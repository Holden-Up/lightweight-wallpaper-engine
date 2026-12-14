//! Custom (Luau) widgets in the engine: runs the script and replays what it
//! drew with Direct2D. Brushes, text formats and images are cached per
//! widget, so a redraw only creates text layouts and path geometry.

use crate::audio::AudioFrame;
use crate::render::{Res, color_f};
use crate::widgets::{Hit, Live, rect_f};
use lwe_common::config::{Color, ScriptWidget};
use lwe_common::layout::RectF;
use lwe_common::lua::{Affine, Align, AudioInfo, DrawCmd, Frame, Inputs, MediaInfo, Paint, ScriptHost, Shape};
use lwe_common::script::{self, Feed};
use lwe_common::sys;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Instant;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::Foundation::GENERIC_READ;
use windows::core::{HSTRING, Result};
use windows_numerics::{Matrix3x2, Vector2};

/// Images are decoded at most this big (per side); scripts scale them when drawing.
const MAX_IMAGE_SIDE: u32 = 2048;

pub struct ScriptRes {
    /// Position in the monitor's widget list.
    pub index: usize,
    /// Monitor px.
    pub rect: RectF,
    name: String,
    feeds: Vec<Feed>,
    host: RefCell<Option<ScriptHost>>,
    /// Why the script isn't running (load or runtime error).
    error: RefCell<Option<String>>,
    /// Redraw requested by the last `draw`: (when drawn, after ms).
    redraw: Cell<Option<(Instant, u32)>>,
    brushes: RefCell<HashMap<Color, ID2D1SolidColorBrush>>,
    formats: RefCell<HashMap<(String, u32, u16), IDWriteTextFormat>>,
    images: RefCell<HashMap<PathBuf, Option<ID2D1Bitmap>>>,
    round: ID2D1StrokeStyle,
}

impl ScriptRes {
    pub fn new(rt: &ID2D1RenderTarget, cfg: &ScriptWidget, index: usize, w: f32, h: f32) -> Result<Self> {
        let rect = cfg.placement.rect_f(w, h);
        let loaded = script::find(&script::widget_dirs(), &cfg.widget).and_then(|pkg| {
            let feeds = pkg.manifest.feeds.clone();
            ScriptHost::load(&pkg, &cfg.settings, rect.w, rect.h).map(|h| (h, feeds))
        });
        let (host, feeds, error) = match loaded {
            Ok((h, feeds)) => (Some(h), feeds, None),
            Err(e) => {
                crate::log!("custom widget {:?}: {e}", cfg.widget);
                (None, Vec::new(), Some(e))
            }
        };
        let round = unsafe {
            let props = D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                dashCap: D2D1_CAP_STYLE_ROUND,
                lineJoin: D2D1_LINE_JOIN_ROUND,
                ..Default::default()
            };
            rt.GetFactory()?.CreateStrokeStyle(&props, None)?
        };
        Ok(Self {
            index,
            rect,
            name: cfg.widget.clone(),
            feeds,
            host: RefCell::new(host),
            error: RefCell::new(error),
            redraw: Cell::new(None),
            brushes: RefCell::new(HashMap::new()),
            formats: RefCell::new(HashMap::new()),
            images: RefCell::new(HashMap::new()),
            round,
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Why the script isn't running, if it isn't.
    pub fn error(&self) -> Option<String> {
        self.error.borrow().clone()
    }

    pub fn wants(&self, feed: Feed) -> bool {
        self.feeds.contains(&feed)
    }

    /// Drawn on the animation layer (it follows the audio).
    pub fn animated(&self) -> bool {
        self.wants(Feed::Audio)
    }

    /// Ms until the script asked to be redrawn.
    pub fn ms_until_change(&self, now: Instant) -> Option<u32> {
        let (at, ms) = self.redraw.get()?;
        Some((ms as u128).saturating_sub(now.saturating_duration_since(at).as_millis()) as u32)
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        (self.wants(Feed::Mouse) && self.rect.contains(x, y)).then_some(Hit::Script { widget: self.index })
    }

    fn inputs<'a>(&self, live: &Live, audio: Option<AudioInfo<'a>>) -> Inputs<'a> {
        let media = self.wants(Feed::Media).then(|| live.media.pick("", live.now)).flatten().map(|t| MediaInfo {
            title: t.title.clone(),
            artist: t.artist.clone(),
            app: t.app.name.clone(),
            browser: t.app.browser,
            playing: t.playing,
            position: t.position(live.now).as_secs_f64(),
            duration: t.duration.as_secs_f64(),
        });
        let hover = live.hover == Some(&Hit::Script { widget: self.index });
        Inputs { time: Some(sys::local_now()), media, audio, hover }
    }

    fn run(&self, inputs: &Inputs) -> Option<Frame> {
        let mut host = self.host.borrow_mut();
        let h = host.as_mut()?;
        let result = h.draw(inputs);
        for line in h.take_prints() {
            crate::log!("[{}] {line}", self.name);
        }
        match result {
            Ok(f) => Some(f),
            Err(e) => {
                crate::log!("custom widget {:?} stopped: {e}", self.name);
                *self.error.borrow_mut() = Some(e);
                *host = None;
                None
            }
        }
    }

    /// Draw on the static layer.
    pub fn draw(&self, rt: &ID2D1RenderTarget, res: &Res, live: &Live) -> Result<()> {
        let frame = self.run(&self.inputs(live, None));
        self.redraw.set(frame.as_ref().and_then(|f| f.redraw_ms).map(|ms| (Instant::now(), ms)));
        self.paint(rt, res, frame.as_ref(), (0.0, 0.0))
    }

    /// Draw on the animation layer (`origin` = the layer's top-left, monitor px).
    pub fn draw_anim(&self, rt: &ID2D1RenderTarget, res: &Res, live: &Live, audio: &AudioFrame, silent: bool, origin: (f32, f32)) -> Result<()> {
        let info = AudioInfo { bands: &audio.bands, wave: &audio.wave, level: audio.level, silent };
        let frame = self.run(&self.inputs(live, Some(info)));
        self.paint(rt, res, frame.as_ref(), origin)
    }

    /// Run the script's `click`. Returns whether it should be redrawn.
    pub fn click(&self, x: f32, y: f32, live: &Live) -> bool {
        let mut host = self.host.borrow_mut();
        let Some(h) = host.as_mut() else { return false };
        match h.click(x - self.rect.x, y - self.rect.y, &self.inputs(live, None)) {
            Ok(had) => had,
            Err(e) => {
                crate::log!("custom widget {:?} stopped: {e}", self.name);
                *self.error.borrow_mut() = Some(e);
                *host = None;
                true
            }
        }
    }

    fn brush(&self, rt: &ID2D1RenderTarget, c: Color) -> Result<ID2D1SolidColorBrush> {
        if let Some(b) = self.brushes.borrow().get(&c) {
            return Ok(b.clone());
        }
        let b = unsafe { rt.CreateSolidColorBrush(&color_f(c, 1.0), None)? };
        let mut cache = self.brushes.borrow_mut();
        if cache.len() > 256 {
            cache.clear(); // a script cycling through colours: don't grow forever
        }
        cache.insert(c, b.clone());
        Ok(b)
    }

    fn format(&self, res: &Res, font: &str, size: f32, weight: u16) -> Result<IDWriteTextFormat> {
        let key = (font.to_string(), (size * 4.0).round() as u32, weight);
        if let Some(f) = self.formats.borrow().get(&key) {
            return Ok(f.clone());
        }
        // Single line, ending in "…" when it doesn't fit (alignment is set per layout).
        let f = res.trimmed_format(font, size, weight)?;
        let mut cache = self.formats.borrow_mut();
        if cache.len() > 64 {
            cache.clear();
        }
        cache.insert(key, f.clone());
        Ok(f)
    }

    fn image(&self, rt: &ID2D1RenderTarget, res: &Res, path: &PathBuf) -> Option<ID2D1Bitmap> {
        if let Some(b) = self.images.borrow().get(path) {
            return b.clone();
        }
        let bitmap = load_asset(rt, res, path);
        if let Err(e) = &bitmap {
            crate::log!("custom widget {:?}: image {}: {e}", self.name, path.display());
        }
        let bitmap = bitmap.ok();
        self.images.borrow_mut().insert(path.clone(), bitmap.clone());
        bitmap
    }

    fn paint(&self, rt: &ID2D1RenderTarget, res: &Res, frame: Option<&Frame>, origin: (f32, f32)) -> Result<()> {
        let (ox, oy) = (self.rect.x - origin.0, self.rect.y - origin.1);
        let clip = RectF::new(ox, oy, self.rect.w, self.rect.h);
        unsafe {
            rt.SetTransform(&identity());
            rt.PushAxisAlignedClip(&rect_f(clip), D2D1_ANTIALIAS_MODE_ALIASED);
        }
        let result = match frame {
            Some(f) => f.cmds.iter().try_for_each(|c| self.paint_cmd(rt, res, c, ox, oy)),
            None => self.paint_error(rt, res, clip),
        };
        unsafe {
            rt.SetTransform(&identity());
            rt.PopAxisAlignedClip();
        }
        result
    }

    fn paint_error(&self, rt: &ID2D1RenderTarget, res: &Res, r: RectF) -> Result<()> {
        let msg = self.error.borrow().clone().unwrap_or_default();
        let card = self.brush(rt, Color { r: 0x60, g: 0x10, b: 0x10, a: 0xc0 })?;
        let edge = self.brush(rt, Color::rgb(0xff, 0x6b, 0x6b))?;
        let text = self.brush(rt, Color::rgb(0xff, 0xff, 0xff))?;
        let size = (r.h / 6.0).clamp(9.0, 15.0);
        let fmt = res.text_format(lwe_common::lua::DEFAULT_FONT, size, 400)?;
        unsafe {
            let rr = D2D1_ROUNDED_RECT { rect: rect_f(r.inset(1.0)), radiusX: 6.0, radiusY: 6.0 };
            rt.FillRoundedRectangle(&rr, &card);
            rt.DrawRoundedRectangle(&rr, &edge, 2.0, None);
            fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
            fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
            fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
            let inner = r.inset(8.0);
            let layout = res.layout(&format!("⚠ {}: {msg}", self.name), &fmt, inner.w.max(1.0), inner.h.max(1.0))?;
            rt.DrawTextLayout(Vector2 { x: inner.x, y: inner.y }, &layout, &text, D2D1_DRAW_TEXT_OPTIONS_CLIP);
        }
        Ok(())
    }

    fn paint_cmd(&self, rt: &ID2D1RenderTarget, res: &Res, cmd: &DrawCmd, ox: f32, oy: f32) -> Result<()> {
        let t = cmd.transform.then(&Affine::translate(ox, oy));
        unsafe {
            rt.SetTransform(&Matrix3x2 { m11: t.m11, m12: t.m12, m21: t.m21, m22: t.m22, m31: t.dx, m32: t.dy });
            match &cmd.shape {
                Shape::Rect { r, radius, paint } => {
                    let b = self.brush(rt, paint_color(paint))?;
                    let rr = D2D1_ROUNDED_RECT { rect: rect_f(*r), radiusX: *radius, radiusY: *radius };
                    match (paint, *radius > 0.0) {
                        (Paint::Fill(_), true) => rt.FillRoundedRectangle(&rr, &b),
                        (Paint::Fill(_), false) => rt.FillRectangle(&rect_f(*r), &b),
                        (Paint::Stroke(_, w), true) => rt.DrawRoundedRectangle(&rr, &b, *w, None),
                        (Paint::Stroke(_, w), false) => rt.DrawRectangle(&rect_f(*r), &b, *w, None),
                    }
                }
                Shape::Circle { cx, cy, r, paint } => {
                    let b = self.brush(rt, paint_color(paint))?;
                    let e = D2D1_ELLIPSE { point: Vector2 { x: *cx, y: *cy }, radiusX: *r, radiusY: *r };
                    match paint {
                        Paint::Fill(_) => rt.FillEllipse(&e, &b),
                        Paint::Stroke(_, w) => rt.DrawEllipse(&e, &b, *w, None),
                    }
                }
                Shape::Line { x1, y1, x2, y2, color, width } => {
                    let b = self.brush(rt, *color)?;
                    rt.DrawLine(Vector2 { x: *x1, y: *y1 }, Vector2 { x: *x2, y: *y2 }, &b, *width, &self.round);
                }
                Shape::Path { points, closed, paint } => {
                    let b = self.brush(rt, paint_color(paint))?;
                    let path = rt.GetFactory()?.CreatePathGeometry()?;
                    let sink = path.Open()?;
                    let v = |p: &(f32, f32)| Vector2 { x: p.0, y: p.1 };
                    let fill = matches!(paint, Paint::Fill(_));
                    sink.BeginFigure(v(&points[0]), if fill { D2D1_FIGURE_BEGIN_FILLED } else { D2D1_FIGURE_BEGIN_HOLLOW });
                    for p in &points[1..] {
                        sink.AddLine(v(p));
                    }
                    sink.EndFigure(if *closed { D2D1_FIGURE_END_CLOSED } else { D2D1_FIGURE_END_OPEN });
                    sink.Close()?;
                    match paint {
                        Paint::Fill(_) => rt.FillGeometry(&path, &b, None),
                        Paint::Stroke(_, w) => rt.DrawGeometry(&path, &b, *w, &self.round),
                    }
                }
                Shape::Text { text, r, color, size, font, weight, align, valign } => {
                    let b = self.brush(rt, *color)?;
                    let fmt = self.format(res, font, *size, *weight)?;
                    let layout = res.layout(text, &fmt, r.w.max(1.0), r.h.max(1.0))?;
                    layout.SetTextAlignment(match align {
                        Align::Start => DWRITE_TEXT_ALIGNMENT_LEADING,
                        Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                        Align::End => DWRITE_TEXT_ALIGNMENT_TRAILING,
                    })?;
                    layout.SetParagraphAlignment(match valign {
                        Align::Start => DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
                        Align::Center => DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                        Align::End => DWRITE_PARAGRAPH_ALIGNMENT_FAR,
                    })?;
                    rt.DrawTextLayout(Vector2 { x: r.x, y: r.y }, &layout, &b, D2D1_DRAW_TEXT_OPTIONS_CLIP);
                }
                Shape::Image { path, r, opacity } => {
                    if let Some(bitmap) = self.image(rt, res, path) {
                        rt.DrawBitmap(&bitmap, Some(&rect_f(*r)), *opacity, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
                    }
                }
            }
        }
        Ok(())
    }
}

fn paint_color(p: &Paint) -> Color {
    match p {
        Paint::Fill(c) | Paint::Stroke(c, _) => *c,
    }
}

fn identity() -> Matrix3x2 {
    Matrix3x2 { m11: 1.0, m12: 0.0, m21: 0.0, m22: 1.0, m31: 0.0, m32: 0.0 }
}

/// Decode an image file from a widget folder, at most [`MAX_IMAGE_SIDE`] per side.
fn load_asset(rt: &ID2D1RenderTarget, res: &Res, path: &std::path::Path) -> Result<ID2D1Bitmap> {
    unsafe {
        let decoder = res.wic.CreateDecoderFromFilename(&HSTRING::from(path.as_os_str()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
        let frame = decoder.GetFrame(0)?;
        let (mut w, mut h) = (0u32, 0u32);
        frame.GetSize(&mut w, &mut h)?;
        let k = (MAX_IMAGE_SIDE as f32 / w.max(h).max(1) as f32).min(1.0);
        let (w, h) = (((w as f32 * k) as u32).max(1), ((h as f32 * k) as u32).max(1));
        Ok(res.prepare(rt, &frame, lwe_common::config::Fit::Stretch, w, h)?.bitmap)
    }
}

//! Renderers for the interactive/live widgets: Now Playing, the app launcher
//! (base layer, redrawn on change) and the audio visualizer (animation layer,
//! redrawn per frame while sound plays). Layout math is shared with the
//! settings preview via `lwe_common::layout`.

use crate::audio::AudioFrame;
use crate::media::MediaState;
use crate::render::{Res, color_f};
use lwe_common::config::{Color, LauncherWidget, NowPlayingWidget, PcStatsWidget, VisualizerWidget, VizColorMode, VizStyle};
use lwe_common::dsp::{bass, resample, smooth};
use lwe_common::layout::{
    LauncherCell, MediaButton, NowPlayingLayout, RectF, bar_rects, launcher_layout, now_playing_layout, pulse_radii, pc_stats_layout, ring_segments, wave_points,
    wave_thickness,
};
use lwe_common::media::fmt_time;
use lwe_common::stats::{self, Stats};
use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Instant;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::{Interface, Result};
use windows_numerics::Vector2;

/// Something clickable on a monitor: (widget index in the monitor's list, what).
#[derive(Clone, Debug, PartialEq)]
pub enum Hit {
    Launch { widget: usize, target: String },
    Media { widget: usize, button: MediaButton },
    /// A custom widget that takes clicks.
    Script { widget: usize },
}

/// Per-frame inputs that aren't part of the config.
pub struct Live<'a> {
    pub media: &'a MediaState,
    pub stats: &'a Stats,
    pub now: Instant,
    pub hover: Option<&'a Hit>,
}

pub fn rect_f(r: RectF) -> D2D_RECT_F {
    D2D_RECT_F { left: r.x, top: r.y, right: r.right(), bottom: r.bottom() }
}

fn rounded(r: RectF, radius: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT { rect: rect_f(r), radiusX: radius, radiusY: radius }
}

/// Icons from Segoe MDL2 Assets (present on Windows 10 and 11).
const ICON_FONT: &str = "Segoe MDL2 Assets";
const GLYPH_PREV: &str = "\u{E892}";
const GLYPH_PLAY: &str = "\u{E768}";
const GLYPH_PAUSE: &str = "\u{E769}";
const GLYPH_NEXT: &str = "\u{E893}";
const GLYPH_MUSIC: &str = "\u{E8D6}";
const ICON_LABEL_FONT: &str = "Segoe UI Variable Text";


/// App icons, decoded once per (target, size) and kept across config reloads
/// (pruned to the ones in use). Failed lookups aren't cached, so an app
/// installed later gets its icon on the next rebuild.
pub type IconCache = RefCell<HashMap<(String, u32), ID2D1Bitmap>>;

// ------------------------------------------------------------------ now playing

pub struct NowPlayingRes {
    cfg: NowPlayingWidget,
    index: usize,
    rect: RectF,
    layout: NowPlayingLayout,
    title: IDWriteTextFormat,
    artist: IDWriteTextFormat,
    source: IDWriteTextFormat,
    times: IDWriteTextFormat,
    icons: IDWriteTextFormat,
    art_glyph: IDWriteTextFormat,
    fg: ID2D1SolidColorBrush,
    soft: ID2D1SolidColorBrush,
    accent: ID2D1SolidColorBrush,
    track: ID2D1SolidColorBrush,
    card: ID2D1SolidColorBrush,
    hover: ID2D1SolidColorBrush,
    shadow: Option<ID2D1SolidColorBrush>,
    /// Album art decoded at the art box size, for one track at a time.
    art: RefCell<Option<(u64, Option<ID2D1Bitmap>)>>,
}

impl NowPlayingRes {
    pub fn new(rt: &ID2D1RenderTarget, res: &Res, cfg: &NowPlayingWidget, index: usize, w: f32, h: f32) -> Result<Self> {
        let rect = cfg.placement.rect_f(w, h);
        let layout = now_playing_layout(rect, cfg.show_art, cfg.show_source, cfg.show_progress, cfg.show_controls);
        let line = |r: RectF, weight: u16| res.trimmed_format(&cfg.font, r.h / 1.3, weight);
        let button_h = layout.buttons.first().map_or(10.0, |b| b.1.h);
        let brush = |c: Color, k: f64| unsafe { rt.CreateSolidColorBrush(&color_f(c, cfg.opacity * k), None) };
        let art_h = layout.art.map_or(10.0, |a| a.h);
        Ok(Self {
            title: line(layout.title, 600)?,
            artist: line(layout.artist, 400)?,
            source: line(layout.source.unwrap_or(layout.artist), 400)?,
            times: res.trimmed_format(&cfg.font, layout.times.map_or(10.0, |t| t.h / 1.4), 400)?,
            icons: res.centered_format(ICON_FONT, button_h * 0.5)?,
            art_glyph: res.centered_format(ICON_FONT, art_h * 0.4)?,
            fg: brush(cfg.color, 1.0)?,
            soft: brush(cfg.color, 0.72)?,
            accent: brush(cfg.accent, 1.0)?,
            track: brush(cfg.color, 0.22)?,
            card: brush(cfg.card_color, 1.0)?,
            hover: brush(Color::rgb(255, 255, 255), 0.16)?,
            shadow: if cfg.shadow { Some(brush(Color { a: 115, ..Color::rgb(0, 0, 0) }, 1.0)?) } else { None },
            cfg: cfg.clone(),
            index,
            rect,
            layout,
            art: RefCell::new(None),
        })
    }

    pub fn visible(&self, live: &Live) -> bool {
        live.media.pick(&self.cfg.preferred_app, live.now).is_some()
    }

    /// Ms until this widget looks different by itself: the next second of
    /// progress while playing, or the moment a paused player hides.
    pub fn ms_until_change(&self, live: &Live) -> Option<u32> {
        let t = live.media.pick(&self.cfg.preferred_app, live.now)?;
        if let Some(hide) = t.hides_at() {
            return Some(hide.saturating_duration_since(live.now).as_millis().clamp(1, u32::MAX as u128) as u32);
        }
        let pos = t.position(live.now);
        let finished = !t.duration.is_zero() && pos >= t.duration; // until the player reports the next track
        (self.cfg.show_progress && !finished).then(|| 1000 - (pos.as_millis() % 1000) as u32)
    }

    /// Text with this widget's optional drop shadow.
    fn text(&self, rt: &ID2D1RenderTarget, res: &Res, text: &str, fmt: &IDWriteTextFormat, r: RectF, brush: &ID2D1SolidColorBrush) -> Result<()> {
        if let Some(shadow) = &self.shadow {
            let off = (r.h * 0.06).max(1.0);
            res.draw_text(rt, text, fmt, RectF { x: r.x + off, y: r.y + off, ..r }, shadow, None)?;
        }
        res.draw_text(rt, text, fmt, r, brush, None)
    }

    pub fn hit(&self, x: f32, y: f32, live: &Live) -> Option<Hit> {
        if !self.visible(live) {
            return None;
        }
        self.layout.buttons.iter().find(|(_, r)| r.contains(x, y)).map(|(button, _)| Hit::Media { widget: self.index, button: *button })
    }

    pub fn draw(&self, rt: &ID2D1RenderTarget, res: &Res, live: &Live) -> Result<()> {
        let Some(track) = live.media.pick(&self.cfg.preferred_app, live.now) else { return Ok(()) };
        let l = &self.layout;
        unsafe {
            if self.cfg.card {
                rt.FillRoundedRectangle(&rounded(self.rect, self.rect.h * 0.08), &self.card);
            }
            if let Some(a) = l.art {
                let mut cache = self.art.borrow_mut();
                if cache.as_ref().is_none_or(|(k, _)| *k != track.art_key) {
                    let bmp = track.art.as_ref().and_then(|bytes| res.decode_fill(rt, bytes, a.w as u32, a.h as u32).ok());
                    *cache = Some((track.art_key, bmp));
                }
                match cache.as_ref().and_then(|(_, b)| b.as_ref()) {
                    Some(bmp) => rt.DrawBitmap(bmp, Some(&rect_f(a)), self.cfg.opacity as f32, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None),
                    None => {
                        rt.FillRoundedRectangle(&rounded(a, a.h * 0.08), &self.track);
                        res.draw_text(rt, GLYPH_MUSIC, &self.art_glyph, a, &self.soft, None)?;
                    }
                }
            }
            self.text(rt, res, if track.title.is_empty() { "Unknown title" } else { &track.title }, &self.title, l.title, &self.fg)?;
            self.text(rt, res, &track.artist, &self.artist, l.artist, &self.soft)?;
            if let Some(s) = l.source {
                let label = if track.app.browser { format!("{} · browser", track.app.name) } else { track.app.name.clone() };
                self.text(rt, res, &label, &self.source, s, &self.accent)?;
            }
            if let (Some(bar), Some(times)) = (l.bar, l.times) {
                let pos = track.position(live.now);
                rt.FillRoundedRectangle(&rounded(bar, bar.h / 2.0), &self.track);
                if !track.duration.is_zero() {
                    let done = (pos.as_secs_f32() / track.duration.as_secs_f32()).clamp(0.0, 1.0);
                    rt.FillRoundedRectangle(&rounded(RectF { w: (bar.w * done).max(bar.h), ..bar }, bar.h / 2.0), &self.accent);
                }
                let total = if track.duration.is_zero() { "live".to_string() } else { fmt_time(track.duration) };
                res.draw_text(rt, &fmt_time(pos), &self.times, times, &self.soft, None)?;
                res.draw_text(rt, &total, &self.times, times, &self.soft, Some(DWRITE_TEXT_ALIGNMENT_TRAILING))?;
            }
            for (button, r) in &l.buttons {
                let (glyph, enabled) = match button {
                    MediaButton::Previous => (GLYPH_PREV, track.can_prev),
                    MediaButton::PlayPause => (if track.playing { GLYPH_PAUSE } else { GLYPH_PLAY }, track.can_toggle),
                    MediaButton::Next => (GLYPH_NEXT, track.can_next),
                };
                let hovered = matches!(live.hover, Some(Hit::Media { widget, button: b }) if *widget == self.index && b == button);
                if hovered && enabled {
                    let (cx, cy) = r.center();
                    let e = D2D1_ELLIPSE { point: Vector2 { x: cx, y: cy }, radiusX: r.w / 2.0, radiusY: r.h / 2.0 };
                    rt.FillEllipse(&e, &self.hover);
                }
                res.draw_text(rt, glyph, &self.icons, *r, if enabled { &self.fg } else { &self.track }, None)?;
            }
        }
        Ok(())
    }
}

// ------------------------------------------------------------------ pc stats

pub struct PcStatsRes {
    pub cfg: PcStatsWidget,
    rect: RectF,
    /// All rows' text is the same size.
    text: IDWriteTextFormat,
    fg: ID2D1SolidColorBrush,
    soft: ID2D1SolidColorBrush,
    accent: ID2D1SolidColorBrush,
    track: ID2D1SolidColorBrush,
    card: ID2D1SolidColorBrush,
    shadow: Option<ID2D1SolidColorBrush>,
}

impl PcStatsRes {
    pub fn new(rt: &ID2D1RenderTarget, res: &Res, cfg: &PcStatsWidget, w: f32, h: f32) -> Result<Self> {
        let rect = cfg.placement.rect_f(w, h);
        let bars: Vec<bool> = stats::rows(cfg, &Stats::default()).iter().map(|r| r.percent.is_some()).collect();
        let text_h = pc_stats_layout(rect, &bars).first().map_or(10.0, |r| r.label.h);
        let brush = |c: Color, k: f64| unsafe { rt.CreateSolidColorBrush(&color_f(c, cfg.opacity * k), None) };
        Ok(Self {
            text: res.trimmed_format(&cfg.font, text_h / 1.3, 400)?,
            fg: brush(cfg.color, 1.0)?,
            soft: brush(cfg.color, 0.72)?,
            accent: brush(cfg.accent, 1.0)?,
            track: brush(cfg.color, 0.22)?,
            card: brush(cfg.card_color, 1.0)?,
            shadow: if cfg.shadow { Some(brush(Color { a: 115, ..Color::rgb(0, 0, 0) }, 1.0)?) } else { None },
            cfg: cfg.clone(),
            rect,
        })
    }

    /// Whether going from `old` to `new` changes anything on screen.
    pub fn looks_different(&self, old: &Stats, new: &Stats) -> bool {
        stats::rows(&self.cfg, old) != stats::rows(&self.cfg, new)
    }

    pub fn draw(&self, rt: &ID2D1RenderTarget, res: &Res, live: &Live) -> Result<()> {
        let rows = stats::rows(&self.cfg, live.stats);
        let bars: Vec<bool> = rows.iter().map(|r| r.percent.is_some()).collect();
        if self.cfg.card {
            let radius = self.rect.h.min(self.rect.w) * 0.06;
            unsafe { rt.FillRoundedRectangle(&rounded(self.rect, radius), &self.card) };
        }
        for (row, l) in rows.iter().zip(pc_stats_layout(self.rect, &bars)) {
            let value_align = if l.stacked { DWRITE_TEXT_ALIGNMENT_LEADING } else { DWRITE_TEXT_ALIGNMENT_TRAILING };
            let texts = [(&row.label, l.label, &self.soft, None), (&row.value, l.value, &self.fg, Some(value_align))];
            for (text, r, brush, align) in texts {
                if let Some(shadow) = &self.shadow {
                    let off = (r.h * 0.06).max(1.0);
                    res.draw_text(rt, text, &self.text, RectF { x: r.x + off, y: r.y + off, ..r }, shadow, align)?;
                }
                res.draw_text(rt, text, &self.text, r, brush, align)?;
            }
            if let (Some(bar), Some(percent)) = (l.bar, row.percent) {
                unsafe { rt.FillRoundedRectangle(&rounded(bar, bar.h / 2.0), &self.track) };
                if percent > 0 {
                    let w = (bar.w * percent as f32 / 100.0).max(bar.h);
                    unsafe { rt.FillRoundedRectangle(&rounded(RectF { w, ..bar }, bar.h / 2.0), &self.accent) };
                }
            }
        }
        Ok(())
    }
}

// ------------------------------------------------------------------ launcher

struct LaunchCell {
    layout: LauncherCell,
    name: String,
    target: String,
    icon_key: (String, u32),
    icon: Option<ID2D1Bitmap>,
}

pub struct LauncherRes {
    index: usize,
    rect: RectF,
    card: Option<ID2D1SolidColorBrush>,
    cells: Vec<LaunchCell>,
    label_fmt: Option<IDWriteTextFormat>,
    label: ID2D1SolidColorBrush,
    hover: ID2D1SolidColorBrush,
}

impl LauncherRes {
    pub fn new(rt: &ID2D1RenderTarget, res: &Res, icons: &IconCache, cfg: &LauncherWidget, index: usize, w: f32, h: f32) -> Result<Self> {
        let rect = cfg.placement.rect_f(w, h);
        let cells = launcher_layout(rect, cfg.items.len(), cfg.columns, cfg.show_labels);
        let label_h = cells.first().and_then(|c| c.label).map_or(10.0, |l| l.h);
        let mut out = Vec::new();
        for (cell, item) in cells.into_iter().zip(&cfg.items) {
            // Icons are fetched at a standard size at/above the cell's, so the
            // shell can return its crispest image.
            let size = [32u32, 48, 64, 96, 128, 256].into_iter().find(|s| *s as f32 >= cell.icon.w).unwrap_or(256);
            let key = (item.target.clone(), size);
            let cached = icons.borrow().get(&key).cloned();
            let icon = cached.or_else(|| {
                let bmp = res.icon(rt, &item.target, size)?;
                icons.borrow_mut().insert(key.clone(), bmp.clone());
                Some(bmp)
            });
            out.push(LaunchCell { layout: cell, name: item.name.clone(), target: item.target.clone(), icon_key: key, icon });
        }
        Ok(Self {
            index,
            rect,
            card: if cfg.card { Some(unsafe { rt.CreateSolidColorBrush(&color_f(cfg.card_color, 1.0), None)? }) } else { None },
            label_fmt: if cfg.show_labels { Some(res.centered_trimmed(ICON_LABEL_FONT, label_h / 1.5)?) } else { None },
            label: unsafe { rt.CreateSolidColorBrush(&color_f(cfg.label_color, 1.0), None)? },
            hover: unsafe { rt.CreateSolidColorBrush(&color_f(Color::rgb(255, 255, 255), 0.14), None)? },
            cells: out,
        })
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        self.cells.iter().find(|c| c.layout.cell.contains(x, y)).map(|c| Hit::Launch { widget: self.index, target: c.target.clone() })
    }

    pub fn icon_keys(&self) -> impl Iterator<Item = (String, u32)> + '_ {
        self.cells.iter().map(|c| c.icon_key.clone())
    }

    pub fn draw(&self, rt: &ID2D1RenderTarget, res: &Res, live: &Live) -> Result<()> {
        unsafe {
            if let Some(card) = &self.card {
                rt.FillRoundedRectangle(&rounded(self.rect, self.rect.w.min(self.rect.h) * 0.06), card);
            }
            for LaunchCell { layout: cell, name, target, icon: bmp, .. } in &self.cells {
                let hovered = matches!(live.hover, Some(Hit::Launch { widget, target: t }) if *widget == self.index && t == target);
                let mut icon = cell.icon;
                if hovered {
                    rt.FillRoundedRectangle(&rounded(cell.cell.inset(2.0), cell.cell.w.min(cell.cell.h) * 0.12), &self.hover);
                    let grow = icon.w * 0.06;
                    icon = RectF::new(icon.x - grow, icon.y - grow, icon.w + 2.0 * grow, icon.h + 2.0 * grow);
                }
                match bmp {
                    Some(b) => rt.DrawBitmap(b, Some(&rect_f(icon)), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None),
                    None => rt.FillRoundedRectangle(&rounded(icon, icon.w * 0.2), &self.hover),
                }
                if let (Some(fmt), Some(label)) = (&self.label_fmt, cell.label) {
                    res.draw_text(rt, name, fmt, label, &self.label, None)?;
                }
            }
        }
        Ok(())
    }
}


// ------------------------------------------------------------------ visualizer

pub struct VizRes {
    cfg: VisualizerWidget,
    /// Widget box in monitor pixels.
    pub rect: RectF,
    /// Smoothed values from the previous frame (bars, or wave samples).
    state: RefCell<Vec<f32>>,
    brush: RefCell<Option<((Color, Color), ID2D1Brush)>>,
    /// Pulse style: one radial brush, resized and faded per frame.
    glow: RefCell<Option<(Color, ID2D1RadialGradientBrush)>>,
}

/// Values below this count as "at rest": the animation can stop.
const REST: f32 = 0.01;

impl VizRes {
    pub fn new(cfg: &VisualizerWidget, w: f32, h: f32) -> Self {
        let n = match cfg.style {
            VizStyle::Wave => 128,
            VizStyle::Pulse => 1,
            _ => cfg.bars as usize,
        };
        Self { cfg: cfg.clone(), rect: cfg.placement.rect_f(w, h), state: RefCell::new(vec![0.0; n]), brush: RefCell::new(None), glow: RefCell::new(None) }
    }

    pub fn uses_album_art(&self) -> bool {
        self.cfg.color_mode == VizColorMode::AlbumArt
    }

    fn colors(&self, art: Option<(Color, Color)>) -> (Color, Color) {
        match self.cfg.color_mode {
            VizColorMode::Solid => (self.cfg.color, self.cfg.color),
            VizColorMode::Gradient => (self.cfg.color, self.cfg.color2),
            VizColorMode::AlbumArt => art.unwrap_or((self.cfg.color, self.cfg.color2)),
        }
    }

    /// Brush across the widget (in layer coordinates), rebuilt only when colours change.
    fn brush(&self, rt: &ID2D1RenderTarget, r: RectF, colors: (Color, Color)) -> Result<ID2D1Brush> {
        if let Some((c, b)) = self.brush.borrow().as_ref()
            && *c == colors {
                return Ok(b.clone());
            }
        let op = self.cfg.opacity;
        let brush: ID2D1Brush = unsafe {
            if colors.0 == colors.1 {
                rt.CreateSolidColorBrush(&color_f(colors.0, op), None)?.cast()?
            } else {
                let stops = [
                    D2D1_GRADIENT_STOP { position: 0.0, color: color_f(colors.0, op) },
                    D2D1_GRADIENT_STOP { position: 1.0, color: color_f(colors.1, op) },
                ];
                let coll = rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
                let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: Vector2 { x: r.x, y: r.y },
                    endPoint: Vector2 { x: r.right(), y: r.y },
                };
                rt.CreateLinearGradientBrush(&props, None, &coll)?.cast()?
            }
        };
        *self.brush.borrow_mut() = Some((colors, brush.clone()));
        Ok(brush)
    }

    /// Advance the animation from `frame` and draw at `origin` (the layer's
    /// top-left in monitor px). Returns false once everything is at rest.
    pub fn draw(&self, rt: &ID2D1RenderTarget, frame: &AudioFrame, silent: bool, art: Option<(Color, Color)>, origin: (f32, f32)) -> Result<bool> {
        let r = RectF::new(self.rect.x - origin.0, self.rect.y - origin.1, self.rect.w, self.rect.h);
        let (smoothing, gain) = (self.cfg.smoothing as f32, self.cfg.sensitivity as f32);
        let mut state = self.state.borrow_mut();
        let n = state.len();
        // Targets: bands resampled to n (or wave samples); zeros when silent.
        let targets: Vec<f32> = match self.cfg.style {
            _ if silent => vec![0.0; n],
            VizStyle::Wave => resample(&frame.wave, n),
            VizStyle::Pulse => vec![bass(&frame.bands)],
            _ => resample(&frame.bands, n),
        };
        for (s, t) in state.iter_mut().zip(&targets) {
            *s = if self.cfg.style == VizStyle::Wave {
                // Signed samples: ease toward the target instead of rise/fall.
                *s + ((t * gain).clamp(-1.0, 1.0) - *s) * (1.0 - smoothing * 0.8)
            } else {
                smooth(*s, *t, smoothing, gain)
            };
        }
        let moving = state.iter().any(|v| v.abs() > REST);
        let brush = self.brush(rt, r, self.colors(art))?;
        unsafe {
            match self.cfg.style {
                VizStyle::Bars => {
                    for b in bar_rects(r, &state, self.cfg.mirror, self.cfg.thickness as f32) {
                        if self.cfg.rounded {
                            rt.FillRoundedRectangle(&rounded(b, b.w / 2.0), &brush);
                        } else {
                            rt.FillRectangle(&rect_f(b), &brush);
                        }
                    }
                }
                VizStyle::Wave => {
                    let factory = rt.GetFactory()?;
                    let mirrors: &[f32] = if self.cfg.mirror { &[1.0, -1.0] } else { &[1.0] };
                    for &sign in mirrors {
                        let pts = wave_points(r, &state, sign);
                        let path = factory.CreatePathGeometry()?;
                        let sink = path.Open()?;
                        let v = |p: (f32, f32)| Vector2 { x: p.0, y: p.1 };
                        sink.BeginFigure(v(pts[0]), D2D1_FIGURE_BEGIN_HOLLOW);
                        for p in &pts[1..] {
                            sink.AddLine(v(*p));
                        }
                        sink.EndFigure(D2D1_FIGURE_END_OPEN);
                        sink.Close()?;
                        rt.DrawGeometry(&path, &brush, wave_thickness(self.cfg.thickness as f32), None);
                    }
                }
                VizStyle::Ring => {
                    let (segs, width) = ring_segments(r, &state, self.cfg.thickness as f32);
                    for (a, b) in segs {
                        rt.DrawLine(Vector2 { x: a.0, y: a.1 }, Vector2 { x: b.0, y: b.1 }, &brush, width, None);
                    }
                }
                VizStyle::Pulse => {
                    let level = state[0];
                    let (c0, _) = self.colors(art);
                    let mut glow = self.glow.borrow_mut();
                    if glow.as_ref().is_none_or(|(c, _)| *c != c0) {
                        let stops = [
                            D2D1_GRADIENT_STOP { position: 0.0, color: color_f(c0, 1.0) },
                            D2D1_GRADIENT_STOP { position: 1.0, color: color_f(c0, 0.0) },
                        ];
                        let coll = rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
                        let (cx, cy) = r.center();
                        let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                            center: Vector2 { x: cx, y: cy },
                            gradientOriginOffset: Vector2 { x: 0.0, y: 0.0 },
                            radiusX: r.w / 2.0,
                            radiusY: r.h / 2.0,
                        };
                        *glow = Some((c0, rt.CreateRadialGradientBrush(&props, None, &coll)?));
                    }
                    if let Some((_, g)) = glow.as_ref() {
                        let (rx, ry) = pulse_radii(r, level);
                        g.SetRadiusX(rx);
                        g.SetRadiusY(ry);
                        g.SetOpacity(self.cfg.opacity as f32 * level);
                        rt.FillRectangle(&rect_f(r), g);
                    }
                }
            }
        }
        Ok(moving)
    }
}

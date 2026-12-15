//! Rendering. Per monitor, a [`Content`] holds everything prepared from the
//! config (background, clocks, Now Playing, launcher, visualizers), built once
//! per config change; a frame only lays out changing text and draws.
//!
//! Each monitor's window shows a DirectComposition tree with two layers: the
//! static layer (background + widgets, redrawn only on change) and, when there
//! are visualizers, a small animation layer covering just them, redrawn per
//! frame while sound plays.
//!
//! Content draws onto any Direct2D render target: the live wallpaper (D3D11 +
//! DirectComposition) and `--render-test` (WIC bitmap → PNG) share the code.

use lwe_common::clock::{self, ClockTime, LineKind};
use lwe_common::config::{Background, ClockWidget, Color, DEFAULT_BG_TOP, Fit, MonitorConfig, Widget};
use lwe_common::layout::{RectF, gradient_line};
use lwe_common::sys::{self, TimeZone};
use crate::audio::AudioFrame;
use crate::script_widget::ScriptRes;
use crate::widgets::{Hit, IconCache, LauncherRes, Live, NowPlayingRes, PcStatsRes, VizRes};
use lwe_common::script::Feed;
use std::path::Path;
use windows::Win32::Foundation::{D2DERR_RECREATE_TARGET, HMODULE, HWND};
pub(crate) use crate::res::{BLACK, ImageRes, Res, TRANSPARENT, color_f, metrics};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::{Interface, Result};
use windows_numerics::Vector2;

// ---------------------------------------------------------------- content


enum BgRes {
    Overlay,
    Color(D2D1_COLOR_F),
    Gradient(D2D1_COLOR_F, ID2D1LinearGradientBrush),
    Image(ImageRes),
}

struct Line {
    kind: LineKind,
    fmt: IDWriteTextFormat,
    top: f32,
    height: f32,
}

pub(crate) struct ClockRes {
    cfg: ClockWidget,
    tz: Option<TimeZone>,
    left: f32,
    pub(crate) width: f32,
    lines: Vec<Line>,
    shadow_offset: f32,
    // Brushes depend only on the config, so they're made once, not per frame.
    main: ID2D1SolidColorBrush,
    soft: ID2D1SolidColorBrush,
    shadow: Option<ID2D1SolidColorBrush>,
}

impl ClockRes {
    fn new(rt: &ID2D1RenderTarget, res: &Res, cfg: &ClockWidget, w: f32, h: f32) -> Result<Self> {
        let (l, t, r, b) = cfg.placement.rect(w as f64, h as f64);
        let (bw, bh) = ((r - l) as f32, (b - t) as f32);
        let mut lines = Vec::new();
        let mut top = t as f32;
        for (kind, share) in clock::line_shares(!cfg.label.is_empty(), cfg.show_date) {
            let height = bh * share;
            let (samples, weight) = match kind {
                LineKind::Label => (vec![cfg.label.clone()], 400),
                LineKind::Time => (clock::time_samples(cfg.hour24, cfg.show_seconds), cfg.weight),
                LineKind::Date => (clock::date_samples(cfg.date_format), 400),
            };
            let size = res.fit_size(&cfg.font, weight, &samples, height / 1.25, bw * 0.98)?;
            lines.push(Line { kind, fmt: res.text_format(&cfg.font, size, weight)?, top, height });
            top += height;
        }
        let tz = sys::find_time_zone(&cfg.time_zone);
        if tz.is_none() && !cfg.time_zone.is_empty() {
            crate::log!("unknown time zone {:?}; showing local time", cfg.time_zone);
        }
        let brush = |c: Color, opacity: f64| unsafe { rt.CreateSolidColorBrush(&color_f(c, opacity), None) };
        Ok(Self {
            cfg: cfg.clone(),
            tz,
            left: l as f32,
            width: bw,
            lines,
            shadow_offset: (bh * 0.006).max(1.5),
            main: brush(cfg.color, cfg.opacity)?,
            soft: brush(cfg.color, cfg.opacity * 0.8)?,
            shadow: if cfg.shadow { Some(brush(Color { a: 115, ..Color::rgb(0, 0, 0) }, cfg.opacity)?) } else { None },
        })
    }

    fn now(&self) -> ClockTime {
        self.tz.as_ref().map(TimeZone::now).unwrap_or_else(sys::local_now)
    }

    fn text(&self, kind: LineKind, t: &ClockTime) -> String {
        match kind {
            LineKind::Label => self.cfg.label.clone(),
            LineKind::Time => t.time_text(self.cfg.hour24, self.cfg.show_seconds),
            LineKind::Date => t.date_text(self.cfg.date_format),
        }
    }

    /// Text layouts for the current time (the text changes, so these are per frame).
    pub(crate) fn layouts(&self, res: &Res, t: &ClockTime) -> Result<Vec<(IDWriteTextLayout, f32)>> {
        self.lines
            .iter()
            .map(|line| Ok((res.layout(&self.text(line.kind, t), &line.fmt, self.width, line.height)?, line.top)))
            .collect()
    }

    fn draw(&self, rt: &ID2D1RenderTarget, res: &Res, t: &ClockTime) -> Result<()> {
        let layouts = self.layouts(res, t)?;
        unsafe {
            if let Some(shadow) = &self.shadow {
                for (layout, top) in &layouts {
                    let origin = Vector2 { x: self.left + self.shadow_offset, y: top + self.shadow_offset };
                    rt.DrawTextLayout(origin, layout, shadow, D2D1_DRAW_TEXT_OPTIONS_NONE);
                }
            }
            for ((layout, top), line) in layouts.iter().zip(&self.lines) {
                let brush = if line.kind == LineKind::Time { &self.main } else { &self.soft };
                rt.DrawTextLayout(Vector2 { x: self.left, y: *top }, layout, brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
            }
        }
        Ok(())
    }
}

/// Prepare a background. Returns whether it fell back because a file failed to
/// load (the app retries those later, e.g. once the file appears).
fn make_background(rt: &ID2D1RenderTarget, res: &Res, bg: &Background, w: u32, h: u32, image: Option<&Path>) -> Result<(BgRes, bool)> {
    let fallback = || BgRes::Color(color_f(DEFAULT_BG_TOP, 1.0));
    let load = |path: &str, fit: Fit| match res.load_image(rt, path, fit, w, h) {
        Ok(img) => (BgRes::Image(img), false),
        Err(e) => {
            crate::log!("background image {path:?}: {e}");
            (fallback(), true)
        }
    };
    Ok(match bg {
        Background::Overlay => (BgRes::Overlay, false),
        Background::Color { color } => (BgRes::Color(color_f(*color, 1.0)), false),
        Background::Gradient { from, to, angle } => {
            let stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: color_f(*from, 1.0) },
                D2D1_GRADIENT_STOP { position: 1.0, color: color_f(*to, 1.0) },
            ];
            let ((x0, y0), (x1, y1)) = gradient_line(*angle, w as f64, h as f64);
            unsafe {
                let coll = rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
                let brush = rt.CreateLinearGradientBrush(
                    &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: Vector2 { x: x0 as f32, y: y0 as f32 },
                        endPoint: Vector2 { x: x1 as f32, y: y1 as f32 },
                    },
                    None,
                    &coll,
                )?;
                (BgRes::Gradient(color_f(*from, 1.0), brush), false)
            }
        }
        Background::Image { path, fit } => load(path, *fit),
        Background::Slideshow { fit, .. } => match image {
            Some(p) => load(&p.to_string_lossy(), *fit),
            // Empty or unreadable folder: retry later in case images show up.
            None => (fallback(), true),
        },
    })
}

/// A static-layer widget (drawn only when something changes).
// A monitor has a handful of widgets: boxing them would only add indirection.
#[allow(clippy::large_enum_variant)]
pub(crate) enum Item {
    Clock(ClockRes),
    NowPlaying(NowPlayingRes),
    Launcher(LauncherRes),
    PcStats(PcStatsRes),
    Script(ScriptRes),
}

/// Everything needed to draw one monitor, prepared from its config. A frame
/// reuses all of it; only text layouts for changing text are made per frame.
/// Animated widgets (visualizers) are kept apart: they draw on the monitor's
/// animation layer so the static content isn't redrawn with them.
pub struct Content {
    bg: BgRes,
    /// The background fell back because an image/folder couldn't be loaded.
    pub bg_failed: bool,
    pub(crate) items: Vec<Item>,
    pub(crate) viz: Vec<VizRes>,
    /// Custom widgets that follow the audio (drawn on the animation layer).
    pub(crate) anim_scripts: Vec<ScriptRes>,
    width: u32,
    height: u32,
}

impl Content {
    /// `image` is the slideshow's current file (ignored for other backgrounds).
    pub fn new(
        rt: &ID2D1RenderTarget,
        res: &Res,
        icons: &IconCache,
        cfg: &MonitorConfig,
        w: u32,
        h: u32,
        image: Option<&Path>,
    ) -> Result<Self> {
        let (bg, bg_failed) = make_background(rt, res, &cfg.background, w, h, image)?;
        let (wf, hf) = (w as f32, h as f32);
        let mut items = Vec::new();
        let mut viz = Vec::new();
        let mut anim_scripts = Vec::new();
        for (i, widget) in cfg.widgets.iter().enumerate() {
            match widget {
                Widget::Clock(c) => items.push(Item::Clock(ClockRes::new(rt, res, c, wf, hf)?)),
                Widget::NowPlaying(n) => items.push(Item::NowPlaying(NowPlayingRes::new(rt, res, n, i, wf, hf)?)),
                Widget::Launcher(l) => items.push(Item::Launcher(LauncherRes::new(rt, res, icons, l, i, wf, hf)?)),
                Widget::PcStats(s) => items.push(Item::PcStats(PcStatsRes::new(rt, res, s, wf, hf)?)),
                Widget::Visualizer(v) => viz.push(VizRes::new(v, wf, hf)),
                Widget::Script(sw) => {
                    let script = ScriptRes::new(rt, sw, i, wf, hf)?;
                    if script.animated() {
                        anim_scripts.push(script);
                    } else {
                        items.push(Item::Script(script));
                    }
                }
            }
        }
        Ok(Self { bg, bg_failed, items, viz, anim_scripts, width: w, height: h })
    }

    /// Swap just the background (slideshow step), keeping the prepared widgets.
    pub fn set_background(&mut self, rt: &ID2D1RenderTarget, res: &Res, bg: &Background, image: Option<&Path>) -> Result<()> {
        // Release the old bitmap first so two monitor-sized images never coexist.
        self.bg = BgRes::Overlay;
        (self.bg, self.bg_failed) = make_background(rt, res, bg, self.width, self.height, image)?;
        Ok(())
    }

    /// Milliseconds until the static layer's content next changes by itself
    /// (a clock's second, a Now Playing progress second).
    pub fn ms_until_change(&self, live: &Live) -> Option<u32> {
        self.items
            .iter()
            .filter_map(|item| match item {
                Item::Clock(c) => Some(c.now().ms_until_change(c.cfg.show_seconds)),
                Item::NowPlaying(n) => n.ms_until_change(live),
                Item::Launcher(_) => None,
                Item::PcStats(_) => None, // redrawn when a read finds new numbers
                Item::Script(s) => s.ms_until_change(live.now),
            })
            .min()
    }

    /// Launcher icon cache keys this content uses (for pruning the cache).
    pub fn icon_keys(&self) -> Vec<(String, u32)> {
        self.items.iter().filter_map(|i| if let Item::Launcher(l) = i { Some(l) } else { None }).flat_map(|l| l.icon_keys()).collect()
    }

    fn scripts(&self) -> impl Iterator<Item = &ScriptRes> {
        self.items.iter().filter_map(|i| if let Item::Script(s) = i { Some(s) } else { None }).chain(&self.anim_scripts)
    }

    pub fn pc_stats(&self) -> impl Iterator<Item = &PcStatsRes> {
        self.items.iter().filter_map(|i| if let Item::PcStats(s) = i { Some(s) } else { None })
    }

    /// Something here shows or follows what's playing.
    pub fn has_now_playing(&self) -> bool {
        self.items.iter().any(|i| matches!(i, Item::NowPlaying(_))) || self.scripts().any(|s| s.wants(Feed::Media))
    }

    pub fn has_clickables(&self) -> bool {
        self.items.iter().any(|i| matches!(i, Item::NowPlaying(_) | Item::Launcher(_))) || self.scripts().any(|s| s.wants(Feed::Mouse))
    }

    /// Something here animates with the audio (visualizers, audio scripts).
    pub fn has_visualizers(&self) -> bool {
        !self.viz.is_empty() || !self.anim_scripts.is_empty()
    }

    pub fn wants_art_colors(&self) -> bool {
        self.viz.iter().any(VizRes::uses_album_art)
    }

    /// The area the animation layer must cover (monitor px), if any.
    pub fn anim_rect(&self) -> Option<RectF> {
        let (w, h) = (self.width as f32, self.height as f32);
        let mut it = self.viz.iter().map(|v| v.rect).chain(self.anim_scripts.iter().map(|s| s.rect));
        let first = it.next()?;
        let (l, t, r, b) = it.fold((first.x, first.y, first.right(), first.bottom()), |(l, t, r, b), v| {
            (l.min(v.x), t.min(v.y), r.max(v.right()), b.max(v.bottom()))
        });
        let (l, t, r, b) = (l.max(0.0).floor(), t.max(0.0).floor(), r.min(w).ceil(), b.min(h).ceil());
        (r - l >= 1.0 && b - t >= 1.0).then(|| RectF::new(l, t, r - l, b - t))
    }

    /// What's clickable at (x, y) in monitor pixels. Later widgets are on top.
    pub fn hit(&self, x: f32, y: f32, live: &Live) -> Option<Hit> {
        // The animation layer is above the static one.
        self.anim_scripts.iter().rev().find_map(|s| s.hit(x, y)).or_else(|| {
            self.items.iter().rev().find_map(|item| match item {
                Item::NowPlaying(n) => n.hit(x, y, live),
                Item::Launcher(l) => l.hit(x, y),
                Item::Script(s) => s.hit(x, y),
                Item::Clock(_) | Item::PcStats(_) => None,
            })
        })
    }

    /// Pass a click to custom widget `widget`. Returns (redraw static layer, redraw animation layer).
    pub fn click_script(&self, widget: usize, x: f32, y: f32, live: &Live) -> (bool, bool) {
        if let Some(s) = self.anim_scripts.iter().find(|s| s.index == widget) {
            return (false, s.click(x, y, live));
        }
        let hit = self.scripts().find(|s| s.index == widget).is_some_and(|s| s.click(x, y, live));
        (hit, false)
    }

    /// Draw the static layer. Caller wraps this in BeginDraw/EndDraw.
    pub fn draw(&self, rt: &ID2D1RenderTarget, res: &Res, live: &Live) -> Result<()> {
        let full = D2D_RECT_F { left: 0.0, top: 0.0, right: self.width as f32, bottom: self.height as f32 };
        unsafe {
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            match &self.bg {
                // Fully transparent: the Windows wallpaper shows through.
                BgRes::Overlay => rt.Clear(Some(&TRANSPARENT)),
                BgRes::Color(c) => rt.Clear(Some(c)),
                BgRes::Gradient(c, brush) => {
                    rt.Clear(Some(c));
                    rt.FillRectangle(&full, brush);
                }
                BgRes::Image(img) => {
                    rt.Clear(Some(&BLACK));
                    match &img.tile {
                        Some(brush) => rt.FillRectangle(&full, brush),
                        None => rt.DrawBitmap(&img.bitmap, Some(&img.dst), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None),
                    }
                }
            }
        }
        for item in &self.items {
            match item {
                Item::Clock(c) => c.draw(rt, res, &c.now())?,
                Item::NowPlaying(n) => n.draw(rt, res, live)?,
                Item::Launcher(l) => l.draw(rt, res, live)?,
                Item::PcStats(s) => s.draw(rt, res, live)?,
                Item::Script(s) => s.draw(rt, res, live)?,
            }
        }
        Ok(())
    }

    /// Draw the animation layer (origin = layer's top-left in monitor px).
    /// Returns whether anything is still moving.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_anim(
        &self,
        rt: &ID2D1RenderTarget,
        res: &Res,
        live: &Live,
        frame: &AudioFrame,
        silent: bool,
        art: Option<(Color, Color)>,
        origin: (f32, f32),
    ) -> Result<bool> {
        unsafe { rt.Clear(Some(&TRANSPARENT)) };
        let mut moving = false;
        for v in &self.viz {
            moving |= v.draw(rt, frame, silent, art, origin)?;
        }
        for s in &self.anim_scripts {
            s.draw_anim(rt, res, live, frame, silent, origin)?;
            moving |= !silent;
        }
        Ok(moving)
    }
}

// ---------------------------------------------------------------- live output

pub struct Gfx {
    /// Software rasterizer fallback (e.g. during a driver reset): costs CPU, so the
    /// app retries hardware later.
    pub is_warp: bool,
    _d3d: ID3D11Device,
    dxgi_factory: IDXGIFactory2,
    d3d_unknown: windows::core::IUnknown,
    dcomp: IDCompositionDevice,
    ctx: ID2D1DeviceContext,
    res: Res,
    icons: IconCache,
}

/// A swapchain and the D2D bitmap that draws into it.
struct Chain {
    swapchain: IDXGISwapChain1,
    target: ID2D1Bitmap1,
}

/// The per-monitor animation layer: a small transparent surface over the
/// static one, covering only the animated widgets.
struct Layer {
    chain: Chain,
    visual: IDCompositionVisual,
    rect: RectF,
}

pub struct Surface {
    chain: Chain,
    // The composition tree: root → [static visual, animation layer visual].
    _dcomp_target: IDCompositionTarget,
    root: IDCompositionVisual,
    base: IDCompositionVisual,
    layer: Option<Layer>,
    pub width: u32,
    pub height: u32,
}

/// Outcome of a frame that the caller has to react to.
pub enum FrameError {
    /// GPU device was lost or reset: rebuild all graphics.
    DeviceLost,
    Other(windows::core::Error),
}

impl From<windows::core::Error> for FrameError {
    fn from(e: windows::core::Error) -> Self {
        let code = e.code();
        if code == DXGI_ERROR_DEVICE_REMOVED || code == DXGI_ERROR_DEVICE_RESET || code == D2DERR_RECREATE_TARGET {
            FrameError::DeviceLost
        } else {
            FrameError::Other(e)
        }
    }
}

fn create_d3d(driver: D3D_DRIVER_TYPE) -> Result<ID3D11Device> {
    // The driver's helper threads speed up games; for a few shapes a second
    // they only cost memory (about 20 threads and 2 MB with NVIDIA). WARP
    // draws on the CPU, so it keeps its threads.
    let mut flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
    if driver == D3D_DRIVER_TYPE_HARDWARE {
        flags |= D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS;
    }
    let mut device = None;
    unsafe {
        D3D11CreateDevice(
            None,
            driver,
            HMODULE::default(),
            flags,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            None,
        )?;
    }
    Ok(device.expect("D3D11CreateDevice returned no device"))
}

/// Cheap probe: can a hardware D3D device be created right now?
pub fn hardware_available() -> bool {
    create_d3d(D3D_DRIVER_TYPE_HARDWARE).is_ok()
}

impl Gfx {
    pub fn new() -> Result<Self> {
        let (d3d, is_warp) = match create_d3d(D3D_DRIVER_TYPE_HARDWARE) {
            Ok(d) => (d, false),
            Err(_) => (create_d3d(D3D_DRIVER_TYPE_WARP)?, true),
        };
        unsafe {
            let dxgi_device: IDXGIDevice = d3d.cast()?;
            let adapter = dxgi_device.GetAdapter()?;
            let dxgi_factory: IDXGIFactory2 = adapter.GetParent()?;
            let d2d_factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let d2d_device = d2d_factory.CreateDevice(&dxgi_device)?;
            let ctx = d2d_device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            ctx.SetDpi(96.0, 96.0); // we work in physical pixels
            let dcomp: IDCompositionDevice = DCompositionCreateDevice(&dxgi_device)?;
            let d3d_unknown = d3d.cast()?;
            Ok(Self { is_warp, _d3d: d3d, dxgi_factory, d3d_unknown, dcomp, ctx, res: Res::new()?, icons: Default::default() })
        }
    }

    /// Composition swapchain with per-pixel alpha, so overlay mode and the
    /// animation layer can be transparent.
    fn chain(&self, width: u32, height: u32) -> Result<Chain> {
        unsafe {
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: width.max(1),
                Height: height.max(1),
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                Flags: 0,
                ..Default::default()
            };
            let swapchain = self.dxgi_factory.CreateSwapChainForComposition(&self.d3d_unknown, &desc, None)?;
            // In flip model, buffer 0 is always the current back buffer, so one
            // D2D bitmap stays valid across presents.
            let buffer: IDXGISurface = swapchain.GetBuffer(0)?;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                colorContext: core::mem::ManuallyDrop::new(None),
            };
            let target = self.ctx.CreateBitmapFromDxgiSurface(&buffer, Some(&props))?;
            Ok(Chain { swapchain, target })
        }
    }

    pub fn create_surface(&self, hwnd: HWND, width: u32, height: u32) -> Result<Surface> {
        let chain = self.chain(width, height)?;
        unsafe {
            let dcomp_target = self.dcomp.CreateTargetForHwnd(hwnd, true)?;
            let root = self.dcomp.CreateVisual()?;
            let base = self.dcomp.CreateVisual()?;
            base.SetContent(&chain.swapchain)?;
            root.AddVisual(&base, false, None)?;
            dcomp_target.SetRoot(&root)?;
            self.dcomp.Commit()?;
            Ok(Surface { chain, _dcomp_target: dcomp_target, root, base, layer: None, width, height })
        }
    }

    /// Give the surface an animation layer covering `rect` (monitor px), or
    /// remove it with `None`. Recreated only when the area changes.
    pub fn set_layer(&self, s: &mut Surface, rect: Option<RectF>) -> Result<()> {
        if s.layer.as_ref().map(|l| l.rect) == rect {
            return Ok(());
        }
        unsafe {
            if let Some(old) = s.layer.take() {
                s.root.RemoveVisual(&old.visual)?;
            }
            if let Some(r) = rect {
                let chain = self.chain(r.w as u32, r.h as u32)?;
                let visual = self.dcomp.CreateVisual()?;
                visual.SetContent(&chain.swapchain)?;
                visual.SetOffsetX2(r.x)?;
                visual.SetOffsetY2(r.y)?;
                s.root.AddVisual(&visual, true, &s.base)?;
                // Present an empty frame so the new layer starts transparent.
                self.ctx.SetTarget(&chain.target);
                self.ctx.BeginDraw();
                self.ctx.Clear(Some(&TRANSPARENT));
                self.ctx.EndDraw(None, None)?;
                self.ctx.SetTarget(None);
                chain.swapchain.Present(0, DXGI_PRESENT(0)).ok()?;
                s.layer = Some(Layer { chain, visual, rect: r });
            }
            self.dcomp.Commit()?;
        }
        Ok(())
    }

    /// Prepare a monitor's content on this device.
    pub fn content(&self, cfg: &MonitorConfig, s: &Surface, image: Option<&Path>) -> Result<Content> {
        Content::new(&self.ctx, &self.res, &self.icons, cfg, s.width, s.height, image)
    }

    /// Next slideshow image: replaces only the background bitmap.
    pub fn set_background(&self, content: &mut Content, bg: &Background, image: Option<&Path>) -> Result<()> {
        content.set_background(&self.ctx, &self.res, bg, image)
    }

    /// Drop cached launcher icons that no content uses any more.
    pub fn prune_icons(&self, used: &std::collections::HashSet<(String, u32)>) {
        self.icons.borrow_mut().retain(|k, _| used.contains(k));
    }

    pub fn art_colors(&self, bytes: &[u8], fallback: (Color, Color)) -> Option<(Color, Color)> {
        self.res.art_colors(bytes, fallback)
    }

    fn check_device(&self) -> std::result::Result<(), FrameError> {
        // A DWM restart can invalidate the composition device while D3D still works:
        // presents would succeed but nothing would show. An error from the check
        // itself counts as healthy, so it can't cause a rebuild loop.
        if unsafe { self.dcomp.CheckDeviceState() }.map(|b| b.as_bool()).unwrap_or(true) { Ok(()) } else { Err(FrameError::DeviceLost) }
    }

    /// Draw into a chain and present it.
    fn present<T>(&self, chain: &Chain, draw: impl FnOnce(&ID2D1RenderTarget) -> Result<T>) -> std::result::Result<T, FrameError> {
        unsafe {
            self.ctx.SetTarget(&chain.target);
            self.ctx.BeginDraw();
            let drawn = draw(&self.ctx);
            let ended = self.ctx.EndDraw(None, None);
            self.ctx.SetTarget(None);
            let out = drawn?;
            ended?;
            chain.swapchain.Present(0, DXGI_PRESENT(0)).ok()?;
            Ok(out)
        }
    }

    pub fn draw_frame(&self, s: &Surface, content: &Content, live: &Live) -> std::result::Result<(), FrameError> {
        self.check_device()?;
        self.present(&s.chain, |rt| content.draw(rt, &self.res, live))
    }

    /// Draw the animation layer. Returns whether it's still moving.
    pub fn draw_layer(
        &self,
        s: &Surface,
        content: &Content,
        live: &Live,
        frame: &AudioFrame,
        silent: bool,
        art: Option<(Color, Color)>,
    ) -> std::result::Result<bool, FrameError> {
        let Some(layer) = &s.layer else { return Ok(false) };
        self.check_device()?;
        self.present(&layer.chain, |rt| content.draw_anim(rt, &self.res, live, frame, silent, art, (layer.rect.x, layer.rect.y)))
    }
}


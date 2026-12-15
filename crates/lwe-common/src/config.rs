//! The `config.toml` schema shared by the engine (reads, live-reloads) and the
//! settings app (reads, edits, writes). Everything here is pure and tested.
//!
//! Sizes and positions are fractions of the monitor, so a layout survives
//! resolution and DPI changes.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const CONFIG_VERSION: u32 = 1;

/// Default share of a monitor windows must hide before it counts as covered.
pub const DEFAULT_COVER_THRESHOLD: f64 = 0.95;
/// The default background's colours (also the fallback when an image fails).
pub const DEFAULT_BG_TOP: Color = Color::rgb(0x1b, 0x1f, 0x33);
pub const DEFAULT_BG_BOTTOM: Color = Color::rgb(0x0b, 0x0c, 0x12);

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Config {
    pub version: u32,
    pub general: General,
    pub performance: Performance,
    /// Settings-window preferences (the engine ignores these).
    pub editor: EditorPrefs,
    /// Used by every monitor that has no section of its own.
    pub default: MonitorConfig,
    /// Keyed by the monitor's hardware id (`sys::MonitorDesc::id`).
    pub monitors: BTreeMap<String, MonitorConfig>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            general: General::default(),
            performance: Performance::default(),
            editor: EditorPrefs::default(),
            default: MonitorConfig::default(),
            monitors: BTreeMap::new(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct General {
    pub start_with_windows: bool,
    /// Use `[default].background` on every monitor (widgets stay per monitor).
    pub same_background_for_all: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Performance {
    /// Upper bound on redraws per second for animated content.
    pub max_fps: u32,
    /// Cap while running on battery.
    pub battery_fps: u32,
    /// Stop drawing a monitor while windows hide it.
    pub pause_when_covered: bool,
    /// How much of a monitor windows must hide before it counts as covered (0.5–1.0).
    pub cover_threshold: f64,
    /// Stop drawing entirely while on battery.
    pub pause_on_battery: bool,
}

impl Default for Performance {
    fn default() -> Self {
        Self { max_fps: 60, battery_fps: 30, pause_when_covered: true, cover_threshold: DEFAULT_COVER_THRESHOLD, pause_on_battery: false }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct EditorPrefs {
    pub show_rulers: bool,
    /// Snap to monitor edges/centre and other widgets while dragging.
    pub smart_guides: bool,
    pub grid: bool,
    /// Grid spacing as a fraction of the monitor (0.01–0.25).
    pub grid_size: f64,
}

impl Default for EditorPrefs {
    fn default() -> Self {
        Self { show_rulers: true, smart_guides: true, grid: false, grid_size: 0.05 }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct MonitorConfig {
    /// Friendly monitor name, informational only (the key is the hardware id).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub background: Background,
    pub widgets: Vec<Widget>,
}

impl Default for MonitorConfig {
    fn default() -> Self {
        Self { name: String::new(), background: Background::default(), widgets: vec![Widget::Clock(ClockWidget::default())] }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Background {
    /// Transparent: widgets float over the Windows wallpaper.
    Overlay,
    Color {
        color: Color,
    },
    Gradient {
        from: Color,
        to: Color,
        /// CSS convention: 180 = top to bottom, 90 = left to right.
        #[serde(default = "default_angle")]
        angle: f64,
    },
    Image {
        path: String,
        #[serde(default)]
        fit: Fit,
    },
    Slideshow {
        folder: String,
        #[serde(default = "default_interval")]
        interval_secs: u32,
        #[serde(default)]
        shuffle: bool,
        #[serde(default)]
        fit: Fit,
    },
}

fn default_angle() -> f64 {
    180.0
}
fn default_interval() -> u32 {
    300
}

impl Default for Background {
    fn default() -> Self {
        Background::Gradient { from: DEFAULT_BG_TOP, to: DEFAULT_BG_BOTTOM, angle: 180.0 }
    }
}

/// The kinds of [`Background`], for pickers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackgroundKind {
    Overlay,
    Color,
    Gradient,
    Image,
    Slideshow,
}

impl BackgroundKind {
    pub const ALL: [BackgroundKind; 5] =
        [BackgroundKind::Overlay, BackgroundKind::Color, BackgroundKind::Gradient, BackgroundKind::Image, BackgroundKind::Slideshow];
    pub fn label(self) -> &'static str {
        match self {
            BackgroundKind::Overlay => "Windows wallpaper",
            BackgroundKind::Color => "Color",
            BackgroundKind::Gradient => "Gradient",
            BackgroundKind::Image => "Image",
            BackgroundKind::Slideshow => "Slideshow",
        }
    }
}

impl Background {
    pub fn kind(&self) -> BackgroundKind {
        match self {
            Background::Overlay => BackgroundKind::Overlay,
            Background::Color { .. } => BackgroundKind::Color,
            Background::Gradient { .. } => BackgroundKind::Gradient,
            Background::Image { .. } => BackgroundKind::Image,
            Background::Slideshow { .. } => BackgroundKind::Slideshow,
        }
    }

    /// A fresh background of `kind`, carrying over what makes sense from `self`.
    pub fn with_kind(&self, kind: BackgroundKind) -> Background {
        let fit = match self {
            Background::Image { fit, .. } | Background::Slideshow { fit, .. } => *fit,
            _ => Fit::default(),
        };
        let base = match self {
            Background::Color { color } => *color,
            Background::Gradient { from, .. } => *from,
            _ => DEFAULT_BG_TOP,
        };
        match kind {
            BackgroundKind::Overlay => Background::Overlay,
            BackgroundKind::Color => Background::Color { color: base },
            BackgroundKind::Gradient => Background::Gradient { from: base, to: DEFAULT_BG_BOTTOM, angle: default_angle() },
            BackgroundKind::Image => Background::Image { path: String::new(), fit },
            BackgroundKind::Slideshow => {
                Background::Slideshow { folder: String::new(), interval_secs: default_interval(), shuffle: false, fit }
            }
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Fit {
    /// Cover the monitor, cropping the overflow (like Windows "Fill").
    #[default]
    Fill,
    /// Show the whole image, letterboxed.
    Fit,
    Stretch,
    Center,
    Tile,
}

impl Fit {
    pub const ALL: [Fit; 5] = [Fit::Fill, Fit::Fit, Fit::Stretch, Fit::Center, Fit::Tile];
    pub fn label(self) -> &'static str {
        match self {
            Fit::Fill => "Fill",
            Fit::Fit => "Fit",
            Fit::Stretch => "Stretch",
            Fit::Center => "Center",
            Fit::Tile => "Tile",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Widget {
    Clock(ClockWidget),
    #[serde(rename = "now-playing")]
    NowPlaying(NowPlayingWidget),
    Visualizer(VisualizerWidget),
    Launcher(LauncherWidget),
    #[serde(rename = "pc-stats")]
    PcStats(PcStatsWidget),
    /// A custom Luau widget (see [`crate::script`]).
    Script(ScriptWidget),
}

impl Widget {
    pub fn placement(&self) -> &Placement {
        match self {
            Widget::Clock(w) => &w.placement,
            Widget::NowPlaying(w) => &w.placement,
            Widget::Visualizer(w) => &w.placement,
            Widget::Launcher(w) => &w.placement,
            Widget::PcStats(w) => &w.placement,
            Widget::Script(w) => &w.placement,
        }
    }
    pub fn placement_mut(&mut self) -> &mut Placement {
        match self {
            Widget::Clock(w) => &mut w.placement,
            Widget::NowPlaying(w) => &mut w.placement,
            Widget::Visualizer(w) => &mut w.placement,
            Widget::Launcher(w) => &mut w.placement,
            Widget::PcStats(w) => &mut w.placement,
            Widget::Script(w) => &mut w.placement,
        }
    }
    pub fn title(&self) -> String {
        match self {
            Widget::Clock(c) if !c.label.is_empty() => format!("Clock – {}", c.label),
            Widget::Clock(_) => "Clock".into(),
            Widget::NowPlaying(_) => "Now Playing".into(),
            Widget::Visualizer(v) => format!("Visualizer – {}", v.style.label()),
            Widget::Launcher(l) => format!("App launcher ({} apps)", l.items.len()),
            Widget::PcStats(_) => "PC stats".into(),
            Widget::Script(w) => format!("Custom – {}", w.widget),
        }
    }
}

/// Shows what's playing in any app that reports to Windows' media controls.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct NowPlayingWidget {
    pub placement: Placement,
    pub show_art: bool,
    pub show_progress: bool,
    pub show_controls: bool,
    /// "Spotify", "Chrome (browser)", ...
    pub show_source: bool,
    /// Prefer this app (name as shown, e.g. "Spotify") whenever it has a
    /// session; otherwise follow Windows' current media session.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub preferred_app: String,
    pub font: String,
    pub color: Color,
    pub accent: Color,
    pub opacity: f64,
    pub shadow: bool,
    /// Draw a translucent card behind the content.
    pub card: bool,
    pub card_color: Color,
}

impl Default for NowPlayingWidget {
    fn default() -> Self {
        Self {
            placement: Placement { anchor: Anchor::BottomLeft, x: 0.02, y: -0.04, width: 0.3, height: 0.13 },
            show_art: true,
            show_progress: true,
            show_controls: true,
            show_source: true,
            preferred_app: String::new(),
            font: "Segoe UI Variable Display".into(),
            color: Color::rgb(0xee, 0xf0, 0xf6),
            accent: Color::rgb(0x2e, 0xe6, 0xc8),
            opacity: 1.0,
            shadow: false,
            card: true,
            card_color: Color { r: 0x0b, g: 0x0c, b: 0x12, a: 0xb0 },
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum VizStyle {
    #[default]
    Bars,
    Wave,
    Ring,
    Pulse,
}

impl VizStyle {
    pub const ALL: [VizStyle; 4] = [VizStyle::Bars, VizStyle::Wave, VizStyle::Ring, VizStyle::Pulse];
    pub fn label(self) -> &'static str {
        match self {
            VizStyle::Bars => "Spectrum bars",
            VizStyle::Wave => "Waveform",
            VizStyle::Ring => "Circular ring",
            VizStyle::Pulse => "Pulse",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "kebab-case")]
pub enum VizColorMode {
    Solid,
    #[default]
    Gradient,
    /// Dominant colours of the current album art.
    AlbumArt,
}

/// Audio visualizer for the Now Playing app's sound.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct VisualizerWidget {
    pub placement: Placement,
    pub style: VizStyle,
    /// Number of bars (bars/ring styles), 4–128.
    pub bars: u32,
    /// Mirror around the centre line (bars, wave).
    pub mirror: bool,
    /// 0 = jumpy, 0.95 = very smooth.
    pub smoothing: f64,
    /// Gain, 0.2–4.
    pub sensitivity: f64,
    /// Bar width share / line thickness, 0.1–1.
    pub thickness: f64,
    pub rounded: bool,
    pub color_mode: VizColorMode,
    pub color: Color,
    pub color2: Color,
    pub opacity: f64,
}

impl Default for VisualizerWidget {
    fn default() -> Self {
        Self {
            // Bottom centre-right: clear of the default Now Playing card (bottom left).
            placement: Placement { anchor: Anchor::Bottom, x: 0.15, y: -0.03, width: 0.5, height: 0.15 },
            style: VizStyle::Bars,
            bars: 48,
            mirror: false,
            smoothing: 0.6,
            sensitivity: 1.0,
            thickness: 0.7,
            rounded: true,
            color_mode: VizColorMode::Gradient,
            color: Color::rgb(0x2e, 0xe6, 0xc8),
            color2: Color::rgb(0x7b, 0x5c, 0xff),
            opacity: 0.9,
        }
    }
}

/// A custom widget: a Luau script package from a `widgets` folder.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct ScriptWidget {
    pub placement: Placement,
    /// The package's folder name.
    pub widget: String,
    /// Values for the settings its `widget.toml` declares (missing or invalid
    /// ones use the declared defaults).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub settings: BTreeMap<String, toml::Value>,
}

/// Something the launcher can open: a program, a shortcut, or an installed
/// app (`shell:AppsFolder\<app id>`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct LaunchItem {
    pub name: String,
    pub target: String,
}

/// A grid of app icons; clicking one opens the app on this monitor.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct LauncherWidget {
    pub placement: Placement,
    pub items: Vec<LaunchItem>,
    pub show_labels: bool,
    /// 0 = choose automatically from the box shape.
    pub columns: u32,
    pub label_color: Color,
    pub card: bool,
    pub card_color: Color,
}

impl Default for LauncherWidget {
    fn default() -> Self {
        Self {
            placement: Placement { anchor: Anchor::Right, x: -0.02, y: 0.0, width: 0.1, height: 0.4 },
            items: Vec::new(),
            show_labels: true,
            columns: 0,
            label_color: Color::rgb(0xee, 0xf0, 0xf6),
            card: true,
            card_color: Color { r: 0x0b, g: 0x0c, b: 0x12, a: 0x90 },
        }
    }
}

/// CPU, memory, disk and network use. Each row can be hidden.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct PcStatsWidget {
    pub placement: Placement,
    pub show_cpu: bool,
    pub show_memory: bool,
    pub show_disk_space: bool,
    pub show_disk_activity: bool,
    pub show_network: bool,
    /// The drive both disk rows are about, e.g. "C:".
    pub drive: String,
    /// Seconds between updates, 1–60.
    pub update_secs: u32,
    /// Draw a usage bar under CPU, memory and disk space.
    pub show_bars: bool,
    pub font: String,
    pub color: Color,
    pub accent: Color,
    pub opacity: f64,
    pub shadow: bool,
    /// Draw a translucent card behind the content.
    pub card: bool,
    pub card_color: Color,
}

impl PcStatsWidget {
    /// The chosen drive's letter, uppercase (C if the setting isn't a drive).
    pub fn drive_letter(&self) -> char {
        match self.drive.trim().as_bytes() {
            [c] | [c, b':'] | [c, b':', b'\\'] if c.is_ascii_alphabetic() => c.to_ascii_uppercase() as char,
            _ => 'C',
        }
    }
}

impl Default for PcStatsWidget {
    fn default() -> Self {
        Self {
            placement: Placement { anchor: Anchor::TopRight, x: -0.02, y: 0.04, width: 0.2, height: 0.24 },
            show_cpu: true,
            show_memory: true,
            show_disk_space: true,
            show_disk_activity: true,
            show_network: true,
            drive: "C:".into(),
            update_secs: 2,
            show_bars: true,
            font: "Segoe UI Variable Display".into(),
            color: Color::rgb(0xee, 0xf0, 0xf6),
            accent: Color::rgb(0x2e, 0xe6, 0xc8),
            opacity: 1.0,
            shadow: false,
            card: true,
            card_color: Color { r: 0x0b, g: 0x0c, b: 0x12, a: 0xb0 },
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "kebab-case")]
pub enum Anchor {
    TopLeft,
    Top,
    TopRight,
    Left,
    #[default]
    Center,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

impl Anchor {
    /// Row-major 3×3 grid, for pickers.
    pub const GRID: [Anchor; 9] = [
        Anchor::TopLeft,
        Anchor::Top,
        Anchor::TopRight,
        Anchor::Left,
        Anchor::Center,
        Anchor::Right,
        Anchor::BottomLeft,
        Anchor::Bottom,
        Anchor::BottomRight,
    ];
    /// Arrow glyph for pickers.
    pub fn arrow(self) -> &'static str {
        ["↖", "↑", "↗", "←", "•", "→", "↙", "↓", "↘"][Self::GRID.iter().position(|a| *a == self).unwrap_or(4)]
    }

    /// The anchor point as fractions (0, 0.5 or 1) of the width and height.
    pub fn fractions(self) -> (f64, f64) {
        let i = Self::GRID.iter().position(|a| *a == self).unwrap_or(4);
        ((i % 3) as f64 * 0.5, (i / 3) as f64 * 0.5)
    }
}

/// Where a widget sits. The box is aligned to the monitor at the same anchor
/// (top-left box at the top-left corner, centred box at the centre, ...), then
/// shifted by (`x`, `y`). All values are fractions of the monitor size.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(default)]
pub struct Placement {
    pub anchor: Anchor,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Default for Placement {
    fn default() -> Self {
        Self { anchor: Anchor::Center, x: 0.0, y: -0.06, width: 0.8, height: 0.3 }
    }
}

pub const MIN_WIDGET_FRACTION: f64 = 0.02;

impl Placement {
    /// The box in pixels on a `w`×`h` monitor: (left, top, right, bottom).
    pub fn rect(&self, w: f64, h: f64) -> (f64, f64, f64, f64) {
        let (ax, ay) = self.anchor.fractions();
        let (bw, bh) = (self.width * w, self.height * h);
        let left = ax * (w - bw) + self.x * w;
        let top = ay * (h - bh) + self.y * h;
        (left, top, left + bw, top + bh)
    }

    /// [`rect`](Self::rect) as a float [`RectF`](crate::layout::RectF).
    pub fn rect_f(&self, w: f32, h: f32) -> crate::layout::RectF {
        let (l, t, r, b) = self.rect(w as f64, h as f64);
        crate::layout::RectF::new(l as f32, t as f32, (r - l) as f32, (b - t) as f32)
    }

    /// Inverse of [`rect`](Self::rect): set offset and size from a pixel box,
    /// keeping the anchor. Used when dragging in the settings preview.
    pub fn set_rect(&mut self, left: f64, top: f64, right: f64, bottom: f64, w: f64, h: f64) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        // Same ranges `Config::sanitize` enforces, so the editor never shows a
        // layout the engine would then correct.
        self.width = ((right - left) / w).clamp(MIN_WIDGET_FRACTION, 1.0);
        self.height = ((bottom - top) / h).clamp(MIN_WIDGET_FRACTION, 1.0);
        let (ax, ay) = self.anchor.fractions();
        self.x = ((left - ax * (w - self.width * w)) / w).clamp(-1.0, 1.0);
        self.y = ((top - ay * (h - self.height * h)) / h).clamp(-1.0, 1.0);
    }

    /// Change the anchor without moving the box on screen.
    pub fn re_anchor(&mut self, anchor: Anchor) {
        let (l, t, r, b) = self.rect(1.0, 1.0);
        self.anchor = anchor;
        self.set_rect(l, t, r, b, 1.0, 1.0);
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "kebab-case")]
pub enum DateFormat {
    /// Sunday, December 13
    #[default]
    Long,
    /// Sun, Dec 13
    Short,
    /// 2026-12-13
    Iso,
    /// 13/12/2026
    DayMonthYear,
    /// 12/13/2026
    MonthDayYear,
}

impl DateFormat {
    pub const ALL: [DateFormat; 5] =
        [DateFormat::Long, DateFormat::Short, DateFormat::Iso, DateFormat::DayMonthYear, DateFormat::MonthDayYear];
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct ClockWidget {
    pub placement: Placement,
    pub hour24: bool,
    /// When off, the clock redraws once a minute instead of every second.
    pub show_seconds: bool,
    pub show_date: bool,
    pub date_format: DateFormat,
    pub font: String,
    /// 100 (thin) – 900 (black).
    pub weight: u16,
    pub color: Color,
    /// 0.0 – 1.0
    pub opacity: f64,
    pub shadow: bool,
    /// Windows time zone key (e.g. "Tokyo Standard Time"); empty = local time.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub time_zone: String,
    /// Optional caption shown above the time (e.g. "Tokyo").
    #[serde(skip_serializing_if = "String::is_empty")]
    pub label: String,
}

impl Default for ClockWidget {
    fn default() -> Self {
        Self {
            placement: Placement::default(),
            hour24: true,
            show_seconds: true,
            show_date: true,
            date_format: DateFormat::Long,
            font: "Segoe UI Variable Display".into(),
            weight: 300,
            color: Color::rgb(0xee, 0xf0, 0xf6),
            opacity: 1.0,
            shadow: true,
            time_zone: String::new(),
            label: String::new(),
        }
    }
}

/// sRGB colour, written as "#rrggbb" or "#rrggbbaa".
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }
    /// Blend toward `other` (t = 0..1), alpha included.
    pub fn lerp(self, other: Color, t: f32) -> Color {
        let t = t.clamp(0.0, 1.0);
        let l = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
        Color { r: l(self.r, other.r), g: l(self.g, other.g), b: l(self.b, other.b), a: l(self.a, other.a) }
    }

    pub fn to_hex(self) -> String {
        if self.a == 255 {
            format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
        } else {
            format!("#{:02x}{:02x}{:02x}{:02x}", self.r, self.g, self.b, self.a)
        }
    }
    pub fn from_hex(s: &str) -> Option<Self> {
        let h = s.strip_prefix('#')?;
        if !h.is_ascii() || (h.len() != 6 && h.len() != 8) {
            return None;
        }
        let byte = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
        Some(Self { r: byte(0)?, g: byte(2)?, b: byte(4)?, a: if h.len() == 8 { byte(6)? } else { 255 } })
    }
}

impl Serialize for Color {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Color::from_hex(&s).ok_or_else(|| serde::de::Error::custom(format!("invalid color \"{s}\" (use \"#rrggbb\")")))
    }
}

/// Clamp to 0..=1, replacing NaN/inf with `default`.
fn unit(v: f64, default: f64) -> f64 {
    if v.is_finite() { v.clamp(0.0, 1.0) } else { default }
}

// ------------------------------------------------------------------ load/save

pub const HEADER: &str = "\
# Lightweight Wallpaper Engine (LWE) configuration.
# Edit with the Settings app (tray icon) or by hand; LWE reloads this file live.
# Positions and sizes are fractions of the monitor (0.5 = half).
# [default] applies to every monitor without its own [monitors.\"<id>\"] section.

";

/// `%APPDATA%\\lightweight-wallpaper\\config.toml`
pub fn config_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("lightweight-wallpaper").join("config.toml"))
}

/// TOML errors span several lines (with a source snippet); keep them on one.
pub(crate) fn one_line(e: impl std::fmt::Display) -> String {
    e.to_string().lines().map(str::trim).filter(|l| !l.is_empty() && *l != "|").collect::<Vec<_>>().join(" ")
}

impl Config {
    /// Parse and sanitize. Old single-key files (`mode = "overlay"`, before
    /// versioning) are migrated.
    pub fn from_toml(text: &str) -> Result<Config, String> {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let table: toml::Table = toml::from_str(text).map_err(|e| format!("config.toml: {}", one_line(e)))?;
        let legacy_overlay = !table.contains_key("version") && table.get("mode").and_then(|v| v.as_str()) == Some("overlay");
        let mut cfg: Config = table.try_into().map_err(|e: toml::de::Error| format!("config.toml: {}", one_line(e)))?;
        if legacy_overlay {
            cfg.default.background = Background::Overlay;
        }
        cfg.version = CONFIG_VERSION;
        cfg.sanitize();
        Ok(cfg)
    }

    pub fn to_toml(&self) -> Result<String, String> {
        let body = toml::to_string_pretty(self).map_err(|e| format!("could not serialize settings: {e}"))?;
        Ok(format!("{HEADER}{body}"))
    }

    /// Read `path`. `Ok(None)` means the file doesn't exist yet; any other
    /// problem is an error, and the caller must not overwrite the file.
    pub fn load(path: &Path) -> Result<Option<Config>, String> {
        match std::fs::read_to_string(path) {
            Ok(text) => Config::from_toml(&text).map(Some),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("could not read {}: {e}", path.display())),
        }
    }

    /// Sanitize and write atomically (temp file + rename), so a reader never
    /// sees a half-written config.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let mut clean = self.clone();
        clean.sanitize();
        let text = clean.to_toml()?;
        let write = || -> std::io::Result<()> {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let tmp = path.with_extension("toml.tmp");
            std::fs::write(&tmp, text)?;
            std::fs::rename(&tmp, path)
        };
        write().map_err(|e| format!("could not save {}: {e}", path.display()))
    }

    /// Clamp values into their valid ranges (hand edits can put anything there).
    pub fn sanitize(&mut self) {
        let p = &mut self.performance;
        p.max_fps = p.max_fps.clamp(1, 240);
        p.battery_fps = p.battery_fps.clamp(1, 240);
        p.cover_threshold = if p.cover_threshold.is_finite() { p.cover_threshold.clamp(0.5, 1.0) } else { DEFAULT_COVER_THRESHOLD };
        for m in std::iter::once(&mut self.default).chain(self.monitors.values_mut()) {
            if let Background::Slideshow { interval_secs, .. } = &mut m.background {
                *interval_secs = (*interval_secs).clamp(5, 7 * 24 * 3600);
            }
            if let Background::Gradient { angle, .. } = &mut m.background {
                *angle = if angle.is_finite() { angle.rem_euclid(360.0) } else { 180.0 };
            }
            for w in &mut m.widgets {
                let pl = w.placement_mut();
                for v in [&mut pl.x, &mut pl.y] {
                    *v = if v.is_finite() { v.clamp(-1.0, 1.0) } else { 0.0 };
                }
                for v in [&mut pl.width, &mut pl.height] {
                    *v = if v.is_finite() { v.clamp(MIN_WIDGET_FRACTION, 1.0) } else { 0.3 };
                }
                match w {
                    Widget::Clock(c) => {
                        c.weight = c.weight.clamp(100, 900);
                        c.opacity = unit(c.opacity, 1.0);
                        if c.font.trim().is_empty() {
                            c.font = ClockWidget::default().font;
                        }
                    }
                    Widget::NowPlaying(n) => {
                        n.opacity = unit(n.opacity, 1.0);
                        if n.font.trim().is_empty() {
                            n.font = NowPlayingWidget::default().font;
                        }
                    }
                    Widget::Visualizer(v) => {
                        v.bars = v.bars.clamp(4, 128);
                        v.smoothing = if v.smoothing.is_finite() { v.smoothing.clamp(0.0, 0.95) } else { 0.6 };
                        v.sensitivity = if v.sensitivity.is_finite() { v.sensitivity.clamp(0.2, 4.0) } else { 1.0 };
                        v.thickness = if v.thickness.is_finite() { v.thickness.clamp(0.1, 1.0) } else { 0.7 };
                        v.opacity = unit(v.opacity, 0.9);
                    }
                    Widget::Launcher(l) => {
                        l.columns = l.columns.min(32);
                        l.items.retain(|i| !i.target.trim().is_empty());
                    }
                    Widget::PcStats(s) => {
                        s.drive = format!("{}:", s.drive_letter());
                        s.update_secs = s.update_secs.clamp(1, 60);
                        s.opacity = unit(s.opacity, 1.0);
                        if s.font.trim().is_empty() {
                            s.font = PcStatsWidget::default().font;
                        }
                    }
                    Widget::Script(_) => {} // settings are checked against the widget's manifest when loaded
                }
            }
        }
        let e = &mut self.editor;
        e.grid_size = if e.grid_size.is_finite() { e.grid_size.clamp(0.01, 0.25) } else { 0.05 };
    }

    /// The background a monitor shows (no cloning of the rest of its settings).
    pub fn background_for(&self, monitor_id: &str) -> &Background {
        match self.monitors.get(monitor_id) {
            Some(m) if !self.general.same_background_for_all => &m.background,
            _ => &self.default.background,
        }
    }

    /// The settings for a monitor: its own section, else `[default]`.
    /// With `same_background_for_all`, the background always comes from `[default]`.
    pub fn resolve(&self, monitor_id: &str) -> MonitorConfig {
        let mut m = self.monitors.get(monitor_id).cloned().unwrap_or_else(|| self.default.clone());
        if self.general.same_background_for_all {
            m.background = self.default.background.clone();
        }
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_round_trips() {
        let cfg = Config::default();
        let text = cfg.to_toml().unwrap();
        assert!(text.starts_with("# Lightweight Wallpaper Engine"));
        assert_eq!(Config::from_toml(&text).unwrap(), cfg);
    }

    #[test]
    fn full_config_round_trips() {
        let mut cfg = Config::default();
        cfg.general.start_with_windows = true;
        cfg.performance.max_fps = 30;
        let mut m = MonitorConfig {
            name: "DELL U2720Q".into(),
            background: Background::Slideshow { folder: r"C:\Pics".into(), interval_secs: 60, shuffle: true, fit: Fit::Tile },
            widgets: vec![],
        };
        let mut clock = ClockWidget { time_zone: "Tokyo Standard Time".into(), label: "Tokyo".into(), hour24: false, ..Default::default() };
        clock.placement.anchor = Anchor::BottomRight;
        m.widgets.push(Widget::Clock(clock));
        cfg.monitors.insert(r"\\?\DISPLAY#DEL41B4#5&1a2b&0&UID4352#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}".into(), m);
        cfg.monitors.insert(
            "other".into(),
            MonitorConfig {
                background: Background::Overlay,
                widgets: vec![
                    Widget::NowPlaying(NowPlayingWidget { preferred_app: "Spotify".into(), ..Default::default() }),
                    Widget::Visualizer(VisualizerWidget { style: VizStyle::Ring, color_mode: VizColorMode::AlbumArt, ..Default::default() }),
                    Widget::Launcher(LauncherWidget {
                        items: vec![LaunchItem { name: "Calc".into(), target: "shell:AppsFolder\\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App".into() }],
                        ..Default::default()
                    }),
                    Widget::PcStats(PcStatsWidget { show_network: false, drive: "D:".into(), ..Default::default() }),
                    Widget::Script(ScriptWidget {
                        widget: "analog-clock".into(),
                        settings: [
                            ("hand".to_string(), toml::Value::String("#ff0000".into())),
                            ("size".to_string(), toml::Value::Float(1.5)),
                            ("seconds".to_string(), toml::Value::Boolean(true)),
                        ]
                        .into(),
                        ..Default::default()
                    }),
                ],
                ..Default::default()
            },
        );
        cfg.editor.grid = true;
        let text = cfg.to_toml().unwrap();
        assert_eq!(Config::from_toml(&text).unwrap(), cfg, "{text}");
    }

    #[test]
    fn empty_file_is_default() {
        assert_eq!(Config::from_toml("").unwrap(), Config::default());
    }

    #[test]
    fn legacy_mode_overlay_migrates() {
        let cfg = Config::from_toml("# old\nmode = \"overlay\"\n").unwrap();
        assert_eq!(cfg.default.background, Background::Overlay);
        assert_eq!(cfg.version, CONFIG_VERSION);
        let cfg = Config::from_toml("mode = \"replace\"\n").unwrap();
        assert_eq!(cfg.default.background, Background::default());
    }

    #[test]
    fn bom_is_accepted() {
        assert!(Config::from_toml("\u{feff}version = 1\n").is_ok());
    }

    #[test]
    fn bad_input_is_an_error_not_a_panic() {
        assert!(Config::from_toml("version = ").is_err());
        assert!(Config::from_toml("[default.background]\nkind = \"lava\"\n").is_err());
        assert!(Config::from_toml("[default.background]\nkind = \"color\"\ncolor = \"red\"\n").is_err());
    }

    #[test]
    fn out_of_range_values_are_clamped() {
        let cfg = Config::from_toml(
            "[performance]\nmax_fps = 0\nbattery_fps = 9999\ncover_threshold = 3.0\n\
             [[default.widgets]]\nkind = \"clock\"\nweight = 5\nopacity = 2.0\nfont = \"  \"\n\
             [default.widgets.placement]\nwidth = 0.0\nx = 5.0\n",
        )
        .unwrap();
        assert_eq!(cfg.performance.max_fps, 1);
        assert_eq!(cfg.performance.battery_fps, 240);
        assert_eq!(cfg.performance.cover_threshold, 1.0);
        let Widget::Clock(c) = &cfg.default.widgets[0] else { panic!() };
        assert_eq!(c.weight, 100);
        assert_eq!(c.opacity, 1.0);
        assert_eq!(c.font, ClockWidget::default().font);
        assert_eq!(c.placement.width, MIN_WIDGET_FRACTION);
        assert_eq!(c.placement.x, 1.0);
    }

    #[test]
    fn resolve_uses_monitor_then_default() {
        let mut cfg = Config::default();
        let own = MonitorConfig { background: Background::Overlay, widgets: vec![], ..Default::default() };
        cfg.monitors.insert("A".into(), own.clone());
        assert_eq!(cfg.resolve("A"), own);
        assert_eq!(cfg.resolve("B"), cfg.default);
        cfg.general.same_background_for_all = true;
        let a = cfg.resolve("A");
        assert_eq!(a.background, cfg.default.background);
        assert!(a.widgets.is_empty(), "widgets stay per monitor");
    }

    #[test]
    fn new_widget_values_are_clamped() {
        let cfg = Config::from_toml(
            "[[default.widgets]]\nkind = \"visualizer\"\nbars = 1000\nsmoothing = 5.0\nsensitivity = 0.0\n\
             [[default.widgets]]\nkind = \"launcher\"\nitems = [{ name = \"x\", target = \" \" }]\n\
             [[default.widgets]]\nkind = \"now-playing\"\nopacity = -1.0\n\
             [[default.widgets]]\nkind = \"pc-stats\"\nupdate_secs = 0\ndrive = \"\\\\\\\\server\"\n\
             [[default.widgets]]\nkind = \"pc-stats\"\ndrive = \"d\"\n\
             [editor]\ngrid_size = 9.0\n",
        )
        .unwrap();
        let [Widget::Visualizer(v), Widget::Launcher(l), Widget::NowPlaying(n), Widget::PcStats(s), Widget::PcStats(d)] = &cfg.default.widgets[..] else { panic!() };
        assert_eq!((v.bars, v.smoothing, v.sensitivity), (128, 0.95, 0.2));
        assert!(l.items.is_empty(), "blank targets dropped");
        assert_eq!(n.opacity, 0.0);
        assert_eq!((s.update_secs, s.drive.as_str()), (1, "C:"), "not a drive letter: falls back to C");
        assert_eq!(d.drive, "D:");
        assert_eq!(cfg.editor.grid_size, 0.25);
    }

    #[test]
    fn color_lerp() {
        let (a, b) = (Color::rgb(0, 0, 0), Color { r: 200, g: 100, b: 50, a: 0 });
        assert_eq!(a.lerp(b, 0.5), Color { r: 100, g: 50, b: 25, a: 128 });
        assert_eq!(a.lerp(b, 7.0), b);
    }

    #[test]
    fn color_hex() {
        assert_eq!(Color::from_hex("#1b1f33"), Some(Color::rgb(0x1b, 0x1f, 0x33)));
        assert_eq!(Color::from_hex("#11223380").map(|c| c.a), Some(0x80));
        assert_eq!(Color::from_hex("1b1f33"), None);
        assert_eq!(Color::from_hex("#xyzxyz"), None);
        assert_eq!(Color::from_hex("#ééé"), None);
        assert_eq!(Color { r: 1, g: 2, b: 3, a: 4 }.to_hex(), "#01020304");
    }

    #[test]
    fn placement_rect_for_each_anchor() {
        let mut p = Placement { anchor: Anchor::TopLeft, x: 0.0, y: 0.0, width: 0.5, height: 0.25 };
        assert_eq!(p.rect(1000.0, 800.0), (0.0, 0.0, 500.0, 200.0));
        p.anchor = Anchor::Center;
        assert_eq!(p.rect(1000.0, 800.0), (250.0, 300.0, 750.0, 500.0));
        p.anchor = Anchor::BottomRight;
        p.x = -0.1;
        assert_eq!(p.rect(1000.0, 800.0), (400.0, 600.0, 900.0, 800.0));
    }

    #[test]
    fn set_rect_inverts_rect() {
        for anchor in Anchor::GRID {
            let mut p = Placement { anchor, ..Default::default() };
            p.set_rect(100.0, 50.0, 400.0, 250.0, 1920.0, 1080.0);
            let (l, t, r, b) = p.rect(1920.0, 1080.0);
            for (got, want) in [(l, 100.0), (t, 50.0), (r, 400.0), (b, 250.0)] {
                assert!((got - want).abs() < 1e-9, "{anchor:?}: {got} != {want}");
            }
        }
    }

    #[test]
    fn set_rect_clamps_to_sanitize_ranges() {
        let mut p = Placement::default();
        p.set_rect(-5000.0, 0.0, 9000.0, 100.0, 1000.0, 1000.0);
        assert_eq!(p.width, 1.0);
        assert!((-1.0..=1.0).contains(&p.x));
        let before = p;
        let mut cfg = Config::default();
        cfg.default.widgets = vec![Widget::Clock(ClockWidget { placement: p, ..Default::default() })];
        cfg.sanitize();
        assert_eq!(*cfg.default.widgets[0].placement(), before, "sanitize changes nothing");
    }

    #[test]
    fn parse_errors_are_one_line() {
        let e = Config::from_toml("version = \n").unwrap_err();
        assert!(!e.contains('\n'), "{e}");
    }

    #[test]
    fn save_and_load_round_trip() {
        let dir = std::env::temp_dir().join(format!("lwe-test-{}", std::process::id()));
        let path = dir.join("config.toml");
        assert_eq!(Config::load(&path), Ok(None));
        let mut cfg = Config::default();
        cfg.performance.max_fps = 999; // out of range: saved sanitized
        cfg.save(&path).unwrap();
        let loaded = Config::load(&path).unwrap().unwrap();
        assert_eq!(loaded.performance.max_fps, 240);
        assert!(!path.with_extension("toml.tmp").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn re_anchor_keeps_box_in_place() {
        let mut p = Placement { anchor: Anchor::Center, x: 0.1, y: -0.2, width: 0.3, height: 0.2 };
        let before = p.rect(1.0, 1.0);
        p.re_anchor(Anchor::BottomLeft);
        let after = p.rect(1.0, 1.0);
        assert!((before.0 - after.0).abs() < 1e-9 && (before.1 - after.1).abs() < 1e-9);
        assert_eq!(p.anchor, Anchor::BottomLeft);
    }

    #[test]
    fn background_kind_switch() {
        let bg = Background::Color { color: Color::rgb(1, 2, 3) };
        for k in BackgroundKind::ALL {
            assert_eq!(bg.with_kind(k).kind(), k);
        }
        if let Background::Gradient { from, .. } = bg.with_kind(BackgroundKind::Gradient) {
            assert_eq!(from, Color::rgb(1, 2, 3), "colour carried over");
        }
    }
}

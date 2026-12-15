//! Settings app state: the config being edited, what's selected, and the
//! debounced auto-save that the engine picks up live.

use eframe::egui;
use lwe_common::config::{Background, Config, MonitorConfig, config_path};
use lwe_common::sys::{self, ENGINE_EXE, MonitorDesc, TimeZone};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Wait this long after the last edit before writing (dragging a slider
/// shouldn't write the file 60 times a second).
const SAVE_DELAY: Duration = Duration::from_millis(300);
/// After a failed save, wait this long before trying again.
const RETRY_DELAY: Duration = Duration::from_secs(2);
/// While edits keep coming (dragging a widget or slider), still save this
/// often so the wallpaper follows along live.
const LIVE_SAVE_INTERVAL: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Selection {
    /// `[default]`: every monitor without its own settings.
    Default,
    /// Index into `SettingsApp::monitors`.
    Monitor(usize),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Background,
    Widgets,
    Profiles,
    Performance,
    General,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Status {
    Saved,
    Pending,
    Error(String),
}

/// Command-line options, mainly so views can be screenshotted/tested without
/// clicking: `--tab background|widgets|profiles|performance|general`,
/// `--monitor <n>|default`, `--widget <n>`.
struct StartupArgs {
    tab: Tab,
    monitor: Option<Selection>,
    widget: Option<usize>,
}

impl StartupArgs {
    fn parse(monitor_count: usize) -> Self {
        let args: Vec<String> = std::env::args().collect();
        let arg = |name: &str| {
            args.iter()
                .position(|a| a == name)
                .and_then(|i| args.get(i + 1))
                .map(String::as_str)
        };
        Self {
            tab: match arg("--tab") {
                Some("widgets") => Tab::Widgets,
                Some("profiles") => Tab::Profiles,
                Some("performance") => Tab::Performance,
                Some("general") => Tab::General,
                _ => Tab::Background,
            },
            monitor: match arg("--monitor") {
                Some("default") => Some(Selection::Default),
                Some(n) => n
                    .parse::<usize>()
                    .ok()
                    .filter(|&i| i < monitor_count)
                    .map(Selection::Monitor),
                None => None,
            },
            widget: arg("--widget").and_then(|n| n.parse().ok()),
        }
    }
}

pub struct SettingsApp {
    pub path: Option<PathBuf>,
    pub cfg: Config,
    /// As loaded when the window opened, for Revert.
    pub original: Config,
    saved: Config,
    /// Time of the last edit (or failed save) the pending write is waiting on.
    last_edit: Option<Instant>,
    last_save: Instant,
    /// In-progress drag in the widget canvas, and the guide lines it shows.
    pub drag: Option<crate::preview::Drag>,
    pub guides: Vec<crate::snap::Guide>,
    icons: std::collections::HashMap<String, Option<egui::TextureHandle>>,
    apps: Option<std::rc::Rc<[lwe_common::shell::InstalledApp]>>,
    pub app_filter: String,
    pub status: Status,
    /// Set when config.toml couldn't be loaded: we don't overwrite it until the
    /// user explicitly chooses to.
    pub load_error: Option<String>,
    pub monitors: Vec<MonitorDesc>,
    pub selection: Selection,
    pub tab: Tab,
    pub selected_widget: Option<usize>,
    /// The widget the list last scrolled to (so it scrolls once per selection).
    pub list_scrolled_to: Option<usize>,
    fonts: Option<Vec<String>>,
    zones: Option<Vec<TimeZone>>,
    pub font_filter: String,
    pub zone_filter: String,
    engine_check: Option<(Instant, bool)>,
    /// Installed custom widgets and their running previews.
    pub custom: crate::custom::Custom,
    /// Background pictures shown in the preview.
    pub backdrop: crate::backdrop::Backdrop,
    pub profiles: crate::profiles_tab::ProfilesUi,
    drives: Option<Vec<char>>,
}

impl SettingsApp {
    pub fn new(ctx: &egui::Context) -> Self {
        Self::open(ctx, config_path())
    }

    /// Edit the config file at `path`.
    pub fn open(ctx: &egui::Context, path: Option<PathBuf>) -> Self {
        crate::theme::apply(ctx);
        install_system_fonts(ctx);
        let (cfg, load_error) = match path.as_deref().map(Config::load) {
            Some(Ok(Some(c))) => (c, None),
            Some(Ok(None)) => (Config::default(), None),
            Some(Err(e)) => (Config::default(), Some(e)),
            None => (
                Config::default(),
                Some("APPDATA is not set; can't locate config.toml".into()),
            ),
        };
        let monitors = sys::monitors();
        let args = StartupArgs::parse(monitors.len());
        let selection = args.monitor.unwrap_or(if monitors.is_empty() {
            Selection::Default
        } else {
            Selection::Monitor(0)
        });
        Self {
            path,
            original: cfg.clone(),
            saved: cfg.clone(),
            cfg,
            last_edit: None,
            last_save: Instant::now(),
            drag: None,
            guides: Vec::new(),
            icons: Default::default(),
            apps: None,
            app_filter: String::new(),
            status: Status::Saved,
            load_error,
            monitors,
            selection,
            tab: args.tab,
            selected_widget: args.widget,
            list_scrolled_to: None,
            fonts: None,
            zones: None,
            font_filter: String::new(),
            zone_filter: String::new(),
            engine_check: None,
            custom: Default::default(),
            backdrop: Default::default(),
            profiles: Default::default(),
            drives: None,
        }
    }

    // -------------------------------------------------------------- selection

    pub fn selected_monitor(&self) -> Option<&MonitorDesc> {
        match self.selection {
            Selection::Monitor(i) => self.monitors.get(i),
            Selection::Default => None,
        }
    }

    /// Whether the selected monitor has its own settings (always true for Default).
    pub fn selection_is_custom(&self) -> bool {
        self.selected_monitor()
            .is_none_or(|m| self.cfg.monitors.contains_key(&m.id))
    }

    /// Settings shown for the selection: its own section, or the defaults it inherits.
    pub fn target(&self) -> &MonitorConfig {
        match self.selected_monitor() {
            Some(m) => self.cfg.monitors.get(&m.id).unwrap_or(&self.cfg.default),
            None => &self.cfg.default,
        }
    }

    /// Mutable settings for the selection. Editing a monitor that inherits the
    /// defaults edits the defaults (the UI says so).
    pub fn target_mut(&mut self) -> &mut MonitorConfig {
        let id = self.selected_monitor().map(|m| m.id.clone());
        match id {
            Some(id) if self.cfg.monitors.contains_key(&id) => {
                self.cfg.monitors.get_mut(&id).unwrap()
            }
            _ => &mut self.cfg.default,
        }
    }

    /// The background the selection shows (shared one if "same for all" is on).
    pub fn background(&self) -> &Background {
        if self.cfg.general.same_background_for_all {
            &self.cfg.default.background
        } else {
            &self.target().background
        }
    }

    pub fn background_mut(&mut self) -> &mut Background {
        if self.cfg.general.same_background_for_all {
            &mut self.cfg.default.background
        } else {
            &mut self.target_mut().background
        }
    }

    /// Give the selected monitor its own settings, starting from the defaults.
    pub fn customize_selected(&mut self) {
        if let Some(m) = self.selected_monitor().cloned() {
            let mut own = self.cfg.default.clone();
            own.name = m.name.clone();
            self.cfg.monitors.insert(m.id, own);
        }
    }

    /// Drop the selected monitor's own settings so it follows the defaults again.
    pub fn reset_selected_to_default(&mut self) {
        if let Some(m) = self.selected_monitor().cloned() {
            self.cfg.monitors.remove(&m.id);
            self.selected_widget = None;
        }
    }

    /// The monitor the preview represents (Default uses the primary).
    pub fn preview_monitor(&self) -> Option<&MonitorDesc> {
        self.selected_monitor()
            .or_else(|| self.monitors.iter().find(|m| m.primary))
            .or(self.monitors.first())
    }

    pub fn preview_size(&self) -> (f32, f32) {
        self.preview_monitor()
            .map(|m| (m.bounds.width() as f32, m.bounds.height() as f32))
            .unwrap_or((1920.0, 1080.0))
    }

    // -------------------------------------------------------------- lookups

    pub fn fonts(&mut self) -> &[String] {
        self.fonts.get_or_insert_with(sys::font_families)
    }

    /// Start menu apps, for the launcher's picker (listed once, on first use).
    pub fn installed_apps(&mut self) -> std::rc::Rc<[lwe_common::shell::InstalledApp]> {
        self.apps
            .get_or_insert_with(|| lwe_common::shell::installed_apps().into())
            .clone()
    }

    /// An app's icon as an egui texture (loaded once per target).
    pub fn icon_texture(&mut self, ctx: &egui::Context, target: &str) -> Option<egui::TextureId> {
        self.icons
            .entry(target.to_string())
            .or_insert_with(|| {
                let (mut px, w, h) = lwe_common::shell::icon_bgra(target, 48)?;
                for p in px.as_chunks_mut::<4>().0 {
                    p.swap(0, 2); // BGRA -> RGBA
                }
                let image =
                    egui::ColorImage::from_rgba_premultiplied([w as usize, h as usize], &px);
                Some(ctx.load_texture(
                    format!("icon:{target}"),
                    image,
                    egui::TextureOptions::LINEAR,
                ))
            })
            .as_ref()
            .map(egui::TextureHandle::id)
    }

    /// This PC's own drives, for the PC stats widget.
    pub fn drives(&mut self) -> &[char] {
        self.drives
            .get_or_insert_with(lwe_common::stats::local_drives)
    }

    pub fn zones(&mut self) -> &[TimeZone] {
        self.zones.get_or_insert_with(sys::time_zones)
    }

    /// Current time in a configured zone (empty key = local time).
    pub fn now_in(&mut self, zone_key: &str) -> lwe_common::clock::ClockTime {
        if zone_key.is_empty() {
            return sys::local_now();
        }
        self.zones()
            .iter()
            .find(|z| z.key.eq_ignore_ascii_case(zone_key))
            .map(TimeZone::now)
            .unwrap_or_else(sys::local_now)
    }

    /// Whether the wallpaper engine is running (checked at most every 2 s).
    pub fn engine_running(&mut self) -> bool {
        if self
            .engine_check
            .is_none_or(|(at, _)| at.elapsed() > Duration::from_secs(2))
        {
            self.engine_check = Some((Instant::now(), sys::engine_running()));
        }
        self.engine_check.is_some_and(|(_, running)| running)
    }

    pub fn start_engine(&mut self) {
        let Some(exe) = sys::sibling_exe(ENGINE_EXE) else {
            self.status = Status::Error(format!("{ENGINE_EXE} not found next to the settings app"));
            return;
        };
        match std::process::Command::new(&exe).spawn() {
            Ok(_) => self.engine_check = None,
            Err(e) => self.status = Status::Error(format!("could not start engine: {e}")),
        }
    }

    // -------------------------------------------------------------- saving

    pub fn revert(&mut self) {
        self.cfg = self.original.clone();
        self.selected_widget = None;
    }

    /// Accept these settings over a broken config file (only on explicit request).
    pub fn discard_broken_file(&mut self) {
        self.load_error = None;
        self.saved = Config {
            version: 0,
            ..Config::default()
        }; // force a write
    }

    pub fn is_dirty(&self) -> bool {
        self.cfg != self.saved
    }

    fn save_now(&mut self) -> Result<(), String> {
        let path = self.path.as_ref().ok_or("no config path")?;
        self.cfg.save(path)?;
        self.saved = self.cfg.clone();
        self.last_save = Instant::now();
        Ok(())
    }

    /// Restart the save delay (call when something changed this frame).
    pub fn touched(&mut self) {
        self.last_edit = Some(Instant::now());
    }

    /// Call once per frame, after the UI: writes the file once editing pauses.
    fn autosave(&mut self, ctx: &egui::Context) {
        let before = self.status.clone();
        if self.load_error.is_some() {
            return;
        }
        if !self.is_dirty() {
            // E.g. an edit undone before it was saved: nothing to write.
            self.last_edit = None;
            if self.status == Status::Pending {
                self.status = Status::Saved;
            }
        } else {
            let since = *self.last_edit.get_or_insert_with(Instant::now);
            // Keep a save error on screen until the retry; otherwise show progress.
            let delay = if matches!(self.status, Status::Error(_)) {
                RETRY_DELAY
            } else {
                SAVE_DELAY
            };
            if !matches!(self.status, Status::Error(_)) {
                self.status = Status::Pending;
            }
            let waited = since.elapsed();
            let live = !matches!(self.status, Status::Error(_))
                && self.last_save.elapsed() >= LIVE_SAVE_INTERVAL;
            if waited < delay && !live {
                ctx.request_repaint_after(delay - waited);
            } else {
                match self.save_now() {
                    Ok(()) => {
                        self.status = Status::Saved;
                        self.last_edit = None;
                    }
                    Err(e) => {
                        self.status = Status::Error(e);
                        self.last_edit = Some(Instant::now()); // back off before retrying
                        ctx.request_repaint_after(RETRY_DELAY);
                    }
                }
            }
        }
        if self.status != before {
            ctx.request_repaint(); // the status line was drawn before this ran
        }
    }
}

/// Use Windows' own UI font (and its symbol fonts as fallbacks for icons like
/// ✓ ⚙ 🖼), loaded from disk only while this window is open.
fn install_system_fonts(ctx: &egui::Context) {
    use egui::epaint::text::{FontData, FontInsert, FontPriority, InsertFontFamily};
    let fonts_dir = std::path::PathBuf::from(
        std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into()),
    )
    .join("Fonts");
    for (file, priority) in [
        ("segoeui.ttf", FontPriority::Highest),
        ("seguisym.ttf", FontPriority::Lowest),
        ("seguiemj.ttf", FontPriority::Lowest),
    ] {
        if let Ok(bytes) = std::fs::read(fonts_dir.join(file)) {
            let family = InsertFontFamily {
                family: egui::FontFamily::Proportional,
                priority,
            };
            ctx.add_font(FontInsert::new(
                file,
                FontData::from_owned(bytes),
                vec![family],
            ));
        }
    }
}

impl SettingsApp {
    /// Draw the whole window and save what changed.
    pub fn frame(&mut self, ui: &mut egui::Ui) {
        let before = self.cfg.clone();
        crate::tabs::top_bar(self, ui);
        egui::Panel::left("monitors")
            .default_size(250.0)
            .resizable(true)
            .show(ui, |ui| crate::tabs::monitor_list(self, ui));
        egui::CentralPanel::default().show(ui, |ui| crate::tabs::central(self, ui));
        if self.cfg != before {
            self.touched();
        }
        let ctx = ui.ctx().clone();
        self.autosave(&ctx);
    }
}

impl eframe::App for SettingsApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.frame(ui);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // Don't lose an edit made in the last few hundred milliseconds.
        if self.load_error.is_none() && self.is_dirty() {
            let _ = self.save_now();
        }
    }
}

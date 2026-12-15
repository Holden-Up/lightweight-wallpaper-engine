//! Controller: owns the per-monitor surfaces, reacts to system events, and
//! renders only when something changed and the monitor is actually visible.
//!
//! Everything runs on one thread driven by a blocking `GetMessageW` loop. Each
//! monitor knows when its content next changes (a clock's next second/minute,
//! a slideshow's next image); the single tick timer is armed for the earliest
//! of those, so when nothing needs drawing the process makes no wakeups at all.

use crate::audio::{Audio, Target};
mod clicks;
mod media;
mod stats;

use crate::host::{self, DesktopHost};
use crate::input::{Input, MouseEvent};
use crate::media::{Media, MediaState};
use crate::widgets::{Hit, Live};
use lwe_common::config::{Color, Widget};
use lwe_common::dsp::SILENCE_RMS;
use crate::log;
use crate::render::{Content, FrameError, Gfx, Surface};
use crate::slideshow::Slideshow;
use crate::tray;
use lwe_common::config::{Background, Config, config_path};
use lwe_common::geom::Rect;
use lwe_common::pause::{GlobalState, monitor_active};
use lwe_common::stats::{Needs, Sampler, Stats};
use lwe_common::sys::{self, CONTROLLER_CLASS, MonitorDesc, SETTINGS_EXE};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::ValidateRect;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::Console::SetConsoleCtrlHandler;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{POWERBROADCAST_SETTING, RegisterPowerSettingNotification};
use windows::Win32::System::RemoteDesktop::{NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification};
use windows::Win32::System::SystemServices::{GUID_ACDC_POWER_SOURCE, GUID_CONSOLE_DISPLAY_STATE};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PCWSTR, Result, w};

const SURFACE_CLASS: PCWSTR = w!("LWWallpaperSurface");

const WM_APP_RECHECK: u32 = WM_APP + 1; // a window moved/showed/hid: re-test occlusion
const WM_APP_REBUILD: u32 = WM_APP + 2; // monitors / explorer changed: recreate surfaces
const WM_APP_REDRAW: u32 = WM_APP + 3; // a surface was exposed: draw now
const WM_APP_CONFIG: u32 = WM_APP + 4; // config.toml changed on disk
/// The visualizer animation timer's state.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Anim {
    Off,
    /// At rest but capturing (a quiet passage): check for sound a few times a second.
    Polling,
    /// Drawing at the fps cap.
    Running,
}

const WM_APP_MEDIA: u32 = WM_APP + 5; // now-playing state changed
const WM_APP_FOREGROUND: u32 = WM_APP + 6; // the active window changed
const WM_APP_SHOWN: u32 = WM_APP + 7; // a window appeared (wparam = hwnd)
const WM_APP_WIDGETS: u32 = WM_APP + 8; // a custom widget's files changed

const TIMER_TICK: usize = 1;
const TIMER_OCCLUSION: usize = 2;
const TIMER_REBUILD: usize = 3;
const TIMER_HW_RETRY: usize = 4;
const TIMER_CONFIG: usize = 5;
const TIMER_RETRY_CONTENT: usize = 6;
const TIMER_ANIM: usize = 7;
const TIMER_STATS: usize = 8;
/// While capturing but silent, check for sound this often (instead of every frame).
const ANIM_IDLE_POLL_MS: u32 = 250;
/// Audio older than this means the capture stopped.
const AUDIO_STALE: Duration = Duration::from_millis(500);
/// How often to retry a background image/folder that failed to load.
const RETRY_CONTENT_MS: u32 = 30_000;
/// While ticking anyway, re-check window coverage at most this often (the
/// window hooks catch almost every change; this is only a safety net).
const OCCLUSION_SAFETY_NET: Duration = Duration::from_secs(5);
/// The fps cap never delays a change by more than this, so a 1 fps cap can't
/// make a seconds clock skip.
const MAX_FRAME_FLOOR: Duration = Duration::from_millis(500);
const HW_RETRY_MS: u32 = 60_000;
const REBUILD_MAX_BACKOFF_MS: u32 = 30_000;
const OCCLUSION_DEBOUNCE_MS: u32 = 150;
const REBUILD_DEBOUNCE_MS: u32 = 500;
/// Editors write a file in several steps: reload shortly after the first
/// change, and at most this often while changes keep coming (live dragging
/// in the settings app saves ~10x a second).
const CONFIG_THROTTLE_MS: u32 = 60;
/// Draw anything due within this window together, instead of waking twice.
const DUE_SLACK: Duration = Duration::from_millis(8);

const WTS_SESSION_LOCK: usize = 0x7;
const WTS_SESSION_UNLOCK: usize = 0x8;
const PBT_POWERSETTINGCHANGE: usize = 0x8013;

static CONTROLLER: AtomicIsize = AtomicIsize::new(0);

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static TASKBAR_CREATED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    static SHELLHOOK: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Run `f` against the app if it isn't already borrowed (re-entrant messages are dropped
/// and the work is re-requested via posted messages instead).
fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

fn controller() -> HWND {
    HWND(CONTROLLER.load(Ordering::Relaxed) as *mut _)
}

fn post(msg: u32) {
    unsafe {
        let _ = PostMessageW(Some(controller()), msg, WPARAM(0), LPARAM(0));
    }
}

// ------------------------------------------------------------------ config file

/// Read and parse config.toml, creating the default file on first run.
/// Only a missing file is ever written: an unreadable or invalid one is left alone.
fn read_config() -> std::result::Result<Config, String> {
    let Some(path) = config_path() else { return Ok(Config::default()) };
    match Config::load(&path)? {
        Some(cfg) => Ok(cfg),
        None => {
            let cfg = Config::default();
            if let Err(e) = cfg.save(&path) {
                log!("{e}");
            }
            Ok(cfg)
        }
    }
}

/// Make the Run registry value match `start_with_windows`.
fn apply_autostart(enabled: bool) {
    let Ok(exe) = std::env::current_exe() else { return };
    let command = format!("\"{}\"", exe.display());
    let current = sys::autostart_command();
    let result = match (enabled, current) {
        (true, Some(c)) if c == command => Ok(()),
        (true, _) => {
            if command.contains(r"\\wsl") {
                log!("start with Windows: exe lives inside WSL; it will only start if WSL is running");
            }
            sys::set_autostart(Some(&command))
        }
        (false, Some(_)) => sys::set_autostart(None),
        (false, None) => Ok(()),
    };
    if let Err(e) = result {
        log!("start with Windows: {e}");
    }
}

fn open_settings() {
    match sys::sibling_exe(SETTINGS_EXE) {
        Some(p) => {
            if let Err(e) = std::process::Command::new(&p).spawn() {
                log!("could not start {}: {e}", p.display());
            }
        }
        None => log!("{SETTINGS_EXE} not found next to the engine"),
    }
}

/// `LWE_TRACE_DRAWS=1` logs every frame (to check the engine draws only when needed).
fn trace_draws() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LWE_TRACE_DRAWS").is_some())
}

// ------------------------------------------------------------------ app

struct MonitorSurface {
    desc: MonitorDesc,
    hwnd: HWND,
    surface: Surface,
    content: Option<Content>,
    slideshow: Option<Slideshow>,
    occluded: bool,
    /// When the content next changes and needs a redraw.
    next_due: Option<Instant>,
}

struct App {
    hwnd: HWND,
    gfx: Option<Gfx>,
    host: Option<DesktopHost>,
    surfaces: Vec<MonitorSurface>,
    global: GlobalState,
    config: Config,
    occlusion_pending: bool,
    config_pending: bool,
    /// Custom widget files changed: rebuild on the next reload even if the config didn't.
    widgets_changed: bool,
    last_occlusion_scan: Instant,
    /// Consecutive failed graphics inits, for retry backoff.
    gfx_failures: u32,
    /// Started on first need (a Now Playing or visualizer widget exists).
    media: Option<Media>,
    media_state: MediaState,
    /// Started on first need (something to capture for a visible visualizer).
    audio: Option<Audio>,
    /// The playing app's exe and its root process (cached: finding it scans
    /// every process).
    audio_pid: Option<(String, Option<u32>)>,
    anim: Anim,
    /// Album art colours for "match album art" visualizers: (art key, colours).
    art_colors: Option<(u64, (Color, Color))>,
    input: Input,
    /// Clickable thing under the cursor: (surface index, what).
    hover: Option<(usize, Hit)>,
    press: Option<(usize, Hit)>,
    pending_launch: Option<crate::launch::Pending>,
    /// The latest PC numbers, and the reader while a visible widget shows them.
    stats: Stats,
    stats_poll: Option<stats::StatsPoll>,
}

impl App {
    fn destroy_surfaces(&mut self) {
        for s in self.surfaces.drain(..) {
            unsafe {
                let _ = DestroyWindow(s.hwnd);
            }
        }
    }

    fn rebuild(&mut self) {
        // Keep each monitor's slideshow position across the rebuild.
        let mut slideshows: HashMap<String, Slideshow> =
            self.surfaces.iter_mut().filter_map(|s| Some((s.desc.id.clone(), s.slideshow.take()?))).collect();
        self.destroy_surfaces();
        let Some(host) = host::find_desktop_host() else {
            log!("desktop host not found (explorer starting?), retrying");
            self.schedule_rebuild();
            return;
        };
        log!("desktop host: {host:?}");
        self.host = Some(host);
        if self.gfx.is_none() {
            match Gfx::new() {
                Ok(g) => {
                    self.gfx_failures = 0;
                    if g.is_warp {
                        log!("no hardware GPU available, using WARP; will retry hardware");
                        unsafe {
                            SetTimer(Some(self.hwnd), TIMER_HW_RETRY, HW_RETRY_MS, None);
                        }
                    }
                    self.gfx = Some(g);
                }
                Err(e) => {
                    // E.g. the driver is mid-reset: keep retrying, backing off.
                    self.gfx_failures += 1;
                    let delay = (REBUILD_DEBOUNCE_MS << self.gfx_failures.min(6)).min(REBUILD_MAX_BACKOFF_MS);
                    log!("graphics init failed ({e}); retry in {delay} ms");
                    unsafe {
                        SetTimer(Some(self.hwnd), TIMER_REBUILD, delay, None);
                    }
                    return;
                }
            }
        }
        let gfx = self.gfx.as_ref().unwrap();
        let parent = host.parent();
        let hinstance: HINSTANCE = unsafe { GetModuleHandleW(None).map(Into::into).unwrap_or_default() };

        for desc in sys::monitors() {
            let r = host::screen_to_parent(parent, desc.bounds);
            let (w, h) = (r.width(), r.height());
            let created = unsafe {
                CreateWindowExW(
                    // No GDI surface: content comes only from DirectComposition, so
                    // transparent pixels really show the wallpaper underneath.
                    WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP,
                    SURFACE_CLASS,
                    w!(""),
                    WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS,
                    r.left,
                    r.top,
                    w,
                    h,
                    Some(parent),
                    None,
                    Some(hinstance),
                    None,
                )
            };
            let hwnd = match created {
                Ok(h) => h,
                Err(e) => {
                    log!("{}: window creation failed: {e}", desc.name);
                    continue;
                }
            };
            if let Some(after) = host.insert_after() {
                unsafe {
                    let _ = SetWindowPos(hwnd, Some(after), r.left, r.top, w, h, SWP_NOACTIVATE);
                }
            }
            match gfx.create_surface(hwnd, w as u32, h as u32) {
                Ok(surface) => {
                    log!("{} ({}): {w}x{h} at {:?}", desc.name, desc.id, desc.bounds);
                    let slideshow = slideshows.remove(&desc.id);
                    self.surfaces.push(MonitorSurface { desc, hwnd, surface, content: None, slideshow, occluded: false, next_due: None });
                }
                Err(e) => {
                    log!("{}: swapchain failed: {e}", desc.name);
                    unsafe {
                        let _ = DestroyWindow(hwnd);
                    }
                }
            }
        }
        self.rebuild_content(false);
        self.recheck_occlusion();
        self.redraw(false);
    }

    /// Re-prepare monitors' content from the current config (keeps windows and
    /// swapchains). `only_failed` retries just the ones whose image didn't load,
    /// re-reading their slideshow folder.
    fn rebuild_content(&mut self, only_failed: bool) {
        let Some(gfx) = self.gfx.as_ref() else { return };
        let now = Instant::now();
        let mut any_failed = false;
        for s in &mut self.surfaces {
            if only_failed {
                if !s.content.as_ref().is_none_or(|c| c.bg_failed) {
                    continue;
                }
                s.slideshow = None; // re-list the folder
            }
            let cfg = self.config.resolve(&s.desc.id);
            s.slideshow = match &cfg.background {
                Background::Slideshow { folder, interval_secs, shuffle, .. } => {
                    // Keep the current position if the slideshow itself didn't change.
                    match s.slideshow.take() {
                        Some(old) if old.same_settings(folder, *interval_secs, *shuffle) => Some(old),
                        _ => Some(Slideshow::new(folder, *interval_secs, *shuffle, now)),
                    }
                }
                _ => None,
            };
            let image = s.slideshow.as_ref().and_then(Slideshow::current);
            s.content = match gfx.content(&cfg, &s.surface, image) {
                Ok(c) => Some(c),
                Err(e) => {
                    log!("{}: content failed: {e}", s.desc.name);
                    None
                }
            };
            any_failed |= s.content.as_ref().is_none_or(|c| c.bg_failed);
            let layer = s.content.as_ref().and_then(Content::anim_rect);
            if let Err(e) = gfx.set_layer(&mut s.surface, layer) {
                log!("{}: animation layer failed: {e}", s.desc.name);
            }
            s.next_due = Some(now);
        }
        self.arm_content_retry(any_failed);
        let used: std::collections::HashSet<(String, u32)> =
            self.surfaces.iter().filter_map(|s| s.content.as_ref()).flat_map(Content::icon_keys).collect();
        gfx.prune_icons(&used);
        if self.anim == Anim::Off {
            self.draw_rest_layers();
        }
        self.ensure_media();
        self.update_art_colors();
        self.update_audio();
        self.update_stats();
        self.update_listening();
    }

    fn arm_content_retry(&self, needed: bool) {
        unsafe {
            if needed {
                SetTimer(Some(self.hwnd), TIMER_RETRY_CONTENT, RETRY_CONTENT_MS, None);
            } else {
                let _ = KillTimer(Some(self.hwnd), TIMER_RETRY_CONTENT);
            }
        }
    }

    fn reload_config(&mut self) {
        // Editor preferences are the settings window's business: don't let
        // toggling rulers/grid there rebuild the wallpaper.
        let read = read_config().map(|mut c| {
            c.editor = self.config.editor.clone();
            c
        });
        let widgets_changed = std::mem::take(&mut self.widgets_changed);
        match read {
            Ok(cfg) if cfg == self.config && !widgets_changed => {}
            Ok(cfg) => {
                log!("{} reloaded", if widgets_changed { "custom widgets" } else { "config" });
                let autostart_changed = cfg.general.start_with_windows != self.config.general.start_with_windows;
                self.config = cfg;
                if autostart_changed {
                    apply_autostart(self.config.general.start_with_windows);
                }
                self.rebuild_content(false);
                self.recheck_occlusion();
                // Draw even covered monitors once, so they're current when uncovered.
                self.redraw(true);
            }
            Err(e) => log!("{e}; keeping the previous settings"),
        }
    }

    fn schedule_rebuild(&self) {
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_REBUILD, REBUILD_DEBOUNCE_MS, None);
        }
    }

    fn request_occlusion_check(&mut self) {
        if !self.occlusion_pending {
            self.occlusion_pending = true;
            unsafe {
                SetTimer(Some(self.hwnd), TIMER_OCCLUSION, OCCLUSION_DEBOUNCE_MS, None);
            }
        }
    }

    /// Returns true if any monitor's occlusion changed.
    fn recheck_occlusion(&mut self) -> bool {
        self.occlusion_pending = false;
        self.last_occlusion_scan = Instant::now();
        let perf = &self.config.performance;
        let areas: Vec<Rect> = self.surfaces.iter().map(|s| s.desc.work).collect();
        let occluded = if perf.pause_when_covered {
            host::occluded_monitors(&areas, perf.cover_threshold)
        } else {
            vec![false; areas.len()]
        };
        let now = Instant::now();
        let mut changed = false;
        for (s, o) in self.surfaces.iter_mut().zip(occluded) {
            if s.occluded != o {
                log!("{}: {}", s.desc.name, if o { "covered -> paused" } else { "visible -> resumed" });
                s.occluded = o;
                if !o {
                    s.next_due = Some(now); // stale while covered: redraw right away
                }
                changed = true;
            }
        }
        if changed {
            self.update_audio();
            self.update_stats();
        }
        changed
    }

    fn set_global(&mut self, f: impl FnOnce(&mut GlobalState)) {
        let before = self.global;
        f(&mut self.global);
        if before != self.global {
            log!("state: {:?}", self.global);
            self.update_audio();
            self.update_stats();
            self.mark_all_due();
            self.redraw(false);
        }
    }

    /// Everything is stale (e.g. after unlock or an expose): draw at the next chance.
    fn mark_all_due(&mut self) {
        let now = Instant::now();
        for s in &mut self.surfaces {
            s.next_due = Some(now);
        }
    }

    /// Shortest gap between two draws of a monitor, from the fps caps.
    fn frame_floor(&self) -> Duration {
        let p = &self.config.performance;
        let fps = if self.global.on_battery { p.battery_fps } else { p.max_fps };
        Duration::from_millis(1000 / fps.max(1) as u64).min(MAX_FRAME_FLOOR)
    }

    /// Draw every visible monitor whose content is due (or every monitor, with
    /// `force`), then arm the timer for the next change — or nothing, if all
    /// monitors are paused.
    fn redraw(&mut self, force: bool) {
        let Some(gfx) = self.gfx.as_ref() else {
            // Nothing to draw with; don't keep a timer alive.
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_TICK);
            }
            return;
        };
        let now = Instant::now();
        let floor = self.frame_floor();
        let pause_on_battery = self.config.performance.pause_on_battery;
        let hover = self.hover.clone();
        let mut device_lost = false;
        let mut slide_failed = false;
        let mut next_wake: Option<Instant> = None;

        for (si, s) in self.surfaces.iter_mut().enumerate() {
            let live = Live { media: &self.media_state, stats: &self.stats, now, hover: hover.as_ref().filter(|h| h.0 == si).map(|h| &h.1) };
            let active = monitor_active(&self.global, pause_on_battery, s.occluded);
            let due = s.next_due.is_some_and(|d| d <= now + DUE_SLACK);
            if force || (active && due) {
                // Slideshow advances only when actually shown (no work while hidden).
                if let (Some(show), Some(content)) = (s.slideshow.as_mut(), s.content.as_mut())
                    && show.advance_if_due(now + DUE_SLACK) {
                        let bg = self.config.background_for(&s.desc.id);
                        if let Err(e) = gfx.set_background(content, bg, show.current()) {
                            log!("{}: slideshow image failed: {e}", s.desc.name);
                        }
                        slide_failed |= content.bg_failed;
                    }
                if trace_draws() {
                    log!("draw {} at {:?}", s.desc.name, sys::local_now());
                }
                if let Some(content) = &s.content {
                    match gfx.draw_frame(&s.surface, content, &live) {
                        Ok(()) => {}
                        Err(FrameError::DeviceLost) => {
                            device_lost = true;
                            break;
                        }
                        Err(FrameError::Other(e)) => log!("{}: draw failed: {e}", s.desc.name),
                    }
                }
                // When does this monitor change next? Nothing animates yet, so it's
                // the soonest clock change or slideshow image, held to the fps cap.
                // Measured *after* drawing, so the time spent drawing can't make the
                // timer fire just before the second changes (and redraw for nothing).
                let after = Instant::now();
                let live = Live { now: after, ..live };
                let clock = s.content.as_ref().and_then(|c| c.ms_until_change(&live)).map(|ms| after + Duration::from_millis(ms as u64 + 2));
                let slide = s.slideshow.as_ref().and_then(Slideshow::next_change);
                s.next_due = [clock, slide].into_iter().flatten().min().map(|d| d.max(now + floor));
            }
            if active
                && let Some(d) = s.next_due {
                    next_wake = Some(next_wake.map_or(d, |n| n.min(d)));
                }
        }

        if device_lost {
            log!("GPU device lost, rebuilding");
            self.gfx = None;
            self.schedule_rebuild();
            return;
        }
        if slide_failed {
            self.arm_content_retry(true);
        }
        unsafe {
            match next_wake {
                Some(at) => {
                    let ms = at.saturating_duration_since(Instant::now()).as_millis().clamp(1, u32::MAX as u128) as u32;
                    SetTimer(Some(self.hwnd), TIMER_TICK, ms, None);
                }
                None => {
                    let _ = KillTimer(Some(self.hwnd), TIMER_TICK);
                }
            }
        }
    }

    fn shutdown(&mut self) {
        // Background threads first: WinRT/audio callbacks during process
        // teardown crash the process.
        if let Some(m) = self.media.take() {
            m.stop();
        }
        if let Some(a) = self.audio.take() {
            a.stop();
        }
        self.input.set_listening(self.hwnd, false);
        self.destroy_surfaces();
        if let Some(h) = self.host {
            h.repaint();
        }
    }
}

unsafe extern "system" fn controller_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_TIMER => {
                match wparam.0 {
                    TIMER_TICK => {
                        with_app(|a| {
                            // Safety net for windows that resize themselves without an
                            // event we hear about; throttled, it costs one EnumWindows.
                            if a.last_occlusion_scan.elapsed() >= OCCLUSION_SAFETY_NET {
                                a.recheck_occlusion();
                            }
                            a.redraw(false);
                        });
                    }
                    TIMER_ANIM => {
                        with_app(|a| a.anim_tick());
                    }
                    TIMER_STATS => {
                        with_app(|a| a.stats_tick());
                    }
                    TIMER_RETRY_CONTENT => {
                        let _ = KillTimer(Some(hwnd), TIMER_RETRY_CONTENT);
                        with_app(|a| {
                            a.rebuild_content(true);
                            a.redraw(false);
                        });
                    }
                    TIMER_OCCLUSION => {
                        let _ = KillTimer(Some(hwnd), TIMER_OCCLUSION);
                        with_app(|a| {
                            if a.recheck_occlusion() {
                                a.redraw(false);
                            }
                        });
                    }
                    TIMER_CONFIG => {
                        let _ = KillTimer(Some(hwnd), TIMER_CONFIG);
                        let done = with_app(|a| {
                            a.config_pending = false;
                            a.reload_config();
                        });
                        if done.is_none() {
                            // Busy (re-entrant): try again shortly, or reloads would stop.
                            SetTimer(Some(hwnd), TIMER_CONFIG, CONFIG_THROTTLE_MS, None);
                        }
                    }
                    TIMER_HW_RETRY => {
                        let _ = KillTimer(Some(hwnd), TIMER_HW_RETRY);
                        with_app(|a| {
                            if a.gfx.as_ref().is_some_and(|g| g.is_warp) {
                                // Only tear down WARP once hardware is really back,
                                // so the wallpaper doesn't flicker every minute.
                                if crate::render::hardware_available() {
                                    log!("hardware GPU available again, switching");
                                    a.gfx = None;
                                    a.rebuild();
                                } else {
                                    SetTimer(Some(hwnd), TIMER_HW_RETRY, HW_RETRY_MS, None);
                                }
                            }
                        });
                    }
                    TIMER_REBUILD => {
                        let _ = KillTimer(Some(hwnd), TIMER_REBUILD);
                        with_app(|a| a.rebuild());
                    }
                    _ => {}
                }
                LRESULT(0)
            }
            WM_APP_RECHECK => {
                with_app(|a| a.request_occlusion_check());
                LRESULT(0)
            }
            WM_APP_REBUILD => {
                with_app(|a| a.schedule_rebuild());
                LRESULT(0)
            }
            WM_APP_REDRAW => {
                with_app(|a| {
                    a.mark_all_due();
                    a.redraw(false);
                });
                LRESULT(0)
            }
            WM_APP_MEDIA => {
                with_app(|a| a.on_media_changed());
                LRESULT(0)
            }
            WM_APP_FOREGROUND => {
                with_app(|a| a.update_listening());
                LRESULT(0)
            }
            WM_APP_SHOWN => {
                with_app(|a| a.on_window_shown(HWND(wparam.0 as *mut _)));
                LRESULT(0)
            }
            WM_INPUT => {
                if let Some(ev) = Input::read(lparam) {
                    with_app(|a| a.on_mouse(ev));
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_APP_WIDGETS => {
                with_app(|a| a.widgets_changed = true);
                post(WM_APP_CONFIG);
                LRESULT(0)
            }
            WM_APP_CONFIG => {
                // Throttle, not debounce: restarting the timer on every change
                // would delay the reload until editing stops.
                with_app(|a| {
                    if !a.config_pending {
                        a.config_pending = true;
                        SetTimer(Some(hwnd), TIMER_CONFIG, CONFIG_THROTTLE_MS, None);
                    }
                });
                LRESULT(0)
            }
            WM_WTSSESSION_CHANGE => {
                match wparam.0 {
                    WTS_SESSION_LOCK => with_app(|a| a.set_global(|g| g.locked = true)),
                    WTS_SESSION_UNLOCK => with_app(|a| a.set_global(|g| g.locked = false)),
                    _ => None,
                };
                LRESULT(0)
            }
            WM_POWERBROADCAST => {
                if wparam.0 == PBT_POWERSETTINGCHANGE {
                    let s = &*(lparam.0 as *const POWERBROADCAST_SETTING);
                    let value = s.Data[0];
                    if s.PowerSetting == GUID_CONSOLE_DISPLAY_STATE {
                        // 0 = off, 1 = on, 2 = dimmed (still visible).
                        with_app(|a| a.set_global(|g| g.display_off = value == 0));
                    } else if s.PowerSetting == GUID_ACDC_POWER_SOURCE {
                        with_app(|a| a.set_global(|g| g.on_battery = value != 0));
                    }
                }
                LRESULT(1)
            }
            WM_DISPLAYCHANGE | WM_DPICHANGED => {
                post(WM_APP_REBUILD);
                LRESULT(0)
            }
            WM_SETTINGCHANGE if wparam.0 == SPI_SETWORKAREA.0 as usize => {
                post(WM_APP_REBUILD);
                LRESULT(0)
            }
            tray::WM_APP_TRAY => {
                match (lparam.0 & 0xffff) as u32 {
                    WM_LBUTTONUP => open_settings(),
                    WM_RBUTTONUP => {
                        // Read state, then release the borrow: the menu runs a modal loop
                        // that re-enters this window procedure.
                        let paused = with_app(|a| a.global.user_paused).unwrap_or(false);
                        match tray::show_menu(hwnd, paused) {
                            tray::CMD_SETTINGS => open_settings(),
                            tray::CMD_TOGGLE_PAUSE => {
                                with_app(|a| a.set_global(|g| g.user_paused = !paused));
                                tray::update(hwnd, !paused);
                            }
                            tray::CMD_QUIT => {
                                let _ = DestroyWindow(hwnd);
                            }
                            _ => {}
                        }
                    }
                    _ => {}
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                tray::remove(hwnd);
                with_app(|a| a.shutdown());
                PostQuitMessage(0);
                LRESULT(0)
            }
            m if m != 0 && m == SHELLHOOK.with(|c| c.get()) => {
                // Any window created/destroyed/activated/min-maxed/moved between monitors.
                with_app(|a| a.request_occlusion_check());
                LRESULT(0)
            }
            m if m != 0 && m == TASKBAR_CREATED.with(|c| c.get()) => {
                log!("explorer restarted, re-attaching");
                let paused = with_app(|a| a.global.user_paused).unwrap_or(false);
                tray::add(hwnd, paused);
                post(WM_APP_REBUILD);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

unsafe extern "system" fn surface_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
            WM_ERASEBKGND => LRESULT(1),
            WM_PAINT => {
                let _ = ValidateRect(Some(hwnd), None);
                post(WM_APP_REDRAW);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

/// Fires on window show/hide/minimize/foreground/move-end/cloak; just pokes the controller.
unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _thread: u32,
    _time: u32,
) {
    if hwnd.is_invalid() || id_object != OBJID_WINDOW.0 || id_child != CHILDID_SELF as i32 {
        return;
    }
    if event != EVENT_OBJECT_DESTROY && unsafe { GetAncestor(hwnd, GA_ROOT) } != hwnd {
        return; // only top-level windows matter
    }
    post(WM_APP_RECHECK);
    if event == EVENT_SYSTEM_FOREGROUND {
        post(WM_APP_FOREGROUND);
    }
    if event == EVENT_OBJECT_SHOW || event == EVENT_SYSTEM_FOREGROUND {
        unsafe {
            let _ = PostMessageW(Some(controller()), WM_APP_SHOWN, WPARAM(hwnd.0 as usize), LPARAM(0));
        }
    }
}

unsafe extern "system" fn ctrl_handler(_ctrl: u32) -> BOOL {
    unsafe {
        let _ = PostMessageW(Some(controller()), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
    TRUE
}

fn register_class(name: PCWSTR, proc_: WNDPROC, hinstance: HINSTANCE) -> Result<()> {
    let wc = WNDCLASSW { lpfnWndProc: proc_, hInstance: hinstance, lpszClassName: name, ..Default::default() };
    if unsafe { RegisterClassW(&wc) } == 0 {
        return Err(windows::core::Error::from_thread());
    }
    Ok(())
}

pub fn run() -> Result<()> {
    unsafe {
        // WIC (image decoding) needs COM on this thread.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--render-test") {
        let dir = args.get(i + 1).map(String::as_str).unwrap_or("render-test");
        let failures = crate::render_test::render_test(std::path::Path::new(dir))?;
        println!("{failures} layout check(s) failed");
        std::process::exit(if failures == 0 { 0 } else { 1 });
    }
    let quit = args.iter().any(|a| a == "--quit");
    unsafe {
        if let Ok(existing) = FindWindowW(CONTROLLER_CLASS, None) {
            let _ = PostMessageW(Some(existing), WM_CLOSE, WPARAM(0), LPARAM(0));
            if quit {
                log!("asked running instance to quit");
            } else {
                log!("already running; replaced previous instance");
                std::thread::sleep(Duration::from_millis(300));
            }
        }
        if quit {
            return Ok(());
        }

        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let hinstance: HINSTANCE = GetModuleHandleW(None)?.into();
        register_class(CONTROLLER_CLASS, Some(controller_proc), hinstance)?;
        register_class(SURFACE_CLASS, Some(surface_proc), hinstance)?;

        // Hidden top-level window: message-only windows don't get broadcasts
        // like TaskbarCreated, session or power notifications.
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            CONTROLLER_CLASS,
            w!("Lightweight Wallpaper Engine"),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(hinstance),
            None,
        )?;
        CONTROLLER.store(hwnd.0 as isize, Ordering::Relaxed);
        TASKBAR_CREATED.with(|c| c.set(RegisterWindowMessageW(w!("TaskbarCreated"))));

        let config = read_config().unwrap_or_else(|e| {
            log!("{e}; using defaults");
            Config::default()
        });
        apply_autostart(config.general.start_with_windows);
        APP.with(|a| {
            *a.borrow_mut() = Some(App {
                hwnd,
                gfx: None,
                host: None,
                surfaces: Vec::new(),
                global: GlobalState::default(),
                config,
                occlusion_pending: false,
                config_pending: false,
                widgets_changed: false,
                last_occlusion_scan: Instant::now(),
                gfx_failures: 0,
                media: None,
                media_state: MediaState::default(),
                audio: None,
                audio_pid: None,
                anim: Anim::Off,
                art_colors: None,
                input: Input::new(),
                hover: None,
                press: None,
                pending_launch: None,
                stats: Stats::default(),
                stats_poll: None,
            })
        });
        with_app(|a| a.rebuild());

        if let Some(dir) = config_path().and_then(|p| p.parent().map(Into::into)) {
            crate::watcher::spawn(dir, Some("config.toml"), || post(WM_APP_CONFIG));
        }
        // Editing a custom widget's files reloads it.
        if let Some(dir) = lwe_common::script::user_widgets_dir() {
            crate::watcher::spawn(dir, None, || post(WM_APP_WIDGETS));
        }

        // Registered after APP exists: these deliver the current state right away.
        let _ = WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION);
        let _ = RegisterPowerSettingNotification(HANDLE(hwnd.0), &GUID_CONSOLE_DISPLAY_STATE, DEVICE_NOTIFY_WINDOW_HANDLE);
        let _ = RegisterPowerSettingNotification(HANDLE(hwnd.0), &GUID_ACDC_POWER_SOURCE, DEVICE_NOTIFY_WINDOW_HANDLE);
        let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
        for (min, max) in [
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
            (EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE),
            (EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND),
            (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
        ] {
            SetWinEventHook(min, max, None, Some(win_event_proc), 0, 0, flags);
        }
        // Maximize/restore have no cheap WinEvent; the shell hook reports them
        // (HSHELL_GETMINRECT) without waking us on every mouse move.
        let _ = RegisterShellHookWindow(hwnd);
        SHELLHOOK.with(|c| c.set(RegisterWindowMessageW(w!("SHELLHOOK"))));
        tray::add(hwnd, false);
        let _ = SetConsoleCtrlHandler(Some(ctrl_handler), true);

        log!("running; Ctrl+C or `--quit` to stop");
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}

//! "Now playing" from Windows' media sessions (the same source as the volume
//! flyout): Spotify, browsers, VLC, ... A background thread owns the session
//! manager; WinRT events wake it, it rebuilds a [`MediaState`] snapshot and
//! pokes the controller. Nothing runs between events.

use lwe_common::layout::MediaButton;
use lwe_common::media::{SourceApp, classify_app, position_at};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::*;
use windows::Storage::Streams::DataReader;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;

/// Album art larger than this is ignored (it's shown as a thumbnail anyway).
const MAX_ART_BYTES: u32 = 1 << 20;

#[derive(Clone, Debug)]
pub struct Track {
    /// The session's AppUserModelID (identifies the player).
    pub app_id: String,
    pub app: SourceApp,
    pub title: String,
    pub artist: String,
    pub playing: bool,
    /// Position when sampled, and when that was.
    position: Duration,
    sampled: Instant,
    rate: f64,
    pub duration: Duration,
    /// Encoded image bytes (PNG/JPEG), and a key that changes with the track.
    pub art: Option<Arc<Vec<u8>>>,
    pub art_key: u64,
    pub can_prev: bool,
    pub can_next: bool,
    pub can_toggle: bool,
    /// When it last played (for hiding a paused player after a while).
    pub last_playing: Instant,
}

impl Track {
    pub fn position(&self, now: Instant) -> Duration {
        position_at(self.position, now.saturating_duration_since(self.sampled), self.playing, self.rate, self.duration)
    }

    /// When a paused track stops being shown (None while playing).
    pub fn hides_at(&self) -> Option<Instant> {
        (!self.playing).then(|| self.last_playing + PAUSED_VISIBLE)
    }

    /// Same as `other` for display purposes (position compared after
    /// extrapolation, so a fresh sample of the same playback isn't a change).
    fn same_as(&self, other: &Track, now: Instant) -> bool {
        let drift = self.position(now).abs_diff(other.position(now));
        self.app_id == other.app_id
            && self.title == other.title
            && self.artist == other.artist
            && self.playing == other.playing
            && self.duration == other.duration
            && self.art_key == other.art_key
            && (self.can_prev, self.can_next, self.can_toggle) == (other.can_prev, other.can_next, other.can_toggle)
            && drift < Duration::from_millis(1500)
    }
}

#[derive(Clone, Debug, Default)]
pub struct MediaState {
    pub tracks: Vec<Track>,
    /// Index of Windows' current session (the one media keys control).
    pub current: Option<usize>,
}

/// How long a paused player stays visible (so it can be resumed from the widget).
pub const PAUSED_VISIBLE: Duration = Duration::from_secs(60);

impl MediaState {
    /// A fake playing track, for `--render-test`.
    pub fn sample() -> MediaState {
        let now = Instant::now();
        MediaState {
            tracks: vec![Track {
                app_id: "Spotify.exe".into(),
                app: classify_app("Spotify.exe", None),
                title: "A Rather Long Song Title That Needs Trimming".into(),
                artist: "The Example Band".into(),
                playing: true,
                position: Duration::from_secs(83),
                sampled: now,
                rate: 1.0,
                duration: Duration::from_secs(200),
                art: None,
                art_key: 0,
                can_prev: true,
                can_next: true,
                can_toggle: true,
                last_playing: now,
            }],
            current: Some(0),
        }
    }

    /// The track a widget shows: the preferred app if it has a session,
    /// else the current session. `None` when nothing (recently) played.
    pub fn pick(&self, preferred: &str, now: Instant) -> Option<&Track> {
        let preferred = (!preferred.trim().is_empty())
            .then(|| self.tracks.iter().find(|t| t.app.name.eq_ignore_ascii_case(preferred.trim())))
            .flatten();
        let t = preferred.or_else(|| self.current.and_then(|i| self.tracks.get(i)))?;
        (t.playing || now.duration_since(t.last_playing) < PAUSED_VISIBLE).then_some(t)
    }
}

enum Msg {
    Refresh,
    Rehook,
    Button(String, MediaButton),
    /// Unhook WinRT events and end the thread (before the process exits:
    /// events arriving during teardown would crash it).
    Quit,
}

/// Handle to the media thread.
pub struct Media {
    state: Arc<Mutex<MediaState>>,
    tx: Sender<Msg>,
    done: Receiver<()>,
}

impl Media {
    /// Start watching media sessions; `notify` runs (on another thread) after
    /// every state change.
    pub fn start(notify: impl Fn() + Send + Sync + 'static) -> Media {
        let state = Arc::new(Mutex::new(MediaState::default()));
        let (tx, rx) = channel();
        let (state2, tx2) = (state.clone(), tx.clone());
        let (done_tx, done) = channel();
        let spawned = std::thread::Builder::new().name("media".into()).spawn(move || {
            if let Err(e) = run(rx, tx2, state2, Arc::new(notify)) {
                crate::log!("media sessions unavailable: {e}");
            }
            let _ = done_tx.send(());
        });
        if let Err(e) = spawned {
            crate::log!("media thread: {e}");
        }
        Media { state, tx, done }
    }

    /// Stop watching (unhooks events) and wait briefly for the thread to end.
    pub fn stop(self) {
        let _ = self.tx.send(Msg::Quit);
        let _ = self.done.recv_timeout(Duration::from_secs(2));
    }

    pub fn snapshot(&self) -> MediaState {
        self.state.lock().map(|s| s.clone()).unwrap_or_default()
    }

    /// Send play/pause/skip to the player with this app id.
    pub fn press(&self, app_id: &str, button: MediaButton) {
        let _ = self.tx.send(Msg::Button(app_id.to_string(), button));
    }
}

fn filetime_now() -> i64 {
    let ft = unsafe { GetSystemTimeAsFileTime() };
    ((ft.dwHighDateTime as i64) << 32) | ft.dwLowDateTime as i64
}

fn ticks(t: i64) -> Duration {
    Duration::from_nanos(t.max(0) as u64 * 100)
}

fn hash(parts: &[&str]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    parts.hash(&mut h);
    h.finish()
}

fn read_art(props: &GlobalSystemMediaTransportControlsSessionMediaProperties) -> Option<Arc<Vec<u8>>> {
    let stream = props.Thumbnail().ok()?.OpenReadAsync().ok()?.join().ok()?;
    let size = u32::try_from(stream.Size().ok()?).ok().filter(|s| *s > 0 && *s <= MAX_ART_BYTES)?;
    let reader = DataReader::CreateDataReader(&stream).ok()?;
    let loaded = reader.LoadAsync(size).ok()?.join().ok()?;
    let mut buf = vec![0u8; loaded as usize];
    reader.ReadBytes(&mut buf).ok()?;
    Some(Arc::new(buf))
}

struct Hooks {
    sessions: Vec<(GlobalSystemMediaTransportControlsSession, [i64; 3])>,
}

impl Hooks {
    fn clear(&mut self) {
        for (s, [a, b, c]) in self.sessions.drain(..) {
            let _ = s.RemoveMediaPropertiesChanged(a);
            let _ = s.RemovePlaybackInfoChanged(b);
            let _ = s.RemoveTimelinePropertiesChanged(c);
        }
    }
}

/// A WinRT event handler that just runs `f` (the event's details are re-read
/// on refresh anyway).
fn handler<S: windows::core::RuntimeType + 'static, A: windows::core::RuntimeType + 'static>(
    f: impl Fn() + Send + Sync + 'static,
) -> TypedEventHandler<S, A> {
    TypedEventHandler::new(move |_, _| {
        f();
        Ok(())
    })
}

fn run(rx: Receiver<Msg>, tx: Sender<Msg>, state: Arc<Mutex<MediaState>>, notify: Arc<dyn Fn() + Send + Sync>) -> windows::core::Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()?.join()?;
    let poke = |msg: fn() -> Msg| {
        let tx = Mutex::new(tx.clone());
        move || {
            if let Ok(tx) = tx.lock() {
                let _ = tx.send(msg());
            }
        }
    };
    let sessions_token = manager.SessionsChanged(&handler(poke(|| Msg::Rehook)))?;
    let current_token = manager.CurrentSessionChanged(&handler(poke(|| Msg::Refresh)))?;

    let mut hooks = Hooks { sessions: Vec::new() };
    let mut names: HashMap<String, Option<String>> = HashMap::new();
    let mut art_cache: HashMap<u64, Arc<Vec<u8>>> = HashMap::new();
    let mut last_playing: HashMap<String, Instant> = HashMap::new();
    let mut previous = MediaState::default();
    let mut need_rehook = true;
    loop {
        if need_rehook {
            hooks.clear();
            if let Ok(list) = manager.GetSessions() {
                for s in list {

                    let tokens = [
                        s.MediaPropertiesChanged(&handler(poke(|| Msg::Refresh))).unwrap_or_default(),
                        s.PlaybackInfoChanged(&handler(poke(|| Msg::Refresh))).unwrap_or_default(),
                        s.TimelinePropertiesChanged(&handler(poke(|| Msg::Refresh))).unwrap_or_default(),
                    ];
                    hooks.sessions.push((s, tokens));
                }
            }
            need_rehook = false;
        }

        // Rebuild the snapshot.
        let now = Instant::now();
        let current_id = manager.GetCurrentSession().and_then(|s| s.SourceAppUserModelId()).map(|h| h.to_string_lossy()).ok();
        let mut tracks = Vec::new();
        for (s, _) in &hooks.sessions {
            let Ok(app_id) = s.SourceAppUserModelId().map(|h| h.to_string_lossy()) else { continue };
            let Ok(props) = s.TryGetMediaPropertiesAsync().and_then(|op| op.join()) else { continue };
            let title = props.Title().map(|h| h.to_string_lossy()).unwrap_or_default();
            let artist = props.Artist().map(|h| h.to_string_lossy()).unwrap_or_default();
            let info = s.GetPlaybackInfo().ok();
            let playing = info
                .as_ref()
                .and_then(|i| i.PlaybackStatus().ok())
                .is_some_and(|st| st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing);
            let rate = info.as_ref().and_then(|i| i.PlaybackRate().ok()).and_then(|r| r.Value().ok()).unwrap_or(1.0);
            let controls = info.as_ref().and_then(|i| i.Controls().ok());
            let (mut position, mut duration) = (Duration::ZERO, Duration::ZERO);
            if let Ok(tl) = s.GetTimelineProperties() {
                let reported = ticks(tl.Position().map(|t| t.duration).unwrap_or(0));
                duration = ticks(tl.EndTime().map(|t| t.duration).unwrap_or(0) - tl.StartTime().map(|t| t.duration).unwrap_or(0));
                // How long ago the player reported that position (ignore nonsense).
                let since = tl
                    .LastUpdatedTime()
                    .ok()
                    .map(|t| ticks(filetime_now() - t.universal_time))
                    .filter(|d| *d < Duration::from_secs(3600))
                    .unwrap_or_default();
                position = position_at(reported, since, playing, rate, duration);
            }
            // "Last playing" is now while playing, and also at the moment it
            // pauses (players may send no events for minutes mid-song).
            let was_playing = previous.tracks.iter().any(|t| t.app_id == app_id && t.playing);
            if playing || was_playing {
                last_playing.insert(app_id.clone(), now);
            }
            let display = names.entry(app_id.clone()).or_insert_with(|| lwe_common::shell::display_name(&app_id)).clone();
            let base_key = hash(&[&app_id, &title, &artist]);
            // Players may publish art after the title: only cache art we got,
            // so a missing one is fetched again on the next event.
            let art = match art_cache.get(&base_key) {
                Some(a) => Some(a.clone()),
                None => read_art(&props).inspect(|a| {
                    art_cache.insert(base_key, a.clone());
                }),
            };
            let art_key = hash(&[&app_id, &title, &artist, if art.is_some() { "art" } else { "" }]);
            tracks.push(Track {
                app: classify_app(&app_id, display.as_deref()),
                title,
                artist,
                playing,
                position,
                sampled: now,
                rate,
                duration,
                art,
                art_key,
                can_prev: controls.as_ref().and_then(|c| c.IsPreviousEnabled().ok()).unwrap_or(false),
                can_next: controls.as_ref().and_then(|c| c.IsNextEnabled().ok()).unwrap_or(false),
                can_toggle: controls.as_ref().and_then(|c| c.IsPlayPauseToggleEnabled().ok()).unwrap_or(false),
                // Never played: already past the visible window (no Instant underflow).
                last_playing: last_playing.get(&app_id).copied().unwrap_or_else(|| now.checked_sub(PAUSED_VISIBLE).unwrap_or(now)),
                app_id,
            });
        }
        // Keep only art for tracks that still exist (bounded memory).
        art_cache.retain(|k, _| tracks.iter().any(|t| hash(&[&t.app_id, &t.title, &t.artist]) == *k));
        let current = current_id.and_then(|id| tracks.iter().position(|t| t.app_id == id));
        let changed = current != previous.current
            || tracks.len() != previous.tracks.len()
            || tracks.iter().zip(&previous.tracks).any(|(a, b)| !a.same_as(b, now));
        let snapshot = MediaState { tracks, current };
        if let Ok(mut st) = state.lock() {
            *st = snapshot.clone();
        }
        previous = snapshot;
        // Players send timeline events every few seconds; only wake the engine
        // when something it shows actually changed.
        if changed {
            notify();
        }

        // Sleep until something happens; coalesce bursts of events.
        let Ok(mut msg) = rx.recv() else { return Ok(()) };
        loop {
            match msg {
                Msg::Quit => {
                    hooks.clear();
                    let _ = manager.RemoveSessionsChanged(sessions_token);
                    let _ = manager.RemoveCurrentSessionChanged(current_token);
                    return Ok(());
                }
                Msg::Refresh => {}
                Msg::Rehook => need_rehook = true,
                Msg::Button(ref app_id, button) => {
                    if let Some((s, _)) = hooks.sessions.iter().find(|(s, _)| s.SourceAppUserModelId().is_ok_and(|h| h.to_string_lossy() == *app_id)) {
                        let op = match button {
                            MediaButton::Previous => s.TrySkipPreviousAsync(),
                            MediaButton::PlayPause => s.TryTogglePlayPauseAsync(),
                            MediaButton::Next => s.TrySkipNextAsync(),
                        };
                        if let Ok(op) = op {
                            let _ = op.join();
                        }
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(30));
            match rx.try_recv() {
                Ok(m) => msg = m,
                Err(_) => break,
            }
        }
    }
}

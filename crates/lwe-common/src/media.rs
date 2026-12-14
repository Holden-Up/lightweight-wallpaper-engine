//! Pure helpers for "now playing": naming the source app, spotting browsers,
//! and extrapolating playback position between the player's (rare) updates.

use std::time::Duration;

/// Who is playing, from Windows' media session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceApp {
    /// Short display name, e.g. "Spotify", "Chrome".
    pub name: String,
    /// The audio comes from a web browser (YouTube, SoundCloud, ...).
    pub browser: bool,
    /// Executable name to look for when isolating this app's audio, if known.
    pub exe: Option<String>,
}

/// (needle, display name, exe, is a browser). A needle matches a word of the
/// lowercased app id / display name: exactly, or as a prefix for long needles
/// ("spotify" matches "spotifyab"), so short ones like "arc" can't match
/// inside unrelated words.
const KNOWN: [(&str, &str, &str, bool); 14] = [
    ("chrome", "Chrome", "chrome.exe", true),
    ("msedge", "Edge", "msedge.exe", true),
    ("microsoftedge", "Edge", "msedge.exe", true),
    ("firefox", "Firefox", "firefox.exe", true),
    // Firefox registers its app id as an install hash.
    ("308046b0af4a39cb", "Firefox", "firefox.exe", true),
    ("opera", "Opera", "opera.exe", true),
    ("brave", "Brave", "brave.exe", true),
    ("vivaldi", "Vivaldi", "vivaldi.exe", true),
    ("thebrowsercompany", "Arc", "arc.exe", true),
    ("arc", "Arc", "arc.exe", true),
    ("spotify", "Spotify", "spotify.exe", false),
    ("applemusic", "Apple Music", "applemusic.exe", false),
    ("vlc", "VLC", "vlc.exe", false),
    ("zunemusic", "Media Player", "microsoft.media.player.exe", false),
];

fn words(s: &str) -> Vec<String> {
    s.to_lowercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect()
}

fn matches(needle: &str, words: &[String]) -> bool {
    words.iter().any(|w| w == needle || (needle.len() >= 5 && w.starts_with(needle)))
}

/// Identify the app behind a media session.
/// `app_id` is the session's AppUserModelID (e.g. "Spotify.exe", "Chrome",
/// "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"); `display` is the shell's
/// friendly name for it, if it could be resolved.
pub fn classify_app(app_id: &str, display: Option<&str>) -> SourceApp {
    let id = app_id.to_lowercase();
    let (id_words, disp_words) = (words(app_id), words(display.unwrap_or_default()));
    // Match on the id first: display names can be localized.
    let known = KNOWN
        .iter()
        .find(|(needle, ..)| matches(needle, &id_words))
        .or_else(|| KNOWN.iter().find(|(needle, ..)| matches(needle, &disp_words)));
    if let Some((_, name, exe, browser)) = known {
        return SourceApp { name: (*name).into(), browser: *browser, exe: Some((*exe).into()) };
    }
    // Unknown: prefer the friendly name, else tidy up the id.
    let exe = id.ends_with(".exe").then(|| id.rsplit(['\\', '/']).next().unwrap_or(&id).to_string());
    let name = match display {
        Some(d) if !d.trim().is_empty() => d.trim().to_string(),
        _ => {
            let tail = app_id.rsplit(['!', '\\', '/']).next().unwrap_or(app_id);
            let stem = tail.strip_suffix(".exe").or_else(|| tail.strip_suffix(".EXE")).unwrap_or(tail);
            if stem.is_empty() { "Media".into() } else { stem.to_string() }
        }
    };
    SourceApp { name, browser: false, exe }
}

/// Where playback is now, given the position the player last reported.
/// Players update their timeline only every few seconds (or on seek), so
/// we extrapolate while playing and clamp to the track length.
pub fn position_at(reported: Duration, since_report: Duration, playing: bool, rate: f64, duration: Duration) -> Duration {
    let pos = if playing && rate.is_finite() && rate > 0.0 { reported + since_report.mul_f64(rate) } else { reported };
    if duration.is_zero() { pos } else { pos.min(duration) }
}

/// "3:07", or "1:02:03" past an hour.
pub fn fmt_time(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_apps() {
        let s = classify_app("Spotify.exe", None);
        assert_eq!((s.name.as_str(), s.browser, s.exe.as_deref()), ("Spotify", false, Some("spotify.exe")));
        assert_eq!(classify_app("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", None).name, "Spotify");
        let c = classify_app("Chrome", Some("Google Chrome"));
        assert!(c.browser && c.name == "Chrome");
        assert!(classify_app("MSEdge", None).browser);
        assert!(classify_app("308046B0AF4A39CB", None).browser, "Firefox's hashed id");
    }

    #[test]
    fn unknown_apps_get_a_readable_name() {
        let a = classify_app(r"C:\Tools\foobar2000.exe", None);
        assert_eq!((a.name.as_str(), a.browser, a.exe.as_deref()), ("foobar2000", false, Some("foobar2000.exe")));
        assert_eq!(classify_app("Some.Pkg_123!Player", Some("Cool Player")).name, "Cool Player");
        assert_eq!(classify_app("", None).name, "Media");
    }

    #[test]
    fn short_needles_do_not_match_inside_words() {
        assert!(!classify_app("Microsoft.Windows.Search_cw5n1h2txyewy!CortanaUI", None).browser);
        assert!(!classify_app("Marcus.Player", Some("Marc's Player")).browser);
        assert!(classify_app("TheBrowserCompany.Arc_ttt1ap7aakyb4!Arc", None).browser);
    }

    #[test]
    fn display_name_used_when_id_is_opaque() {
        assert_eq!(classify_app("ABC123", Some("Brave Browser")).name, "Brave");
    }

    #[test]
    fn position_extrapolates_only_while_playing() {
        let d = Duration::from_secs;
        assert_eq!(position_at(d(10), d(5), true, 1.0, d(200)), d(15));
        assert_eq!(position_at(d(10), d(5), false, 1.0, d(200)), d(10));
        assert_eq!(position_at(d(10), d(4), true, 1.5, d(200)), d(16));
        assert_eq!(position_at(d(198), d(10), true, 1.0, d(200)), d(200), "clamped to length");
        assert_eq!(position_at(d(10), d(5), true, 1.0, Duration::ZERO), d(15), "live streams have no length");
        assert_eq!(position_at(d(10), d(5), true, f64::NAN, d(200)), d(10));
    }

    #[test]
    fn time_format() {
        assert_eq!(fmt_time(Duration::from_secs(0)), "0:00");
        assert_eq!(fmt_time(Duration::from_secs(187)), "3:07");
        assert_eq!(fmt_time(Duration::from_secs(3723)), "1:02:03");
    }
}

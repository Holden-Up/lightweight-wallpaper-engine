//! Profiles: named setups saved next to `config.toml`, and the checks made
//! before a profile file from elsewhere is accepted.
//!
//! A profile is an ordinary config file without the settings that belong to
//! this PC rather than to a look ([`portable`]): start with Windows and the
//! settings window's own preferences.

use crate::config::{Background, Config, Widget, config_path};
use std::path::{Path, PathBuf};

/// Real profiles are a few KB; anything bigger isn't one.
const MAX_FILE_BYTES: u64 = 1 << 20;
const MAX_NAME_CHARS: usize = 60;
/// Limits for imported files, far above any real setup. They keep a hostile
/// one from freezing the review (or the desktop, once used).
const MAX_MONITORS: usize = 32;
const MAX_WIDGETS: usize = 100;
const MAX_LAUNCH_ITEMS: usize = 100;
const MAX_REVIEWED: usize = 300;
const MAX_TARGET_CHARS: usize = 260;

/// `%APPDATA%\lightweight-wallpaper\profiles`
pub fn profiles_dir() -> Option<PathBuf> {
    config_path().map(|p| p.with_file_name("profiles"))
}

/// `cfg` with everything that isn't part of a profile at its default.
pub fn portable(cfg: &Config) -> Config {
    let mut c = cfg.clone();
    c.editor = Default::default();
    c.general.start_with_windows = false;
    c.sanitize();
    c
}

/// `profile` with this PC's own settings taken from `current`.
pub fn apply(profile: &Config, current: &Config) -> Config {
    let mut c = profile.clone();
    c.editor = current.editor.clone();
    c.general.start_with_windows = current.general.start_with_windows;
    c
}

/// A profile's file contents.
pub fn to_toml(cfg: &Config) -> Result<String, String> {
    let mut table = toml::Table::try_from(portable(cfg)).map_err(|e| format!("could not write the profile: {e}"))?;
    table.remove("editor");
    if let Some(g) = table.get_mut("general").and_then(|g| g.as_table_mut()) {
        g.remove("start_with_windows");
    }
    let body = toml::to_string_pretty(&table).map_err(|e| format!("could not write the profile: {e}"))?;
    Ok(format!("# Lightweight Wallpaper Engine (LWE) profile.\n# Import it in Settings > Profiles.\n\n{body}"))
}

/// Check a profile name typed by the user (it becomes a file name).
pub fn check_name(name: &str) -> Result<&str, &'static str> {
    let name = name.trim();
    let stem = name.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.as_bytes()[3].is_ascii_digit());
    if name.is_empty() {
        Err("Type a name")
    } else if name.chars().count() > MAX_NAME_CHARS {
        Err("That name is too long")
    } else if name.chars().any(|c| c.is_control() || r#"<>:"/\|?*"#.contains(c)) {
        Err(r#"Names can't contain < > : " / \ | ? *"#)
    } else if name.ends_with('.') || name.starts_with('.') || device {
        Err("Windows doesn't allow that name")
    } else {
        Ok(name)
    }
}

/// A saved profile. A broken file stays listed, with its error.
#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub name: String,
    pub config: Result<Config, String>,
}

/// The folder profiles are kept in.
#[derive(Clone, Debug)]
pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{name}.toml"))
    }

    /// Every profile, sorted by name.
    pub fn list(&self) -> Vec<Profile> {
        let Ok(dir) = std::fs::read_dir(&self.dir) else { return Vec::new() };
        let mut out: Vec<Profile> = dir
            .filter_map(|e| {
                let path = e.ok()?.path();
                if !path.extension()?.eq_ignore_ascii_case("toml") {
                    return None;
                }
                Some(Profile { name: path.file_stem()?.to_str()?.to_string(), config: read(&path) })
            })
            .collect();
        out.sort_by_key(|p| p.name.to_lowercase());
        out
    }

    pub fn exists(&self, name: &str) -> bool {
        self.path(name).exists()
    }

    /// `base`, or "base 2", "base 3"... if that's taken.
    pub fn free_name(&self, base: &str) -> String {
        let base = check_name(base).unwrap_or("Imported");
        if !self.exists(base) {
            return base.to_string();
        }
        // Leave room for the number.
        let base: String = base.chars().take(MAX_NAME_CHARS - 5).collect();
        (2..).map(|n| format!("{} {n}", base.trim_end())).find(|n| !self.exists(n)).expect("some number is free")
    }

    /// Write a profile, replacing one of the same name.
    pub fn save(&self, name: &str, cfg: &Config) -> Result<(), String> {
        let name = check_name(name)?;
        let text = to_toml(cfg)?;
        let path = self.path(name);
        let write = || {
            std::fs::create_dir_all(&self.dir)?;
            let tmp = self.dir.join(format!("{name}.tmp"));
            std::fs::write(&tmp, text)?;
            std::fs::rename(&tmp, &path)
        };
        write().map_err(|e: std::io::Error| format!("could not save {}: {e}", path.display()))
    }

    pub fn rename(&self, from: &str, to: &str) -> Result<(), String> {
        let to = check_name(to)?;
        // Changing only upper/lower case finds the same file: that's fine.
        if self.exists(to) && from.to_lowercase() != to.to_lowercase() {
            return Err(format!("There's already a profile called {to}"));
        }
        std::fs::rename(self.path(from), self.path(to)).map_err(|e| format!("could not rename {from}: {e}"))
    }

    pub fn delete(&self, name: &str) -> Result<(), String> {
        std::fs::remove_file(self.path(name)).map_err(|e| format!("could not delete {name}: {e}"))
    }
}

fn read(path: &Path) -> Result<Config, String> {
    use std::io::Read;
    let mut bytes = Vec::new();
    let file = std::fs::File::open(path).map_err(|e| format!("could not read it: {e}"))?;
    file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes).map_err(|e| format!("could not read it: {e}"))?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err("the file is too big to be a profile".into());
    }
    let text = String::from_utf8(bytes).map_err(|_| "this isn't a text file".to_string())?;
    let cfg = Config::from_toml(&text).map_err(|e| e.trim_start_matches("config.toml: ").to_string())?;
    Ok(portable(&cfg))
}

// ------------------------------------------------------------------ import

/// An app shortcut found in an imported profile. Clicking one on the desktop
/// runs `target`, so the user decides about each.
#[derive(Clone, Debug, PartialEq)]
pub struct AppToApprove {
    pub name: String,
    pub target: String,
    pub allowed: bool,
}

/// A profile file that was read and checked, waiting for the user's OK.
#[derive(Clone, Debug, PartialEq)]
pub struct Import {
    /// Suggested profile name (the file's).
    pub name: String,
    config: Config,
    pub apps: Vec<AppToApprove>,
    /// What was taken out: merely showing a picture or icon from another
    /// computer contacts it, with the user's Windows sign-in.
    pub removed: Vec<String>,
    /// Images and folders that aren't on this PC.
    pub missing_files: Vec<String>,
    /// Custom widgets that aren't installed here.
    pub missing_widgets: Vec<String>,
}

/// Whether a file or folder is on this PC. Drives mapped to other computers
/// aren't asked: that could hang, and contacts them before the user agreed.
fn exists_here(path: &str) -> bool {
    #[cfg(windows)]
    if !path.chars().next().is_some_and(crate::stats::is_local) {
        return false;
    }
    Path::new(path).exists()
}

/// Read `path` and check it. Nothing is saved or applied.
/// `has_widget` tells whether a custom widget is installed.
pub fn inspect(path: &Path, has_widget: impl Fn(&str) -> bool) -> Result<Import, String> {
    let name = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let mut imp = check(read(path)?, has_widget, exists_here)?;
    imp.name = name;
    Ok(imp)
}

fn check(mut config: Config, has_widget: impl Fn(&str) -> bool, exists: impl Fn(&str) -> bool) -> Result<Import, String> {
    let (mut apps, mut removed, mut missing_files, mut missing_widgets) = (Vec::<AppToApprove>::new(), vec![], vec![], vec![]);
    let too_big = |m: &crate::config::MonitorConfig| {
        m.widgets.len() > MAX_WIDGETS || m.widgets.iter().any(|w| matches!(w, Widget::Launcher(l) if l.items.len() > MAX_LAUNCH_ITEMS))
    };
    if config.monitors.len() > MAX_MONITORS || sections(&mut config).any(|m| too_big(m)) {
        return Err("it has far more monitors, widgets or shortcuts than a real setup".into());
    }
    let once = |list: &mut Vec<String>, s: &str| {
        if !list.iter().any(|x| x == s) {
            list.push(s.to_string());
        }
    };
    let mut known_widgets = std::collections::BTreeMap::<String, bool>::new();
    for m in sections(&mut config) {
        if let Background::Image { path, .. } | Background::Slideshow { folder: path, .. } = &mut m.background
            && !path.is_empty()
        {
            if !is_local_path(path) {
                once(&mut removed, path);
                path.clear();
            } else if !exists(path) {
                once(&mut missing_files, path);
            }
        }
        for w in &mut m.widgets {
            match w {
                Widget::Launcher(l) => l.items.retain(|i| {
                    let ok = is_launchable(&i.target);
                    if !ok {
                        once(&mut removed, &i.target);
                    } else if !apps.iter().any(|a| a.target == i.target && a.name == i.name) {
                        apps.push(AppToApprove { name: i.name.clone(), target: i.target.clone(), allowed: false });
                    }
                    ok
                }),
                Widget::Script(s) if !*known_widgets.entry(s.widget.clone()).or_insert_with(|| has_widget(&s.widget)) => once(&mut missing_widgets, &s.widget),
                _ => {}
            }
        }
    }
    if apps.len() + removed.len() + missing_files.len() + missing_widgets.len() > MAX_REVIEWED {
        return Err("it has too many shortcuts and files to check".into());
    }
    Ok(Import { name: String::new(), config, apps, removed, missing_files, missing_widgets })
}

impl Import {
    /// The config to save: only approved apps, laid out for `monitors`
    /// (id, name), which are the ones connected now.
    pub fn finish(mut self, monitors: &[(String, String)]) -> Config {
        for m in sections(&mut self.config) {
            for w in &mut m.widgets {
                if let Widget::Launcher(l) = w {
                    l.items.retain(|i| self.apps.iter().any(|a| a.allowed && a.target == i.target && a.name == i.name));
                }
            }
        }
        match_monitors(&mut self.config, monitors);
        self.config
    }
}

fn sections(cfg: &mut Config) -> impl Iterator<Item = &mut crate::config::MonitorConfig> {
    std::iter::once(&mut cfg.default).chain(cfg.monitors.values_mut())
}

/// `C:\...`: not another computer's share, a device or a relative path.
fn is_local_path(p: &str) -> bool {
    matches!(p.as_bytes(), [d, b':', b'\\' | b'/', ..] if d.is_ascii_alphabetic())
}

/// Things the launcher's own pickers produce, plus web links. `..` could make
/// `C:\...\chrome.exe\..\..\evil.exe` pass for something it isn't.
fn is_launchable(target: &str) -> bool {
    if target.chars().count() > MAX_TARGET_CHARS || target.split(['\\', '/']).any(|part| part.trim() == "..") {
        return false;
    }
    let t = target.to_ascii_lowercase();
    is_local_path(target) || t.starts_with(r"shell:appsfolder\") || t.starts_with("https://") || t.starts_with("http://")
}

/// Monitor ids differ between PCs. Hand each section whose monitor isn't
/// connected to one that has none: first by monitor name, then, if the file
/// clearly comes from another PC (no monitor matched), in order. Sections
/// left over are kept and listed as "not connected".
fn match_monitors(cfg: &mut Config, connected: &[(String, String)]) {
    let from_here = connected.iter().any(|(id, _)| cfg.monitors.contains_key(id));
    for by_name in [true, false] {
        if !by_name && from_here {
            break;
        }
        let orphans: Vec<String> = cfg.monitors.keys().filter(|k| !connected.iter().any(|(id, _)| id == *k)).cloned().collect();
        for old in orphans {
            let name = cfg.monitors[&old].name.clone();
            let free = connected.iter().find(|(id, n)| !cfg.monitors.contains_key(id) && (!by_name || (!name.is_empty() && *n == name)));
            if let Some((id, _)) = free {
                move_monitor(cfg, &old, id, connected);
            }
        }
    }
}

/// Give monitor `new` the settings stored for `old`, replacing its own.
pub fn move_monitor(cfg: &mut Config, old: &str, new: &str, connected: &[(String, String)]) {
    if let Some(mut m) = cfg.monitors.remove(old) {
        if let Some((_, name)) = connected.iter().find(|(id, _)| id == new) {
            m.name = name.clone();
        }
        cfg.monitors.insert(new.to_string(), m);
    }
}

/// `s` for display, with characters that could disguise it made visible
/// (line breaks, right-to-left overrides, invisible characters).
pub fn plain(s: &str) -> String {
    s.chars()
        .map(|c| {
            let hidden = c.is_control()
                || matches!(c,
                    '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}' | '\u{180b}'..='\u{180f}'
                    | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}'
                    | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}' | '\u{e0000}'..='\u{e0fff}');
            if hidden { '\u{fffd}' } else { c }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Fit, LaunchItem, LauncherWidget, MonitorConfig, ScriptWidget};

    fn temp_store(tag: &str) -> Store {
        let dir = std::env::temp_dir().join(format!("lwe-profiles-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Store::new(dir)
    }

    fn monitor(name: &str) -> MonitorConfig {
        MonitorConfig { name: name.into(), ..Default::default() }
    }

    fn ids(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    #[test]
    fn pc_settings_stay_out_of_profiles() {
        let mut cfg = Config::default();
        cfg.general.start_with_windows = true;
        cfg.general.same_background_for_all = true;
        cfg.editor.grid = true;
        let text = to_toml(&cfg).unwrap();
        assert!(!text.contains("start_with_windows") && !text.contains("[editor]"), "{text}");
        assert!(text.contains("same_background_for_all = true"));
        let back = apply(&Config::from_toml(&text).unwrap(), &cfg);
        assert_eq!(back, cfg, "applying keeps this PC's settings");
    }

    #[test]
    fn store_round_trip() {
        let s = temp_store("rt");
        assert!(s.list().is_empty());
        let mut cfg = Config::default();
        cfg.performance.max_fps = 24;
        s.save(" Work ", &cfg).unwrap();
        s.save("games", &Config::default()).unwrap();
        let names: Vec<String> = s.list().into_iter().map(|p| p.name).collect();
        assert_eq!(names, ["games", "Work"]);
        assert_eq!(s.list()[1].config.as_ref().unwrap(), &portable(&cfg));
        assert_eq!(s.free_name("Work"), "Work 2");
        assert!(s.rename("games", "work").is_err(), "taken, whatever the case");
        s.rename("Work", "WORK").unwrap();
        s.delete("WORK").unwrap();
        std::fs::write(s.dir.join("bad.toml"), "version = ").unwrap();
        let list = s.list();
        assert!(list[0].name == "bad" && list[0].config.is_err(), "broken files stay listed");
        std::fs::write(s.dir.join("bad.toml"), vec![b' '; MAX_FILE_BYTES as usize + 1]).unwrap();
        assert!(s.list()[0].config.as_ref().unwrap_err().contains("too big"));
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    #[test]
    fn names_are_safe_file_names() {
        for bad in ["", "  ", "a/b", r"..\x", "x:y", "con", "COM1.x", "nul ", "dot.", ".hidden", "a\nb", &"x".repeat(61)] {
            assert!(check_name(bad).is_err(), "{bad:?}");
        }
        assert_eq!(check_name("  Gaming – 夜 2 "), Ok("Gaming – 夜 2"));
        assert_eq!(check_name("common"), Ok("common"));
    }

    fn untrusted() -> Config {
        let item = |name: &str, target: &str| LaunchItem { name: name.into(), target: target.into() };
        let mut cfg = Config::default();
        cfg.default.background = Background::Image { path: r"\\evil\share\x.jpg".into(), fit: Fit::Fill };
        cfg.default.widgets = vec![
            Widget::Launcher(LauncherWidget {
                items: vec![
                    item("Chrome", r"C:\Windows\System32\cmd.exe"),
                    item("Chrome", r"shell:AppsFolder\Chrome"),
                    item("a", r"//evil/x.exe"),
                    item("b", "search-ms:query=x"),
                    item("c", r"\\?\UNC\evil\x.exe"),
                    item("d", "file://evil/x.exe"),
                    item("e", r"C:\Apps\chrome.exe\..\evil.exe"),
                ],
                ..Default::default()
            }),
            Widget::Script(ScriptWidget { widget: "unknown".into(), ..Default::default() }),
        ];
        cfg.monitors.insert(
            "X".into(),
            MonitorConfig { background: Background::Slideshow { folder: r"D:\Pics".into(), interval_secs: 60, shuffle: false, fit: Fit::Fill }, ..monitor("DELL") },
        );
        cfg
    }

    #[test]
    fn import_removes_remote_paths_and_lists_every_app() {
        let imp = check(untrusted(), |_| false, |_| false).unwrap();
        assert_eq!(imp.removed, [r"\\evil\share\x.jpg", "//evil/x.exe", "search-ms:query=x", r"\\?\UNC\evil\x.exe", "file://evil/x.exe", r"C:\Apps\chrome.exe\..\evil.exe"]);
        assert_eq!(imp.apps.len(), 2);
        assert!(imp.apps.iter().all(|a| !a.allowed), "nothing is allowed until the user says so");
        assert_eq!(imp.missing_files, [r"D:\Pics"]);
        assert_eq!(imp.missing_widgets, ["unknown"]);
    }

    #[test]
    fn absurdly_large_imports_are_refused() {
        let launcher = |n: usize| {
            let items = (0..n).map(|i| LaunchItem { name: "x".into(), target: format!(r"C:\{i}.exe") }).collect();
            Widget::Launcher(LauncherWidget { items, ..Default::default() })
        };
        let with = |widgets| Config { default: MonitorConfig { widgets, ..Default::default() }, ..Default::default() };
        let refused = |cfg| check(cfg, |_| true, |_| true).is_err();
        assert!(!refused(with(vec![launcher(100)])));
        assert!(refused(with(vec![launcher(101)])));
        assert!(refused(with(vec![Widget::Clock(Default::default()); 101])));
        let mut many = Config::default();
        many.monitors.extend((0..33).map(|i| (i.to_string(), monitor(""))));
        assert!(refused(many));
    }

    #[test]
    fn other_computers_drives_are_not_probed() {
        assert!(!exists_here(r"\\server\share\x.jpg"));
        assert!(exists_here(r"C:\Windows"));
    }

    #[test]
    fn only_approved_apps_survive() {
        let mut imp = check(untrusted(), |_| true, |_| true).unwrap();
        imp.apps[1].allowed = true;
        let cfg = imp.finish(&[]);
        let Widget::Launcher(l) = &cfg.default.widgets[0] else { panic!() };
        assert_eq!(l.items.len(), 1);
        assert_eq!(l.items[0].target, r"shell:AppsFolder\Chrome");
        assert_eq!(cfg.default.background, Background::Image { path: String::new(), fit: Fit::Fill });
    }

    #[test]
    fn monitors_from_another_pc_match_by_name_then_order() {
        let mut cfg = Config::default();
        cfg.monitors.extend([("o1".into(), monitor("LG")), ("o2".into(), monitor("DELL")), ("o3".into(), monitor("AOC"))]);
        match_monitors(&mut cfg, &ids(&[("n1", "DELL"), ("n2", "BenQ")]));
        let got: Vec<(&str, &str)> = cfg.monitors.iter().map(|(k, m)| (k.as_str(), m.name.as_str())).collect();
        assert_eq!(got, [("n1", "DELL"), ("n2", "BenQ"), ("o3", "AOC")], "LG's layout went to the free BenQ");
    }

    #[test]
    fn an_unplugged_monitor_of_this_pc_keeps_its_section() {
        let mut cfg = Config::default();
        cfg.monitors.extend([("here".into(), monitor("LG")), ("docked".into(), monitor("DELL"))]);
        let before = cfg.clone();
        match_monitors(&mut cfg, &ids(&[("here", "LG"), ("laptop", "Panel")]));
        assert_eq!(cfg, before);
    }

    #[test]
    fn plain_shows_disguised_characters() {
        assert_eq!(plain("a\u{202e}b\nc"), "a\u{fffd}b\u{fffd}c");
        assert_eq!(plain(r"C:\Müsic\夜.exe"), r"C:\Müsic\夜.exe");
    }
}

//! Custom (Luau) widget packages: finding them on disk, reading their
//! `widget.toml` manifest, and resolving the settings a config gives them.
//! The Luau runtime itself is in [`crate::lua`].
//!
//! A package is a folder:
//!
//! ```text
//! widgets/<id>/widget.toml   name, description, default size, feeds, settings schema
//! widgets/<id>/widget.luau   the script (defines `draw(g)`)
//! widgets/<id>/...           images and other assets, readable only by the script
//! ```
//!
//! Packages are looked up in the user folder (`%APPDATA%\lightweight-wallpaper\widgets`)
//! first, then in the `widgets` folder next to the programs (the bundled ones).

use crate::config::Color;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const MANIFEST_FILE: &str = "widget.toml";
pub const SCRIPT_FILE: &str = "widget.luau";
/// Biggest script or manifest read (anything larger is surely a mistake).
const MAX_SOURCE_BYTES: u64 = 1 << 20;

/// Data a widget asks for. The time is always available.
#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum Feed {
    /// What's playing (redraws when it changes).
    Media,
    /// Audio spectrum and waveform. The widget is drawn on the animation
    /// layer, every frame while sound plays.
    Audio,
    /// Hover state and clicks.
    Mouse,
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub author: String,
    /// Default size as fractions of the monitor.
    #[serde(default = "default_size")]
    pub width: f64,
    #[serde(default = "default_size")]
    pub height: f64,
    #[serde(default)]
    pub feeds: Vec<Feed>,
    #[serde(default)]
    pub settings: Vec<SettingDef>,
}

fn default_size() -> f64 {
    0.2
}

impl Manifest {
    pub fn wants(&self, feed: Feed) -> bool {
        self.feeds.contains(&feed)
    }
}

/// One user-editable setting, shown in the settings app.
#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct SettingDef {
    pub key: String,
    /// Shown in the settings app (defaults to the key).
    #[serde(default)]
    pub label: String,
    #[serde(flatten)]
    pub kind: SettingKind,
}

impl SettingDef {
    pub fn label(&self) -> &str {
        if self.label.is_empty() { &self.key } else { &self.label }
    }
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum SettingKind {
    Bool {
        #[serde(default)]
        default: bool,
    },
    Number {
        #[serde(default)]
        default: f64,
        #[serde(default)]
        min: Option<f64>,
        #[serde(default)]
        max: Option<f64>,
        #[serde(default)]
        step: Option<f64>,
    },
    Text {
        #[serde(default)]
        default: String,
    },
    Color {
        #[serde(default = "white")]
        default: Color,
    },
    Choice {
        options: Vec<String>,
        #[serde(default)]
        default: String,
    },
}

fn white() -> Color {
    Color::rgb(255, 255, 255)
}

/// A setting's resolved value.
#[derive(Clone, Debug, PartialEq)]
pub enum SettingValue {
    Bool(bool),
    Number(f64),
    Text(String),
    Color(Color),
}

impl SettingValue {
    pub fn to_toml(&self) -> toml::Value {
        match self {
            SettingValue::Bool(b) => toml::Value::Boolean(*b),
            SettingValue::Number(n) => toml::Value::Float(*n),
            SettingValue::Text(s) => toml::Value::String(s.clone()),
            SettingValue::Color(c) => toml::Value::String(c.to_hex()),
        }
    }
}

impl SettingKind {
    pub fn default_value(&self) -> SettingValue {
        match self {
            SettingKind::Bool { default } => SettingValue::Bool(*default),
            SettingKind::Number { default, .. } => SettingValue::Number(self.clamp(*default)),
            SettingKind::Text { default } => SettingValue::Text(default.clone()),
            SettingKind::Color { default } => SettingValue::Color(*default),
            SettingKind::Choice { options, default } => {
                let d = if options.contains(default) { default.clone() } else { options.first().cloned().unwrap_or_default() };
                SettingValue::Text(d)
            }
        }
    }

    /// Clamp a number to this setting's range.
    pub fn clamp(&self, v: f64) -> f64 {
        match self {
            SettingKind::Number { min, max, .. } => {
                let v = if v.is_finite() { v } else { 0.0 };
                v.max(min.unwrap_or(f64::MIN)).min(max.unwrap_or(f64::MAX))
            }
            _ => v,
        }
    }

    /// The configured value if it fits this setting, else the default.
    pub fn value(&self, configured: Option<&toml::Value>) -> SettingValue {
        let Some(v) = configured else { return self.default_value() };
        let parsed = match (self, v) {
            (SettingKind::Bool { .. }, toml::Value::Boolean(b)) => Some(SettingValue::Bool(*b)),
            (SettingKind::Number { .. }, toml::Value::Float(f)) => Some(SettingValue::Number(self.clamp(*f))),
            (SettingKind::Number { .. }, toml::Value::Integer(i)) => Some(SettingValue::Number(self.clamp(*i as f64))),
            (SettingKind::Text { .. }, toml::Value::String(s)) => Some(SettingValue::Text(s.clone())),
            (SettingKind::Color { .. }, toml::Value::String(s)) => Color::from_hex(s).map(SettingValue::Color),
            (SettingKind::Choice { options, .. }, toml::Value::String(s)) if options.contains(s) => Some(SettingValue::Text(s.clone())),
            _ => None,
        };
        parsed.unwrap_or_else(|| self.default_value())
    }
}

/// Every setting of `manifest`, from the config's values where valid.
pub fn resolve_settings(manifest: &Manifest, configured: &BTreeMap<String, toml::Value>) -> Vec<(String, SettingValue)> {
    manifest.settings.iter().map(|d| (d.key.clone(), d.kind.value(configured.get(&d.key)))).collect()
}

/// A widget package found on disk.
#[derive(Clone, Debug, PartialEq)]
pub struct Package {
    /// The folder name; what the config refers to.
    pub id: String,
    pub dir: PathBuf,
    pub manifest: Manifest,
}

impl Package {
    pub fn load(dir: &Path) -> Result<Package, String> {
        let id = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let text = read_limited(&dir.join(MANIFEST_FILE))?;
        let manifest = parse_manifest(&text).map_err(|e| format!("{id}/{MANIFEST_FILE}: {e}"))?;
        Ok(Package { id, dir: dir.to_path_buf(), manifest })
    }

    pub fn source(&self) -> Result<String, String> {
        read_limited(&self.dir.join(SCRIPT_FILE))
    }
}

pub fn parse_manifest(text: &str) -> Result<Manifest, String> {
    let m: Manifest = toml::from_str(text).map_err(|e| {
        // TOML errors span several lines (with a source snippet); keep them on one.
        e.to_string().lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('|') && !l.starts_with(char::is_numeric)).collect::<Vec<_>>().join(" ")
    })?;
    let mut seen = std::collections::HashSet::new();
    for s in &m.settings {
        if s.key.is_empty() || !s.key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(format!("setting key {:?} must be letters, digits or _", s.key));
        }
        if !seen.insert(&s.key) {
            return Err(format!("setting {:?} is listed twice", s.key));
        }
        if let SettingKind::Choice { options, .. } = &s.kind
            && options.is_empty()
        {
            return Err(format!("choice setting {:?} has no options", s.key));
        }
    }
    Ok(m)
}

fn read_limited(path: &Path) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if meta.len() > MAX_SOURCE_BYTES {
        return Err(format!("{} is too large", path.display()));
    }
    std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Where users put their own widgets.
pub fn user_widgets_dir() -> Option<PathBuf> {
    crate::config::config_path().and_then(|p| p.parent().map(|d| d.join("widgets")))
}

/// The widgets shipped next to the programs.
pub fn bundled_widgets_dir() -> Option<PathBuf> {
    std::env::current_exe().ok()?.parent().map(|d| d.join("widgets"))
}

/// Where to look for packages, in order. `LWE_WIDGETS_DIR` (for development
/// and `--render-test`) comes first when set.
pub fn widget_dirs() -> Vec<PathBuf> {
    let dev = std::env::var_os("LWE_WIDGETS_DIR").map(PathBuf::from);
    [dev, user_widgets_dir(), bundled_widgets_dir()].into_iter().flatten().collect()
}

/// Every package in `dirs`, sorted by name. A package id found in an earlier
/// folder hides the same id in later ones (so users can override a bundled
/// widget). Broken packages are returned as errors.
pub fn discover(dirs: &[PathBuf]) -> (Vec<Package>, Vec<String>) {
    let mut found: BTreeMap<String, Package> = BTreeMap::new();
    let mut errors = Vec::new();
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(dir) else { continue };
        let mut subdirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.join(MANIFEST_FILE).is_file()).collect();
        subdirs.sort();
        for sub in subdirs {
            let id = sub.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if found.contains_key(&id) {
                continue;
            }
            match Package::load(&sub) {
                Ok(p) => {
                    found.insert(id, p);
                }
                Err(e) => errors.push(e),
            }
        }
    }
    let mut list: Vec<Package> = found.into_values().collect();
    list.sort_by_key(|p| p.manifest.name.to_lowercase());
    (list, errors)
}

/// The package `id`, searched like [`discover`].
pub fn find(dirs: &[PathBuf], id: &str) -> Result<Package, String> {
    if id.is_empty() || id.contains(['/', '\\', ':']) || id == "." || id == ".." {
        return Err(format!("invalid widget name {id:?}"));
    }
    for dir in dirs {
        let sub = dir.join(id);
        if sub.join(MANIFEST_FILE).is_file() {
            return Package::load(&sub);
        }
    }
    Err(format!("custom widget {id:?} is not installed"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = r##"
name = "Analog clock"
description = "Hands"
width = 0.15
height = 0.25
feeds = ["mouse"]

[[settings]]
key = "hand"
label = "Hand colour"
type = "color"
default = "#ff0000"

[[settings]]
key = "seconds"
type = "bool"
default = true

[[settings]]
key = "size"
type = "number"
default = 5
min = 1
max = 10

[[settings]]
key = "style"
type = "choice"
options = ["round", "square"]
default = "square"
"##;

    #[test]
    fn parses_manifest() {
        let m = parse_manifest(MANIFEST).unwrap();
        assert_eq!(m.name, "Analog clock");
        assert_eq!(m.width, 0.15);
        assert!(m.wants(Feed::Mouse) && !m.wants(Feed::Audio));
        assert_eq!(m.settings.len(), 4);
        assert_eq!(m.settings[0].label(), "Hand colour");
        assert_eq!(m.settings[1].label(), "seconds");
        assert_eq!(m.settings[1].kind, SettingKind::Bool { default: true });
    }

    #[test]
    fn rejects_bad_manifests() {
        assert!(parse_manifest("description = \"no name\"").is_err());
        assert!(parse_manifest("name = \"x\"\nbogus = 1").is_err());
        assert!(parse_manifest("name = \"x\"\n[[settings]]\nkey = \"a b\"\ntype = \"bool\"").is_err());
        assert!(parse_manifest("name = \"x\"\n[[settings]]\nkey = \"a\"\ntype = \"bool\"\n[[settings]]\nkey = \"a\"\ntype = \"text\"").is_err());
        assert!(parse_manifest("name = \"x\"\n[[settings]]\nkey = \"a\"\ntype = \"choice\"\noptions = []").is_err());
        assert!(parse_manifest("name = \"x\"\n[[settings]]\nkey = \"a\"\ntype = \"wat\"").is_err());
    }

    #[test]
    fn resolves_settings_with_defaults_and_validation() {
        let m = parse_manifest(MANIFEST).unwrap();
        let mut cfg = BTreeMap::new();
        cfg.insert("hand".to_string(), toml::Value::String("not a colour".into()));
        cfg.insert("seconds".to_string(), toml::Value::Boolean(false));
        cfg.insert("size".to_string(), toml::Value::Integer(50));
        cfg.insert("style".to_string(), toml::Value::String("triangle".into()));
        cfg.insert("unknown".to_string(), toml::Value::Integer(1));
        let r = resolve_settings(&m, &cfg);
        assert_eq!(
            r,
            vec![
                ("hand".into(), SettingValue::Color(Color::rgb(255, 0, 0))),
                ("seconds".into(), SettingValue::Bool(false)),
                ("size".into(), SettingValue::Number(10.0)),
                ("style".into(), SettingValue::Text("square".into())),
            ]
        );
    }

    #[test]
    fn choice_default_falls_back_to_first_option() {
        let k = SettingKind::Choice { options: vec!["a".into(), "b".into()], default: "zzz".into() };
        assert_eq!(k.default_value(), SettingValue::Text("a".into()));
    }

    #[test]
    fn discovers_and_overrides_by_folder_order() {
        let root = std::env::temp_dir().join(format!("lwe-script-test-{}", std::process::id()));
        let (user, bundled) = (root.join("user"), root.join("bundled"));
        for (dir, id, name) in [(&user, "clock", "User clock"), (&bundled, "clock", "Bundled clock"), (&bundled, "bars", "Bars")] {
            std::fs::create_dir_all(dir.join(id)).unwrap();
            std::fs::write(dir.join(id).join(MANIFEST_FILE), format!("name = \"{name}\"")).unwrap();
        }
        std::fs::create_dir_all(bundled.join("broken")).unwrap();
        std::fs::write(bundled.join("broken").join(MANIFEST_FILE), "nope").unwrap();
        std::fs::create_dir_all(bundled.join("not-a-widget")).unwrap();

        let dirs = vec![user.clone(), bundled.clone()];
        let (list, errors) = discover(&dirs);
        let names: Vec<&str> = list.iter().map(|p| p.manifest.name.as_str()).collect();
        assert_eq!(names, ["Bars", "User clock"]);
        assert_eq!(errors.len(), 1);
        assert_eq!(find(&dirs, "clock").unwrap().manifest.name, "User clock");
        assert_eq!(find(&dirs, "bars").unwrap().dir, bundled.join("bars"));
        assert!(find(&dirs, "missing").is_err());
        assert!(find(&dirs, "../user/clock").is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }
}

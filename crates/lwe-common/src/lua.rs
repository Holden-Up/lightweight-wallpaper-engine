//! The Luau runtime for custom widgets.
//!
//! Each widget instance gets its own sandboxed Luau VM:
//! - only the `math`, `string`, `table`, `utf8`, `bit32` and `buffer` libraries
//!   are loaded. There is no file, network, process, OS or `require` access;
//! - globals are read-only (writes go to the script's own environment);
//! - memory is capped, and every call has a time budget. A script that errors
//!   or overruns is disabled until it's reloaded, and shows its error instead.
//!
//! A script draws by calling `g.rect`, `g.text`, ... on the `g` it is given.
//! Those calls are only *recorded* as [`DrawCmd`]s. The engine replays them
//! with Direct2D and the settings app with egui, so a script never touches the
//! GPU and its output looks the same in both places.

use crate::clock::ClockTime;
use crate::config::Color;
use crate::layout::RectF;
use crate::script::{Feed, Package, SettingValue, resolve_settings};
use mlua::{Function, Lua, LuaOptions, StdLib, Table, Value, VmState};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Time a script may spend loading (top-level code).
pub const LOAD_BUDGET: Duration = Duration::from_millis(200);
/// Time a script may spend in one `draw` or `click` call.
pub const CALL_BUDGET: Duration = Duration::from_millis(25);
const MEMORY_LIMIT: usize = 32 << 20;
const MAX_COMMANDS: usize = 20_000;
const MAX_PATH_POINTS: usize = 8_192;
const MAX_TEXT: usize = 2_000;
const MAX_STACK: usize = 32;
const MAX_PRINT_LINES: usize = 50;
/// The shortest redraw interval a script can ask for.
pub const MIN_REDRAW_MS: u32 = 16;

/// A 2D affine transform, Direct2D layout: x' = x*m11 + y*m21 + dx.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine {
    pub m11: f32,
    pub m12: f32,
    pub m21: f32,
    pub m22: f32,
    pub dx: f32,
    pub dy: f32,
}

impl Affine {
    pub const IDENTITY: Affine = Affine { m11: 1.0, m12: 0.0, m21: 0.0, m22: 1.0, dx: 0.0, dy: 0.0 };

    pub fn apply(&self, x: f32, y: f32) -> (f32, f32) {
        (x * self.m11 + y * self.m21 + self.dx, x * self.m12 + y * self.m22 + self.dy)
    }

    /// `self` applied after `inner` (points go through `inner` first).
    pub fn then(&self, outer: &Affine) -> Affine {
        let (a, b) = (self, outer);
        Affine {
            m11: a.m11 * b.m11 + a.m12 * b.m21,
            m12: a.m11 * b.m12 + a.m12 * b.m22,
            m21: a.m21 * b.m11 + a.m22 * b.m21,
            m22: a.m21 * b.m12 + a.m22 * b.m22,
            dx: a.dx * b.m11 + a.dy * b.m21 + b.dx,
            dy: a.dx * b.m12 + a.dy * b.m22 + b.dy,
        }
    }

    pub fn translate(x: f32, y: f32) -> Affine {
        Affine { dx: x, dy: y, ..Affine::IDENTITY }
    }

    pub fn scale(sx: f32, sy: f32) -> Affine {
        Affine { m11: sx, m22: sy, ..Affine::IDENTITY }
    }

    /// Rotation by `deg` degrees clockwise (screen coordinates, y down).
    pub fn rotate(deg: f32) -> Affine {
        let (s, c) = deg.to_radians().sin_cos();
        Affine { m11: c, m12: s, m21: -s, m22: c, dx: 0.0, dy: 0.0 }
    }

    /// Whether this only moves and scales (axis-aligned boxes stay axis-aligned).
    pub fn is_axis_aligned(&self) -> bool {
        self.m12.abs() < 1e-6 && self.m21.abs() < 1e-6
    }

    /// Average scale factor (for line widths and font sizes).
    pub fn mean_scale(&self) -> f32 {
        ((self.m11 * self.m22 - self.m12 * self.m21).abs()).sqrt()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Start,
    Center,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Paint {
    Fill(Color),
    /// Colour and line width.
    Stroke(Color, f32),
}

/// One recorded drawing operation, in widget-local pixels (before `transform`).
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Rect { r: RectF, radius: f32, paint: Paint },
    Circle { cx: f32, cy: f32, r: f32, paint: Paint },
    Line { x1: f32, y1: f32, x2: f32, y2: f32, color: Color, width: f32 },
    Path { points: Vec<(f32, f32)>, closed: bool, paint: Paint },
    Text { text: String, r: RectF, color: Color, size: f32, font: String, weight: u16, align: Align, valign: Align },
    /// `path` is inside the widget's folder (checked when recorded).
    Image { path: PathBuf, r: RectF, opacity: f32 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct DrawCmd {
    pub transform: Affine,
    pub shape: Shape,
}

pub const DEFAULT_FONT: &str = "Segoe UI Variable Display";

/// What a script sees each call besides its settings.
#[derive(Clone, Debug, Default)]
pub struct Inputs<'a> {
    pub time: Option<ClockTime>,
    pub media: Option<MediaInfo>,
    pub audio: Option<AudioInfo<'a>>,
    pub hover: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MediaInfo {
    pub title: String,
    pub artist: String,
    pub app: String,
    pub browser: bool,
    pub playing: bool,
    pub position: f64,
    pub duration: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct AudioInfo<'a> {
    pub bands: &'a [f32],
    pub wave: &'a [f32],
    pub level: f32,
    pub silent: bool,
}

/// The result of one `draw` call.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frame {
    pub cmds: Vec<DrawCmd>,
    /// The script asked to be redrawn after this many ms.
    pub redraw_ms: Option<u32>,
}

/// State shared between the host and the `g` functions.
struct Recorder {
    cmds: Vec<DrawCmd>,
    stack: Vec<Affine>,
    current: Affine,
}

impl Recorder {
    fn push(&mut self, shape: Shape) -> mlua::Result<()> {
        if self.cmds.len() >= MAX_COMMANDS {
            return Err(mlua::Error::runtime(format!("more than {MAX_COMMANDS} drawing calls in one frame")));
        }
        self.cmds.push(DrawCmd { transform: self.current, shape });
        Ok(())
    }
}

/// One running widget script.
pub struct ScriptHost {
    lua: Lua,
    draw: Function,
    click: Option<Function>,
    g: Table,
    rec: Rc<RefCell<Recorder>>,
    deadline: Rc<Cell<Instant>>,
    prints: Rc<RefCell<Vec<String>>>,
    feeds: Vec<Feed>,
    error: Option<String>,
}

fn to_err(e: mlua::Error) -> String {
    // Keep the message, drop the Rust-side traceback noise.
    let s = match &e {
        mlua::Error::CallbackError { cause, .. } => return to_err((**cause).clone()),
        mlua::Error::MemoryError(_) => "out of memory (limit 32 MB)".to_string(),
        other => other.to_string(),
    };
    s.lines().next().unwrap_or_default().trim().to_string()
}

fn color_arg(v: &Value) -> mlua::Result<Color> {
    match v {
        Value::String(s) => {
            let s = s.to_str()?;
            Color::from_hex(&s).ok_or_else(|| mlua::Error::runtime(format!("bad colour {:?} (use \"#rrggbb\" or \"#rrggbbaa\")", &*s)))
        }
        _ => Err(mlua::Error::runtime("colour must be a string like \"#ff8800\"")),
    }
}

fn opt<T: mlua::FromLua>(t: &Option<Table>, key: &str) -> mlua::Result<Option<T>> {
    match t {
        Some(t) => t.get::<Option<T>>(key),
        None => Ok(None),
    }
}

fn paint(color: Color, opts: &Option<Table>) -> mlua::Result<Paint> {
    Ok(match opt::<f32>(opts, "stroke")? {
        Some(w) if w > 0.0 => Paint::Stroke(color, w),
        _ => Paint::Fill(color),
    })
}

fn align(s: Option<String>, what: &str) -> mlua::Result<Align> {
    Ok(match s.as_deref() {
        None | Some("left") | Some("top") => Align::Start,
        Some("center") | Some("middle") => Align::Center,
        Some("right") | Some("bottom") => Align::End,
        Some(other) => return Err(mlua::Error::runtime(format!("bad {what} {other:?}"))),
    })
}

fn finite(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

impl std::fmt::Debug for ScriptHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScriptHost").field("feeds", &self.feeds).field("error", &self.error).finish_non_exhaustive()
    }
}

impl ScriptHost {
    /// Load `package` with its settings for a `width`×`height` px widget.
    pub fn load(package: &Package, configured: &BTreeMap<String, toml::Value>, width: f32, height: f32) -> Result<ScriptHost, String> {
        let source = package.source()?;
        let settings = resolve_settings(&package.manifest, configured);
        Self::from_source(&source, &package.id, package.dir.clone(), &settings, &package.manifest.feeds, width, height)
    }

    pub fn from_source(
        source: &str,
        name: &str,
        dir: PathBuf,
        settings: &[(String, SettingValue)],
        feeds: &[Feed],
        width: f32,
        height: f32,
    ) -> Result<ScriptHost, String> {
        let libs = StdLib::MATH | StdLib::STRING | StdLib::TABLE | StdLib::UTF8 | StdLib::BIT | StdLib::BUFFER;
        let lua = Lua::new_with(libs, LuaOptions::default()).map_err(to_err)?;
        lua.set_memory_limit(MEMORY_LIMIT).map_err(to_err)?;
        let deadline = Rc::new(Cell::new(Instant::now() + LOAD_BUDGET));
        {
            let deadline = deadline.clone();
            lua.set_interrupt(move |_| {
                if Instant::now() > deadline.get() {
                    Err(mlua::Error::runtime("took too long (time limit exceeded)"))
                } else {
                    Ok(VmState::Continue)
                }
            });
        }
        let rec = Rc::new(RefCell::new(Recorder { cmds: Vec::new(), stack: Vec::new(), current: Affine::IDENTITY }));
        let prints = Rc::new(RefCell::new(Vec::new()));
        let g = Self::make_api(&lua, &rec, &prints, dir).map_err(to_err)?;
        let globals = lua.globals();
        let set = || -> mlua::Result<()> {
            let widget = lua.create_table()?;
            widget.set("width", width)?;
            widget.set("height", height)?;
            globals.set("widget", widget)?;
            let st = lua.create_table()?;
            for (k, v) in settings {
                match v {
                    SettingValue::Bool(b) => st.set(k.as_str(), *b)?,
                    SettingValue::Number(n) => st.set(k.as_str(), *n)?,
                    SettingValue::Text(s) => st.set(k.as_str(), s.as_str())?,
                    SettingValue::Color(c) => st.set(k.as_str(), c.to_hex())?,
                }
            }
            globals.set("settings", st)?;
            Ok(())
        };
        set().map_err(to_err)?;
        // Not needed by widgets, and they'd let code escape the time budget's
        // bookkeeping or the environment rules.
        for name in ["loadstring", "getfenv", "setfenv"] {
            globals.set(name, Value::Nil).map_err(to_err)?;
        }
        // Read-only globals from here on; the script's own globals live in its environment.
        lua.sandbox(true).map_err(to_err)?;
        lua.load(source).set_name(format!("={name}")).exec().map_err(to_err)?;
        let env = lua.globals();
        let draw = match env.get::<Value>("draw").map_err(to_err)? {
            Value::Function(f) => f,
            _ => return Err("the script must define a draw(g) function".into()),
        };
        let click = env.get::<Option<Function>>("click").map_err(to_err)?;
        Ok(ScriptHost { lua, draw, click, g, rec, deadline, prints, feeds: feeds.to_vec(), error: None })
    }

    fn make_api(lua: &Lua, rec: &Rc<RefCell<Recorder>>, prints: &Rc<RefCell<Vec<String>>>, dir: PathBuf) -> mlua::Result<Table> {
        let g = lua.create_table()?;
        let r = rec.clone();
        g.set(
            "rect",
            lua.create_function(move |_, (x, y, w, h, color, opts): (f32, f32, f32, f32, Value, Option<Table>)| {
                let c = color_arg(&color)?;
                let radius = opt::<f32>(&opts, "radius")?.unwrap_or(0.0).max(0.0);
                let r2 = RectF::new(finite(x), finite(y), finite(w).max(0.0), finite(h).max(0.0));
                r.borrow_mut().push(Shape::Rect { r: r2, radius, paint: paint(c, &opts)? })
            })?,
        )?;
        let r = rec.clone();
        g.set(
            "circle",
            lua.create_function(move |_, (cx, cy, rad, color, opts): (f32, f32, f32, Value, Option<Table>)| {
                let c = color_arg(&color)?;
                r.borrow_mut().push(Shape::Circle { cx: finite(cx), cy: finite(cy), r: finite(rad).max(0.0), paint: paint(c, &opts)? })
            })?,
        )?;
        let r = rec.clone();
        g.set(
            "line",
            lua.create_function(move |_, (x1, y1, x2, y2, color, width): (f32, f32, f32, f32, Value, Option<f32>)| {
                let c = color_arg(&color)?;
                let width = width.unwrap_or(1.0).max(0.0);
                r.borrow_mut().push(Shape::Line { x1: finite(x1), y1: finite(y1), x2: finite(x2), y2: finite(y2), color: c, width })
            })?,
        )?;
        let r = rec.clone();
        g.set(
            "path",
            lua.create_function(move |_, (pts, color, opts): (Table, Value, Option<Table>)| {
                let c = color_arg(&color)?;
                let n = pts.raw_len();
                if n > MAX_PATH_POINTS * 2 {
                    return Err(mlua::Error::runtime(format!("a path can have at most {MAX_PATH_POINTS} points")));
                }
                let mut points = Vec::with_capacity(n / 2);
                for i in (1..n).step_by(2) {
                    points.push((finite(pts.raw_get::<f32>(i)?), finite(pts.raw_get::<f32>(i + 1)?)));
                }
                if points.len() < 2 {
                    return Ok(());
                }
                let closed = opt::<bool>(&opts, "closed")?.unwrap_or(false);
                let p = paint(c, &opts)?;
                // An unclosed path is drawn as a line unless asked to fill.
                let p = match (p, closed, opt::<bool>(&opts, "fill")?) {
                    (Paint::Fill(c), false, None | Some(false)) => Paint::Stroke(c, 1.0),
                    (p, ..) => p,
                };
                r.borrow_mut().push(Shape::Path { points, closed, paint: p })
            })?,
        )?;
        let r = rec.clone();
        g.set(
            "text",
            lua.create_function(move |_, (text, x, y, w, h, color, opts): (String, f32, f32, f32, f32, Value, Option<Table>)| {
                let c = color_arg(&color)?;
                let (w, h) = (finite(w).max(0.0), finite(h).max(0.0));
                let text: String = text.chars().take(MAX_TEXT).collect();
                let size = opt::<f32>(&opts, "size")?.unwrap_or(h / 1.3).clamp(1.0, 2000.0);
                let font = opt::<String>(&opts, "font")?.filter(|f| !f.trim().is_empty()).unwrap_or_else(|| DEFAULT_FONT.into());
                let weight = opt::<u16>(&opts, "weight")?.unwrap_or(400).clamp(100, 900);
                let align_h = align(opt(&opts, "align")?, "align")?;
                let valign = align(opt(&opts, "valign")?.or(Some("center".into())), "valign")?;
                let r2 = RectF::new(finite(x), finite(y), w, h);
                r.borrow_mut().push(Shape::Text { text, r: r2, color: c, size, font, weight, align: align_h, valign })
            })?,
        )?;
        let r = rec.clone();
        g.set(
            "image",
            lua.create_function(move |_, (file, x, y, w, h, opacity): (String, f32, f32, f32, f32, Option<f32>)| {
                let path = asset_path(&dir, &file).map_err(mlua::Error::runtime)?;
                let r2 = RectF::new(finite(x), finite(y), finite(w).max(0.0), finite(h).max(0.0));
                r.borrow_mut().push(Shape::Image { path, r: r2, opacity: opacity.unwrap_or(1.0).clamp(0.0, 1.0) })
            })?,
        )?;
        // Transforms apply to everything drawn after them, until pop/reset.
        let r = rec.clone();
        g.set(
            "translate",
            lua.create_function(move |_, (x, y): (f32, f32)| {
                let mut rec = r.borrow_mut();
                rec.current = Affine::translate(finite(x), finite(y)).then(&rec.current);
                Ok(())
            })?,
        )?;
        let r = rec.clone();
        g.set(
            "rotate",
            lua.create_function(move |_, (deg, cx, cy): (f32, Option<f32>, Option<f32>)| {
                let (cx, cy) = (finite(cx.unwrap_or(0.0)), finite(cy.unwrap_or(0.0)));
                let t = Affine::translate(-cx, -cy).then(&Affine::rotate(finite(deg))).then(&Affine::translate(cx, cy));
                let mut rec = r.borrow_mut();
                rec.current = t.then(&rec.current);
                Ok(())
            })?,
        )?;
        let r = rec.clone();
        g.set(
            "scale",
            lua.create_function(move |_, (sx, sy): (f32, Option<f32>)| {
                let sx = finite(sx);
                let mut rec = r.borrow_mut();
                rec.current = Affine::scale(sx, finite(sy.unwrap_or(sx))).then(&rec.current);
                Ok(())
            })?,
        )?;
        let r = rec.clone();
        g.set(
            "push",
            lua.create_function(move |_, ()| {
                let mut rec = r.borrow_mut();
                if rec.stack.len() >= MAX_STACK {
                    return Err(mlua::Error::runtime("g.push nested too deeply"));
                }
                let cur = rec.current;
                rec.stack.push(cur);
                Ok(())
            })?,
        )?;
        let r = rec.clone();
        g.set(
            "pop",
            lua.create_function(move |_, ()| {
                let mut rec = r.borrow_mut();
                rec.current = rec.stack.pop().unwrap_or(Affine::IDENTITY);
                Ok(())
            })?,
        )?;

        // Helpers in the global (read-only) environment.
        let globals = lua.globals();
        globals.set(
            "rgb",
            lua.create_function(|_, (r, g, b, a): (f64, f64, f64, Option<f64>)| {
                let byte = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                Ok(Color { r: byte(r), g: byte(g), b: byte(b), a: byte(a.unwrap_or(1.0)) }.to_hex())
            })?,
        )?;
        globals.set(
            "mix",
            lua.create_function(|_, (a, b, t): (Value, Value, f32)| Ok(color_arg(&a)?.lerp(color_arg(&b)?, t).to_hex()))?,
        )?;
        globals.set(
            "fade",
            lua.create_function(|_, (c, alpha): (Value, f64)| {
                let c = color_arg(&c)?;
                Ok(Color { a: (c.a as f64 * alpha.clamp(0.0, 1.0)).round() as u8, ..c }.to_hex())
            })?,
        )?;
        let p = prints.clone();
        globals.set(
            "print",
            lua.create_function(move |_, args: mlua::Variadic<Value>| {
                let line: Vec<String> = args.iter().map(|v| v.to_string().unwrap_or_else(|_| "?".into())).collect();
                let mut p = p.borrow_mut();
                if p.len() < MAX_PRINT_LINES {
                    p.push(line.join("\t"));
                }
                Ok(())
            })?,
        )?;
        Ok(g)
    }

    pub fn wants(&self, feed: Feed) -> bool {
        self.feeds.contains(&feed)
    }

    pub fn has_click(&self) -> bool {
        self.click.is_some()
    }

    /// The error that disabled this script, if any.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Lines the script printed since the last call (for the log).
    pub fn take_prints(&self) -> Vec<String> {
        std::mem::take(&mut self.prints.borrow_mut())
    }

    fn set_inputs(&self, inputs: &Inputs) -> mlua::Result<()> {
        let lua = &self.lua;
        // Feeds live in the script's environment table (globals are read-only).
        let env = lua.globals();
        if let Some(t) = &inputs.time {
            let time = lua.create_table()?;
            time.set("year", t.year)?;
            time.set("month", t.month)?;
            time.set("day", t.day)?;
            time.set("weekday", t.weekday)?;
            time.set("hour", t.hour)?;
            time.set("minute", t.minute)?;
            time.set("second", t.second)?;
            time.set("millis", t.millis)?;
            // Seconds since 1970 (UTC), with a fraction: for measuring durations.
            let unix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
            time.set("unix", unix)?;
            env.raw_set("time", time)?;
        }
        if self.wants(Feed::Media) {
            match &inputs.media {
                Some(m) => {
                    let media = lua.create_table()?;
                    media.set("title", m.title.as_str())?;
                    media.set("artist", m.artist.as_str())?;
                    media.set("app", m.app.as_str())?;
                    media.set("browser", m.browser)?;
                    media.set("playing", m.playing)?;
                    media.set("position", m.position)?;
                    media.set("duration", m.duration)?;
                    env.raw_set("media", media)?;
                }
                None => env.raw_set("media", Value::Nil)?,
            }
        }
        if self.wants(Feed::Audio) {
            let audio = lua.create_table()?;
            let (bands, wave, level, silent) = match &inputs.audio {
                Some(a) => (a.bands, a.wave, a.level, a.silent),
                None => (&[][..], &[][..], 0.0, true),
            };
            audio.set("bands", lua.create_sequence_from(bands.iter().copied())?)?;
            audio.set("wave", lua.create_sequence_from(wave.iter().copied())?)?;
            audio.set("level", level)?;
            audio.set("silent", silent)?;
            env.raw_set("audio", audio)?;
        }
        if self.wants(Feed::Mouse) {
            let mouse = lua.create_table()?;
            mouse.set("hover", inputs.hover)?;
            env.raw_set("mouse", mouse)?;
        }
        Ok(())
    }

    fn begin(&self) {
        let mut rec = self.rec.borrow_mut();
        rec.cmds.clear();
        rec.stack.clear();
        rec.current = Affine::IDENTITY;
        self.deadline.set(Instant::now() + CALL_BUDGET);
    }

    fn fail(&mut self, e: String) -> String {
        self.error = Some(e.clone());
        self.rec.borrow_mut().cmds.clear();
        e
    }

    /// Run the script's `draw`. Once it has failed, it stays failed.
    pub fn draw(&mut self, inputs: &Inputs) -> Result<Frame, String> {
        if let Some(e) = &self.error {
            return Err(e.clone());
        }
        self.begin();
        let result = self.set_inputs(inputs).and_then(|_| self.draw.call::<Value>(self.g.clone()));
        match result {
            Ok(ret) => {
                let redraw_ms = match ret {
                    Value::Integer(n) => Some(n as f64),
                    Value::Number(n) => Some(n),
                    _ => None,
                }
                .filter(|n| n.is_finite() && *n >= 0.0)
                .map(|n| (n as u32).max(MIN_REDRAW_MS));
                let cmds = std::mem::take(&mut self.rec.borrow_mut().cmds);
                Ok(Frame { cmds, redraw_ms })
            }
            Err(e) => Err(self.fail(to_err(e))),
        }
    }

    /// Run the script's `click(x, y)` (widget-local px). Returns whether it has one.
    pub fn click(&mut self, x: f32, y: f32, inputs: &Inputs) -> Result<bool, String> {
        if let Some(e) = &self.error {
            return Err(e.clone());
        }
        let Some(click) = self.click.clone() else { return Ok(false) };
        self.begin();
        match self.set_inputs(inputs).and_then(|_| click.call::<()>((x, y))) {
            Ok(()) => Ok(true),
            Err(e) => Err(self.fail(to_err(e))),
        }
    }
}

/// Resolve `file` inside the widget folder `dir`, refusing anything outside it.
pub fn asset_path(dir: &std::path::Path, file: &str) -> Result<PathBuf, String> {
    let rel = std::path::Path::new(file);
    let ok = !file.is_empty()
        && rel.components().all(|c| matches!(c, std::path::Component::Normal(_)))
        && !file.contains(':');
    if ok { Ok(dir.join(rel)) } else { Err(format!("image {file:?} must be a file inside the widget's folder")) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Color;

    fn host(src: &str, feeds: &[Feed]) -> Result<ScriptHost, String> {
        let settings = vec![("accent".to_string(), SettingValue::Color(Color::rgb(255, 0, 0))), ("n".to_string(), SettingValue::Number(3.0))];
        ScriptHost::from_source(src, "test", PathBuf::from("C:/w/test"), &settings, feeds, 200.0, 100.0)
    }

    fn time() -> ClockTime {
        ClockTime { year: 2026, month: 12, day: 14, weekday: 1, hour: 9, minute: 30, second: 15, millis: 250 }
    }

    #[test]
    fn records_shapes_with_settings_and_widget_size() {
        let mut h = host(
            r##"
            function draw(g)
                g.rect(0, 0, widget.width, widget.height, settings.accent, { radius = 4 })
                g.circle(10, 10, 5, "#00ff00", { stroke = 2 })
                g.line(0, 0, 10, 10, "#0000ff")
                g.text("hi " .. settings.n, 0, 0, 100, 20, "#ffffff", { align = "center", weight = 700 })
                g.path({0, 0, 10, 0, 10, 10}, "#ffffff", { closed = true })
                g.image("art/pic.png", 0, 0, 10, 10, 0.5)
                return 1000 - time.millis
            end
        "##,
            &[],
        )
        .unwrap();
        let f = h.draw(&Inputs { time: Some(time()), ..Default::default() }).unwrap();
        assert_eq!(f.redraw_ms, Some(750));
        assert_eq!(f.cmds.len(), 6);
        assert_eq!(f.cmds[0].shape, Shape::Rect { r: RectF::new(0.0, 0.0, 200.0, 100.0), radius: 4.0, paint: Paint::Fill(Color::rgb(255, 0, 0)) });
        assert_eq!(f.cmds[1].shape, Shape::Circle { cx: 10.0, cy: 10.0, r: 5.0, paint: Paint::Stroke(Color::rgb(0, 255, 0), 2.0) });
        match &f.cmds[3].shape {
            Shape::Text { text, align, valign, weight, .. } => {
                assert_eq!(text, "hi 3");
                assert_eq!((*align, *valign, *weight), (Align::Center, Align::Center, 700));
            }
            s => panic!("{s:?}"),
        }
        assert!(matches!(&f.cmds[4].shape, Shape::Path { points, closed: true, paint: Paint::Fill(_) } if points.len() == 3));
        assert!(matches!(&f.cmds[5].shape, Shape::Image { path, .. } if path.ends_with("pic.png")));
    }

    #[test]
    fn transforms_stack() {
        let mut h = host(
            r##"
            function draw(g)
                g.push()
                g.translate(10, 20)
                g.rotate(90, 0, 0)
                g.rect(0, 0, 1, 1, "#fff")
                g.pop()
                g.rect(0, 0, 1, 1, "#ffffff")
            end
        "##,
            &[],
        );
        // "#fff" isn't a valid colour: scripts get a clear error.
        assert!(h.as_mut().unwrap().draw(&Inputs::default()).unwrap_err().contains("bad colour"));
        let mut h = host(
            r##"
            function draw(g)
                g.push()
                g.translate(10, 20)
                g.rotate(90, 0, 0)
                g.rect(0, 0, 1, 1, "#ffffff")
                g.pop()
                g.rect(0, 0, 1, 1, "#ffffff")
            end
        "##,
            &[],
        )
        .unwrap();
        let f = h.draw(&Inputs::default()).unwrap();
        let (x, y) = f.cmds[0].transform.apply(1.0, 0.0);
        assert!((x - 10.0).abs() < 1e-4 && (y - 21.0).abs() < 1e-4, "{x},{y}");
        assert_eq!(f.cmds[1].transform, Affine::IDENTITY);
    }

    #[test]
    fn sandbox_blocks_dangerous_things() {
        for src in [
            "io.open('x')",
            "os.execute('calc')",
            "require('x')",
            "loadstring('return 1')()",
            "debug.getinfo(1)",
            "collectgarbage('collect')",
            "math.floor = nil",
            "string.rep = nil",
        ] {
            let r = host(&format!("{src}\nfunction draw(g) end"), &[]);
            assert!(r.is_err(), "{src} should fail");
        }
    }

    #[test]
    fn script_globals_are_private_and_persist() {
        let mut h = host("count = 0\nfunction draw(g) count += 1; return count end", &[]).unwrap();
        h.draw(&Inputs::default()).unwrap();
        assert_eq!(h.draw(&Inputs::default()).unwrap().redraw_ms, Some(MIN_REDRAW_MS));
    }

    #[test]
    fn runaway_scripts_are_stopped_and_stay_disabled() {
        let mut h = host("function draw(g) while true do end end", &[]).unwrap();
        let start = Instant::now();
        let e = h.draw(&Inputs::default()).unwrap_err();
        assert!(e.contains("too long"), "{e}");
        assert!(start.elapsed() < Duration::from_secs(2));
        assert_eq!(h.error(), Some(e.as_str()));
        assert!(h.draw(&Inputs::default()).is_err());

        assert!(host("while true do end\nfunction draw(g) end", &[]).unwrap_err().contains("too long"));
        let mut h = host("function draw(g) local t = {} for i = 1, 1e9 do t[i] = string.rep('x', 1000) end end", &[]).unwrap();
        let e = h.draw(&Inputs::default()).unwrap_err();
        assert!(e.contains("memory") || e.contains("too long"), "{e}");
        let mut h = host("function draw(g) for i = 1, 100000 do g.rect(0,0,1,1,'#ffffff') end end", &[]).unwrap();
        let e = h.draw(&Inputs::default()).unwrap_err();
        assert!(e.contains("drawing calls") || e.contains("too long"), "{e}");
    }

    #[test]
    fn needs_a_draw_function_and_reports_syntax_errors() {
        assert!(host("x = 1", &[]).unwrap_err().contains("draw"));
        assert!(host("function draw(g", &[]).unwrap_err().contains("test"));
    }

    #[test]
    fn feeds_only_when_asked() {
        let src = "function draw(g) return (media and 1 or 0) + (audio and 10 or 0) + (mouse and 100 or 0) end";
        let media = MediaInfo { title: "t".into(), artist: "a".into(), app: "Spotify".into(), browser: false, playing: true, position: 1.0, duration: 2.0 };
        let bands = [0.5f32; 4];
        let inputs = Inputs {
            media: Some(media),
            audio: Some(AudioInfo { bands: &bands, wave: &bands, level: 0.5, silent: false }),
            hover: true,
            ..Default::default()
        };
        assert_eq!(host(src, &[]).unwrap().draw(&inputs).unwrap().redraw_ms, Some(MIN_REDRAW_MS));
        assert_eq!(host(src, &[Feed::Media, Feed::Audio, Feed::Mouse]).unwrap().draw(&inputs).unwrap().redraw_ms, Some(111));
        let mut h = host("function draw(g) return #audio.bands * 100 + (mouse.hover and 1 or 0) end", &[Feed::Audio, Feed::Mouse]).unwrap();
        assert_eq!(h.draw(&inputs).unwrap().redraw_ms, Some(401));
    }

    #[test]
    fn click_and_helpers() {
        let mut h = host(
            r##"
            on = false
            function click(x, y) on = x > 50 end
            function draw(g) g.rect(0, 0, 1, 1, on and rgb(1, 0, 0) or mix("#000000", "#ffffff", 0.5)) print("drawn", on) end
        "##,
            &[Feed::Mouse],
        )
        .unwrap();
        assert!(h.has_click());
        let color = |f: Frame| match f.cmds[0].shape {
            Shape::Rect { paint: Paint::Fill(c), .. } => c,
            _ => panic!(),
        };
        assert_eq!(color(h.draw(&Inputs::default()).unwrap()), Color::rgb(128, 128, 128));
        assert!(h.click(60.0, 5.0, &Inputs::default()).unwrap());
        assert_eq!(color(h.draw(&Inputs::default()).unwrap()), Color::rgb(255, 0, 0));
        assert_eq!(h.take_prints(), vec!["drawn\tfalse".to_string(), "drawn\ttrue".to_string()]);
    }

    #[test]
    fn assets_stay_inside_the_widget_folder() {
        let dir = std::path::Path::new("C:/w/x");
        assert!(asset_path(dir, "a/b.png").is_ok());
        for bad in ["../x.png", "C:/Windows/x.png", "/etc/passwd", "a/../../b.png", "", "\\\\server\\share\\x.png"] {
            assert!(asset_path(dir, bad).is_err(), "{bad}");
        }
    }

    /// The example widgets shipped in `widgets/` load and draw without errors.
    #[test]
    fn bundled_widgets_run() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../widgets");
        let (packages, errors) = crate::script::discover(&[dir]);
        assert!(errors.is_empty(), "{errors:?}");
        assert!(packages.len() >= 3, "{packages:?}");
        let bands = [0.6f32; 64];
        let wave = [0.1f32; 256];
        let media = MediaInfo { title: "Song".into(), artist: "Artist".into(), app: "Spotify".into(), browser: false, playing: true, position: 30.0, duration: 200.0 };
        for p in &packages {
            let mut h = ScriptHost::load(p, &BTreeMap::new(), 300.0, 300.0).unwrap_or_else(|e| panic!("{}: {e}", p.id));
            for hover in [false, true] {
                let inputs = Inputs {
                    time: Some(time()),
                    media: Some(media.clone()),
                    audio: Some(AudioInfo { bands: &bands, wave: &wave, level: 0.4, silent: false }),
                    hover,
                };
                let f = h.draw(&inputs).unwrap_or_else(|e| panic!("{}: {e}", p.id));
                assert!(!f.cmds.is_empty(), "{} drew nothing", p.id);
                if h.has_click() {
                    h.click(150.0, 150.0, &inputs).unwrap_or_else(|e| panic!("{}: {e}", p.id));
                }
            }
        }
    }

    #[test]
    fn affine_compose() {
        let t = Affine::translate(5.0, 0.0).then(&Affine::scale(2.0, 2.0));
        assert_eq!(t.apply(1.0, 1.0), (12.0, 2.0));
        assert!((Affine::rotate(30.0).mean_scale() - 1.0).abs() < 1e-5);
        assert!(!Affine::rotate(30.0).is_axis_aligned());
    }
}

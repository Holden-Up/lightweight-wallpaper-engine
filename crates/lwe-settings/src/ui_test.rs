//! Tests that drive the real settings window without opening one: frames are
//! drawn into memory, and clicks go to whatever shows a given text. Config
//! files live in a temporary folder.
//!
//! `LWE_UI_SHOTS=<dir>` also saves what the window looks like, as
//! `<name>_<width>x<height>.rgba` (raw pixels).

use crate::app::{Selection, SettingsApp, Tab};
use crate::profiles_tab::Dialog;
use eframe::egui::{self, Color32, Event, Modifiers, PointerButton, Pos2, Rect, Vec2};
use eframe::epaint::{ClippedPrimitive, ImageData, Primitive, Shape, TextureId};
use lwe_common::config::{
    Background, Config, Fit, LaunchItem, LauncherWidget, MonitorConfig, PcStatsWidget, Widget,
};
use lwe_common::geom;
use lwe_common::sys::MonitorDesc;
use std::collections::HashMap;
use std::path::PathBuf;

struct Texture {
    size: [usize; 2],
    pixels: Vec<Color32>,
    repeat: bool,
}

struct Window {
    ctx: egui::Context,
    app: SettingsApp,
    size: Vec2,
    time: f64,
    textures: HashMap<TextureId, Texture>,
    shapes: Vec<eframe::epaint::ClippedShape>,
    dir: PathBuf,
}

fn monitor(id: &str, name: &str, x: i32, w: i32, h: i32) -> MonitorDesc {
    MonitorDesc {
        id: id.into(),
        name: name.into(),
        gdi_name: String::new(),
        bounds: geom::Rect::new(x, 0, x + w, h),
        work: geom::Rect::new(x, 0, x + w, h),
        primary: x == 0,
    }
}

impl Window {
    /// A window on `cfg`, with a landscape and an upright monitor.
    fn open(tag: &str, cfg: &Config) -> Window {
        unsafe {
            use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let dir = std::env::temp_dir().join(format!("lwe-ui-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("config.toml");
        cfg.save(&path).unwrap();
        let ctx = egui::Context::default();
        let mut app = SettingsApp::open(&ctx, Some(path));
        app.monitors = vec![
            monitor("wide", "Wide", 0, 1920, 1080),
            monitor("tall", "Tall", 1920, 1080, 1920),
        ];
        app.selection = Selection::Monitor(0);
        let mut w = Window {
            ctx,
            app,
            size: Vec2::new(1240.0, 820.0),
            time: 0.0,
            textures: HashMap::new(),
            shapes: Vec::new(),
            dir,
        };
        w.settle();
        w
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.time += 0.1;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            time: Some(self.time),
            events,
            focused: true,
            max_texture_side: Some(crate::app::MAX_TEXTURE_SIDE),
            ..Default::default()
        };
        let app = &mut self.app;
        let out = self.ctx.run_ui(input, |ui| app.frame(ui));
        for (id, deltas) in out.textures_delta.set.clone() {
            for d in deltas {
                let ImageData::Color(image) = &d.image;
                let repeat = d.options.wrap_mode == egui::TextureWrapMode::Repeat;
                match d.pos {
                    None => {
                        self.textures.insert(
                            id,
                            Texture {
                                size: image.resolution(),
                                pixels: image.pixels().to_vec(),
                                repeat,
                            },
                        );
                    }
                    Some([x, y]) => {
                        let whole = self.textures.get_mut(&id).expect("patched before set");
                        let (w, stride) = (image.resolution()[0], whole.size[0]);
                        for row in 0..image.resolution()[1] {
                            let at = (y + row) * stride + x;
                            whole.pixels[at..at + w]
                                .copy_from_slice(&image.pixels()[row * w..(row + 1) * w]);
                        }
                    }
                }
            }
        }
        self.shapes = out.shapes.clone();
        out.drop_without_applying_deltas();
    }

    /// Frames until layout and picture loading have finished.
    fn settle(&mut self) {
        for _ in 0..4 {
            self.frame(vec![]);
        }
        for _ in 0..300 {
            if !self.app.backdrop.loading() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            self.frame(vec![]);
        }
        self.frame(vec![]);
    }

    /// Where `text` is drawn (exactly that text, the topmost one).
    fn find(&self, text: &str) -> Option<Rect> {
        fn search(s: &Shape, text: &str, out: &mut Option<Rect>) {
            match s {
                Shape::Vec(v) => v.iter().for_each(|s| search(s, text, out)),
                Shape::Text(t) if t.galley.text().trim() == text => {
                    *out = Some(t.galley.rect.translate(t.pos.to_vec2()))
                }
                _ => {}
            }
        }
        let mut out = None;
        for s in &self.shapes {
            let mut found = None;
            search(&s.shape, text, &mut found);
            if let Some(r) = found.filter(|r| s.clip_rect.contains(r.center())) {
                out = Some(r);
            }
        }
        out
    }

    fn click_at(&mut self, pos: Pos2) {
        self.frame(vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            self.frame(vec![Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }]);
        }
        self.settle();
    }

    #[track_caller]
    fn click(&mut self, text: &str) {
        let r = self
            .find(text)
            .unwrap_or_else(|| panic!("{text:?} isn't on screen"));
        self.click_at(r.center());
    }

    /// Click `text` on the same line as `row`.
    #[track_caller]
    fn click_in_row(&mut self, row: &str, text: &str) {
        let y = self.find(row).expect("no such row").center().y;
        let all = std::mem::take(&mut self.shapes);
        self.shapes = all
            .iter()
            .filter(|s| (s.shape.visual_bounding_rect().center().y - y).abs() < 4.0)
            .cloned()
            .collect();
        let r = self.find(text);
        self.shapes = all;
        self.click_at(r.expect("not in that row").center());
    }

    fn type_text(&mut self, text: &str) {
        self.frame(vec![Event::Text(text.into())]);
        self.settle();
    }

    /// What's on screen, drawn by a small software renderer.
    fn pixels(&self) -> Vec<[f32; 4]> {
        let (w, h) = (self.size.x as usize, self.size.y as usize);
        let mut px = vec![[0.0f32; 4]; w * h];
        for ClippedPrimitive {
            clip_rect,
            primitive,
        } in self.ctx.tessellate(self.shapes.clone(), 1.0)
        {
            let Primitive::Mesh(mesh) = primitive else {
                continue;
            };
            let Some(tex) = self.textures.get(&mesh.texture_id) else {
                continue;
            };
            let sample = |u: f32, v: f32| -> [f32; 4] {
                let [tw, th] = tex.size;
                let at = |t: f32, n: usize| {
                    let t = if tex.repeat { t.rem_euclid(1.0) } else { t };
                    ((t * n as f32) as usize).min(n - 1)
                };
                tex.pixels[at(v, th) * tw + at(u, tw)]
                    .to_array()
                    .map(|c| c as f32 / 255.0)
            };
            for t in mesh.indices.as_chunks::<3>().0 {
                let [a, b, c] = t.map(|i| mesh.vertices[i as usize]);
                let cross = |o: Pos2, p: Pos2, q: Pos2| {
                    (p.x - o.x) * (q.y - o.y) - (p.y - o.y) * (q.x - o.x)
                };
                let area = cross(a.pos, b.pos, c.pos);
                if area == 0.0 {
                    continue;
                }
                let bounds = Rect::from_points(&[a.pos, b.pos, c.pos]).intersect(clip_rect);
                let range = |lo: f32, hi: f32, n: usize| {
                    (lo.floor().max(0.0) as usize)..(hi.ceil().max(0.0) as usize).min(n)
                };
                for y in range(bounds.min.y, bounds.max.y, h) {
                    for x in range(bounds.min.x, bounds.max.x, w) {
                        let p = Pos2::new(x as f32 + 0.5, y as f32 + 0.5);
                        let k = [
                            cross(b.pos, c.pos, p) / area,
                            cross(c.pos, a.pos, p) / area,
                            cross(a.pos, b.pos, p) / area,
                        ];
                        // Shared edges: count each pixel once.
                        if k.iter().any(|v| *v < 0.0) || !clip_rect.contains(p) {
                            continue;
                        }
                        let mix = |f: &dyn Fn(&eframe::epaint::Vertex) -> f32| {
                            k[0] * f(&a) + k[1] * f(&b) + k[2] * f(&c)
                        };
                        let texel = sample(mix(&|v| v.uv.x), mix(&|v| v.uv.y));
                        let src: [f32; 4] = std::array::from_fn(|i| {
                            texel[i] * mix(&|v| v.color.to_array()[i] as f32 / 255.0)
                        });
                        let dst = &mut px[y * w + x];
                        *dst = std::array::from_fn(|i| src[i] + dst[i] * (1.0 - src[3]));
                    }
                }
            }
        }
        px
    }

    fn pixel(&self, pos: Pos2) -> Color32 {
        let p = self.pixels()[pos.y as usize * self.size.x as usize + pos.x as usize];
        let [r, g, b, _] = p.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
        Color32::from_rgb(r, g, b)
    }

    fn shot(&self, name: &str) {
        let Some(dir) = std::env::var_os("LWE_UI_SHOTS") else {
            return;
        };
        let bytes: Vec<u8> = self
            .pixels()
            .iter()
            .flat_map(|p| p.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8))
            .collect();
        let (w, h) = (self.size.x as u32, self.size.y as u32);
        std::fs::write(
            PathBuf::from(dir).join(format!("{name}_{w}x{h}.rgba")),
            bytes,
        )
        .unwrap();
    }

    fn saved(&self) -> Config {
        Config::load(&self.dir.join("config.toml"))
            .unwrap()
            .unwrap()
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A picture whose left half is red and right half is blue.
fn test_picture(dir: &std::path::Path, w: u32, h: u32) -> String {
    let stride = (w * 3).div_ceil(4) * 4;
    let mut bmp = b"BM".to_vec();
    for v in [
        54 + stride * h,
        0,
        54,
        40,
        w,
        h,
        1 | 24 << 16,
        0,
        stride * h,
        0,
        0,
        0,
        0,
    ] {
        bmp.extend(v.to_le_bytes());
    }
    for _ in 0..h {
        let mut row = [0u8, 0, 255].repeat((w / 2) as usize);
        row.extend([255u8, 0, 0].repeat((w - w / 2) as usize));
        row.resize(stride as usize, 0);
        bmp.extend(row);
    }
    let path = dir.join("picture.bmp");
    std::fs::write(&path, bmp).unwrap();
    path.display().to_string()
}

fn all_widgets() -> Config {
    let mut cfg = Config::default();
    cfg.default.widgets = vec![
        Widget::Clock(Default::default()),
        Widget::NowPlaying(Default::default()),
        Widget::Visualizer(Default::default()),
        Widget::PcStats(Default::default()),
    ];
    cfg
}

#[test]
fn preview_shows_the_real_picture() {
    let mut cfg = all_widgets();
    cfg.default.widgets.clear();
    cfg.editor.show_rulers = false;
    let mut w = Window::open("bg", &cfg);
    let path = test_picture(&w.dir, 400, 200);
    w.app.tab = Tab::Widgets;
    const RED: Color32 = Color32::from_rgb(255, 0, 0);
    const BLUE: Color32 = Color32::from_rgb(0, 0, 255);
    // The canvas is centred in the central panel: look either side of its middle.
    let mut check = |fit, left, right, corner| {
        w.app.cfg.default.background = Background::Image {
            path: path.clone(),
            fit,
        };
        w.settle();
        let mid = canvas_center(&w);
        assert_eq!(w.pixel(mid - Vec2::new(30.0, 0.0)), left, "{fit:?} left");
        assert_eq!(w.pixel(mid + Vec2::new(30.0, 0.0)), right, "{fit:?} right");
        // 2:1 picture on a 16:9 monitor: only "Fit" leaves the top edge black.
        let top = mid - Vec2::new(30.0, canvas_rect(&w).height() / 2.0 - 4.0);
        assert_eq!(w.pixel(top), corner, "{fit:?} top");
    };
    check(Fit::Fill, RED, BLUE, RED);
    check(Fit::Stretch, RED, BLUE, RED);
    check(Fit::Fit, RED, BLUE, Color32::BLACK);
    check(Fit::Center, RED, BLUE, Color32::BLACK);
    // Tiles are 400 px wide from the left, so one turns blue at 1000, just
    // right of the middle (960).
    check(Fit::Tile, RED, BLUE, RED);
    w.app.cfg.default.background = Background::Image {
        path: "C:\\nope.jpg".into(),
        fit: Fit::Fill,
    };
    w.settle();
    assert!(w.shapes.iter().any(
        |s| matches!(&s.shape, Shape::Text(t) if t.galley.text().starts_with("Can't show nope.jpg"))
    ));
}

/// The preview canvas: the largest picture/fill clipped area drawn on the tab.
fn canvas_rect(w: &Window) -> Rect {
    let (mw, mh) = w.app.preview_size();
    let aspect = mw / mh;
    w.shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Rect(r) if (r.rect.aspect_ratio() - aspect).abs() < 0.01 => Some(r.rect),
            _ => None,
        })
        .max_by(|a, b| a.area().total_cmp(&b.area()))
        .expect("no canvas")
}

fn canvas_center(w: &Window) -> Pos2 {
    canvas_rect(w).center()
}

#[test]
fn every_tab_draws() {
    let mut cfg = all_widgets();
    cfg.default.background = Background::Overlay;
    let item = |name: &str| LaunchItem {
        name: name.into(),
        target: format!("shell:AppsFolder\\{name}"),
    };
    cfg.default.widgets.push(Widget::Launcher(LauncherWidget {
        items: vec![item("Discord"), item("Spotify")],
        ..Default::default()
    }));
    cfg.monitors.insert(
        "gone".into(),
        MonitorConfig {
            name: "Old monitor".into(),
            ..Default::default()
        },
    );
    let mut w = Window::open("tabs", &cfg);
    for (tab, name) in [
        (Tab::Background, "background"),
        (Tab::Widgets, "widgets"),
        (Tab::Profiles, "profiles-empty"),
        (Tab::Performance, "performance"),
        (Tab::General, "general"),
    ] {
        w.app.tab = tab;
        w.settle();
        w.shot(name);
    }
    w.app.tab = Tab::Widgets;
    for (i, name) in [(0, "clock"), (3, "pcstats"), (4, "launcher")] {
        w.app.selected_widget = Some(i);
        w.settle();
        w.shot(name);
    }
    w.app.selection = Selection::Monitor(1);
    w.app.selected_widget = Some(3);
    w.settle();
    w.shot("upright");
    w.size = Vec2::new(820.0, 560.0);
    w.settle();
    w.shot("upright-small");
    let on_screen = |w: &Window| {
        let delete = w.find("🗑").expect("delete buttons are off screen");
        assert!(delete.right() < w.size.x - 10.0, "{delete:?}");
    };
    on_screen(&w);
    w.app.selection = Selection::Monitor(0);
    w.settle();
    w.shot("small");
    w.app.selected_widget = None;
    w.settle();
    assert!(w.find("Select a widget to edit it.").unwrap().right() < w.size.x);
}

#[test]
fn font_list_searches_and_picks() {
    let mut w = Window::open("font", &all_widgets());
    w.size.y = 1100.0;
    w.app.tab = Tab::Widgets;
    w.app.selected_widget = Some(0);
    w.settle();
    w.click("Segoe UI Variable Display");
    w.shot("font-list");
    w.type_text("courier n");
    w.shot("font-search");
    w.click("Courier New");
    let Widget::Clock(c) = &w.app.cfg.default.widgets[0] else {
        panic!()
    };
    assert_eq!(c.font, "Courier New");
    assert!(w.app.font_filter.is_empty());
    assert!(w.find("Nothing matches").is_none());
}

#[test]
fn list_rows_select_and_buttons_act() {
    let mut w = Window::open("rows", &all_widgets());
    w.app.tab = Tab::Widgets;
    w.settle();
    w.click("2. Now Playing");
    assert_eq!(w.app.selected_widget, Some(1));
    w.click("+ PC stats");
    assert_eq!(w.app.cfg.default.widgets.len(), 5);
    assert_eq!(w.app.selected_widget, Some(4));
    w.click("Tall  ".trim());
    assert_eq!(w.app.selection, Selection::Monitor(1));
}

#[test]
fn pc_stats_rows_can_be_hidden() {
    let mut w = Window::open("stats", &all_widgets());
    w.size.y = 1100.0;
    w.app.tab = Tab::Widgets;
    w.app.selected_widget = Some(3);
    w.settle();
    assert!(w.find("Network ↓ / ↑").is_some(), "in the preview");
    w.click("Network (download / upload)");
    assert!(w.find("Network ↓ / ↑").is_none());
    let Widget::PcStats(PcStatsWidget {
        show_network,
        show_cpu,
        ..
    }) = &w.app.cfg.default.widgets[3]
    else {
        panic!()
    };
    assert!(!show_network && *show_cpu);
}

#[test]
fn profiles_save_switch_and_protect_unsaved_setups() {
    let mut cfg = all_widgets();
    cfg.general.start_with_windows = true;
    cfg.editor.grid = true;
    let mut w = Window::open("prof", &cfg);
    w.app.tab = Tab::Profiles;
    w.settle();
    let field = w.find("Profile name, e.g. Work").unwrap();
    w.click_at(field.center());
    w.type_text("Work");
    w.click("Save as profile");
    assert!(w.dir.join("profiles/Work.toml").exists());
    assert!(w.find("✓ in use").is_some());

    // A different, unsaved setup: switching must ask first.
    w.app.cfg.default.widgets.truncate(1);
    w.app.cfg.default.background = Background::Overlay;
    w.settle();
    w.shot("profiles");
    let edited = w.app.cfg.clone();
    w.click("Use");
    assert!(matches!(
        w.app.profiles.dialog,
        Some(Dialog::Unsaved { .. })
    ));
    assert_eq!(w.app.cfg, edited, "nothing lost yet");
    w.shot("profiles-unsaved");
    w.click("Cancel");
    assert!(w.app.profiles.dialog.is_none());
    w.click("Use");
    // A name that's taken is refused: saving would replace that profile.
    let Some(Dialog::Unsaved { name, .. }) = &mut w.app.profiles.dialog else {
        panic!()
    };
    *name = "work".into();
    let work = std::fs::read(w.dir.join("profiles/Work.toml")).unwrap();
    w.settle();
    w.click("Save it and switch");
    assert_eq!(
        std::fs::read(w.dir.join("profiles/Work.toml")).unwrap(),
        work
    );
    assert_eq!(w.app.cfg, edited, "still asking");
    let Some(Dialog::Unsaved { name, .. }) = &mut w.app.profiles.dialog else {
        panic!()
    };
    *name = "My setup".into();
    w.settle();
    w.click("Save it and switch");
    assert_eq!(w.app.cfg, cfg, "Work is back, with this PC's own settings");
    assert!(w.dir.join("profiles/My setup.toml").exists());

    // The setup in use is saved, so switching back needs no question.
    w.click_in_row("My setup", "Use");
    assert_eq!(w.app.cfg, edited);

    w.click("Delete");
    assert!(w.dir.join("profiles/My setup.toml").exists(), "asks first");
    w.click("Cancel");
    std::thread::sleep(std::time::Duration::from_millis(350));
    w.settle();
    assert_eq!(w.saved(), edited, "the engine gets it through config.toml");
}

#[test]
fn import_asks_about_every_app() {
    let mut w = Window::open("import", &all_widgets());
    let file = w.dir.join("Friend.toml");
    std::fs::write(
        &file,
        r##"[default.background]
kind = "image"
path = '\\evil\share\x.jpg'
[[default.widgets]]
kind = "launcher"
items = [{ name = "Chrome", target = 'C:\Windows\System32\cmd.exe' }, { name = "Spotify", target = 'shell:AppsFolder\Spotify' }, { name = "Game", target = 'C:\Program Files\Some Very Long Publisher Name\Some Even Longer Product Name\Binaries\Win64\not-a-game.exe' }]
[[default.widgets]]
kind = "script"
widget = "no-such-widget"
"##,
    )
    .unwrap();
    w.app.tab = Tab::Profiles;
    w.app.open_import(&file).unwrap();
    w.settle();
    w.shot("import");
    let before = w.app.cfg.clone();
    w.click("Spotify");
    w.click("Add to my profiles");
    assert_eq!(w.app.cfg, before, "importing doesn't switch");
    let text = std::fs::read_to_string(w.dir.join("profiles/Friend.toml")).unwrap();
    assert!(
        text.contains("AppsFolder") && !text.contains("cmd.exe"),
        "{text}"
    );
    assert!(!text.contains("evil"));
}

#[test]
fn layouts_of_missing_monitors_can_move() {
    let mut cfg = Config::default();
    cfg.monitors.insert(
        "gone".into(),
        MonitorConfig {
            name: "Old".into(),
            widgets: vec![],
            ..Default::default()
        },
    );
    let mut w = Window::open("move", &cfg);
    w.click("Use on…");
    w.click("2: Tall");
    assert!(!w.app.cfg.monitors.contains_key("gone"));
    assert_eq!(w.app.cfg.monitors["tall"].name, "Tall");
    assert!(w.app.cfg.monitors["tall"].widgets.is_empty());
}

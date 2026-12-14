//! Custom (Luau) widgets in the settings app: the "+ Custom" menu, a settings
//! panel generated from each widget's `widget.toml`, and a live preview that
//! runs the real script and paints what it draws with egui.

use crate::app::SettingsApp;
use crate::tabs::{color_button, hint, to_color32};
use eframe::egui::{
    self, Align2, Color32, FontId, Pos2, Rect, RichText, Shape as EShape, Stroke, Vec2,
};
use lwe_common::config::{Placement, ScriptWidget, Widget};
use lwe_common::lua::{Affine, Align, AudioInfo, Inputs, MediaInfo, Paint, ScriptHost, Shape};
use lwe_common::script::{self, Feed, Package, SettingKind, SettingValue};
use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant, SystemTime};

/// Re-list the widget folders at most this often.
const RESCAN: Duration = Duration::from_secs(2);
/// Check a running preview's files for edits at most this often.
const FILE_CHECK: Duration = Duration::from_secs(1);

/// A preview's running script and what it was loaded from.
struct Preview {
    id: String,
    settings: BTreeMap<String, toml::Value>,
    size: (u32, u32),
    stamp: Option<SystemTime>,
    checked: Instant,
    host: Result<ScriptHost, String>,
}

#[derive(Default)]
pub struct Custom {
    scanned: Option<Instant>,
    packages: Vec<Package>,
    errors: Vec<String>,
    /// Keyed by widget index in the shown monitor's list.
    previews: HashMap<usize, Preview>,
}

impl Custom {
    fn rescan_if_stale(&mut self) {
        if self.scanned.is_none_or(|t| t.elapsed() >= RESCAN) {
            (self.packages, self.errors) = script::discover(&script::widget_dirs());
            self.scanned = Some(Instant::now());
        }
    }

    pub fn packages(&mut self) -> &[Package] {
        self.rescan_if_stale();
        &self.packages
    }

    pub fn find(&mut self, id: &str) -> Option<Package> {
        self.rescan_if_stale();
        self.packages.iter().find(|p| p.id == id).cloned()
    }

    /// The name to show in the widget list.
    pub fn title(&mut self, w: &ScriptWidget) -> String {
        match self.find(&w.widget) {
            Some(p) => p.manifest.name,
            None => format!("{} (missing)", w.widget),
        }
    }
}

fn open_in_explorer(path: &std::path::Path) {
    let _ = std::process::Command::new("explorer").arg(path).spawn();
}

fn open_user_folder() {
    if let Some(dir) = script::user_widgets_dir() {
        let _ = std::fs::create_dir_all(&dir);
        open_in_explorer(&dir);
    }
}

/// The "+ Custom" menu. Returns the widget to add, if one was picked.
pub fn add_menu(app: &mut SettingsApp, ui: &mut egui::Ui) -> Option<Widget> {
    let mut picked = None;
    ui.menu_button("+ Custom ▾", |ui| {
        let packages = app.custom.packages().to_vec();
        if packages.is_empty() {
            ui.label("No custom widgets installed.");
        }
        for p in &packages {
            let m = &p.manifest;
            let resp = ui.button(&m.name);
            let resp = if m.description.is_empty() {
                resp
            } else {
                resp.on_hover_text(&m.description)
            };
            if resp.clicked() {
                picked = Some(Widget::Script(ScriptWidget {
                    placement: Placement {
                        width: m.width.clamp(0.02, 1.0),
                        height: m.height.clamp(0.02, 1.0),
                        ..Placement::default()
                    },
                    widget: p.id.clone(),
                    settings: BTreeMap::new(),
                }));
                ui.close();
            }
        }
        ui.separator();
        if ui
            .button("Open my widgets folder")
            .on_hover_text("Put widget folders here; they show up in this menu")
            .clicked()
        {
            open_user_folder();
            ui.close();
        }
        for e in &app.custom.errors {
            ui.label(
                RichText::new(format!("⚠ {e}"))
                    .color(Color32::LIGHT_RED)
                    .small(),
            );
        }
    });
    picked
}

/// The selected custom widget's own settings, generated from its manifest.
pub fn properties(app: &mut SettingsApp, ui: &mut egui::Ui, w: &mut ScriptWidget) {
    let Some(pkg) = app.custom.find(&w.widget) else {
        ui.label(RichText::new(format!("Custom widget “{}”", w.widget)).strong());
        ui.label(
            RichText::new("This widget isn't installed. Put its folder in your widgets folder.")
                .color(Color32::LIGHT_RED),
        );
        if ui.button("Open my widgets folder").clicked() {
            open_user_folder();
        }
        return;
    };
    let m = &pkg.manifest;
    ui.label(RichText::new(&m.name).strong());
    if !m.description.is_empty() {
        hint(ui, &m.description);
    }
    let mut about = format!("Custom widget “{}”", pkg.id);
    if !m.author.is_empty() {
        about += &format!(" by {}", m.author);
    }
    let feeds: Vec<&str> = m
        .feeds
        .iter()
        .map(|f| match f {
            Feed::Media => "now playing",
            Feed::Audio => "audio",
            Feed::Mouse => "clicks",
        })
        .collect();
    if !feeds.is_empty() {
        about += &format!(" · uses {}", feeds.join(", "));
    }
    ui.label(RichText::new(about).small().weak());
    if let Some(Preview { host: Err(e), .. }) = app
        .custom
        .previews
        .get(&app.selected_widget.unwrap_or(usize::MAX))
    {
        ui.label(RichText::new(format!("⚠ {e}")).color(Color32::LIGHT_RED));
    }
    ui.add_space(6.0);

    if m.settings.is_empty() {
        hint(ui, "This widget has no settings.");
    }
    egui::Grid::new("custom_settings")
        .num_columns(2)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            for def in &m.settings {
                ui.label(def.label());
                let current = def.kind.value(w.settings.get(&def.key));
                let mut changed: Option<SettingValue> = None;
                match (&def.kind, current) {
                    (SettingKind::Bool { .. }, SettingValue::Bool(mut b)) => {
                        if ui.checkbox(&mut b, "").changed() {
                            changed = Some(SettingValue::Bool(b));
                        }
                    }
                    (SettingKind::Number { min, max, step, .. }, SettingValue::Number(mut n)) => {
                        let resp = match (min, max) {
                            (Some(lo), Some(hi)) => {
                                let mut s = egui::Slider::new(&mut n, *lo..=*hi);
                                if let Some(st) = step {
                                    s = s.step_by(*st);
                                }
                                ui.add(s)
                            }
                            _ => ui.add(egui::DragValue::new(&mut n).speed(step.unwrap_or(0.1))),
                        };
                        if resp.changed() {
                            changed = Some(SettingValue::Number(def.kind.clamp(n)));
                        }
                    }
                    (SettingKind::Text { .. }, SettingValue::Text(mut s)) => {
                        if ui.text_edit_singleline(&mut s).changed() {
                            changed = Some(SettingValue::Text(s));
                        }
                    }
                    (SettingKind::Color { .. }, SettingValue::Color(mut c)) => {
                        let before = c;
                        color_button(ui, &mut c);
                        if c != before {
                            changed = Some(SettingValue::Color(c));
                        }
                    }
                    (SettingKind::Choice { options, .. }, SettingValue::Text(mut s)) => {
                        egui::ComboBox::from_id_salt(("custom_choice", &def.key))
                            .selected_text(s.clone())
                            .show_ui(ui, |ui| {
                                for o in options {
                                    if ui.selectable_value(&mut s, o.clone(), o).changed() {
                                        changed = Some(SettingValue::Text(s.clone()));
                                    }
                                }
                            });
                    }
                    _ => {}
                }
                if let Some(v) = changed {
                    w.settings.insert(def.key.clone(), v.to_toml());
                }
                ui.end_row();
            }
        });
    ui.add_space(8.0);
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(
                !w.settings.is_empty(),
                egui::Button::new("Reset to defaults"),
            )
            .clicked()
        {
            w.settings.clear();
        }
        if ui.button("Open widget folder").clicked() {
            open_in_explorer(&pkg.dir);
        }
        if ui
            .button("Edit script")
            .on_hover_text("Opens widget.luau in Notepad; saved edits show up live")
            .clicked()
        {
            let _ = std::process::Command::new("notepad")
                .arg(pkg.dir.join(script::SCRIPT_FILE))
                .spawn();
        }
    });
}

fn files_stamp(dir: &std::path::Path) -> Option<SystemTime> {
    [script::SCRIPT_FILE, script::MANIFEST_FILE]
        .iter()
        .filter_map(|f| {
            std::fs::metadata(dir.join(f))
                .and_then(|m| m.modified())
                .ok()
        })
        .max()
}

/// Paint a custom widget's preview. Returns how soon (ms) to repaint.
pub fn preview(
    app: &mut SettingsApp,
    p: &egui::Painter,
    r: Rect,
    w: &ScriptWidget,
    index: usize,
) -> u64 {
    let (mw, mh) = app.preview_size();
    let px = w.placement.rect_f(mw, mh);
    let size = (px.w.round().max(1.0) as u32, px.h.round().max(1.0) as u32);
    let pkg = app.custom.find(&w.widget);
    let previews = &mut app.custom.previews;

    // (Re)load when the widget, its settings, its size or its files change.
    let stale = match previews.get_mut(&index) {
        None => true,
        Some(pv) => {
            let mut stale = pv.id != w.widget || pv.settings != w.settings || pv.size != size;
            if !stale && pv.checked.elapsed() >= FILE_CHECK {
                pv.checked = Instant::now();
                stale = pkg.as_ref().map(|p| files_stamp(&p.dir)) != Some(pv.stamp);
            }
            stale
        }
    };
    if stale {
        let host = match &pkg {
            Some(pkg) => ScriptHost::load(pkg, &w.settings, size.0 as f32, size.1 as f32),
            None => Err(format!("custom widget {:?} is not installed", w.widget)),
        };
        previews.insert(
            index,
            Preview {
                id: w.widget.clone(),
                settings: w.settings.clone(),
                size,
                stamp: pkg.as_ref().and_then(|p| files_stamp(&p.dir)),
                checked: Instant::now(),
                host,
            },
        );
    }
    let pv = previews.get_mut(&index).expect("just inserted");

    let t = p.ctx().input(|i| i.time) as f32;
    let bands = crate::widgets_preview::sample_values(64, t);
    let wave: Vec<f32> = (0..256)
        .map(|i| (i as f32 * 0.2 + t * 6.0).sin() * 0.5)
        .collect();
    let animated = pv.host.as_ref().is_ok_and(|h| h.wants(Feed::Audio));
    let inputs = Inputs {
        time: Some(lwe_common::sys::local_now()),
        media: Some(MediaInfo {
            title: "Song Title".into(),
            artist: "Artist".into(),
            app: "Spotify".into(),
            browser: false,
            playing: true,
            position: 62.0,
            duration: 214.0,
        }),
        audio: Some(AudioInfo {
            bands: &bands,
            wave: &wave,
            level: 0.35,
            silent: false,
        }),
        hover: false,
    };
    let frame = match &mut pv.host {
        Ok(h) => h.draw(&inputs),
        Err(e) => Err(e.clone()),
    };
    if let (Err(e), Ok(_)) = (&frame, &pv.host) {
        pv.host = Err(e.clone());
    }
    let clip = p.with_clip_rect(r.intersect(p.clip_rect()));
    match frame {
        Ok(f) => {
            let scale = r.width() / px.w.max(1.0);
            let to_screen = Affine::scale(scale, scale).then(&Affine::translate(r.left(), r.top()));
            for cmd in &f.cmds {
                paint_shape(&clip, &cmd.shape, &cmd.transform.then(&to_screen));
            }
            if animated {
                33
            } else {
                f.redraw_ms.map_or(1000, |ms| ms as u64).clamp(16, 1000)
            }
        }
        Err(e) => {
            clip.rect_filled(
                r,
                4.0,
                Color32::from_rgba_unmultiplied(0x60, 0x10, 0x10, 0xc0),
            );
            clip.rect_stroke(
                r,
                4.0,
                Stroke::new(1.5, Color32::from_rgb(0xff, 0x6b, 0x6b)),
                egui::StrokeKind::Inside,
            );
            let galley = clip.layout(
                format!("⚠ {e}"),
                FontId::proportional(11.0),
                Color32::WHITE,
                (r.width() - 8.0).max(10.0),
            );
            clip.galley(r.min + Vec2::splat(4.0), galley, Color32::WHITE);
            1000
        }
    }
}

fn pos(t: &Affine, x: f32, y: f32) -> Pos2 {
    let (x, y) = t.apply(x, y);
    Pos2::new(x, y)
}

fn paint_shape(p: &egui::Painter, shape: &Shape, t: &Affine) {
    let k = t.mean_scale();
    match shape {
        Shape::Rect { r, radius, paint } => {
            let (color, stroke) = split(paint, k);
            if t.is_axis_aligned() {
                let rect = Rect::from_two_pos(pos(t, r.x, r.y), pos(t, r.right(), r.bottom()));
                let rounding = radius * k;
                match stroke {
                    None => p.rect_filled(rect, rounding, color),
                    Some(s) => p.rect_stroke(rect, rounding, s, egui::StrokeKind::Middle),
                };
            } else {
                let pts = vec![
                    pos(t, r.x, r.y),
                    pos(t, r.right(), r.y),
                    pos(t, r.right(), r.bottom()),
                    pos(t, r.x, r.bottom()),
                ];
                p.add(match stroke {
                    None => EShape::convex_polygon(pts, color, Stroke::NONE),
                    Some(s) => EShape::closed_line(pts, s),
                });
            }
        }
        Shape::Circle { cx, cy, r, paint } => {
            let (color, stroke) = split(paint, k);
            let c = pos(t, *cx, *cy);
            match stroke {
                None => p.circle_filled(c, r * k, color),
                Some(s) => p.circle_stroke(c, r * k, s),
            };
        }
        Shape::Line {
            x1,
            y1,
            x2,
            y2,
            color,
            width,
        } => {
            p.line_segment(
                [pos(t, *x1, *y1), pos(t, *x2, *y2)],
                Stroke::new(width * k, to_color32(*color)),
            );
        }
        Shape::Path {
            points,
            closed,
            paint,
        } => {
            let pts: Vec<Pos2> = points.iter().map(|(x, y)| pos(t, *x, *y)).collect();
            let (color, stroke) = split(paint, k);
            p.add(match (stroke, closed) {
                (None, _) => EShape::convex_polygon(pts, color, Stroke::NONE),
                (Some(s), true) => EShape::closed_line(pts, s),
                (Some(s), false) => EShape::line(pts, s),
            });
        }
        Shape::Text {
            text,
            r,
            color,
            size,
            align,
            valign,
            ..
        } => {
            let (x, y) = (
                match align {
                    Align::Start => r.x,
                    Align::Center => r.x + r.w / 2.0,
                    Align::End => r.right(),
                },
                match valign {
                    Align::Start => r.y,
                    Align::Center => r.y + r.h / 2.0,
                    Align::End => r.bottom(),
                },
            );
            let anchor = Align2([egui_align(*align), egui_align(*valign)]);
            let bounds = Rect::from_two_pos(pos(t, r.x, r.y), pos(t, r.right(), r.bottom()));
            p.with_clip_rect(bounds.intersect(p.clip_rect())).text(
                pos(t, x, y),
                anchor,
                text,
                FontId::proportional((size * k).max(1.0)),
                to_color32(*color),
            );
        }
        Shape::Image { r, opacity, .. } => {
            // Images aren't decoded in the editor: show where they go.
            let rect = Rect::from_two_pos(pos(t, r.x, r.y), pos(t, r.right(), r.bottom()));
            p.rect_filled(rect, 2.0, Color32::from_white_alpha((40.0 * opacity) as u8));
            p.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "🖼",
                FontId::proportional((rect.height() * 0.4).clamp(6.0, 40.0)),
                Color32::from_white_alpha(120),
            );
        }
    }
}

fn egui_align(a: Align) -> egui::Align {
    match a {
        Align::Start => egui::Align::Min,
        Align::Center => egui::Align::Center,
        Align::End => egui::Align::Max,
    }
}

fn split(paint: &Paint, k: f32) -> (Color32, Option<Stroke>) {
    match paint {
        Paint::Fill(c) => (to_color32(*c), None),
        Paint::Stroke(c, w) => (to_color32(*c), Some(Stroke::new(w * k, to_color32(*c)))),
    }
}

/// Drop previews of widgets that no longer exist (or moved in the list).
pub fn prune(app: &mut SettingsApp) {
    let ids: Vec<Option<String>> = app
        .target()
        .widgets
        .iter()
        .map(|w| {
            if let Widget::Script(s) = w {
                Some(s.widget.clone())
            } else {
                None
            }
        })
        .collect();
    app.custom
        .previews
        .retain(|i, pv| ids.get(*i).and_then(|o| o.as_ref()) == Some(&pv.id));
}

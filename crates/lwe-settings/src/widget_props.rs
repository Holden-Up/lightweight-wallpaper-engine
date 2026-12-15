//! Property panels for the selected widget: position & size (shown under the
//! widget list) and each widget type's own options (shown beside it).

use crate::app::SettingsApp;
use crate::tabs::{ListAction, apply_list_action, color_button, hint};
use crate::theme;
use eframe::egui::{self, RichText, Vec2};
use lwe_common::config::{
    Anchor, ClockWidget, DateFormat, LaunchItem, LauncherWidget, NowPlayingWidget, PcStatsWidget,
    Placement, VisualizerWidget, VizColorMode, VizStyle, Widget,
};

pub fn placement_grid(ui: &mut egui::Ui, pl: &mut Placement) {
    egui::Grid::new("placement")
        .num_columns(2)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            ui.label("Anchor");
            egui::Grid::new("anchor")
                .spacing([2.0, 2.0])
                .show(ui, |ui| {
                    for (i, a) in Anchor::GRID.iter().enumerate() {
                        if ui
                            .selectable_label(pl.anchor == *a, a.arrow())
                            .on_hover_text(format!("{a:?}"))
                            .clicked()
                        {
                            // Keep the widget where it is on screen; just change what it's pinned to.
                            pl.re_anchor(*a);
                        }
                        if i % 3 == 2 {
                            ui.end_row();
                        }
                    }
                });
            ui.end_row();
            let pct = |ui: &mut egui::Ui,
                       label: &str,
                       v: &mut f64,
                       range: std::ops::RangeInclusive<f64>| {
                ui.label(label);
                let mut p = *v * 100.0;
                if ui
                    .add(
                        egui::DragValue::new(&mut p)
                            .range(range)
                            .speed(0.2)
                            .suffix(" %")
                            .max_decimals(1),
                    )
                    .changed()
                {
                    *v = p / 100.0;
                }
                ui.end_row();
            };
            pct(ui, "Offset X", &mut pl.x, -100.0..=100.0);
            pct(ui, "Offset Y", &mut pl.y, -100.0..=100.0);
            pct(ui, "Width", &mut pl.width, 2.0..=100.0);
            pct(ui, "Height", &mut pl.height, 2.0..=100.0);
        });
    ui.add_space(8.0);
}

fn font_combo(
    ui: &mut egui::Ui,
    id: &str,
    font: &mut String,
    fonts: &[String],
    filter: &mut String,
) {
    let items = fonts.iter().map(|f| (f.as_str(), f.as_str()));
    theme::search_combo(ui, id, 240.0, font, filter, items);
}

pub fn widget_properties(app: &mut SettingsApp, ui: &mut egui::Ui, index: usize) {
    if index >= app.target().widgets.len() {
        app.selected_widget = None;
        return;
    }
    // The launcher editor needs `app` (icons, installed apps): edit a copy.
    if let Widget::Launcher(l) = &app.target().widgets[index] {
        let mut copy = l.clone();
        launcher_properties(app, ui, &mut copy);
        if let Widget::Launcher(l) = &mut app.target_mut().widgets[index]
            && *l != copy
        {
            *l = copy;
        }
        return;
    }
    // So does a custom widget's (its manifest, its preview's errors).
    if let Widget::Script(s) = &app.target().widgets[index] {
        let mut copy = s.clone();
        crate::custom::properties(app, ui, &mut copy);
        if let Widget::Script(s) = &mut app.target_mut().widgets[index]
            && *s != copy
        {
            *s = copy;
        }
        return;
    }
    // Lookups borrow `app`, so fetch them before borrowing the widget.
    let fonts = app.fonts().to_vec();
    let zones: Vec<(String, String)> = app
        .zones()
        .iter()
        .map(|z| (z.key.clone(), z.display.clone()))
        .collect();
    let drives = app.drives().to_vec();
    let mut font_filter = std::mem::take(&mut app.font_filter);
    let mut zone_filter = std::mem::take(&mut app.zone_filter);
    match &mut app.target_mut().widgets[index] {
        Widget::Clock(c) => {
            clock_properties(ui, c, &fonts, &zones, &mut font_filter, &mut zone_filter)
        }
        Widget::NowPlaying(n) => now_playing_properties(ui, n, &fonts, &mut font_filter),
        Widget::Visualizer(v) => visualizer_properties(ui, v),
        Widget::PcStats(s) => pc_stats_properties(ui, s, &fonts, &drives, &mut font_filter),
        Widget::Launcher(_) | Widget::Script(_) => {}
    }
    app.font_filter = font_filter;
    app.zone_filter = zone_filter;
}

fn clock_properties(
    ui: &mut egui::Ui,
    c: &mut ClockWidget,
    fonts: &[String],
    zones: &[(String, String)],
    font_filter: &mut String,
    zone_filter: &mut String,
) {
    ui.label(RichText::new("Clock").strong());
    egui::Grid::new("clock")
        .num_columns(2)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            ui.label("Format");
            ui.horizontal(|ui| {
                ui.selectable_value(&mut c.hour24, true, "24-hour");
                ui.selectable_value(&mut c.hour24, false, "12-hour");
            });
            ui.end_row();
            ui.label("Seconds");
            ui.checkbox(&mut c.show_seconds, "Show seconds")
                .on_hover_text("Off: redraws once a minute instead of every second");
            ui.end_row();
            ui.label("Date");
            ui.horizontal(|ui| {
                ui.checkbox(&mut c.show_date, "");
                ui.add_enabled_ui(c.show_date, |ui| {
                    let sample = lwe_common::sys::local_now();
                    egui::ComboBox::from_id_salt("datefmt")
                        .selected_text(sample.date_text(c.date_format))
                        .show_ui(ui, |ui| {
                            for f in DateFormat::ALL {
                                ui.selectable_value(&mut c.date_format, f, sample.date_text(f));
                            }
                        });
                });
            });
            ui.end_row();
            ui.label("Label");
            ui.add(
                egui::TextEdit::singleline(&mut c.label)
                    .hint_text("optional, e.g. Tokyo")
                    .desired_width(200.0),
            );
            ui.end_row();
            ui.label("Time zone");
            let local = ("", "Local time");
            let items =
                std::iter::once(local).chain(zones.iter().map(|(k, d)| (k.as_str(), d.as_str())));
            theme::search_combo(ui, "tz", 300.0, &mut c.time_zone, zone_filter, items);
            ui.end_row();
            ui.label("Font");
            font_combo(ui, "font", &mut c.font, fonts, font_filter);
            ui.end_row();
            ui.label("Weight");
            ui.add(egui::Slider::new(&mut c.weight, 100..=900).step_by(100.0));
            ui.end_row();
            ui.label("Color");
            color_button(ui, &mut c.color);
            ui.end_row();
            ui.label("Opacity");
            ui.add(egui::Slider::new(&mut c.opacity, 0.0..=1.0).fixed_decimals(2));
            ui.end_row();
            ui.label("Shadow");
            ui.checkbox(&mut c.shadow, "Drop shadow")
                .on_hover_text("Keeps text readable on bright wallpapers");
            ui.end_row();
        });
}

fn now_playing_properties(
    ui: &mut egui::Ui,
    n: &mut NowPlayingWidget,
    fonts: &[String],
    font_filter: &mut String,
) {
    ui.label(RichText::new("Now Playing").strong());
    hint(
        ui,
        "Shows any app that reports to Windows' media controls (Spotify, browsers, …). Hidden while nothing plays.",
    );
    egui::Grid::new("np")
        .num_columns(2)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            ui.label("Show");
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut n.show_art, "Album art");
                ui.checkbox(&mut n.show_source, "Source app");
                ui.checkbox(&mut n.show_progress, "Progress");
                ui.checkbox(&mut n.show_controls, "Buttons");
            });
            ui.end_row();
            ui.label("Preferred app");
            ui.add(
                egui::TextEdit::singleline(&mut n.preferred_app)
                    .hint_text("optional, e.g. Spotify")
                    .desired_width(200.0),
            )
            .on_hover_text(
                "Follow this app whenever it has a media session; otherwise Windows' current one",
            );
            ui.end_row();
            ui.label("Font");
            font_combo(ui, "np_font", &mut n.font, fonts, font_filter);
            ui.end_row();
            ui.label("Text / accent");
            ui.horizontal(|ui| {
                color_button(ui, &mut n.color);
                color_button(ui, &mut n.accent);
            });
            ui.end_row();
            ui.label("Card");
            ui.horizontal(|ui| {
                ui.checkbox(&mut n.card, "");
                if n.card {
                    color_button(ui, &mut n.card_color);
                }
            });
            ui.end_row();
            ui.label("Opacity");
            ui.add(egui::Slider::new(&mut n.opacity, 0.0..=1.0).fixed_decimals(2));
            ui.end_row();
            ui.label("Shadow");
            ui.checkbox(&mut n.shadow, "Text shadow");
            ui.end_row();
        });
}

fn pc_stats_properties(
    ui: &mut egui::Ui,
    s: &mut PcStatsWidget,
    fonts: &[String],
    drives: &[char],
    font_filter: &mut String,
) {
    ui.label(RichText::new("PC stats").strong());
    hint(
        ui,
        "Read only while the widget is visible. The preview shows sample numbers.",
    );
    egui::Grid::new("pc_stats")
        .num_columns(2)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            ui.label("Show");
            ui.vertical(|ui| {
                ui.checkbox(&mut s.show_cpu, "CPU");
                ui.checkbox(&mut s.show_memory, "Memory");
                ui.checkbox(&mut s.show_disk_space, "Disk space");
                ui.checkbox(&mut s.show_disk_activity, "Disk activity (read / write)");
                ui.checkbox(&mut s.show_network, "Network (download / upload)");
            });
            ui.end_row();
            ui.label("Drive");
            ui.add_enabled_ui(s.show_disk_space || s.show_disk_activity, |ui| {
                egui::ComboBox::from_id_salt("drive")
                    .selected_text(&s.drive)
                    .show_ui(ui, |ui| {
                        for d in drives {
                            let d = format!("{d}:");
                            ui.selectable_value(&mut s.drive, d.clone(), d);
                        }
                    });
            });
            ui.end_row();
            ui.label("Update every");
            ui.add(egui::Slider::new(&mut s.update_secs, 1..=60).suffix(" s"));
            ui.end_row();
            ui.label("Bars");
            ui.checkbox(&mut s.show_bars, "Usage bars");
            ui.end_row();
            ui.label("Font");
            font_combo(ui, "stats_font", &mut s.font, fonts, font_filter);
            ui.end_row();
            ui.label("Text / accent");
            ui.horizontal(|ui| {
                color_button(ui, &mut s.color);
                color_button(ui, &mut s.accent);
            });
            ui.end_row();
            ui.label("Card");
            ui.horizontal(|ui| {
                ui.checkbox(&mut s.card, "");
                if s.card {
                    color_button(ui, &mut s.card_color);
                }
            });
            ui.end_row();
            ui.label("Opacity");
            ui.add(egui::Slider::new(&mut s.opacity, 0.0..=1.0).fixed_decimals(2));
            ui.end_row();
            ui.label("Shadow");
            ui.checkbox(&mut s.shadow, "Text shadow");
            ui.end_row();
        });
}

fn visualizer_properties(ui: &mut egui::Ui, v: &mut VisualizerWidget) {
    ui.label(RichText::new("Visualizer").strong());
    hint(
        ui,
        "Reacts to the Now Playing app's audio (all system audio if that can't be isolated). Still when silent.",
    );
    egui::Grid::new("viz")
        .num_columns(2)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            ui.label("Style");
            ui.horizontal_wrapped(|ui| {
                for s in VizStyle::ALL {
                    ui.selectable_value(&mut v.style, s, s.label());
                }
            });
            ui.end_row();
            if matches!(v.style, VizStyle::Bars | VizStyle::Ring) {
                ui.label("Bars");
                ui.add(egui::Slider::new(&mut v.bars, 4..=128));
                ui.end_row();
            }
            if matches!(v.style, VizStyle::Bars | VizStyle::Wave) {
                ui.label("Mirror");
                ui.checkbox(&mut v.mirror, "Centre line");
                ui.end_row();
            }
            ui.label("Thickness");
            ui.add(egui::Slider::new(&mut v.thickness, 0.1..=1.0).fixed_decimals(2));
            ui.end_row();
            if v.style == VizStyle::Bars {
                ui.label("Rounded");
                ui.checkbox(&mut v.rounded, "");
                ui.end_row();
            }
            ui.label("Smoothing");
            ui.add(egui::Slider::new(&mut v.smoothing, 0.0..=0.95).fixed_decimals(2));
            ui.end_row();
            ui.label("Sensitivity");
            ui.add(
                egui::Slider::new(&mut v.sensitivity, 0.2..=4.0)
                    .logarithmic(true)
                    .fixed_decimals(2),
            );
            ui.end_row();
            ui.label("Colours");
            ui.horizontal(|ui| {
                ui.selectable_value(&mut v.color_mode, VizColorMode::Solid, "Solid");
                ui.selectable_value(&mut v.color_mode, VizColorMode::Gradient, "Gradient");
                ui.selectable_value(&mut v.color_mode, VizColorMode::AlbumArt, "Album art");
            });
            ui.end_row();
            ui.label(if v.color_mode == VizColorMode::AlbumArt {
                "Fallback"
            } else {
                ""
            });
            ui.horizontal(|ui| {
                color_button(ui, &mut v.color);
                if v.color_mode != VizColorMode::Solid {
                    color_button(ui, &mut v.color2);
                }
            });
            ui.end_row();
            ui.label("Opacity");
            ui.add(egui::Slider::new(&mut v.opacity, 0.0..=1.0).fixed_decimals(2));
            ui.end_row();
        });
}

fn launcher_properties(app: &mut SettingsApp, ui: &mut egui::Ui, l: &mut LauncherWidget) {
    ui.label(RichText::new("App launcher").strong());
    hint(
        ui,
        "Click an icon on the desktop to open the app on this monitor.",
    );
    egui::Grid::new("launcher")
        .num_columns(2)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            ui.label("Labels");
            ui.horizontal(|ui| {
                ui.checkbox(&mut l.show_labels, "");
                if l.show_labels {
                    color_button(ui, &mut l.label_color);
                }
            });
            ui.end_row();
            ui.label("Columns");
            ui.horizontal(|ui| {
                let mut auto = l.columns == 0;
                if ui.checkbox(&mut auto, "Auto").changed() {
                    l.columns = if auto { 0 } else { 2 };
                }
                if !auto {
                    ui.add(egui::Slider::new(&mut l.columns, 1..=12));
                }
            });
            ui.end_row();
            ui.label("Card");
            ui.horizontal(|ui| {
                ui.checkbox(&mut l.card, "");
                if l.card {
                    color_button(ui, &mut l.card_color);
                }
            });
            ui.end_row();
        });

    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Apps").strong());
        if ui.button("Browse .exe / shortcut…").clicked()
            && let Some(p) = rfd::FileDialog::new()
                .add_filter("Programs & shortcuts", &["exe", "lnk", "url"])
                .pick_file()
        {
            let name = p
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            l.items.push(LaunchItem {
                name,
                target: p.display().to_string(),
            });
        }
    });
    // Current items: icon, name (editable), reorder, remove.
    let ctx = ui.ctx().clone();
    let mut action: Option<(usize, ListAction)> = None;
    let count = l.items.len();
    if count == 0 {
        hint(ui, "No apps yet.");
    } else {
        theme::list(ui, |ui| {
            for (i, item) in l.items.iter_mut().enumerate() {
                theme::list_row(ui, i, false, 30.0, |ui| {
                    if let Some(tex) = app.icon_texture(&ctx, &item.target) {
                        ui.image((tex, Vec2::splat(20.0)));
                    }
                    ui.add(
                        egui::TextEdit::singleline(&mut item.name)
                            .background_color(theme::CARD)
                            .desired_width(150.0),
                    )
                    .on_hover_text(&item.target);
                    if ui
                        .add_enabled(i > 0, egui::Button::new("▲").small())
                        .clicked()
                    {
                        action = Some((i, ListAction::Up));
                    }
                    if ui
                        .add_enabled(i + 1 < count, egui::Button::new("▼").small())
                        .clicked()
                    {
                        action = Some((i, ListAction::Down));
                    }
                    if ui.small_button("🗑").clicked() {
                        action = Some((i, ListAction::Delete));
                    }
                });
            }
        });
    }
    if let Some((i, what)) = action {
        apply_list_action(&mut l.items, i, what, |_| {});
    }

    // Installed-apps picker (the Start menu's list), with search.
    ui.add_space(6.0);
    egui::CollapsingHeader::new("Add installed apps").show(ui, |ui| {
        ui.add(
            egui::TextEdit::singleline(&mut app.app_filter)
                .hint_text("Search apps…")
                .desired_width(240.0),
        );
        let filter = app.app_filter.to_lowercase();
        // The list is shared (Rc), and only indices are filtered: no copying per frame.
        let all = app.installed_apps();
        let shown: Vec<usize> = (0..all.len())
            .filter(|&i| filter.is_empty() || all[i].name.to_lowercase().contains(&filter))
            .collect();
        theme::list(ui, |ui| {
            egui::ScrollArea::vertical()
                .max_height(360.0)
                .id_salt("apps")
                .show_rows(ui, 28.0, shown.len(), |ui, rows| {
                    for n in rows {
                        let a = &all[shown[n]];
                        let added = l.items.iter().any(|i| i.target == a.target);
                        let mut add = false;
                        let row = theme::list_row(ui, n, false, 28.0, |ui| {
                            if let Some(tex) = app.icon_texture(&ctx, &a.target) {
                                ui.image((tex, Vec2::splat(20.0)));
                            }
                            let text = if added { "✓" } else { "+" };
                            let button = egui::Button::new(text).small();
                            add = ui.add_enabled(!added, button).clicked();
                            theme::row_text(ui, &a.name);
                        });
                        if !added && (add || row.clicked()) {
                            l.items.push(LaunchItem {
                                name: a.name.clone(),
                                target: a.target.clone(),
                            });
                        }
                    }
                });
        });
    });
}

//! The settings UI: top bar, monitor list and the four tabs.

use crate::app::{Selection, SettingsApp, Status, Tab};
use crate::preview;
use eframe::egui::{self, Color32, RichText};
use lwe_common::config::{
    Background, BackgroundKind, ClockWidget, Color, Fit, LauncherWidget, NowPlayingWidget,
    Placement, VisualizerWidget, Widget,
};
use lwe_common::images::{IMAGE_EXTENSIONS, list_images};

pub const ACCENT: Color32 = Color32::from_rgb(0x2e, 0xe6, 0xc8);
const MUTED: Color32 = Color32::from_rgb(0x9a, 0xa0, 0xb4);

pub fn to_color32(c: Color) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r, c.g, c.b, c.a)
}

pub fn from_color32(c: Color32) -> Color {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    Color { r, g, b, a }
}

/// Colour picker bound to a config colour.
pub fn color_button(ui: &mut egui::Ui, color: &mut Color) {
    let mut c = to_color32(*color);
    if ui.color_edit_button_srgba(&mut c).changed() {
        *color = from_color32(c);
    }
}

pub fn hint(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).small().color(MUTED));
}

// ------------------------------------------------------------------ top bar

pub fn top_bar(app: &mut SettingsApp, ui: &mut egui::Ui) {
    egui::Panel::top("top").show(ui, |ui| {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("LWE").strong().color(ACCENT).size(18.0));
            ui.label(RichText::new("Lightweight Wallpaper Engine").size(16.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let can_revert = app.cfg != app.original;
                if ui
                    .add_enabled(can_revert, egui::Button::new("↺ Revert"))
                    .on_hover_text("Undo every change made since this window opened")
                    .clicked()
                {
                    app.revert();
                }
                match &app.status {
                    _ if app.load_error.is_some() => ui.label(
                        RichText::new("⚠ Not saving: config.toml has errors")
                            .color(Color32::LIGHT_RED),
                    ),
                    Status::Saved => {
                        ui.label(RichText::new("✓ Saved — applied live").color(ACCENT))
                    }
                    Status::Pending => ui.label(RichText::new("Saving…").color(MUTED)),
                    Status::Error(e) => {
                        ui.label(RichText::new(format!("⚠ {e}")).color(Color32::LIGHT_RED))
                    }
                };
                ui.separator();
                if app.engine_running() {
                    ui.label(RichText::new("● Engine running").color(ACCENT));
                } else {
                    if ui.button("Start engine").clicked() {
                        app.start_engine();
                    }
                    ui.label(RichText::new("● Engine not running").color(Color32::LIGHT_RED));
                }
            });
        });
        if let Some(err) = app.load_error.clone() {
            ui.add_space(4.0);
            egui::Frame::new()
                .fill(Color32::from_rgb(0x5a, 0x1e, 0x1e))
                .inner_margin(8.0)
                .corner_radius(4.0)
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(
                            "Your config.toml couldn't be loaded, so it won't be touched:",
                        )
                        .strong(),
                    );
                    ui.label(&err);
                    ui.horizontal(|ui| {
                        if ui.button("Open config.toml").clicked()
                            && let Some(p) = &app.path
                        {
                            let _ = std::process::Command::new("notepad").arg(p).spawn();
                        }
                        if ui
                            .button("Replace it with these settings")
                            .on_hover_text("Overwrites the file with the settings shown here")
                            .clicked()
                        {
                            app.discard_broken_file();
                        }
                    });
                });
        }
        ui.add_space(4.0);
    });
}

// ------------------------------------------------------------------ monitor list

pub fn monitor_list(app: &mut SettingsApp, ui: &mut egui::Ui) {
    ui.add_space(6.0);
    ui.heading("Monitors");
    hint(ui, "Click a screen to configure it.");
    ui.add_space(4.0);
    preview::monitor_map(app, ui);
    ui.add_space(8.0);

    for i in 0..app.monitors.len() {
        let m = &app.monitors[i];
        let custom = app.cfg.monitors.contains_key(&m.id);
        let label = format!("{}{}", m.name, if m.primary { "  (primary)" } else { "" });
        let sub = if custom {
            "own settings"
        } else {
            "uses defaults"
        };
        let selected = app.selection == Selection::Monitor(i);
        let resp = ui.selectable_label(
            selected,
            format!(
                "🖵  {label}\n      {}×{} · {sub}",
                m.bounds.width(),
                m.bounds.height()
            ),
        );
        if resp.clicked() {
            app.selection = Selection::Monitor(i);
            app.selected_widget = None;
        }
    }
    ui.separator();
    if ui
        .selectable_label(
            app.selection == Selection::Default,
            "⚙  Default settings\n      for monitors without their own",
        )
        .clicked()
    {
        app.selection = Selection::Default;
        app.selected_widget = None;
    }

    // Monitors configured earlier but not connected now.
    let connected: Vec<&str> = app.monitors.iter().map(|m| m.id.as_str()).collect();
    let orphans: Vec<(String, String)> = app
        .cfg
        .monitors
        .iter()
        .filter(|(id, _)| !connected.contains(&id.as_str()))
        .map(|(id, m)| (id.clone(), m.name.clone()))
        .collect();
    if !orphans.is_empty() {
        ui.add_space(8.0);
        ui.label(RichText::new("Not connected").strong());
        for (id, name) in orphans {
            ui.horizontal(|ui| {
                ui.label(if name.is_empty() {
                    "Unknown monitor".to_string()
                } else {
                    name
                });
                if ui.small_button("Forget").on_hover_text(&id).clicked() {
                    app.cfg.monitors.remove(&id);
                }
            });
        }
    }
}

// ------------------------------------------------------------------ central area

pub fn central(app: &mut SettingsApp, ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        for (tab, label) in [
            (Tab::Background, "🖼  Background"),
            (Tab::Widgets, "🕒  Widgets"),
            (Tab::Performance, "⚡  Performance"),
            (Tab::General, "⚙  General"),
        ] {
            ui.selectable_value(&mut app.tab, tab, RichText::new(label).size(15.0));
        }
    });
    ui.separator();

    if matches!(app.tab, Tab::Background | Tab::Widgets) {
        selection_banner(app, ui);
    }
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| match app.tab {
            Tab::Background => background_tab(app, ui),
            Tab::Widgets => widgets_tab(app, ui),
            Tab::Performance => performance_tab(app, ui),
            Tab::General => general_tab(app, ui),
        });
}

/// Explains what the current selection's edits affect, with customize/reset actions.
fn selection_banner(app: &mut SettingsApp, ui: &mut egui::Ui) {
    let Some(m) = app.selected_monitor().cloned() else {
        hint(
            ui,
            "Editing the defaults, used by every monitor without its own settings.",
        );
        ui.add_space(4.0);
        return;
    };
    ui.horizontal(|ui| {
        ui.label(RichText::new(&m.name).strong().size(16.0));
        if app.selection_is_custom() {
            ui.label(RichText::new("has its own settings").color(ACCENT));
            if ui
                .button("Use defaults instead")
                .on_hover_text("Delete this monitor's own settings")
                .clicked()
            {
                app.reset_selected_to_default();
            }
        } else {
            ui.label(
                RichText::new("uses the default settings — edits here change the defaults")
                    .color(MUTED),
            );
            if ui
                .button("Customize this monitor")
                .on_hover_text("Give this monitor its own settings, starting from the defaults")
                .clicked()
            {
                app.customize_selected();
            }
        }
    });
    ui.add_space(4.0);
}

// ------------------------------------------------------------------ background

fn background_tab(app: &mut SettingsApp, ui: &mut egui::Ui) {
    if app.cfg.general.same_background_for_all {
        ui.horizontal(|ui| {
            ui.label(RichText::new("All monitors share one background").color(ACCENT));
            hint(ui, "(General → Same background on all monitors). Editing it here changes every monitor.");
        });
    }
    let bg = app.background_mut();

    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label("Type");
        for kind in BackgroundKind::ALL {
            if ui
                .selectable_label(bg.kind() == kind, kind.label())
                .clicked()
                && bg.kind() != kind
            {
                *bg = bg.with_kind(kind);
            }
        }
    });
    ui.add_space(8.0);

    egui::Grid::new("bg").num_columns(2).spacing([16.0, 10.0]).show(ui, |ui| match bg {
        Background::Overlay => {
            ui.label("");
            hint(ui, "Transparent: your normal Windows wallpaper shows, with widgets on top.\nSlideshows, Spotlight and per-monitor wallpapers keep working.");
            ui.end_row();
        }
        Background::Color { color } => {
            ui.label("Color");
            color_button(ui, color);
            ui.end_row();
        }
        Background::Gradient { from, to, angle } => {
            ui.label("From");
            color_button(ui, from);
            ui.end_row();
            ui.label("To");
            color_button(ui, to);
            ui.end_row();
            ui.label("Direction");
            ui.add(egui::Slider::new(angle, 0.0..=359.0).suffix("°").integer());
            ui.end_row();
            ui.label("");
            hint(ui, "180° = top to bottom, 90° = left to right");
            ui.end_row();
        }
        Background::Image { path, fit } => {
            ui.label("Image");
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(path).desired_width(420.0).hint_text("C:\\Pictures\\wallpaper.jpg"));
                if ui.button("Browse…").clicked()
                    && let Some(p) = rfd::FileDialog::new().add_filter("Images", &IMAGE_EXTENSIONS).pick_file() {
                        *path = p.display().to_string();
                    }
            });
            ui.end_row();
            fit_row(ui, fit);
            if !path.is_empty() && !std::path::Path::new(path.as_str()).exists() {
                ui.label("");
                ui.label(RichText::new("⚠ File not found").color(Color32::LIGHT_RED));
                ui.end_row();
            }
        }
        Background::Slideshow { folder, interval_secs, shuffle, fit } => {
            ui.label("Folder");
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(folder).desired_width(420.0).hint_text("C:\\Pictures\\Wallpapers"));
                if ui.button("Browse…").clicked()
                    && let Some(p) = rfd::FileDialog::new().pick_folder() {
                        *folder = p.display().to_string();
                    }
            });
            ui.end_row();
            ui.label("Change every");
            let mut minutes = *interval_secs as f64 / 60.0;
            if ui.add(egui::Slider::new(&mut minutes, 0.5..=1440.0).logarithmic(true).suffix(" min").max_decimals(1)).changed() {
                *interval_secs = (minutes * 60.0).round() as u32;
            }
            ui.end_row();
            ui.label("Order");
            ui.checkbox(shuffle, "Shuffle");
            ui.end_row();
            fit_row(ui, fit);
            if !folder.is_empty() {
                ui.label("");
                match list_images(folder) {
                    Some(files) => hint(ui, &format!("{} image(s) in this folder", files.len())),
                    None => {
                        ui.label(RichText::new("⚠ Folder not found").color(Color32::LIGHT_RED));
                    }
                }
                ui.end_row();
            }
        }
    });
}

fn fit_row(ui: &mut egui::Ui, fit: &mut Fit) {
    ui.label("Fit");
    ui.horizontal(|ui| {
        for f in Fit::ALL {
            ui.selectable_value(fit, f, f.label());
        }
    });
    ui.end_row();
}

// ------------------------------------------------------------------ widgets

fn widgets_tab(app: &mut SettingsApp, ui: &mut egui::Ui) {
    editor_toolbar(app, ui);
    preview::widget_canvas(app, ui);
    ui.add_space(8.0);

    // Left: the widget list with the selected widget's position & size under
    // it. Right: that widget's own options.
    ui.columns(2, |cols| {
        widget_list(app, &mut cols[0]);
        match app
            .selected_widget
            .filter(|i| *i < app.target().widgets.len())
        {
            Some(i) => {
                cols[0].add_space(10.0);
                crate::widget_props::placement_grid(
                    &mut cols[0],
                    app.target_mut().widgets[i].placement_mut(),
                );
                crate::widget_props::widget_properties(app, &mut cols[1], i);
            }
            None => hint(&mut cols[1], "Select a widget to edit it."),
        }
    });
}

fn editor_toolbar(app: &mut SettingsApp, ui: &mut egui::Ui) {
    let e = &mut app.cfg.editor;
    ui.horizontal(|ui| {
        ui.checkbox(&mut e.show_rulers, "Rulers");
        ui.checkbox(&mut e.smart_guides, "Smart guides")
            .on_hover_text("Snap to monitor edges/centre and other widgets");
        ui.checkbox(&mut e.grid, "Grid");
        if e.grid {
            let mut pct = e.grid_size * 100.0;
            if ui
                .add(
                    egui::DragValue::new(&mut pct)
                        .range(1.0..=25.0)
                        .speed(0.1)
                        .suffix(" %")
                        .max_decimals(1),
                )
                .changed()
            {
                e.grid_size = pct / 100.0;
            }
        }
        ui.separator();
        hint(
            ui,
            "Drag to move · corner to resize · Alt: no snapping · arrows nudge (Shift ×10)",
        );
    });
}

/// A button press in a list (widgets, launcher apps), applied after the list is drawn.
#[derive(Clone, Copy)]
pub enum ListAction {
    Up,
    Down,
    Duplicate,
    Delete,
}

/// Apply `action` to item `i`; returns the index to select afterwards.
/// `on_duplicate` adjusts the copy.
pub fn apply_list_action<T: Clone>(
    items: &mut Vec<T>,
    i: usize,
    action: ListAction,
    on_duplicate: impl FnOnce(&mut T),
) -> Option<usize> {
    if i >= items.len() {
        return None;
    }
    match action {
        ListAction::Up if i > 0 => {
            items.swap(i, i - 1);
            Some(i - 1)
        }
        ListAction::Down if i + 1 < items.len() => {
            items.swap(i, i + 1);
            Some(i + 1)
        }
        ListAction::Up | ListAction::Down => Some(i),
        ListAction::Duplicate => {
            let mut copy = items[i].clone();
            on_duplicate(&mut copy);
            items.insert(i + 1, copy);
            Some(i + 1)
        }
        ListAction::Delete => {
            items.remove(i);
            None
        }
    }
}

fn widget_list(app: &mut SettingsApp, ui: &mut egui::Ui) {
    ui.label(RichText::new("Widgets").strong());
    ui.horizontal_wrapped(|ui| {
        let added = [
            (
                "+ Clock",
                Widget::Clock(ClockWidget {
                    placement: Placement {
                        width: 0.35,
                        height: 0.15,
                        ..Placement::default()
                    },
                    ..Default::default()
                }),
            ),
            (
                "+ Now Playing",
                Widget::NowPlaying(NowPlayingWidget::default()),
            ),
            (
                "+ Visualizer",
                Widget::Visualizer(VisualizerWidget::default()),
            ),
            (
                "+ App launcher",
                Widget::Launcher(LauncherWidget::default()),
            ),
        ]
        .into_iter()
        .find_map(|(label, w)| ui.button(label).clicked().then_some(w));
        let added = added.or_else(|| crate::custom::add_menu(app, ui));
        if let Some(mut w) = added {
            let widgets = &mut app.target_mut().widgets;
            // Offset new widgets so they don't land exactly on top of an existing one.
            let pl = w.placement_mut();
            pl.y = (pl.y + 0.03 * widgets.len() as f64).clamp(-1.0, 1.0);
            widgets.push(w);
            app.selected_widget = Some(widgets.len() - 1);
        }
    });
    let count = app.target().widgets.len();
    if count == 0 {
        hint(ui, "No widgets on this monitor.");
    }
    let mut action: Option<(usize, ListAction)> = None;
    // Many widgets: the list scrolls instead of pushing everything down.
    egui::ScrollArea::vertical()
        .id_salt("widget_list")
        .max_height(180.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for i in 0..count {
                let title = match &app.target().widgets[i] {
                    Widget::Script(s) => {
                        let s = s.clone();
                        app.custom.title(&s)
                    }
                    w => w.title(),
                };
                ui.horizontal(|ui| {
                    let selected = app.selected_widget == Some(i);
                    let row = ui.selectable_label(selected, format!("{}. {title}", i + 1));
                    if row.clicked() {
                        app.selected_widget = Some(i);
                    }
                    // Bring a newly selected widget (e.g. clicked in the
                    // preview) into view; leave manual scrolling alone after.
                    if selected && app.list_scrolled_to != Some(i) {
                        row.scroll_to_me(None);
                        app.list_scrolled_to = Some(i);
                    }
                    if ui
                        .add_enabled(i > 0, egui::Button::new("▲").small())
                        .on_hover_text("Draw earlier (behind)")
                        .clicked()
                    {
                        action = Some((i, ListAction::Up));
                    }
                    if ui
                        .add_enabled(i + 1 < count, egui::Button::new("▼").small())
                        .on_hover_text("Draw later (in front)")
                        .clicked()
                    {
                        action = Some((i, ListAction::Down));
                    }
                    if ui.small_button("⧉").on_hover_text("Duplicate").clicked() {
                        action = Some((i, ListAction::Duplicate));
                    }
                    if ui.small_button("🗑").on_hover_text("Delete").clicked() {
                        action = Some((i, ListAction::Delete));
                    }
                });
            }
        });
    if let Some((i, what)) = action {
        let widgets = &mut app.target_mut().widgets;
        app.selected_widget = apply_list_action(widgets, i, what, |copy| {
            let pl = copy.placement_mut();
            pl.y = (pl.y + 0.03).min(1.0); // offset the copy so it's visible
        });
    }
}

// ------------------------------------------------------------------ performance & general

fn performance_tab(app: &mut SettingsApp, ui: &mut egui::Ui) {
    let p = &mut app.cfg.performance;
    ui.add_space(6.0);
    egui::Grid::new("perf").num_columns(2).spacing([16.0, 10.0]).show(ui, |ui| {
        ui.label("Max frame rate");
        ui.add(egui::Slider::new(&mut p.max_fps, 1..=240).suffix(" fps"));
        ui.end_row();
        ui.label("On battery");
        ui.add(egui::Slider::new(&mut p.battery_fps, 1..=240).suffix(" fps"));
        ui.end_row();
        ui.label("");
        hint(ui, "Caps how often a monitor may redraw. Clocks and slideshows only redraw when they change\n(once a second at most), so these matter for animated content.");
        ui.end_row();
        ui.label("Pause when covered");
        ui.checkbox(&mut p.pause_when_covered, "Stop drawing a monitor while windows hide it");
        ui.end_row();
        ui.label("Covered means");
        ui.add_enabled(
            p.pause_when_covered,
            egui::Slider::new(&mut p.cover_threshold, 0.5..=1.0).custom_formatter(|v, _| format!("{:.0}% hidden", v * 100.0)),
        );
        ui.end_row();
        ui.label("Battery");
        ui.checkbox(&mut p.pause_on_battery, "Pause everything while on battery");
        ui.end_row();
    });
    ui.add_space(12.0);
    hint(
        ui,
        "Always paused: when the screen is locked or the display is off.",
    );
}

fn general_tab(app: &mut SettingsApp, ui: &mut egui::Ui) {
    ui.add_space(6.0);
    let g = &mut app.cfg.general;
    ui.checkbox(
        &mut g.start_with_windows,
        "Start Lightweight Wallpaper Engine when I sign in",
    );
    ui.checkbox(
        &mut g.same_background_for_all,
        "Same background on all monitors (widgets stay per monitor)",
    );
    ui.add_space(16.0);
    ui.label(RichText::new("Config file").strong());
    if let Some(path) = app.path.clone() {
        ui.label(RichText::new(path.display().to_string()).monospace());
        hint(
            ui,
            "You can also edit it by hand; the wallpaper reloads it live. Saving from this window\nrewrites the file, so comments you add by hand are not kept.",
        );
        ui.horizontal(|ui| {
            if ui.button("Open folder").clicked()
                && let Some(dir) = path.parent()
            {
                let _ = std::process::Command::new("explorer").arg(dir).spawn();
            }
            if ui.button("Open in Notepad").clicked() {
                let _ = std::process::Command::new("notepad").arg(&path).spawn();
            }
        });
    }
    ui.add_space(16.0);
    ui.label(RichText::new("Reset").strong());
    if ui
        .button("Reset everything to defaults")
        .on_hover_text("Removes all monitor-specific settings too")
        .clicked()
    {
        app.cfg = lwe_common::config::Config::default();
        app.selected_widget = None;
    }
}

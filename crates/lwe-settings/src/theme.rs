//! The window's look: three clearly different shades (panel, card, list), so
//! lists, menus and drop-downs stand out from what's around them.

use eframe::egui::{self, Color32, Frame, Margin, Response, RichText, Sense, Stroke, Vec2};

pub const ACCENT: Color32 = Color32::from_rgb(0x2e, 0xe6, 0xc8);
pub const MUTED: Color32 = Color32::from_rgb(0x9a, 0xa0, 0xb4);
const PANEL: Color32 = Color32::from_rgb(0x20, 0x23, 0x2d);
pub const CARD: Color32 = Color32::from_rgb(0x29, 0x2d, 0x39);
/// Lists, menus and drop-downs.
const LIST: Color32 = Color32::from_rgb(0x0f, 0x11, 0x17);
const LIST_STRIPE: Color32 = Color32::from_rgb(0x17, 0x1a, 0x22);
const LIST_HOVER: Color32 = Color32::from_rgb(0x26, 0x2c, 0x3a);
const SELECTED: Color32 = Color32::from_rgb(0x15, 0x5a, 0x58);
const BORDER: Color32 = Color32::from_rgb(0x3f, 0x46, 0x58);

pub fn apply(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = PANEL;
    // Menus, drop-downs and dialogs.
    v.window_fill = LIST;
    v.window_stroke = Stroke::new(1.0, Color32::from_rgb(0x5a, 0x63, 0x7a));
    // Text boxes, slider rails.
    v.extreme_bg_color = LIST;
    v.faint_bg_color = LIST_STRIPE;
    v.selection.bg_fill = SELECTED;
    v.selection.stroke = Stroke::new(1.0, Color32::WHITE);
    v.slider_trailing_fill = true;
    let w = &mut v.widgets;
    w.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    w.noninteractive.fg_stroke.color = Color32::from_rgb(0xd2, 0xd6, 0xe2);
    for (s, fill) in [
        (&mut w.inactive, Color32::from_rgb(0x3a, 0x40, 0x50)),
        (&mut w.hovered, Color32::from_rgb(0x4a, 0x52, 0x66)),
        (&mut w.active, Color32::from_rgb(0x58, 0x62, 0x7a)),
        (&mut w.open, Color32::from_rgb(0x3a, 0x40, 0x50)),
    ] {
        s.weak_bg_fill = fill;
        s.bg_fill = fill;
    }
    w.inactive.fg_stroke.color = Color32::from_rgb(0xe2, 0xe5, 0xee);
    ctx.set_visuals(v);
    ctx.all_styles_mut(|s| {
        s.spacing.combo_height = 320.0;
        if let Some(small) = s.text_styles.get_mut(&egui::TextStyle::Small) {
            small.size = 11.0;
        }
        s.spacing.button_padding = Vec2::new(8.0, 3.0);
    });
}

/// A group of related settings with a title.
pub fn card<R>(ui: &mut egui::Ui, title: &str, content: impl FnOnce(&mut egui::Ui) -> R) -> R {
    Frame::new()
        .fill(CARD)
        .corner_radius(6.0)
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if !title.is_empty() {
                ui.label(RichText::new(title).strong().size(14.0));
                ui.add_space(2.0);
            }
            content(ui)
        })
        .inner
}

/// Dialogs: lighter than the lists and text boxes inside them.
pub fn dialog_frame(ctx: &egui::Context) -> Frame {
    Frame::popup(&ctx.global_style())
        .fill(CARD)
        .corner_radius(8.0)
        .inner_margin(Margin::same(16))
}

/// The dark box a list's rows go in.
pub fn list<R>(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui) -> R) -> R {
    Frame::new()
        .fill(LIST)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(4.0)
        .inner_margin(Margin::same(3))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            content(ui)
        })
        .inner
}

/// One full-width row of a [`list`], striped by index and highlighted when
/// selected. Returns the row's own response (click anywhere on it).
pub fn list_row(
    ui: &mut egui::Ui,
    index: usize,
    selected: bool,
    height: f32,
    content: impl FnOnce(&mut egui::Ui),
) -> Response {
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::click());
    let fill = if selected {
        SELECTED
    } else if resp.hovered() {
        LIST_HOVER
    } else if index % 2 == 1 {
        LIST_STRIPE
    } else {
        LIST
    };
    ui.painter().rect_filled(rect, 3.0, fill);
    let mut inner = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(("row", index))
            .max_rect(rect.shrink2(Vec2::new(6.0, 0.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    inner.set_clip_rect(rect.intersect(ui.clip_rect()));
    inner.spacing_mut().item_spacing.x = 4.0;
    content(&mut inner);
    resp
}

/// A list entry as tall as its content, for text that must be seen in full.
pub fn list_entry<R>(
    ui: &mut egui::Ui,
    index: usize,
    content: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    Frame::new()
        .fill(if index % 2 == 1 { LIST_STRIPE } else { LIST })
        .inner_margin(Margin::symmetric(6, 4))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            content(ui)
        })
        .inner
}

/// Text in a list row: cut off with "…" rather than wrapped, and leaving
/// clicks to the row.
pub fn row_text(ui: &mut egui::Ui, text: impl Into<egui::WidgetText>) {
    ui.add(egui::Label::new(text).truncate().selectable(false));
}

/// A drop-down with a search box that stays put above its scrolling list.
/// `items` are (value, text shown).
pub fn search_combo<'a>(
    ui: &mut egui::Ui,
    id: &str,
    width: f32,
    current: &mut String,
    filter: &mut String,
    items: impl Iterator<Item = (&'a str, &'a str)> + Clone,
) {
    let shown = items
        .clone()
        .find(|(v, _)| v.eq_ignore_ascii_case(current))
        .map_or_else(|| current.clone(), |(_, text)| text.to_string());
    egui::ComboBox::from_id_salt(id)
        .width(width)
        .selected_text(shown)
        .height(f32::INFINITY) // only the rows below scroll
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show_ui(ui, |ui| {
            // Not drawn in the previous pass: it was just opened.
            let pass = ui.ctx().cumulative_pass_nr();
            let key = ui.scope_id().with("last_pass");
            let last = ui.data_mut(|d| {
                let last = d.get_temp::<u64>(key);
                d.insert_temp(key, pass);
                last
            });
            let opening = last.is_none_or(|l| l + 1 < pass);
            let search = ui.add(
                egui::TextEdit::singleline(filter)
                    .hint_text("Search…")
                    .desired_width(width),
            );
            if opening {
                search.request_focus();
                filter.clear(); // left over from last time
            }
            ui.add_space(4.0);
            let f = filter.to_lowercase();
            let matching: Vec<(&str, &str)> = items
                .filter(|(v, t)| {
                    f.is_empty() || t.to_lowercase().contains(&f) || v.to_lowercase().contains(&f)
                })
                .collect();
            if matching.is_empty() {
                ui.label(RichText::new("Nothing matches").color(MUTED));
            }
            ui.spacing_mut().item_spacing.y = 0.0;
            const ROW: f32 = 24.0;
            let mut scroll = egui::ScrollArea::vertical()
                .id_salt((id, "rows"))
                .max_height(300.0);
            if opening && let Some(i) = matching.iter().position(|(v, _)| v == current) {
                // The current choice starts in view.
                scroll = scroll.vertical_scroll_offset((i as f32 - 4.0).max(0.0) * ROW);
            }
            scroll.show_rows(ui, ROW, matching.len(), |ui, rows| {
                for i in rows {
                    let (value, text) = matching[i];
                    let row = list_row(ui, i, value == current, ROW, |ui| row_text(ui, text));
                    if row.clicked() {
                        *current = value.to_string();
                        filter.clear();
                        ui.close();
                    }
                }
            });
        });
}

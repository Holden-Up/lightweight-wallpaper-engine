//! Visual pieces: the monitor arrangement map and the draggable widget canvas.

use crate::app::{Selection, SettingsApp};
use crate::snap::{Box4, DragKind, Guide, SnapInput, snap};
use crate::tabs::{ACCENT, to_color32};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use lwe_common::config::{Background, Widget};
use lwe_common::layout::gradient_line;

const HANDLE: f32 = 10.0;

/// Miniature of the monitors as arranged in Windows display settings.
pub fn monitor_map(app: &mut SettingsApp, ui: &mut egui::Ui) {
    if app.monitors.is_empty() {
        return;
    }
    let (min_x, min_y, max_x, max_y) =
        app.monitors
            .iter()
            .fold((i32::MAX, i32::MAX, i32::MIN, i32::MIN), |a, m| {
                (
                    a.0.min(m.bounds.left),
                    a.1.min(m.bounds.top),
                    a.2.max(m.bounds.right),
                    a.3.max(m.bounds.bottom),
                )
            });
    let (tw, th) = ((max_x - min_x).max(1) as f32, (max_y - min_y).max(1) as f32);
    let width = ui.available_width().min(260.0);
    let scale = (width / tw).min(140.0 / th);
    let (resp, painter) = ui.allocate_painter(Vec2::new(width, th * scale), Sense::click());
    let origin = resp.rect.min + Vec2::new((width - tw * scale) / 2.0, 0.0);
    for (i, m) in app.monitors.iter().enumerate() {
        let r = Rect::from_min_max(
            origin
                + Vec2::new(
                    (m.bounds.left - min_x) as f32,
                    (m.bounds.top - min_y) as f32,
                ) * scale,
            origin
                + Vec2::new(
                    (m.bounds.right - min_x) as f32,
                    (m.bounds.bottom - min_y) as f32,
                ) * scale,
        )
        .shrink(2.0);
        let selected = app.selection == Selection::Monitor(i);
        let custom = app.cfg.monitors.contains_key(&m.id);
        painter.rect_filled(
            r,
            3.0,
            if selected {
                Color32::from_rgb(0x24, 0x4a, 0x5c)
            } else {
                Color32::from_rgb(0x2a, 0x2e, 0x3a)
            },
        );
        painter.rect_stroke(
            r,
            3.0,
            Stroke::new(
                if selected { 2.0 } else { 1.0 },
                if selected { ACCENT } else { Color32::GRAY },
            ),
            StrokeKind::Inside,
        );
        painter.text(
            r.center(),
            Align2::CENTER_CENTER,
            format!("{}", i + 1),
            FontId::proportional(18.0),
            Color32::WHITE,
        );
        if custom {
            painter.circle_filled(r.right_top() + Vec2::new(-7.0, 7.0), 3.0, ACCENT);
        }
        if resp.clicked() && resp.interact_pointer_pos().is_some_and(|p| r.contains(p)) {
            app.selection = Selection::Monitor(i);
            app.selected_widget = None;
        }
    }
}

/// Fill `rect` with a linear gradient using vertex colours (exact for linear gradients).
fn paint_gradient(painter: &egui::Painter, rect: Rect, from: Color32, to: Color32, angle_deg: f64) {
    // Same gradient line the engine uses; colour each corner by its position along it.
    let ((x0, y0), (x1, y1)) = gradient_line(angle_deg, rect.width() as f64, rect.height() as f64);
    let start = rect.min + Vec2::new(x0 as f32, y0 as f32);
    let along = Vec2::new((x1 - x0) as f32, (y1 - y0) as f32);
    let (from, to) = (
        crate::tabs::from_color32(from),
        crate::tabs::from_color32(to),
    );
    let color_at = |p: Pos2| {
        let t = ((p - start).dot(along) / along.length_sq().max(1e-6)).clamp(0.0, 1.0);
        to_color32(from.lerp(to, t))
    };
    let mut mesh = egui::Mesh::default();
    for p in [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
    ] {
        mesh.colored_vertex(p, color_at(p));
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(egui::Shape::mesh(mesh));
}

fn paint_background(painter: &egui::Painter, rect: Rect, bg: &Background) {
    let faint = Color32::from_white_alpha(90);
    match bg {
        Background::Overlay => {
            painter.rect_filled(rect, 4.0, Color32::from_rgb(0x2a, 0x30, 0x40));
            // Hatching: "something else shows through here".
            let step = 18.0;
            let mut x = rect.left() - rect.height();
            while x < rect.right() {
                let a = Pos2::new(x.max(rect.left()), rect.bottom() - (x.max(rect.left()) - x));
                let b_x = (x + rect.height()).min(rect.right());
                let b = Pos2::new(b_x, rect.bottom() - (b_x - x));
                painter.line_segment([a, b], Stroke::new(1.0, Color32::from_white_alpha(12)));
                x += step;
            }
            painter.text(
                rect.left_bottom() + Vec2::new(10.0, -10.0),
                Align2::LEFT_BOTTOM,
                "Your Windows wallpaper",
                FontId::proportional(13.0),
                faint,
            );
        }
        Background::Color { color } => {
            painter.rect_filled(rect, 4.0, to_color32(*color));
        }
        Background::Gradient { from, to, angle } => {
            paint_gradient(painter, rect, to_color32(*from), to_color32(*to), *angle)
        }
        Background::Image { path, fit } => {
            painter.rect_filled(rect, 4.0, Color32::from_rgb(0x1b, 0x1f, 0x2a));
            let name = std::path::Path::new(path)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "no image chosen".into());
            painter.text(
                rect.left_bottom() + Vec2::new(10.0, -10.0),
                Align2::LEFT_BOTTOM,
                format!("🖼 {name} · {}", fit.label()),
                FontId::proportional(13.0),
                faint,
            );
        }
        Background::Slideshow {
            folder,
            interval_secs,
            ..
        } => {
            painter.rect_filled(rect, 4.0, Color32::from_rgb(0x1b, 0x1f, 0x2a));
            let name = if folder.is_empty() {
                "no folder chosen".to_string()
            } else {
                folder.clone()
            };
            painter.text(
                rect.left_bottom() + Vec2::new(10.0, -10.0),
                Align2::LEFT_BOTTOM,
                format!(
                    "🖼 Slideshow: {name} · every {}",
                    fmt_interval(*interval_secs)
                ),
                FontId::proportional(13.0),
                faint,
            );
        }
    }
}

fn fmt_interval(secs: u32) -> String {
    if secs < 120 {
        format!("{secs} s")
    } else if secs < 7200 {
        format!("{} min", secs / 60)
    } else {
        format!("{} h", secs / 3600)
    }
}

/// An in-progress drag in the widget canvas, in monitor pixels. Tracking the
/// total movement from the start (instead of per-frame deltas) keeps snapping
/// stable: the box follows the pointer and only *displays* snapped.
pub struct Drag {
    pub index: usize,
    pub kind: DragKind,
    pub start: Box4,
    pub moved: Vec2,
}

const RULER: f32 = 18.0;

/// A tick step (monitor px) giving roughly 50+ screen px between labels.
fn ruler_step(scale: f32) -> f32 {
    [10.0, 20.0, 50.0, 100.0, 200.0, 250.0, 500.0, 1000.0]
        .into_iter()
        .find(|s| s * scale >= 50.0)
        .unwrap_or(2000.0)
}

fn paint_rulers(
    painter: &egui::Painter,
    canvas: Rect,
    scale: f32,
    (mw, mh): (f32, f32),
    sel: Option<Box4>,
) {
    let bg = Color32::from_rgb(0x22, 0x25, 0x2e);
    let tick = Color32::from_white_alpha(110);
    let top = Rect::from_min_max(
        Pos2::new(canvas.left(), canvas.top() - RULER),
        Pos2::new(canvas.right(), canvas.top()),
    );
    let left = Rect::from_min_max(
        Pos2::new(canvas.left() - RULER, canvas.top()),
        Pos2::new(canvas.left(), canvas.bottom()),
    );
    painter.rect_filled(top, 0.0, bg);
    painter.rect_filled(left, 0.0, bg);
    if let Some([l, t, r, b]) = sel {
        // Highlight the selected widget's extent on both rulers.
        let band = Color32::from_rgba_unmultiplied(0x2e, 0xe6, 0xc8, 60);
        painter.rect_filled(
            Rect::from_x_y_ranges(
                canvas.left() + l * scale..=canvas.left() + r * scale,
                top.y_range(),
            ),
            0.0,
            band,
        );
        painter.rect_filled(
            Rect::from_x_y_ranges(
                left.x_range(),
                canvas.top() + t * scale..=canvas.top() + b * scale,
            ),
            0.0,
            band,
        );
    }
    let step = ruler_step(scale);
    let font = FontId::proportional(9.0);
    let mut v = 0.0;
    while v <= mw {
        let x = canvas.left() + v * scale;
        painter.line_segment(
            [Pos2::new(x, top.bottom() - 6.0), Pos2::new(x, top.bottom())],
            Stroke::new(1.0, tick),
        );
        painter.text(
            Pos2::new(x + 2.0, top.top() + 1.0),
            Align2::LEFT_TOP,
            format!("{v:.0}"),
            font.clone(),
            tick,
        );
        v += step;
    }
    let mut v = 0.0;
    while v <= mh {
        let y = canvas.top() + v * scale;
        painter.line_segment(
            [Pos2::new(left.right() - 6.0, y), Pos2::new(left.right(), y)],
            Stroke::new(1.0, tick),
        );
        painter.text(
            Pos2::new(left.left() + 1.0, y + 1.0),
            Align2::LEFT_TOP,
            format!("{v:.0}"),
            font.clone(),
            tick,
        );
        v += step;
    }
}

fn paint_grid(painter: &egui::Painter, canvas: Rect, size: f32) {
    let stroke = Stroke::new(1.0, Color32::from_white_alpha(18));
    let (sx, sy) = (canvas.width() * size, canvas.height() * size);
    let mut x = canvas.left() + sx;
    while x < canvas.right() - 0.5 {
        painter.line_segment(
            [Pos2::new(x, canvas.top()), Pos2::new(x, canvas.bottom())],
            stroke,
        );
        x += sx;
    }
    let mut y = canvas.top() + sy;
    while y < canvas.bottom() - 0.5 {
        painter.line_segment(
            [Pos2::new(canvas.left(), y), Pos2::new(canvas.right(), y)],
            stroke,
        );
        y += sy;
    }
}

fn box_of(w: &Widget, mw: f32, mh: f32) -> Box4 {
    let (l, t, r, b) = w.placement().rect(mw as f64, mh as f64);
    [l as f32, t as f32, r as f32, b as f32]
}

/// Scaled monitor preview; widgets can be selected, dragged, resized, snapped
/// and nudged with the arrow keys.
pub fn widget_canvas(app: &mut SettingsApp, ui: &mut egui::Ui) {
    let (mw, mh) = app.preview_size();
    let prefs = app.cfg.editor.clone();
    let margin = if prefs.show_rulers { RULER } else { 0.0 };
    let max_w = ui.available_width().min(760.0) - margin;
    let scale = (max_w / mw).min(380.0 / mh);
    let (resp, painter) = ui.allocate_painter(
        Vec2::new(mw * scale + margin, mh * scale + margin),
        Sense::click(),
    );
    let canvas = Rect::from_min_size(
        resp.rect.min + Vec2::splat(margin),
        Vec2::new(mw * scale, mh * scale),
    );

    paint_background(&painter, canvas, app.background());
    if prefs.grid {
        paint_grid(&painter, canvas, prefs.grid_size as f32);
    }

    let widgets = app.target().widgets.clone();
    let boxes: Vec<Box4> = widgets.iter().map(|w| box_of(w, mw, mh)).collect();
    let to_screen = |b: Box4| {
        Rect::from_min_max(
            canvas.min + Vec2::new(b[0], b[1]) * scale,
            canvas.min + Vec2::new(b[2], b[3]) * scale,
        )
    };

    // Interact: bodies first, then handles, so handles win where they overlap.
    let bodies: Vec<_> = boxes
        .iter()
        .enumerate()
        .map(|(i, b)| {
            ui.interact(
                to_screen(*b),
                ui.scope_id().with(("widget", i)),
                Sense::click_and_drag(),
            )
        })
        .collect();
    let handles: Vec<_> = boxes
        .iter()
        .enumerate()
        .map(|(i, b)| {
            ui.interact(
                Rect::from_center_size(to_screen(*b).right_bottom(), Vec2::splat(HANDLE)),
                ui.scope_id().with(("handle", i)),
                Sense::drag(),
            )
        })
        .collect();

    // Start / continue / finish drags.
    let mut clicked_widget = false;
    for i in 0..widgets.len() {
        let (body, handle) = (&bodies[i], &handles[i]);
        if body.clicked() {
            app.selected_widget = Some(i);
            clicked_widget = true;
        }
        let kind = if handle.drag_started() {
            Some(DragKind::Resize)
        } else if body.drag_started() {
            Some(DragKind::Move)
        } else {
            None
        };
        if let Some(kind) = kind {
            app.selected_widget = Some(i);
            app.drag = Some(Drag {
                index: i,
                kind,
                start: boxes[i],
                moved: Vec2::ZERO,
            });
            clicked_widget = true;
        }
    }
    app.guides.clear();
    if app.drag.as_ref().is_some_and(|d| d.index >= widgets.len()) {
        app.drag = None; // the widget went away mid-drag (deleted, monitor switched)
    }
    if let Some(drag) = app.drag.as_mut() {
        let (body, handle) = (&bodies[drag.index], &handles[drag.index]);
        let active = if drag.kind == DragKind::Resize {
            handle
        } else {
            body
        };
        if !(active.dragged() || active.drag_stopped()) {
            app.drag = None;
        } else {
            drag.moved += active.drag_delta() / scale;
            let [l, t, r, b] = drag.start;
            let (dx, dy) = (drag.moved.x, drag.moved.y);
            let raw = match drag.kind {
                DragKind::Move => [l + dx, t + dy, r + dx, b + dy],
                DragKind::Resize => [l, t, (r + dx).max(l + 4.0), (b + dy).max(t + 4.0)],
            };
            let free = ui.input(|i| i.modifiers.alt);
            let others: Vec<Box4> = boxes
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != drag.index)
                .map(|(_, b)| *b)
                .collect();
            let input = SnapInput {
                size: (mw, mh),
                others: &others,
                smart_guides: prefs.smart_guides && !free,
                grid: (prefs.grid && !free).then_some(prefs.grid_size as f32),
                threshold: 6.0 / scale, // 6 screen px, whatever the zoom
            };
            let (snapped, guides) = snap(raw, drag.kind, &input);
            let index = drag.index;
            let stopped = active.drag_stopped();
            app.guides = guides;
            let [l, t, r, b] = snapped.map(|v| v as f64);
            app.target_mut().widgets[index]
                .placement_mut()
                .set_rect(l, t, r, b, mw as f64, mh as f64);
            if stopped {
                app.drag = None;
                app.guides.clear();
            }
        }
    }
    // Arrow keys nudge the selected widget (1 px, Shift: 10 px) unless typing.
    if let Some(i) = app.selected_widget.filter(|i| *i < widgets.len()) {
        let typing = ui.ctx().memory(|m| m.focused().is_some());
        if !typing && app.drag.is_none() {
            let (dx, dy) = ui.input(|inp| {
                let step = if inp.modifiers.shift { 10.0 } else { 1.0 };
                let mut d = (0.0f32, 0.0f32);
                if inp.key_pressed(egui::Key::ArrowLeft) {
                    d.0 -= step
                }
                if inp.key_pressed(egui::Key::ArrowRight) {
                    d.0 += step
                }
                if inp.key_pressed(egui::Key::ArrowUp) {
                    d.1 -= step
                }
                if inp.key_pressed(egui::Key::ArrowDown) {
                    d.1 += step
                }
                d
            });
            if dx != 0.0 || dy != 0.0 {
                let [l, t, r, b] = box_of(&app.target().widgets[i], mw, mh).map(|v| v as f64);
                let (dx, dy) = (dx as f64, dy as f64);
                app.target_mut().widgets[i].placement_mut().set_rect(
                    l + dx,
                    t + dy,
                    r + dx,
                    b + dy,
                    mw as f64,
                    mh as f64,
                );
            }
        }
    }
    if resp.clicked() && !clicked_widget {
        app.selected_widget = None;
    }

    // Paint widgets from the (possibly just updated) config.
    let widgets = app.target().widgets.clone();
    crate::custom::prune(app);
    let clip = painter.with_clip_rect(canvas);
    let mut repaint_ms = 1000u64;
    for (i, w) in widgets.iter().enumerate() {
        let r = to_screen(box_of(w, mw, mh));
        repaint_ms = repaint_ms.min(crate::widgets_preview::paint(app, &clip, r, w, i));
        let selected = app.selected_widget == Some(i);
        let hovered = bodies.get(i).is_some_and(|b| b.hovered())
            || handles.get(i).is_some_and(|h| h.hovered());
        let stroke = if selected {
            Stroke::new(2.0, ACCENT)
        } else if hovered {
            Stroke::new(1.0, Color32::WHITE)
        } else {
            Stroke::new(1.0, Color32::from_white_alpha(60))
        };
        painter.rect_stroke(r, 2.0, stroke, StrokeKind::Outside);
        if selected || hovered {
            painter.rect_filled(
                Rect::from_center_size(r.right_bottom(), Vec2::splat(HANDLE)),
                2.0,
                ACCENT,
            );
        }
    }
    for g in &app.guides {
        let stroke = Stroke::new(1.0, Color32::from_rgb(0xff, 0x4f, 0xa3));
        match *g {
            Guide::V(x) => clip.line_segment(
                [
                    Pos2::new(canvas.left() + x * scale, canvas.top()),
                    Pos2::new(canvas.left() + x * scale, canvas.bottom()),
                ],
                stroke,
            ),
            Guide::H(y) => clip.line_segment(
                [
                    Pos2::new(canvas.left(), canvas.top() + y * scale),
                    Pos2::new(canvas.right(), canvas.top() + y * scale),
                ],
                stroke,
            ),
        };
    }
    if prefs.show_rulers {
        let sel = app
            .selected_widget
            .and_then(|i| app.target().widgets.get(i))
            .map(|w| box_of(w, mw, mh));
        paint_rulers(&painter, canvas, scale, (mw, mh), sel);
    }

    if bodies.iter().any(|b| b.hovered()) {
        ui.ctx().set_cursor_icon(if app.drag.is_some() {
            egui::CursorIcon::Grabbing
        } else {
            egui::CursorIcon::Grab
        });
    }
    if handles.iter().any(|h| h.hovered() || h.dragged()) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeNwSe);
    }
    // Keep animated previews (clock seconds, visualizer) moving while shown.
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(repaint_ms));
}

//! How each widget type looks in the editor preview. Uses the same layout
//! functions as the engine (`lwe_common::layout`/`clock`), with sample data.

use crate::app::SettingsApp;
use crate::tabs::to_color32;
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Shape, Stroke, Vec2};
use lwe_common::clock::{self, LineKind};
use lwe_common::config::{
    ClockWidget, LauncherWidget, NowPlayingWidget, PcStatsWidget, VisualizerWidget, VizColorMode,
    VizStyle, Widget,
};
use lwe_common::layout::{
    MediaButton, RectF, bar_rects, launcher_layout, now_playing_layout, pc_stats_layout,
    pulse_radii, ring_segments, wave_points, wave_thickness,
};
use lwe_common::stats::{self, Stats};

pub fn to_rectf(r: Rect) -> RectF {
    RectF::new(r.left(), r.top(), r.width(), r.height())
}

fn to_rect(r: RectF) -> Rect {
    Rect::from_min_size(Pos2::new(r.x, r.y), Vec2::new(r.w, r.h))
}

/// Text fitted to a line box (egui can't measure the real font cheaply, so
/// this approximates the engine's fit-to-width).
fn fitted_text(p: &egui::Painter, r: RectF, text: &str, color: Color32, align: Align2) {
    let size = (r.h / 1.25)
        .min(r.w * 0.98 / (text.chars().count().max(1) as f32 * 0.55))
        .max(3.0);
    let pos = match align {
        Align2::LEFT_CENTER => Pos2::new(r.x, r.y + r.h / 2.0),
        Align2::RIGHT_CENTER => Pos2::new(r.right(), r.y + r.h / 2.0),
        _ => Pos2::new(r.x + r.w / 2.0, r.y + r.h / 2.0),
    };
    p.text(pos, align, text, FontId::proportional(size), color);
}

/// Paint one widget; returns how soon (ms) the preview should repaint.
pub fn paint(app: &mut SettingsApp, p: &egui::Painter, r: Rect, w: &Widget, index: usize) -> u64 {
    match w {
        Widget::Script(s) => crate::custom::preview(app, p, r, s, index),
        Widget::Clock(c) => clock_preview(app, p, r, c),
        Widget::NowPlaying(n) => now_playing_preview(p, r, n),
        Widget::Visualizer(v) => visualizer_preview(p, r, v),
        Widget::PcStats(s) => pc_stats_preview(p, r, s),
        Widget::Launcher(l) => launcher_preview(app, p, r, l),
    }
}

fn clock_preview(app: &mut SettingsApp, p: &egui::Painter, r: Rect, c: &ClockWidget) -> u64 {
    let now = app.now_in(&c.time_zone);
    let color = to_color32(c.color).gamma_multiply(c.opacity as f32);
    let mut top = r.top();
    for (kind, share) in clock::line_shares(!c.label.is_empty(), c.show_date) {
        let h = r.height() * share;
        let (text, color) = match kind {
            LineKind::Label => (c.label.clone(), color.gamma_multiply(0.8)),
            LineKind::Time => (now.time_text(c.hour24, c.show_seconds), color),
            LineKind::Date => (now.date_text(c.date_format), color.gamma_multiply(0.8)),
        };
        fitted_text(
            p,
            RectF::new(r.left(), top, r.width(), h),
            &text,
            color,
            Align2::CENTER_CENTER,
        );
        top += h;
    }
    1000 - now.millis as u64
}

fn now_playing_preview(p: &egui::Painter, r: Rect, n: &NowPlayingWidget) -> u64 {
    let fg = to_color32(n.color).gamma_multiply(n.opacity as f32);
    let accent = to_color32(n.accent).gamma_multiply(n.opacity as f32);
    if n.card {
        p.rect_filled(r, r.height() * 0.08, to_color32(n.card_color));
    }
    let l = now_playing_layout(
        to_rectf(r),
        n.show_art,
        n.show_source,
        n.show_progress,
        n.show_controls,
    );
    if let Some(a) = l.art {
        p.rect_filled(to_rect(a), a.h * 0.08, Color32::from_rgb(0x3a, 0x40, 0x58));
        fitted_text(p, a.inset(a.h * 0.2), "♪", fg, Align2::CENTER_CENTER);
    }
    fitted_text(p, l.title, "Song title", fg, Align2::LEFT_CENTER);
    fitted_text(
        p,
        l.artist,
        "Artist name",
        fg.gamma_multiply(0.75),
        Align2::LEFT_CENTER,
    );
    if let Some(s) = l.source {
        let label = if n.preferred_app.is_empty() {
            "Spotify"
        } else {
            n.preferred_app.as_str()
        };
        fitted_text(p, s, label, accent, Align2::LEFT_CENTER);
    }
    if let Some(bar) = l.bar {
        p.rect_filled(to_rect(bar), bar.h / 2.0, fg.gamma_multiply(0.25));
        p.rect_filled(
            to_rect(RectF {
                w: bar.w * 0.4,
                ..bar
            }),
            bar.h / 2.0,
            accent,
        );
    }
    if let Some(t) = l.times {
        let half = RectF { w: t.w / 2.0, ..t };
        fitted_text(p, half, "1:23", fg.gamma_multiply(0.7), Align2::LEFT_CENTER);
        fitted_text(
            p,
            RectF {
                x: t.x + t.w / 2.0,
                ..half
            },
            "3:20",
            fg.gamma_multiply(0.7),
            Align2::RIGHT_CENTER,
        );
    }
    for (button, b) in &l.buttons {
        let glyph = match button {
            MediaButton::Previous => "⏮",
            MediaButton::PlayPause => "⏯",
            MediaButton::Next => "⏭",
        };
        fitted_text(p, *b, glyph, fg, Align2::CENTER_CENTER);
    }
    1000
}

fn pc_stats_preview(p: &egui::Painter, r: Rect, s: &PcStatsWidget) -> u64 {
    let fg = to_color32(s.color).gamma_multiply(s.opacity as f32);
    let accent = to_color32(s.accent).gamma_multiply(s.opacity as f32);
    if s.card {
        let card = to_color32(s.card_color).gamma_multiply(s.opacity as f32);
        p.rect_filled(r, r.width().min(r.height()) * 0.06, card);
    }
    let rows = stats::rows(s, &Stats::sample(s.drive_letter()));
    let bars: Vec<bool> = rows.iter().map(|r| r.percent.is_some()).collect();
    for (row, l) in rows.iter().zip(pc_stats_layout(to_rectf(r), &bars)) {
        // One size for every row, like the engine.
        let font = FontId::proportional((l.label.h / 1.3).max(2.0));
        let (left, right) = (l.label.x, l.value.right());
        let mid = |r: RectF| r.y + r.h / 2.0;
        let soft = fg.gamma_multiply(0.72);
        let (lp, vp) = (Pos2::new(left, mid(l.label)), mid(l.value));
        p.text(lp, Align2::LEFT_CENTER, &row.label, font.clone(), soft);
        let (value_at, align) = if l.stacked {
            (Pos2::new(left, vp), Align2::LEFT_CENTER)
        } else {
            (Pos2::new(right, vp), Align2::RIGHT_CENTER)
        };
        p.text(value_at, align, &row.value, font, fg);
        if let (Some(bar), Some(percent)) = (l.bar, row.percent) {
            p.rect_filled(to_rect(bar), bar.h / 2.0, fg.gamma_multiply(0.22));
            let w = bar.w * percent as f32 / 100.0;
            p.rect_filled(to_rect(RectF { w, ..bar }), bar.h / 2.0, accent);
        }
    }
    1000
}

/// A believable fake spectrum that moves, for previewing styles.
pub(crate) fn sample_values(n: usize, t: f32) -> Vec<f32> {
    (0..n)
        .map(|i| {
            let x = i as f32 / n.max(1) as f32;
            let base = (1.0 - x).powf(1.5) * 0.8 + 0.1;
            (base * (0.65 + 0.35 * (t * 5.0 + i as f32 * 0.7).sin())).clamp(0.02, 1.0)
        })
        .collect()
}

fn visualizer_preview(p: &egui::Painter, r: Rect, v: &VisualizerWidget) -> u64 {
    let t = p.ctx().input(|i| i.time) as f32;
    let rf = to_rectf(r);
    // Same colouring as the engine: a horizontal gradient across the widget.
    // (Album-art colours aren't known in the editor: show the fallback pair.)
    let color_at = |x: f32| {
        let c = if v.color_mode == VizColorMode::Solid {
            v.color
        } else {
            v.color.lerp(v.color2, (x - rf.x) / rf.w.max(1.0))
        };
        to_color32(c).gamma_multiply(v.opacity as f32)
    };
    // Shared engine geometry, fed with fake values.
    match v.style {
        VizStyle::Bars => {
            for b in bar_rects(
                rf,
                &sample_values(v.bars as usize, t),
                v.mirror,
                v.thickness as f32,
            ) {
                let round = if v.rounded { b.w / 2.0 } else { 0.0 };
                p.rect_filled(to_rect(b), round, color_at(b.center().0));
            }
        }
        VizStyle::Wave => {
            let n = 128;
            let samples: Vec<f32> = (0..n)
                .map(|i| {
                    let x = i as f32 / (n - 1) as f32;
                    (x * 18.0 + t * 6.0).sin() * 0.6 * (x * 3.1).sin().abs()
                })
                .collect();
            let signs: &[f32] = if v.mirror { &[1.0, -1.0] } else { &[1.0] };
            for &sign in signs {
                let pts: Vec<Pos2> = wave_points(rf, &samples, sign)
                    .into_iter()
                    .map(|(x, y)| Pos2::new(x, y))
                    .collect();
                p.add(Shape::line(
                    pts,
                    Stroke::new(wave_thickness(v.thickness as f32), color_at(rf.center().0)),
                ));
            }
        }
        VizStyle::Ring => {
            let (segs, width) =
                ring_segments(rf, &sample_values(v.bars as usize, t), v.thickness as f32);
            for (a, b) in segs {
                p.line_segment(
                    [Pos2::new(a.0, a.1), Pos2::new(b.0, b.1)],
                    Stroke::new(width, color_at((a.0 + b.0) / 2.0)),
                );
            }
        }
        VizStyle::Pulse => {
            // egui has no radial gradient: approximate the engine's glow with rings.
            let level = 0.5 + 0.5 * (t * 4.0).sin().abs();
            let (rx, ry) = pulse_radii(rf, level);
            let c = r.center();
            for k in 0..8 {
                let f = 1.0 - k as f32 / 8.0;
                p.add(Shape::ellipse_filled(
                    c,
                    Vec2::new(rx * f, ry * f),
                    color_at(rf.x).gamma_multiply(0.1 * level),
                ));
            }
        }
    }
    33 // animate at ~30 fps while the preview is visible
}

fn launcher_preview(app: &mut SettingsApp, p: &egui::Painter, r: Rect, l: &LauncherWidget) -> u64 {
    if l.card {
        p.rect_filled(
            r,
            r.width().min(r.height()) * 0.06,
            to_color32(l.card_color),
        );
    }
    if l.items.is_empty() {
        fitted_text(
            p,
            to_rectf(r).inset(r.width() * 0.15),
            "+ apps",
            Color32::from_white_alpha(120),
            Align2::CENTER_CENTER,
        );
        return 1000;
    }
    let cells = launcher_layout(to_rectf(r), l.items.len(), l.columns, l.show_labels);
    for (item, cell) in l.items.iter().zip(cells) {
        match app.icon_texture(p.ctx(), &item.target) {
            Some(tex) => {
                p.image(
                    tex,
                    to_rect(cell.icon),
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
            None => {
                p.rect_filled(
                    to_rect(cell.icon),
                    cell.icon.w * 0.2,
                    Color32::from_rgb(0x3a, 0x40, 0x58),
                );
            }
        }
        if let Some(label) = cell.label {
            fitted_text(
                p,
                label,
                &item.name,
                to_color32(l.label_color),
                Align2::CENTER_CENTER,
            );
        }
    }
    1000
}

//! Pure layout math shared by the engine (drawing, click hit-testing) and the
//! settings preview, so the two can't drift apart: background image fit modes,
//! and the inner layout of the Now Playing, launcher and visualizer widgets.

use crate::config::Fit;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IRect {
    pub x: i64,
    pub y: i64,
    pub w: i64,
    pub h: i64,
}

/// What to draw: the `src` region of the image, scaled into `dst` on the
/// monitor. For [`Fit::Tile`], `dst` is the first tile (repeat it with a brush).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImagePlan {
    pub src: IRect,
    pub dst: IRect,
}

pub fn image_plan(iw: i64, ih: i64, mw: i64, mh: i64, fit: Fit) -> ImagePlan {
    let (iw, ih, mw, mh) = (iw.max(1), ih.max(1), mw.max(1), mh.max(1));
    let full = IRect { x: 0, y: 0, w: iw, h: ih };
    match fit {
        Fit::Stretch => ImagePlan { src: full, dst: IRect { x: 0, y: 0, w: mw, h: mh } },
        Fit::Tile => ImagePlan { src: full, dst: IRect { x: 0, y: 0, w: iw, h: ih } },
        Fit::Fill => {
            // Crop the source to the monitor's aspect ratio, centred.
            let (sw, sh) = if iw * mh > ih * mw { (ih * mw / mh, ih) } else { (iw, iw * mh / mw) };
            let (sw, sh) = (sw.max(1), sh.max(1));
            ImagePlan { src: IRect { x: (iw - sw) / 2, y: (ih - sh) / 2, w: sw, h: sh }, dst: IRect { x: 0, y: 0, w: mw, h: mh } }
        }
        Fit::Fit => {
            let (dw, dh) = if iw * mh > ih * mw { (mw, ih * mw / iw) } else { (iw * mh / ih, mh) };
            let (dw, dh) = (dw.max(1), dh.max(1));
            ImagePlan { src: full, dst: IRect { x: (mw - dw) / 2, y: (mh - dh) / 2, w: dw, h: dh } }
        }
        Fit::Center => {
            // 1:1 pixels; crop whatever doesn't fit on screen.
            let (cw, ch) = (iw.min(mw), ih.min(mh));
            ImagePlan {
                src: IRect { x: (iw - cw) / 2, y: (ih - ch) / 2, w: cw, h: ch },
                dst: IRect { x: (mw - cw) / 2, y: (mh - ch) / 2, w: cw, h: ch },
            }
        }
    }
}

/// Start and end points of a CSS-style linear gradient over a `w`×`h` box
/// (0° points up, 90° right, 180° down). The line spans the whole box, so both
/// end colours reach the corners.
pub fn gradient_line(angle_deg: f64, w: f64, h: f64) -> ((f64, f64), (f64, f64)) {
    let rad = angle_deg.to_radians();
    let (dx, dy) = (rad.sin(), -rad.cos());
    let half = (w * dx.abs() + h * dy.abs()) / 2.0;
    let (cx, cy) = (w / 2.0, h / 2.0);
    ((cx - dx * half, cy - dy * half), (cx + dx * half, cy + dy * half))
}

/// A float rectangle (x, y, width, height), used for widget-internal layout
/// shared by the engine (drawing, click hit-testing) and the settings preview.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.right() && py >= self.y && py < self.bottom()
    }
    /// Shrink by `d` on every side (never below zero size).
    pub fn inset(&self, d: f32) -> RectF {
        let d = d.min(self.w / 2.0).min(self.h / 2.0).max(0.0);
        RectF::new(self.x + d, self.y + d, self.w - 2.0 * d, self.h - 2.0 * d)
    }
}

// ------------------------------------------------------------------ now playing

/// Media buttons, left to right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaButton {
    Previous,
    PlayPause,
    Next,
}

pub const MEDIA_BUTTONS: [MediaButton; 3] = [MediaButton::Previous, MediaButton::PlayPause, MediaButton::Next];

/// Where each part of a Now Playing widget goes.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct NowPlayingLayout {
    pub art: Option<RectF>,
    pub title: RectF,
    pub artist: RectF,
    pub source: Option<RectF>,
    /// The progress bar track.
    pub bar: Option<RectF>,
    /// Elapsed / total time text, under the bar.
    pub times: Option<RectF>,
    /// Previous, play/pause, next (empty if controls are off).
    pub buttons: Vec<(MediaButton, RectF)>,
}

pub fn now_playing_layout(b: RectF, art: bool, source: bool, progress: bool, controls: bool) -> NowPlayingLayout {
    let pad = (b.h * 0.08).max(2.0);
    let inner = b.inset(pad);
    // Square art: as tall as the card, unless that would take over 40% of its
    // width (then smaller, centred vertically).
    let art_rect = art.then(|| {
        let side = inner.h.min(inner.w * 0.4);
        RectF::new(inner.x, inner.y + (inner.h - side) / 2.0, side, side)
    });
    let x0 = art_rect.map_or(inner.x, |a| a.right() + pad);
    let width = (inner.right() - x0).max(0.0);
    let bottom_row = progress || controls;
    #[derive(Clone, Copy)]
    enum Row {
        Title,
        Artist,
        Source,
        Bottom,
    }
    let rows: Vec<(Row, f32)> = [(Row::Title, 0.30, true), (Row::Artist, 0.22, true), (Row::Source, 0.16, source), (Row::Bottom, 0.32, bottom_row)]
        .into_iter()
        .filter(|r| r.2)
        .map(|(k, share, _)| (k, share))
        .collect();
    let total: f32 = rows.iter().map(|r| r.1).sum();
    let mut out = NowPlayingLayout { art: art_rect, ..Default::default() };
    let mut y = inner.y;
    for (kind, share) in rows {
        let h = inner.h * share / total;
        let row = RectF::new(x0, y, width, h);
        match kind {
            Row::Title => out.title = row,
            Row::Artist => out.artist = row,
            Row::Source => out.source = Some(row),
            Row::Bottom => {
                let mut x = x0;
                if controls {
                    let side = h * 0.9;
                    for (i, button) in MEDIA_BUTTONS.into_iter().enumerate() {
                        out.buttons.push((button, RectF::new(x0 + i as f32 * side * 1.1, y + (h - side) / 2.0, side, side)));
                    }
                    x = x0 + 3.0 * side * 1.1 + pad;
                }
                if progress && row.right() - x > 8.0 {
                    let bar_h = (h * 0.1).max(2.0);
                    out.bar = Some(RectF::new(x, y + h * 0.3 - bar_h / 2.0, row.right() - x, bar_h));
                    out.times = Some(RectF::new(x, y + h * 0.42, row.right() - x, h * 0.58));
                }
            }
        }
        y += h;
    }
    out
}

// ------------------------------------------------------------------ pc stats

/// One row of the PC stats widget. Label and value share a line (value at the
/// right end), or the value is under the label if `stacked`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StatRowLayout {
    pub label: RectF,
    pub value: RectF,
    pub bar: Option<RectF>,
    pub stacked: bool,
}

/// One equal row per entry of `bars` (whether that row has a bar). Every
/// row's text has the same height, limited by the box's width so the longest
/// label and value fit. Tall, narrow boxes put the value under the label when
/// that makes the text bigger.
pub fn pc_stats_layout(b: RectF, bars: &[bool]) -> Vec<StatRowLayout> {
    if bars.is_empty() {
        return Vec::new();
    }
    let inner = b.inset((b.h.min(b.w) * 0.07).max(2.0));
    let pitch = inner.h / bars.len() as f32;
    let (side_by_side, under) = ((pitch * 0.68).min(inner.w / 12.5), (pitch * 0.38).min(inner.w / 8.0));
    let stacked = under > side_by_side;
    let text_h = if stacked { under } else { side_by_side };
    let lines_h = if stacked { text_h * 2.0 } else { text_h };
    let bar_h = (text_h * 0.16).max(2.0);
    let gap = text_h * 0.12;
    bars.iter()
        .enumerate()
        .map(|(i, &bar)| {
            let content = if bar { lines_h + gap + bar_h } else { lines_h };
            let y = inner.y + i as f32 * pitch + (pitch - content) / 2.0;
            let label_w = if stacked { inner.w } else { inner.w * 0.48 };
            StatRowLayout {
                label: RectF::new(inner.x, y, label_w, text_h),
                value: if stacked {
                    RectF::new(inner.x, y + text_h, inner.w, text_h)
                } else {
                    RectF::new(inner.x + label_w, y, inner.w - label_w, text_h)
                },
                bar: bar.then(|| RectF::new(inner.x, y + lines_h + gap, inner.w, bar_h)),
                stacked,
            }
        })
        .collect()
}

// ------------------------------------------------------------------ launcher

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LauncherCell {
    /// Clickable area.
    pub cell: RectF,
    pub icon: RectF,
    pub label: Option<RectF>,
}

/// Lay `n` icons out in a grid inside `b`. `columns` = 0 picks the column
/// count that gives the biggest icons.
pub fn launcher_cells(b: RectF, n: usize, columns: u32, labels: bool) -> Vec<LauncherCell> {
    if n == 0 || b.w <= 0.0 || b.h <= 0.0 {
        return Vec::new();
    }
    let icon_size = |cols: usize| {
        let rows = n.div_ceil(cols);
        let (cw, ch) = (b.w / cols as f32, b.h / rows as f32);
        if labels { (cw * 0.62).min(ch * 0.55) } else { cw.min(ch) * 0.72 }
    };
    let cols = if columns > 0 {
        (columns as usize).min(n)
    } else {
        (1..=n).max_by(|a, c| icon_size(*a).total_cmp(&icon_size(*c))).unwrap_or(1)
    };
    let rows = n.div_ceil(cols);
    let (cw, ch) = (b.w / cols as f32, b.h / rows as f32);
    let icon = icon_size(cols);
    (0..n)
        .map(|i| {
            let cell = RectF::new(b.x + (i % cols) as f32 * cw, b.y + (i / cols) as f32 * ch, cw, ch);
            let (cx, cy) = cell.center();
            if labels {
                let top = cell.y + ch * 0.08;
                LauncherCell {
                    cell,
                    icon: RectF::new(cx - icon / 2.0, top, icon, icon),
                    label: Some(RectF::new(cell.x + 2.0, top + icon + ch * 0.04, cw - 4.0, ch * 0.26)),
                }
            } else {
                LauncherCell { cell, icon: RectF::new(cx - icon / 2.0, cy - icon / 2.0, icon, icon), label: None }
            }
        })
        .collect()
}

/// The launcher widget's cells: [`launcher_cells`] inside the widget box,
/// inset a little so icons don't touch the card's edge.
pub fn launcher_layout(widget: RectF, n: usize, columns: u32, labels: bool) -> Vec<LauncherCell> {
    launcher_cells(widget.inset(widget.w.min(widget.h) * 0.04), n, columns, labels)
}

// ------------------------------------------------------------------ visualizer

/// Ring style: one radial segment (inner point, outer point) per value, and
/// the stroke width to draw them with.
/// A line from one point to another.
pub type Segment = ((f32, f32), (f32, f32));

pub fn ring_segments(b: RectF, values: &[f32], thickness: f32) -> (Vec<Segment>, f32) {
    let n = values.len().max(1);
    let (cx, cy) = b.center();
    let radius = b.w.min(b.h) * 0.28;
    let reach = b.w.min(b.h) * 0.2;
    let width = (std::f32::consts::TAU * radius / n as f32 * thickness.clamp(0.1, 1.0)).max(1.0);
    let segs = values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let a = i as f32 / n as f32 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
            let (dx, dy) = (a.cos(), a.sin());
            let len = reach * v.clamp(0.02, 1.0);
            ((cx + dx * radius, cy + dy * radius), (cx + dx * (radius + len), cy + dy * (radius + len)))
        })
        .collect();
    (segs, width)
}

/// Waveform style: points of the line for signed samples (-1..1), flipped
/// vertically with `sign` = -1 for the mirrored copy.
pub fn wave_points(b: RectF, samples: &[f32], sign: f32) -> Vec<(f32, f32)> {
    let n = samples.len();
    samples
        .iter()
        .enumerate()
        .map(|(i, s)| (b.x + b.w * i as f32 / (n.max(2) - 1) as f32, b.y + b.h / 2.0 - s.clamp(-1.0, 1.0) * sign * b.h / 2.0))
        .collect()
}

/// Line thickness (px) for the waveform style.
pub fn wave_thickness(thickness: f32) -> f32 {
    (thickness * 6.0).max(1.0)
}

/// Pulse style: the glow's radii for a level (0..1).
pub fn pulse_radii(b: RectF, level: f32) -> (f32, f32) {
    let k = 0.7 + 0.3 * level.clamp(0.0, 1.0);
    (b.w / 2.0 * k, b.h / 2.0 * k)
}

/// Bar rectangles for the bars style: one per value (0..=1), bottom-aligned,
/// or centred vertically when mirrored.
pub fn bar_rects(b: RectF, values: &[f32], mirror: bool, thickness: f32) -> Vec<RectF> {
    let n = values.len().max(1) as f32;
    let slot = b.w / n;
    let bw = (slot * thickness.clamp(0.1, 1.0)).max(1.0);
    values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let h = (v.clamp(0.0, 1.0) * b.h).max(1.0);
            let x = b.x + i as f32 * slot + (slot - bw) / 2.0;
            let y = if mirror { b.y + (b.h - h) / 2.0 } else { b.bottom() - h };
            RectF::new(x, y, bw, h)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn now_playing_full_layout_fits_inside() {
        let b = RectF::new(100.0, 50.0, 600.0, 150.0);
        let l = now_playing_layout(b, true, true, true, true);
        let art = l.art.unwrap();
        assert!((art.w - art.h).abs() < 0.01, "square art");
        let narrow = now_playing_layout(RectF::new(0.0, 0.0, 200.0, 150.0), true, true, true, true).art.unwrap();
        assert!((narrow.w - narrow.h).abs() < 0.01 && narrow.y > 0.0, "square and centred when narrow: {narrow:?}");
        assert!(l.title.x > art.right() && l.title.y < l.artist.y);
        assert_eq!(l.buttons.len(), 3);
        let bar = l.bar.unwrap();
        assert!(bar.x > l.buttons[2].1.right());
        for r in [art, l.title, l.artist, l.source.unwrap(), bar, l.times.unwrap()] {
            assert!(r.x >= b.x && r.y >= b.y && r.right() <= b.right() + 0.01 && r.bottom() <= b.bottom() + 0.01, "{r:?}");
        }
    }

    #[test]
    fn now_playing_minimal_layout() {
        let l = now_playing_layout(RectF::new(0.0, 0.0, 300.0, 80.0), false, false, false, false);
        assert!(l.art.is_none() && l.source.is_none() && l.bar.is_none() && l.buttons.is_empty());
        assert!(l.title.h > l.artist.h);
    }

    #[test]
    fn launcher_auto_columns_suit_the_shape() {
        let tall = launcher_cells(RectF::new(0.0, 0.0, 100.0, 600.0), 6, 0, false);
        assert!(tall.iter().all(|c| c.cell.x == 0.0), "one column in a tall box");
        let wide = launcher_cells(RectF::new(0.0, 0.0, 600.0, 100.0), 6, 0, false);
        assert!(wide.iter().all(|c| c.cell.y == 0.0), "one row in a wide box");
        let fixed = launcher_cells(RectF::new(0.0, 0.0, 300.0, 300.0), 5, 2, true);
        assert_eq!(fixed[2].cell.y, fixed[3].cell.y);
        assert!(fixed[0].label.unwrap().y > fixed[0].icon.bottom());
        assert!(launcher_cells(RectF::new(0.0, 0.0, 10.0, 10.0), 0, 0, true).is_empty());
    }

    #[test]
    fn launcher_cells_do_not_overlap() {
        let cells = launcher_cells(RectF::new(0.0, 0.0, 400.0, 300.0), 7, 0, true);
        for (i, a) in cells.iter().enumerate() {
            for b in &cells[i + 1..] {
                let overlap = a.cell.x < b.cell.right() && b.cell.x < a.cell.right() && a.cell.y < b.cell.bottom() && b.cell.y < a.cell.bottom();
                assert!(!overlap, "{a:?} {b:?}");
            }
            assert!(a.icon.x >= a.cell.x && a.icon.right() <= a.cell.right() + 0.01);
        }
    }

    #[test]
    fn launcher_layout_insets_cells() {
        let b = RectF::new(0.0, 0.0, 200.0, 100.0);
        let c = launcher_layout(b, 1, 0, false);
        assert!(c[0].cell.x > 0.0 && c[0].cell.right() < 200.0);
    }

    #[test]
    fn ring_and_wave_geometry() {
        let b = RectF::new(0.0, 0.0, 100.0, 100.0);
        let (segs, width) = ring_segments(b, &[1.0, 0.0, 0.5, 0.5], 1.0);
        assert_eq!(segs.len(), 4);
        assert!(width >= 1.0);
        let ((x0, y0), (x1, y1)) = segs[0];
        assert!((x0 - 50.0).abs() < 1e-3 && y0 < 50.0 && y1 < y0 && (x1 - 50.0).abs() < 1e-3, "first segment points up");
        let pts = wave_points(b, &[0.0, 1.0, -1.0], 1.0);
        assert_eq!(pts, vec![(0.0, 50.0), (50.0, 0.0), (100.0, 100.0)]);
        assert_eq!(wave_points(b, &[1.0], -1.0)[0].1, 100.0, "mirrored");
        assert_eq!(pulse_radii(b, 1.0), (50.0, 50.0));
    }

    #[test]
    fn bars_bottom_aligned_or_mirrored() {
        let b = RectF::new(0.0, 0.0, 100.0, 50.0);
        let bars = bar_rects(b, &[0.0, 1.0, 0.5, 0.5], false, 0.5);
        assert_eq!(bars.len(), 4);
        assert_eq!(bars[1].h, 50.0);
        assert_eq!(bars[2].bottom(), 50.0);
        assert_eq!(bars[0].h, 1.0, "silent bars keep a sliver");
        let m = bar_rects(b, &[0.5], true, 1.0);
        assert_eq!((m[0].y, m[0].h), (12.5, 25.0));
    }

    fn close(a: (f64, f64), b: (f64, f64)) -> bool {
        (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9
    }

    #[test]
    fn gradient_directions() {
        let (s, e) = gradient_line(180.0, 100.0, 50.0); // top to bottom
        assert!(close(s, (50.0, 0.0)) && close(e, (50.0, 50.0)), "{s:?} {e:?}");
        let (s, e) = gradient_line(90.0, 100.0, 50.0); // left to right
        assert!(close(s, (0.0, 25.0)) && close(e, (100.0, 25.0)), "{s:?} {e:?}");
        let (s, e) = gradient_line(0.0, 100.0, 50.0); // bottom to top
        assert!(close(s, (50.0, 50.0)) && close(e, (50.0, 0.0)));
    }

    #[test]
    fn fill_crops_wide_image_to_monitor_aspect() {
        // 4000x1000 image on a 1920x1080 monitor: keep full height, crop width.
        let p = image_plan(4000, 1000, 1920, 1080, Fit::Fill);
        assert_eq!(p.src.h, 1000);
        assert_eq!(p.src.w, 1000 * 1920 / 1080);
        assert_eq!(p.src.x, (4000 - p.src.w) / 2);
        assert_eq!(p.dst, IRect { x: 0, y: 0, w: 1920, h: 1080 });
    }

    #[test]
    fn fill_crops_tall_image() {
        let p = image_plan(1000, 3000, 1920, 1080, Fit::Fill);
        assert_eq!(p.src.w, 1000);
        assert_eq!(p.src.h, 1000 * 1080 / 1920);
    }

    #[test]
    fn fit_letterboxes() {
        let p = image_plan(1000, 1000, 1920, 1080, Fit::Fit);
        assert_eq!(p.dst, IRect { x: 420, y: 0, w: 1080, h: 1080 });
        let p = image_plan(4000, 1000, 1920, 1080, Fit::Fit);
        assert_eq!(p.dst.w, 1920);
        assert_eq!(p.dst.h, 480);
    }

    #[test]
    fn center_crops_large_and_centres_small() {
        let p = image_plan(4000, 3000, 1920, 1080, Fit::Center);
        assert_eq!(p.src, IRect { x: 1040, y: 960, w: 1920, h: 1080 });
        assert_eq!(p.dst, IRect { x: 0, y: 0, w: 1920, h: 1080 });
        let p = image_plan(100, 50, 1920, 1080, Fit::Center);
        assert_eq!(p.dst, IRect { x: 910, y: 515, w: 100, h: 50 });
    }

    #[test]
    fn stretch_and_tile() {
        assert_eq!(image_plan(10, 10, 1920, 1080, Fit::Stretch).dst, IRect { x: 0, y: 0, w: 1920, h: 1080 });
        assert_eq!(image_plan(64, 32, 1920, 1080, Fit::Tile).dst, IRect { x: 0, y: 0, w: 64, h: 32 });
    }

    #[test]
    fn degenerate_sizes_do_not_panic() {
        for fit in Fit::ALL {
            let p = image_plan(0, 0, 0, 0, fit);
            assert!(p.src.w >= 1 && p.src.h >= 1 && p.dst.w >= 1 && p.dst.h >= 1, "{fit:?}");
        }
    }

    #[test]
    fn pc_stats_rows_stay_inside_and_never_overlap() {
        for (w, h) in [(400.0, 260.0), (90.0, 600.0), (900.0, 40.0)] {
            let b = RectF::new(10.0, 20.0, w, h);
            for n in 1..=5 {
                let rows = pc_stats_layout(b, &vec![true; n]);
                assert_eq!(rows.len(), n);
                let mut y = b.y;
                for r in rows {
                    let bar = r.bar.unwrap();
                    assert!(r.label.y >= y - 0.01 && bar.bottom() <= b.bottom() + 2.0, "{w}x{h} n={n}: {r:?}");
                    assert_eq!(r.stacked, r.value.x == r.label.x);
                    assert!(r.stacked || r.label.right() <= r.value.x + 0.01);
                    assert!(r.value.right() <= b.right() + 0.01);
                    y = bar.bottom() - 2.0;
                }
            }
        }
        assert!(pc_stats_layout(RectF::new(0.0, 0.0, 10.0, 10.0), &[]).is_empty());
    }
}

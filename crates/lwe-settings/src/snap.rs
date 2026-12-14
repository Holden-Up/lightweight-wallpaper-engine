//! Snapping for the widget editor: smart guides (monitor edges/centre and
//! other widgets) and an optional grid. Pure, in monitor pixels.

/// A box as (left, top, right, bottom).
pub type Box4 = [f32; 4];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DragKind {
    /// The whole box moves.
    Move,
    /// The bottom-right corner moves.
    Resize,
}

/// A guide line to draw: vertical at x, or horizontal at y (monitor px).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Guide {
    V(f32),
    H(f32),
}

pub struct SnapInput<'a> {
    /// Monitor size.
    pub size: (f32, f32),
    /// Other widgets' boxes (smart-guide targets).
    pub others: &'a [Box4],
    pub smart_guides: bool,
    /// Grid spacing as a fraction of the monitor, if the grid is on.
    pub grid: Option<f32>,
    /// How close (monitor px) an edge must be to snap.
    pub threshold: f32,
}

/// Best snap for some features along one axis: the shift that moves the
/// closest feature onto a target, if within the threshold. `guide` says
/// whether to draw the target as a guide line.
fn best(features: &[f32], targets: &[(f32, bool)], threshold: f32) -> Option<(f32, f32, bool)> {
    let mut found: Option<(f32, f32, bool)> = None; // (shift, target, guide)
    for &f in features {
        for &(t, guide) in targets {
            let d = t - f;
            if d.abs() <= threshold && found.is_none_or(|(s, ..)| d.abs() < s.abs()) {
                found = Some((d, t, guide));
            }
        }
    }
    found
}

/// Snap `b` (dragged as `kind`). Returns the snapped box and guides to show.
pub fn snap(b: Box4, kind: DragKind, inp: &SnapInput) -> (Box4, Vec<Guide>) {
    let (w, h) = inp.size;
    let mut tx: Vec<(f32, bool)> = Vec::new();
    let mut ty: Vec<(f32, bool)> = Vec::new();
    if inp.smart_guides {
        tx.extend([0.0, w / 2.0, w].map(|x| (x, true)));
        ty.extend([0.0, h / 2.0, h].map(|y| (y, true)));
        for o in inp.others {
            tx.extend([o[0], (o[0] + o[2]) / 2.0, o[2]].map(|x| (x, true)));
            ty.extend([o[1], (o[1] + o[3]) / 2.0, o[3]].map(|y| (y, true)));
        }
    }
    if let Some(g) = inp.grid.filter(|g| *g > 0.0) {
        let (sx, sy) = (g * w, g * h);
        let nx = (w / sx).ceil() as i32;
        let ny = (h / sy).ceil() as i32;
        tx.extend((0..=nx).map(|i| (i as f32 * sx, false)));
        ty.extend((0..=ny).map(|i| (i as f32 * sy, false)));
    }
    let [l, t, r, bt] = b;
    let (fx, fy): (Vec<f32>, Vec<f32>) = match kind {
        DragKind::Move => (vec![l, (l + r) / 2.0, r], vec![t, (t + bt) / 2.0, bt]),
        DragKind::Resize => (vec![r], vec![bt]),
    };
    let mut out = b;
    let mut guides = Vec::new();
    if let Some((dx, x, guide)) = best(&fx, &tx, inp.threshold) {
        match kind {
            DragKind::Move => {
                out[0] += dx;
                out[2] += dx;
            }
            DragKind::Resize => out[2] += dx,
        }
        if guide {
            guides.push(Guide::V(x));
        }
    }
    if let Some((dy, y, guide)) = best(&fy, &ty, inp.threshold) {
        match kind {
            DragKind::Move => {
                out[1] += dy;
                out[3] += dy;
            }
            DragKind::Resize => out[3] += dy,
        }
        if guide {
            guides.push(Guide::H(y));
        }
    }
    (out, guides)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(others: &[Box4], guides: bool, grid: Option<f32>) -> SnapInput<'_> {
        SnapInput {
            size: (1000.0, 500.0),
            others,
            smart_guides: guides,
            grid,
            threshold: 8.0,
        }
    }

    #[test]
    fn snaps_to_monitor_centre_with_guide() {
        // Box centre at x=495 → snaps to 500.
        let (b, g) = snap(
            [395.0, 100.0, 595.0, 150.0],
            DragKind::Move,
            &input(&[], true, None),
        );
        assert_eq!(b, [400.0, 100.0, 600.0, 150.0]);
        assert!(g.contains(&Guide::V(500.0)));
    }

    #[test]
    fn snaps_to_other_widget_edges() {
        let others = [[100.0, 300.0, 300.0, 400.0]];
        let (b, g) = snap(
            [304.0, 20.0, 404.0, 60.0],
            DragKind::Move,
            &input(&others, true, None),
        );
        assert_eq!(b[0], 300.0, "left edge onto the other's right edge");
        assert_eq!(g, vec![Guide::V(300.0)]);
    }

    #[test]
    fn far_from_everything_does_not_move() {
        let b = [123.0, 77.0, 223.0, 177.0];
        assert_eq!(
            snap(b, DragKind::Move, &input(&[], true, None)),
            (b, vec![])
        );
    }

    #[test]
    fn disabled_guides_never_snap() {
        let b = [395.0, 100.0, 595.0, 150.0];
        assert_eq!(snap(b, DragKind::Move, &input(&[], false, None)).0, b);
    }

    #[test]
    fn grid_snaps_without_guides() {
        // 10% grid → lines every 100 px horizontally.
        let (b, g) = snap(
            [203.0, 13.0, 293.0, 53.0],
            DragKind::Move,
            &input(&[], false, Some(0.1)),
        );
        assert_eq!(b[0], 200.0);
        assert!(g.is_empty());
    }

    #[test]
    fn resize_moves_only_the_corner() {
        let (b, _) = snap(
            [100.0, 100.0, 497.0, 247.0],
            DragKind::Resize,
            &input(&[], true, None),
        );
        assert_eq!(b, [100.0, 100.0, 500.0, 250.0]);
    }
}

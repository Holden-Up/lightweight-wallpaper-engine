//! Integer screen geometry and the "is this monitor hidden by windows?" test.
//! Pure, so it can be unit-tested.

/// A screen rectangle in physical pixels, as Win32 reports them (edges, not size).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self { left, top, right, bottom }
    }
    pub fn width(&self) -> i32 {
        (self.right - self.left).max(0)
    }
    pub fn height(&self) -> i32 {
        (self.bottom - self.top).max(0)
    }
    pub fn area(&self) -> i64 {
        self.width() as i64 * self.height() as i64
    }
    pub fn intersect(&self, other: &Rect) -> Rect {
        Rect {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        }
    }
}

/// Pieces of `r` left after cutting out `cut` (at most 4 rects).
pub fn subtract(r: &Rect, cut: &Rect) -> Vec<Rect> {
    let i = r.intersect(cut);
    if i.area() == 0 {
        return vec![*r];
    }
    [
        Rect::new(r.left, r.top, r.right, i.top),       // above
        Rect::new(r.left, i.bottom, r.right, r.bottom), // below
        Rect::new(r.left, i.top, i.left, i.bottom),     // left
        Rect::new(i.right, i.top, r.right, i.bottom),   // right
    ]
    .into_iter()
    .filter(|p| p.area() > 0)
    .collect()
}

/// Above this many fragments, give up and treat the area as visible (never wrongly pauses).
const MAX_FRAGMENTS: usize = 4096;

/// True if the union of `windows` hides at least `threshold` of `area`.
/// Every top-level window sits above the wallpaper, so z-order between them doesn't matter.
pub fn union_covers(windows: &[Rect], area: &Rect, threshold: f64) -> bool {
    let total = area.area();
    if total == 0 {
        return false;
    }
    let allowed_visible = total as f64 * (1.0 - threshold);
    let hidden_enough = |visible: &[Rect]| visible.iter().map(Rect::area).sum::<i64>() as f64 <= allowed_visible;
    let mut visible = vec![*area];
    for w in windows {
        visible = visible.iter().flat_map(|v| subtract(v, w)).collect();
        if visible.len() > MAX_FRAGMENTS {
            return false;
        }
        if hidden_enough(&visible) {
            return true;
        }
    }
    hidden_enough(&visible)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK: Rect = Rect::new(0, 0, 1920, 1040); // 1080p minus taskbar
    const T: f64 = 0.95;

    #[test]
    fn maximized_window_covers_work_area() {
        // Maximized windows overhang the work area by a few pixels on each side.
        assert!(union_covers(&[Rect::new(-8, -8, 1928, 1048)], &WORK, T));
    }

    #[test]
    fn fullscreen_window_covers() {
        assert!(union_covers(&[Rect::new(0, 0, 1920, 1080)], &WORK, T));
    }

    #[test]
    fn half_snapped_window_does_not_cover() {
        assert!(!union_covers(&[Rect::new(0, 0, 960, 1040)], &WORK, T));
    }

    #[test]
    fn window_on_other_monitor_does_not_cover() {
        assert!(!union_covers(&[Rect::new(1920, 0, 3840, 1080)], &WORK, T));
    }

    #[test]
    fn zero_area_never_covered() {
        assert!(!union_covers(&[Rect::new(0, 0, 100, 100)], &Rect::default(), T));
    }

    #[test]
    fn subtract_middle_leaves_four_pieces_with_correct_area() {
        let r = Rect::new(0, 0, 100, 100);
        let parts = subtract(&r, &Rect::new(25, 25, 75, 75));
        assert_eq!(parts.len(), 4);
        assert_eq!(parts.iter().map(Rect::area).sum::<i64>(), 100 * 100 - 50 * 50);
    }

    #[test]
    fn subtract_disjoint_keeps_rect() {
        let r = Rect::new(0, 0, 10, 10);
        assert_eq!(subtract(&r, &Rect::new(20, 20, 30, 30)), vec![r]);
    }

    #[test]
    fn stacked_windows_cover_together() {
        // Portrait monitor tiled by three windows, none covering it alone.
        let work = Rect::new(0, 0, 1080, 1880);
        let wins = [Rect::new(0, 0, 1080, 600), Rect::new(0, 600, 1080, 1200), Rect::new(0, 1200, 1080, 1880)];
        assert!(wins.iter().all(|w| !union_covers(std::slice::from_ref(w), &work, T)));
        assert!(union_covers(&wins, &work, T));
    }

    #[test]
    fn overlapping_windows_with_gap_do_not_cover() {
        let work = Rect::new(0, 0, 1000, 1000);
        let wins = [Rect::new(0, 0, 1000, 600), Rect::new(0, 400, 1000, 800)]; // bottom 20% visible
        assert!(!union_covers(&wins, &work, T));
    }

    #[test]
    fn union_with_no_windows_is_visible() {
        assert!(!union_covers(&[], &WORK, T));
    }
}

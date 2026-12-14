//! When the engine draws nothing at all.

/// System-wide reasons to stop rendering everything.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GlobalState {
    pub locked: bool,
    pub display_off: bool,
    pub user_paused: bool,
    pub on_battery: bool,
}

impl GlobalState {
    /// True if nothing should be drawn. `pause_on_battery` comes from the config.
    pub fn halted(&self, pause_on_battery: bool) -> bool {
        self.locked || self.display_off || self.user_paused || (self.on_battery && pause_on_battery)
    }
}

/// Whether a monitor should draw right now.
pub fn monitor_active(global: &GlobalState, pause_on_battery: bool, occluded: bool) -> bool {
    !global.halted(pause_on_battery) && !occluded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pause_rules() {
        let mut g = GlobalState::default();
        assert!(monitor_active(&g, false, false));
        assert!(!monitor_active(&g, false, true));
        g.on_battery = true; // battery alone doesn't halt unless configured to
        assert!(monitor_active(&g, false, false));
        assert!(!monitor_active(&g, true, false));
        for g in [
            GlobalState { locked: true, ..Default::default() },
            GlobalState { display_off: true, ..Default::default() },
            GlobalState { user_paused: true, ..Default::default() },
        ] {
            assert!(!monitor_active(&g, false, false), "{g:?}");
        }
    }
}

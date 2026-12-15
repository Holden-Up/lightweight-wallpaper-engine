//! Engine side of the PC stats widget: read the PC's numbers on a timer, but
//! only while a visible widget shows them, and redraw only what changed.

use super::*;

/// The first read only sets a baseline (CPU, disk and network are differences
/// between two reads), so the second follows quickly.
const FIRST_GAP_MS: u32 = 700;

/// Present while the timer runs.
pub(super) struct StatsPoll {
    sampler: Sampler,
    needs: Needs,
    /// The armed timer period.
    period_ms: u32,
}

impl App {
    /// Start, adjust or stop reading. Called whenever visibility can change
    /// (windows, lock, pause, battery, config).
    pub(super) fn update_stats(&mut self) {
        let pause_on_battery = self.config.performance.pause_on_battery;
        let mut needs = Needs::default();
        let mut secs = u32::MAX;
        for s in self.surfaces.iter().filter(|s| monitor_active(&self.global, pause_on_battery, s.occluded)) {
            for w in s.content.iter().flat_map(Content::pc_stats) {
                needs.add(&w.cfg);
                secs = secs.min(w.cfg.update_secs);
            }
        }
        if needs.is_empty() {
            if self.stats_poll.take().is_some() {
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), TIMER_STATS);
                }
            }
            return;
        }
        match &mut self.stats_poll {
            Some(p) => {
                p.needs = needs;
                // Re-arm only for a new period: the settings app saves many
                // times a second during a drag, which would starve the timer.
                if p.period_ms != FIRST_GAP_MS && p.period_ms != secs * 1000 {
                    self.arm_stats(secs * 1000);
                }
            }
            None => {
                // A fresh sampler: an old baseline would average over the pause.
                let mut sampler = Sampler::default();
                let first = sampler.sample(&needs);
                self.stats_poll = Some(StatsPoll { sampler, needs, period_ms: 0 });
                // Until the second read, keep showing the last known rates.
                let old = std::mem::take(&mut self.stats);
                self.stats = Stats { cpu: old.cpu, network: old.network, activity: old.activity, ..first };
                self.arm_stats(FIRST_GAP_MS);
            }
        }
    }

    fn arm_stats(&mut self, period_ms: u32) {
        if let Some(p) = &mut self.stats_poll {
            p.period_ms = period_ms;
            unsafe {
                SetTimer(Some(self.hwnd), TIMER_STATS, period_ms, None);
            }
        }
    }

    pub(super) fn stats_tick(&mut self) {
        let Some(p) = &mut self.stats_poll else { return };
        let new = p.sampler.sample(&p.needs);
        if p.period_ms == FIRST_GAP_MS {
            p.period_ms = 0;
            self.update_stats(); // settle into the configured period
        }
        let now = Instant::now();
        let mut changed = false;
        for s in &mut self.surfaces {
            if s.content.iter().flat_map(Content::pc_stats).any(|w| w.looks_different(&self.stats, &new)) {
                s.next_due = Some(now);
                changed = true;
            }
        }
        self.stats = new;
        if changed {
            self.redraw(false);
        }
    }
}

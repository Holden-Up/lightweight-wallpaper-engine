//! Clock text formatting and tick timing (pure).

use crate::config::DateFormat;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct ClockTime {
    pub year: u16,
    /// 1..=12
    pub month: u16,
    pub day: u16,
    /// 0 = Sunday
    pub weekday: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
    pub millis: u16,
}

const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTHS: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November",
    "December",
];

impl ClockTime {
    fn weekday_name(&self) -> &'static str {
        DAYS[self.weekday as usize % 7]
    }
    fn month_name(&self) -> &'static str {
        MONTHS[(self.month as usize + 11) % 12]
    }

    pub fn time_text(&self, hour24: bool, seconds: bool) -> String {
        let (h, suffix) = if hour24 {
            (self.hour, "")
        } else {
            let h12 = match self.hour % 12 {
                0 => 12,
                h => h,
            };
            (h12, if self.hour < 12 { " AM" } else { " PM" })
        };
        let hh = if hour24 { format!("{h:02}") } else { h.to_string() };
        if seconds {
            format!("{hh}:{:02}:{:02}{suffix}", self.minute, self.second)
        } else {
            format!("{hh}:{:02}{suffix}", self.minute)
        }
    }

    pub fn date_text(&self, fmt: DateFormat) -> String {
        match fmt {
            DateFormat::Long => format!("{}, {} {}", self.weekday_name(), self.month_name(), self.day),
            DateFormat::Short => format!("{}, {} {}", &self.weekday_name()[..3], &self.month_name()[..3], self.day),
            DateFormat::Iso => format!("{:04}-{:02}-{:02}", self.year, self.month, self.day),
            DateFormat::DayMonthYear => format!("{:02}/{:02}/{:04}", self.day, self.month, self.year),
            DateFormat::MonthDayYear => format!("{:02}/{:02}/{:04}", self.month, self.day, self.year),
        }
    }

    /// Milliseconds until the text next changes (next second or next minute).
    pub fn ms_until_change(&self, seconds: bool) -> u32 {
        let pos = if seconds { self.millis as u32 } else { self.second as u32 * 1000 + self.millis as u32 };
        ms_until_next_tick(pos, if seconds { 1000 } else { 60_000 })
    }
}

/// Milliseconds until the next multiple of `period_ms`, given the current
/// position within the period. Never returns 0 so a timer can't spin.
pub fn ms_until_next_tick(pos_in_period_ms: u32, period_ms: u32) -> u32 {
    let period = period_ms.max(1);
    (period - pos_in_period_ms % period).max(1)
}

/// The lines a clock widget shows, top to bottom.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LineKind {
    Label,
    Time,
    Date,
}

/// Each line with its share of the widget's height (shares sum to 1).
/// The engine and the settings preview both lay clocks out with this.
pub fn line_shares(has_label: bool, show_date: bool) -> Vec<(LineKind, f32)> {
    let mut parts = Vec::with_capacity(3);
    if has_label {
        parts.push((LineKind::Label, 0.18));
    }
    parts.push((LineKind::Time, 0.58));
    if show_date {
        parts.push((LineKind::Date, 0.24));
    }
    let total: f32 = parts.iter().map(|p| p.1).sum();
    parts.into_iter().map(|(k, s)| (k, s / total)).collect()
}

/// Every string a time line can be as wide as; fonts are sized to the widest.
/// Digits are drawn tabular, so one digit pattern is enough.
pub fn time_samples(hour24: bool, seconds: bool) -> Vec<String> {
    [0u16, 12]
        .iter()
        .map(|&hour| ClockTime { hour: hour + 10, minute: 0, ..Default::default() })
        .map(|t| t.time_text(hour24, seconds).replace(|c: char| c.is_ascii_digit(), "0"))
        .collect()
}

/// Every string a date line can be as wide as, for font sizing.
pub fn date_samples(fmt: DateFormat) -> Vec<String> {
    let mut out = Vec::new();
    for weekday in 0..7 {
        for month in 1..=12 {
            let t = ClockTime { year: 2000, month, day: 28, weekday, ..Default::default() };
            // Digits are tabular, so they all measure the same: normalize to dedupe.
            out.push(t.date_text(fmt).replace(|c: char| c.is_ascii_digit(), "0"));
        }
    }
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(hour: u16, minute: u16, second: u16) -> ClockTime {
        ClockTime { year: 2026, month: 12, day: 13, weekday: 0, hour, minute, second, millis: 250 }
    }

    #[test]
    fn twenty_four_hour() {
        assert_eq!(t(9, 5, 4).time_text(true, true), "09:05:04");
        assert_eq!(t(23, 59, 0).time_text(true, false), "23:59");
    }

    #[test]
    fn twelve_hour() {
        assert_eq!(t(0, 5, 4).time_text(false, true), "12:05:04 AM");
        assert_eq!(t(12, 0, 0).time_text(false, false), "12:00 PM");
        assert_eq!(t(13, 7, 9).time_text(false, true), "1:07:09 PM");
    }

    #[test]
    fn date_formats() {
        let d = t(0, 0, 0);
        assert_eq!(d.date_text(DateFormat::Long), "Sunday, December 13");
        assert_eq!(d.date_text(DateFormat::Short), "Sun, Dec 13");
        assert_eq!(d.date_text(DateFormat::Iso), "2026-12-13");
        assert_eq!(d.date_text(DateFormat::DayMonthYear), "13/12/2026");
        assert_eq!(d.date_text(DateFormat::MonthDayYear), "12/13/2026");
    }

    #[test]
    fn out_of_range_fields_do_not_panic() {
        let d = ClockTime { weekday: 9, month: 0, ..Default::default() };
        assert_eq!(d.date_text(DateFormat::Short), "Tue, Dec 0");
    }

    #[test]
    fn change_timing() {
        assert_eq!(t(0, 0, 10).ms_until_change(true), 750);
        assert_eq!(t(0, 0, 10).ms_until_change(false), 60_000 - 10_250);
    }

    #[test]
    fn tick_waits_until_next_boundary() {
        assert_eq!(ms_until_next_tick(0, 1000), 1000);
        assert_eq!(ms_until_next_tick(250, 1000), 750);
        assert_eq!(ms_until_next_tick(999, 1000), 1);
        assert_eq!(ms_until_next_tick(1500, 1000), 500);
        assert_eq!(ms_until_next_tick(5, 0), 1); // degenerate period never spins
    }

    #[test]
    fn line_shares_sum_to_one() {
        for (label, date) in [(false, false), (true, false), (false, true), (true, true)] {
            let s = line_shares(label, date);
            assert!((s.iter().map(|p| p.1).sum::<f32>() - 1.0).abs() < 1e-6);
            assert_eq!(s.len(), 1 + label as usize + date as usize);
            assert!(s.iter().any(|p| p.0 == LineKind::Time));
        }
    }

    #[test]
    fn samples_cover_am_and_pm() {
        let s = time_samples(false, true);
        assert!(s.contains(&"00:00:00 AM".to_string()) && s.contains(&"00:00:00 PM".to_string()), "{s:?}");
        assert_eq!(time_samples(true, false), vec!["00:00".to_string(), "00:00".to_string()]);
        assert!(date_samples(DateFormat::Long).contains(&"Wednesday, September 00".to_string()));
        assert_eq!(date_samples(DateFormat::Iso).len(), 1);
    }
}

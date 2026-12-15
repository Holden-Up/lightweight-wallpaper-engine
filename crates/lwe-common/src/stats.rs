//! PC performance numbers for the PC stats widget: what to read, how to read
//! it ([`Sampler`], Windows only) and how to word it ([`rows`], shared by the
//! engine and the settings preview).

use crate::config::PcStatsWidget;
use std::collections::{BTreeMap, BTreeSet};

/// Bytes in use out of a total.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Usage {
    pub used: u64,
    pub total: u64,
}

/// Bytes per second in both directions (down/up, or read/write).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rates {
    pub input: u64,
    pub output: u64,
}

/// The latest numbers. `None` = not read yet, or this PC can't tell.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stats {
    /// 0–1 across all cores.
    pub cpu: Option<f32>,
    pub memory: Option<Usage>,
    pub network: Option<Rates>,
    pub space: BTreeMap<char, Usage>,
    pub activity: BTreeMap<char, Rates>,
}

impl Stats {
    /// Believable numbers for previews and render tests.
    pub fn sample(drive: char) -> Self {
        const GB: u64 = 1 << 30;
        Stats {
            cpu: Some(0.37),
            memory: Some(Usage { used: 12 * GB + GB / 2, total: 32 * GB }),
            network: Some(Rates { input: 3_600_000, output: 240_000 }),
            space: [(drive, Usage { used: 412 * GB, total: 931 * GB })].into(),
            activity: [(drive, Rates { input: 1_300_000, output: 340_000 })].into(),
        }
    }
}

/// What the visible widgets show, so nothing else is read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Needs {
    pub cpu: bool,
    pub memory: bool,
    pub network: bool,
    pub space: BTreeSet<char>,
    pub activity: BTreeSet<char>,
}

impl Needs {
    pub fn add(&mut self, w: &PcStatsWidget) {
        self.cpu |= w.show_cpu;
        self.memory |= w.show_memory;
        self.network |= w.show_network;
        if w.show_disk_space {
            self.space.insert(w.drive_letter());
        }
        if w.show_disk_activity {
            self.activity.insert(w.drive_letter());
        }
    }

    pub fn is_empty(&self) -> bool {
        *self == Needs::default()
    }
}

/// One line of the widget, ready to draw. Two equal rows look the same, so
/// comparing rows tells whether a redraw is needed.
#[derive(Clone, Debug, PartialEq)]
pub struct StatRow {
    pub label: String,
    pub value: String,
    /// How full the bar is, in percent (`None`: this row has no bar).
    pub percent: Option<u8>,
}

/// The rows `w` shows, in order.
pub fn rows(w: &PcStatsWidget, s: &Stats) -> Vec<StatRow> {
    const UNKNOWN: &str = "–";
    let drive = w.drive_letter();
    let usage = |u: Option<Usage>| {
        let percent = u.map_or(0, |u| percent(u.used as f64 / u.total.max(1) as f64));
        (u.map_or(UNKNOWN.into(), fmt_usage), Some(percent))
    };
    let rates = |r: Option<Rates>| (r.map_or(UNKNOWN.into(), fmt_rates), None);
    let cpu = s.cpu.map(|c| percent(c as f64));
    [
        (w.show_cpu, "CPU".to_string(), (cpu.map_or(UNKNOWN.into(), |p| format!("{p}%")), Some(cpu.unwrap_or(0)))),
        (w.show_memory, "Memory".to_string(), usage(s.memory)),
        (w.show_disk_space, format!("Disk {drive}:"), usage(s.space.get(&drive).copied())),
        (w.show_disk_activity, format!("{drive}: read / write"), rates(s.activity.get(&drive).copied())),
        (w.show_network, "Network ↓ / ↑".to_string(), rates(s.network)),
    ]
    .into_iter()
    .filter(|(show, ..)| *show)
    .map(|(_, label, (value, percent))| StatRow { label, value, percent: percent.filter(|_| w.show_bars) })
    .collect()
}

fn percent(share: f64) -> u8 {
    (share.clamp(0.0, 1.0) * 100.0).round() as u8
}

/// "12.5 / 32.0 GB": one unit for both, so they compare at a glance.
fn fmt_usage(u: Usage) -> String {
    let (unit, name) = if u.total >= 1000 << 30 {
        (1u64 << 40, "TB")
    } else if u.total >= 1 << 30 {
        (1 << 30, "GB")
    } else {
        (1 << 20, "MB")
    };
    let (used, total) = (u.used as f64 / unit as f64, u.total as f64 / unit as f64);
    let digits = if total < 100.0 { 1 } else { 0 };
    format!("{used:.digits$} / {total:.digits$} {name}")
}

/// "3.4 / 0.2 MB/s", in the unit that suits the larger one.
fn fmt_rates(r: Rates) -> String {
    let (unit, name) = match r.input.max(r.output) {
        m if m >= 1000 << 20 => (1u64 << 30, "GB/s"),
        m if m >= 1000 << 10 => (1 << 20, "MB/s"),
        _ => (1 << 10, "KB/s"),
    };
    let one = |v: u64| {
        let v = v as f64 / unit as f64;
        // Whole KB: a decimal there is only noise.
        if v >= 10.0 || unit == 1 << 10 { format!("{v:.0}") } else { format!("{v:.1}") }
    };
    format!("{} / {} {name}", one(r.input), one(r.output))
}

#[cfg(windows)]
pub use windows_impl::{Sampler, is_local, local_drives};

#[cfg(windows)]
mod windows_impl {
    use super::*;
    use std::time::Instant;
    use windows::Win32::Foundation::{CloseHandle, FILETIME};
    use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
    use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows::Win32::Storage::FileSystem::*;
    use windows::Win32::System::IO::DeviceIoControl;
    use windows::Win32::System::Ioctl::{DISK_PERFORMANCE, IOCTL_DISK_PERFORMANCE};
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    use windows::Win32::System::Threading::GetSystemTimes;
    use windows::core::HSTRING;

    // Not worth the Win32_System_WindowsProgramming feature for two constants.
    const DRIVE_REMOVABLE: u32 = 2;
    const DRIVE_FIXED: u32 = 3;

    /// Cumulative byte counters and when they were read.
    #[derive(Clone, Copy)]
    struct Counters {
        at: Instant,
        input: u64,
        output: u64,
    }

    impl Counters {
        fn rates_since(&self, before: &Counters) -> Option<Rates> {
            let secs = self.at.duration_since(before.at).as_secs_f64();
            // A counter that went backwards was reset (adapter re-plugged).
            let per_sec = |now: u64, then: u64| (now.saturating_sub(then) as f64 / secs) as u64;
            (secs > 0.0).then(|| Rates { input: per_sec(self.input, before.input), output: per_sec(self.output, before.output) })
        }
    }

    /// Reads [`Stats`]. CPU, disk activity and network are differences between
    /// two reads, so it keeps the previous counters; the first read has none.
    #[derive(Default)]
    pub struct Sampler {
        /// (idle, total) CPU time.
        cpu: Option<(u64, u64)>,
        network: Option<Counters>,
        activity: BTreeMap<char, Counters>,
    }

    impl Sampler {
        /// A few quick system calls: safe on a UI thread.
        pub fn sample(&mut self, needs: &Needs) -> Stats {
            let mut out = Stats::default();
            // Forget baselines of rows nobody shows now: much later they would
            // give an average over all the time in between.
            self.cpu = self.cpu.filter(|_| needs.cpu);
            self.network = self.network.filter(|_| needs.network);
            self.activity.retain(|d, _| needs.activity.contains(d));
            if needs.cpu {
                let now = cpu_times();
                if let (Some((idle0, total0)), Some((idle, total))) = (self.cpu, now) {
                    let (idle, total) = (idle.saturating_sub(idle0), total.saturating_sub(total0));
                    out.cpu = (total > 0).then(|| (1.0 - idle as f64 / total as f64).clamp(0.0, 1.0) as f32);
                }
                self.cpu = now;
            }
            if needs.memory {
                out.memory = memory();
            }
            if needs.network {
                let now = network_counters();
                out.network = now.zip(self.network).and_then(|(now, before)| now.rates_since(&before));
                self.network = now;
            }
            // Network drives could block for seconds: local ones only.
            for &d in needs.space.iter().filter(|d| is_local(**d)) {
                if let Some(u) = disk_space(d) {
                    out.space.insert(d, u);
                }
            }
            for &d in needs.activity.iter().filter(|d| is_local(**d)) {
                let Some(now) = disk_counters(d) else { continue };
                if let Some(r) = self.activity.insert(d, now).and_then(|before| now.rates_since(&before)) {
                    out.activity.insert(d, r);
                }
            }
            out
        }
    }

    /// A drive in this PC, not one mapped to another computer.
    pub fn is_local(letter: char) -> bool {
        matches!(unsafe { GetDriveTypeW(&HSTRING::from(format!("{letter}:\\"))) }, DRIVE_FIXED | DRIVE_REMOVABLE)
    }

    /// Letters of this PC's own drives (no network or optical ones).
    pub fn local_drives() -> Vec<char> {
        let mask = unsafe { GetLogicalDrives() };
        ('A'..='Z').enumerate().filter(|(i, c)| mask & (1 << i) != 0 && is_local(*c)).map(|(_, c)| c).collect()
    }

    fn cpu_times() -> Option<(u64, u64)> {
        let (mut idle, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
        unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).ok()? };
        let t = |f: FILETIME| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64;
        // Kernel time includes idle time.
        Some((t(idle), t(kernel) + t(user)))
    }

    fn memory() -> Option<Usage> {
        let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        unsafe { GlobalMemoryStatusEx(&mut m).ok()? };
        Some(Usage { used: m.ullTotalPhys.saturating_sub(m.ullAvailPhys), total: m.ullTotalPhys })
    }

    fn disk_space(letter: char) -> Option<Usage> {
        let (mut total, mut free) = (0u64, 0u64);
        unsafe { GetDiskFreeSpaceExW(&HSTRING::from(format!("{letter}:\\")), None, Some(&mut total), Some(&mut free)).ok()? };
        Some(Usage { used: total.saturating_sub(free), total })
    }

    /// Opened per read: a handle kept open would block ejecting a USB drive.
    fn disk_counters(letter: char) -> Option<Counters> {
        let mut p = DISK_PERFORMANCE::default();
        unsafe {
            // No access rights requested: works without admin.
            let name = HSTRING::from(format!(r"\\.\{letter}:"));
            let h = CreateFileW(&name, 0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None).ok()?;
            let mut got = 0u32;
            let r = DeviceIoControl(
                h,
                IOCTL_DISK_PERFORMANCE,
                None,
                0,
                Some(&mut p as *mut _ as *mut _),
                size_of::<DISK_PERFORMANCE>() as u32,
                Some(&mut got),
                None,
            );
            let _ = CloseHandle(h);
            r.ok()?;
        }
        Some(Counters { at: Instant::now(), input: p.BytesRead.max(0) as u64, output: p.BytesWritten.max(0) as u64 })
    }

    /// Bytes through every connected physical adapter. VPNs and virtual
    /// switches run on top of one, so counting them too would double it.
    fn network_counters() -> Option<Counters> {
        const HARDWARE: u8 = 1; // InterfaceAndOperStatusFlags: HardwareInterface
        const FILTER: u8 = 2; // ... FilterInterface (a layer on another adapter)
        let (mut input, mut output) = (0u64, 0u64);
        unsafe {
            let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
            GetIfTable2(&mut table).ok().ok()?;
            let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
            for r in rows {
                let flags = r.InterfaceAndOperStatusFlags._bitfield;
                if r.OperStatus == IfOperStatusUp && flags & HARDWARE != 0 && flags & FILTER == 0 {
                    input += r.InOctets;
                    output += r.OutOctets;
                }
            }
            FreeMibTable(table as *const _);
        }
        Some(Counters { at: Instant::now(), input, output })
    }

    #[cfg(test)]
    mod tests {
        //! These run against the real Windows machine.
        use super::*;
        use std::time::Duration;

        #[test]
        fn reads_this_pc() {
            let drive = local_drives().into_iter().find(|d| *d == 'C').expect("C: drive");
            let mut needs = Needs::default();
            needs.add(&PcStatsWidget { drive: format!("{drive}:"), ..Default::default() });
            let mut s = Sampler::default();
            let first = s.sample(&needs);
            assert!(first.cpu.is_none() && first.network.is_none() && first.activity.is_empty(), "no baseline yet");
            let mem = first.memory.unwrap();
            assert!(mem.used > 0 && mem.used < mem.total);
            let space = first.space[&drive];
            assert!(space.used > 0 && space.used < space.total);
            // Write 32 MB straight to disk: the activity counter must see it.
            let path = std::env::temp_dir().join(format!("lwe-stats-{}", std::process::id()));
            let f = std::fs::File::create(&path).unwrap();
            std::io::Write::write_all(&mut &f, &vec![7u8; 32 << 20]).unwrap();
            f.sync_all().unwrap();
            drop(f);
            let _ = std::fs::remove_file(path);
            std::thread::sleep(Duration::from_millis(300));
            let t = Instant::now();
            let second = s.sample(&needs);
            println!("sampled in {:?}: {second:?}", t.elapsed());
            assert!((0.0..=1.0).contains(&second.cpu.unwrap()));
            assert!(second.network.is_some());
            assert!(second.activity[&drive].output > 1 << 20, "{:?}", second.activity);
        }

        #[test]
        fn reads_only_what_is_needed() {
            let needs = Needs { memory: true, ..Default::default() };
            let s = Sampler::default().sample(&needs);
            assert!(s.memory.is_some());
            assert_eq!(Stats { memory: None, ..s }, Stats::default());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_rows_are_left_out_and_not_needed() {
        let all = PcStatsWidget::default();
        let labels: Vec<String> = rows(&all, &Stats::sample('C')).into_iter().map(|r| r.label).collect();
        assert_eq!(labels, ["CPU", "Memory", "Disk C:", "C: read / write", "Network ↓ / ↑"]);
        let some = PcStatsWidget { show_cpu: false, show_disk_space: false, show_network: false, ..all };
        let r = rows(&some, &Stats::sample('C'));
        assert_eq!(r.len(), 2);
        let mut n = Needs::default();
        n.add(&some);
        assert_eq!(n, Needs { memory: true, activity: ['C'].into(), ..Default::default() });
        assert!(Needs::default().is_empty() && !n.is_empty());
    }

    #[test]
    fn unknown_values_show_a_dash() {
        for r in rows(&PcStatsWidget::default(), &Stats::default()) {
            assert_eq!(r.value, "–", "{}", r.label);
        }
    }

    #[test]
    fn wording() {
        const GB: u64 = 1 << 30;
        assert_eq!(fmt_usage(Usage { used: 12 * GB + GB / 2, total: 32 * GB }), "12.5 / 32.0 GB");
        assert_eq!(fmt_usage(Usage { used: 412 * GB, total: 931 * GB }), "412 / 931 GB");
        assert_eq!(fmt_usage(Usage { used: 1024 * GB, total: 3725 * GB }), "1.0 / 3.6 TB");
        assert_eq!(fmt_rates(Rates { input: 0, output: 0 }), "0 / 0 KB/s");
        assert_eq!(fmt_rates(Rates { input: 5 << 20, output: 200 << 10 }), "5.0 / 0.2 MB/s");
        assert_eq!(fmt_rates(Rates { input: 90 << 20, output: 0 }), "90 / 0.0 MB/s");
    }
}

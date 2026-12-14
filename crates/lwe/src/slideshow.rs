//! Slideshow state: which image is showing and when the next one is due.
//! Only the image on screen is ever decoded; the rest are just paths.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};


pub struct Slideshow {
    folder: String,
    interval: Duration,
    shuffle: bool,
    files: Vec<PathBuf>,
    index: usize,
    next: Instant,
    rng: u64,
}

fn list_images(folder: &str) -> Vec<PathBuf> {
    lwe_common::images::list_images(folder).unwrap_or_else(|| {
        crate::log!("slideshow: cannot read folder {folder:?}");
        Vec::new()
    })
}

impl Slideshow {
    pub fn new(folder: &str, interval_secs: u32, shuffle: bool, now: Instant) -> Self {
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1);
        Self::from_files(folder, list_images(folder), interval_secs, shuffle, now, seed)
    }

    fn from_files(folder: &str, files: Vec<PathBuf>, interval_secs: u32, shuffle: bool, now: Instant, seed: u64) -> Self {
        let mut s = Self {
            folder: folder.to_string(),
            interval: Duration::from_secs(interval_secs.max(1) as u64),
            shuffle,
            files,
            index: 0,
            next: now + Duration::from_secs(interval_secs.max(1) as u64),
            rng: seed | 1,
        };
        if shuffle {
            s.shuffle_files();
        }
        s
    }

    pub fn same_settings(&self, folder: &str, interval_secs: u32, shuffle: bool) -> bool {
        self.folder == folder && self.interval == Duration::from_secs(interval_secs.max(1) as u64) && self.shuffle == shuffle
    }

    fn next_random(&mut self) -> u64 {
        // xorshift64: plenty for picking a picture order.
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        self.rng
    }

    fn shuffle_files(&mut self) {
        for i in (1..self.files.len()).rev() {
            let j = (self.next_random() % (i as u64 + 1)) as usize;
            self.files.swap(i, j);
        }
    }

    pub fn current(&self) -> Option<&Path> {
        self.files.get(self.index).map(PathBuf::as_path)
    }

    /// When the picture next changes (None if there's nothing to cycle through).
    pub fn next_change(&self) -> Option<Instant> {
        (self.files.len() > 1).then_some(self.next)
    }

    /// Move to the next picture if its time has come. Returns true if it changed.
    /// After a full cycle the folder is re-read, picking up added/removed files.
    pub fn advance_if_due(&mut self, now: Instant) -> bool {
        if now < self.next {
            return false;
        }
        self.next = now + self.interval;
        if self.files.len() < 2 {
            return false;
        }
        let before = self.current().map(Path::to_path_buf);
        self.index += 1;
        if self.index >= self.files.len() {
            self.index = 0;
            let fresh = list_images(&self.folder);
            if !fresh.is_empty() {
                self.files = fresh;
            }
            if self.shuffle {
                self.shuffle_files();
            }
        }
        self.current().map(Path::to_path_buf) != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(n: usize) -> Vec<PathBuf> {
        (0..n).map(|i| PathBuf::from(format!("img{i}.jpg"))).collect()
    }

    #[test]
    fn advances_only_when_due() {
        let t0 = Instant::now();
        let mut s = Slideshow::from_files("x", files(3), 10, false, t0, 1);
        assert_eq!(s.current(), Some(Path::new("img0.jpg")));
        assert!(!s.advance_if_due(t0 + Duration::from_secs(5)));
        assert!(s.advance_if_due(t0 + Duration::from_secs(10)));
        assert_eq!(s.current(), Some(Path::new("img1.jpg")));
        assert_eq!(s.next_change(), Some(t0 + Duration::from_secs(20)));
    }

    #[test]
    fn single_image_never_schedules() {
        let t0 = Instant::now();
        let mut s = Slideshow::from_files("x", files(1), 10, false, t0, 1);
        assert_eq!(s.next_change(), None);
        assert!(!s.advance_if_due(t0 + Duration::from_secs(60)));
        let empty = Slideshow::from_files("x", vec![], 10, true, t0, 1);
        assert_eq!(empty.current(), None);
        assert_eq!(empty.next_change(), None);
    }

    #[test]
    fn shuffle_is_a_permutation() {
        let s = Slideshow::from_files("x", files(20), 10, true, Instant::now(), 12345);
        let mut got = s.files.clone();
        got.sort();
        let mut want = files(20);
        want.sort();
        assert_eq!(got, want);
        assert_ne!(s.files, files(20), "order changed");
    }

    #[test]
    fn same_settings_detects_changes() {
        let s = Slideshow::from_files("a", files(2), 30, false, Instant::now(), 1);
        assert!(s.same_settings("a", 30, false));
        assert!(!s.same_settings("b", 30, false));
        assert!(!s.same_settings("a", 31, false));
        assert!(!s.same_settings("a", 30, true));
    }
}

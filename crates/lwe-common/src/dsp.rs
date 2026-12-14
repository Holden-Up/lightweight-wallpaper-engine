//! Audio analysis and colour math for the visualizer (pure, tested).
//! The FFT itself runs in the engine; this turns its output into bars.

use crate::config::Color;

/// Hann window coefficients (reduces spectral leakage before the FFT).
pub fn hann(n: usize) -> Vec<f32> {
    if n < 2 {
        return vec![1.0; n];
    }
    (0..n).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / (n - 1) as f32).cos()).collect()
}

/// Lowest and highest frequencies shown (music lives here).
pub const MIN_HZ: f32 = 40.0;
pub const MAX_HZ: f32 = 16_000.0;
/// Level (in dB below full scale) that maps to an empty bar.
const FLOOR_DB: f32 = -70.0;

/// Group FFT magnitudes into `count` log-spaced bands, each 0..=1.
/// `mags[i]` is the magnitude of bin i for an FFT of `fft_len` samples.
pub fn bands(mags: &[f32], sample_rate: u32, fft_len: usize, count: usize) -> Vec<f32> {
    if count == 0 || mags.is_empty() || fft_len == 0 || sample_rate == 0 {
        return vec![0.0; count];
    }
    let hz_per_bin = sample_rate as f32 / fft_len as f32;
    let top = MAX_HZ.min(sample_rate as f32 / 2.0);
    let ratio = (top / MIN_HZ).max(1.0);
    // Normalize so a full-scale sine with a Hann window reads ~0 dB.
    let norm = 4.0 / fft_len as f32;
    (0..count)
        .map(|b| {
            let lo = MIN_HZ * ratio.powf(b as f32 / count as f32);
            let hi = MIN_HZ * ratio.powf((b + 1) as f32 / count as f32);
            let first = ((lo / hz_per_bin) as usize).min(mags.len() - 1);
            let last = ((hi / hz_per_bin).ceil() as usize).clamp(first + 1, mags.len());
            let peak = mags[first..last].iter().copied().fold(0.0f32, f32::max) * norm;
            let db = 20.0 * peak.max(1e-9).log10();
            ((db - FLOOR_DB) / -FLOOR_DB).clamp(0.0, 1.0)
        })
        .collect()
}

/// One animation step toward `target`: rises quickly, falls by `smoothing`
/// (0 = instant, 0.95 = slow), with `gain` applied first.
pub fn smooth(prev: f32, target: f32, smoothing: f32, gain: f32) -> f32 {
    let t = (target * gain).clamp(0.0, 1.0);
    if t >= prev { prev + (t - prev) * 0.7 } else { t + (prev - t) * smoothing.clamp(0.0, 0.95) }
}

/// Resample analysis bands to `n` bars (each bar takes the loudest band it covers).
pub fn resample(bands: &[f32], n: usize) -> Vec<f32> {
    if bands.is_empty() {
        return vec![0.0; n];
    }
    (0..n)
        .map(|i| {
            let lo = (i * bands.len() / n).min(bands.len() - 1);
            let hi = ((i + 1) * bands.len() / n).max(lo + 1).min(bands.len());
            bands[lo..hi].iter().copied().fold(0.0, f32::max)
        })
        .collect()
}

/// Bass level (0..1) for the pulse style: the lowest few bands.
pub fn bass(bands: &[f32]) -> f32 {
    let low = &bands[..bands.len().min(6)];
    if low.is_empty() { 0.0 } else { low.iter().sum::<f32>() / low.len() as f32 }
}

/// Root-mean-square level of samples (0..=1 for normalized audio).
pub fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
}

/// Below this RMS the audio counts as silence (animation can stop).
pub const SILENCE_RMS: f32 = 0.0015;

/// Two dominant, reasonably vivid colours of an RGBA image (for "match album
/// art"). Buckets hues, weights by saturation so greys don't win, and returns
/// the two heaviest buckets (or a fallback pair for greyscale art).
pub fn dominant_colors(rgba: &[u8], fallback: (Color, Color)) -> (Color, Color) {
    const BUCKETS: usize = 12;
    let mut weight = [0f32; BUCKETS];
    let mut sum = [[0f32; 3]; BUCKETS];
    for px in rgba.as_chunks::<4>().0 {
        if px[3] < 128 {
            continue;
        }
        let (r, g, b) = (px[0] as f32 / 255.0, px[1] as f32 / 255.0, px[2] as f32 / 255.0);
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let sat = if max > 0.0 { (max - min) / max } else { 0.0 };
        if sat < 0.2 || max < 0.15 {
            continue; // grey, white or near-black: not a "colour"
        }
        let d = max - min;
        let hue = if max == r {
            ((g - b) / d).rem_euclid(6.0)
        } else if max == g {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        } / 6.0;
        let i = ((hue * BUCKETS as f32) as usize).min(BUCKETS - 1);
        let w = sat * max;
        weight[i] += w;
        for (acc, c) in sum[i].iter_mut().zip([r, g, b]) {
            *acc += c * w;
        }
    }
    let mut order: Vec<usize> = (0..BUCKETS).filter(|&i| weight[i] > 0.0).collect();
    order.sort_by(|a, b| weight[*b].total_cmp(&weight[*a]));
    let color = |i: usize| {
        let to8 = |v: f32| ((v / weight[i]).clamp(0.0, 1.0) * 255.0).round() as u8;
        Color::rgb(to8(sum[i][0]), to8(sum[i][1]), to8(sum[i][2]))
    };
    match order.as_slice() {
        [] => fallback,
        [only] => (color(*only), fallback.1),
        [a, b, ..] => (color(*a), color(*b)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hann_shape() {
        let w = hann(5);
        assert!(w[0].abs() < 1e-6 && w[4].abs() < 1e-6 && (w[2] - 1.0).abs() < 1e-6);
        assert_eq!(hann(0).len(), 0);
    }

    #[test]
    fn tone_lights_up_its_band_only() {
        // Synthesize the magnitude spectrum of a 1 kHz tone: one strong bin.
        let (rate, n) = (48_000u32, 2048usize);
        let mut mags = vec![0.0f32; n / 2];
        let bin = (1000.0 / (rate as f32 / n as f32)).round() as usize;
        mags[bin] = n as f32 / 4.0; // full scale after normalization
        let b = bands(&mags, rate, n, 32);
        let hot = b.iter().position(|&v| v > 0.9).expect("a loud band");
        assert!(b.iter().enumerate().all(|(i, &v)| i == hot || v < 0.05), "{b:?}");
        assert!(hot > 10 && hot < 22, "1 kHz sits mid-range: {hot}");
    }

    #[test]
    fn silence_is_empty_and_degenerate_input_is_safe() {
        assert!(bands(&vec![0.0; 1024], 48_000, 2048, 16).iter().all(|&v| v == 0.0));
        assert_eq!(bands(&[], 48_000, 2048, 8), vec![0.0; 8]);
        assert_eq!(bands(&[1.0], 0, 0, 3), vec![0.0; 3]);
    }

    #[test]
    fn smoothing_rises_fast_falls_slow() {
        assert!(smooth(0.0, 1.0, 0.9, 1.0) >= 0.7);
        let fall = smooth(1.0, 0.0, 0.9, 1.0);
        assert!(fall > 0.85, "{fall}");
        assert_eq!(smooth(1.0, 0.0, 0.0, 1.0), 0.0);
        assert_eq!(smooth(0.0, 0.8, 0.5, 4.0).min(1.0), smooth(0.0, 0.8, 0.5, 4.0));
    }

    #[test]
    fn resample_takes_loudest_band() {
        assert_eq!(resample(&[0.1, 0.9, 0.2, 0.3], 2), vec![0.9, 0.3]);
        assert_eq!(resample(&[0.5, 0.7], 4), vec![0.5, 0.5, 0.7, 0.7]);
        assert_eq!(resample(&[], 3), vec![0.0; 3]);
        assert_eq!(bass(&[1.0, 1.0]), 1.0);
        assert_eq!(bass(&[]), 0.0);
    }

    #[test]
    fn rms_levels() {
        assert_eq!(rms(&[]), 0.0);
        assert!((rms(&[0.5, -0.5]) - 0.5).abs() < 1e-6);
        assert!(rms(&[0.0; 64]) < SILENCE_RMS);
    }

    #[test]
    fn dominant_colors_pick_vivid_hues() {
        let mut img = Vec::new();
        for _ in 0..60 {
            img.extend_from_slice(&[230, 20, 20, 255]); // red, most
        }
        for _ in 0..30 {
            img.extend_from_slice(&[20, 20, 230, 255]); // blue
        }
        for _ in 0..200 {
            img.extend_from_slice(&[128, 128, 128, 255]); // grey: ignored
        }
        let fb = (Color::rgb(1, 1, 1), Color::rgb(2, 2, 2));
        let (a, b) = dominant_colors(&img, fb);
        assert!(a.r > 200 && a.b < 50, "{a:?}");
        assert!(b.b > 200 && b.r < 50, "{b:?}");
        assert_eq!(dominant_colors(&[128, 128, 128, 255], fb), fb, "greyscale falls back");
    }
}

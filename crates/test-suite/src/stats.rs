//! Sample statistics: min/max/mean/median/stddev and percentiles,
//! computed from real measurements (never fabricated).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct SampleStats {
    pub count: usize,
    pub min: f64,
    pub max: f64,
    pub mean: f64,
    pub median: f64,
    pub stddev: f64,
    pub p50: f64,
    pub p95: f64,
    pub p99: f64,
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    if sorted.len() == 1 {
        return sorted[0];
    }
    let rank = (p / 100.0) * (sorted.len() - 1) as f64;
    let low = rank.floor() as usize;
    let high = rank.ceil() as usize;
    if low == high {
        sorted[low]
    } else {
        let frac = rank - low as f64;
        sorted[low] * (1.0 - frac) + sorted[high] * frac
    }
}

pub fn compute(samples: &[f64]) -> SampleStats {
    if samples.is_empty() {
        return SampleStats {
            count: 0,
            min: 0.0,
            max: 0.0,
            mean: 0.0,
            median: 0.0,
            stddev: 0.0,
            p50: 0.0,
            p95: 0.0,
            p99: 0.0,
        };
    }
    let mut sorted = samples.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let count = sorted.len();
    let mean = sorted.iter().sum::<f64>() / count as f64;
    let variance = sorted.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>() / count as f64;
    SampleStats {
        count,
        min: sorted[0],
        max: sorted[count - 1],
        mean,
        median: percentile(&sorted, 50.0),
        stddev: variance.sqrt(),
        p50: percentile(&sorted, 50.0),
        p95: percentile(&sorted, 95.0),
        p99: percentile(&sorted, 99.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_distribution() {
        let samples: Vec<f64> = (1..=100).map(f64::from).collect();
        let s = compute(&samples);
        assert_eq!(s.count, 100);
        assert_eq!(s.min, 1.0);
        assert_eq!(s.max, 100.0);
        assert!((s.mean - 50.5).abs() < 1e-9);
        assert!((s.median - 50.5).abs() < 1e-9);
        assert!(s.p50 <= s.p95 && s.p95 <= s.p99 && s.p99 <= s.max);
        // Population stddev of 1..=100 is sqrt((100^2-1)/12) ≈ 28.87.
        assert!((s.stddev - 28.8665).abs() < 0.01, "{}", s.stddev);
    }

    #[test]
    fn empty_and_single() {
        assert_eq!(compute(&[]).count, 0);
        let s = compute(&[42.0]);
        assert_eq!((s.min, s.max, s.mean, s.p99), (42.0, 42.0, 42.0, 42.0));
    }
}

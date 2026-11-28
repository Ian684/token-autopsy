//! Small, dependency-free statistics for experiment comparisons.

use serde::Serialize;

use crate::Rng;

/// Quantile with linear interpolation between order statistics (R type 7).
/// `sorted` must be ascending and non-empty.
pub fn quantile(sorted: &[f64], q: f64) -> f64 {
    let h = (sorted.len() - 1) as f64 * q;
    let lo = h.floor() as usize;
    let hi = h.ceil() as usize;
    sorted[lo] + (h - lo as f64) * (sorted[hi] - sorted[lo])
}

pub fn median(xs: &[f64]) -> Option<f64> {
    if xs.is_empty() {
        return None;
    }
    let mut v = xs.to_vec();
    v.sort_by(f64::total_cmp);
    Some(quantile(&v, 0.5))
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Dist {
    pub n: usize,
    pub median: Option<f64>,
    pub q1: Option<f64>,
    pub q3: Option<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
}

pub fn dist(xs: &[f64]) -> Dist {
    if xs.is_empty() {
        return Dist {
            n: 0,
            median: None,
            q1: None,
            q3: None,
            min: None,
            max: None,
        };
    }
    let mut v = xs.to_vec();
    v.sort_by(f64::total_cmp);
    Dist {
        n: v.len(),
        median: Some(quantile(&v, 0.5)),
        q1: Some(quantile(&v, 0.25)),
        q3: Some(quantile(&v, 0.75)),
        min: v.first().copied(),
        max: v.last().copied(),
    }
}

/// Wilson score 95% interval for k successes out of n.
pub fn wilson(k: usize, n: usize) -> Option<(f64, f64)> {
    if n == 0 {
        return None;
    }
    let (k, n, z) = (k as f64, n as f64, 1.96f64);
    let p = k / n;
    let d = 1.0 + z * z / n;
    let c = (p + z * z / (2.0 * n)) / d;
    let h = z * ((p * (1.0 - p) / n + z * z / (4.0 * n * n)).sqrt()) / d;
    Some(((c - h).max(0.0), (c + h).min(1.0)))
}

/// Percentile bootstrap 95% CI of `median(b) - median(a)`.
pub fn bootstrap_median_diff(
    a: &[f64],
    b: &[f64],
    resamples: usize,
    seed: u64,
) -> Option<(f64, f64)> {
    if a.is_empty() || b.is_empty() || resamples < 100 {
        return None;
    }
    let mut rng = Rng::new(seed);
    let mut diffs = Vec::with_capacity(resamples);
    let mut ra = vec![0.0; a.len()];
    let mut rb = vec![0.0; b.len()];
    for _ in 0..resamples {
        for x in ra.iter_mut() {
            *x = a[rng.below(a.len())];
        }
        for x in rb.iter_mut() {
            *x = b[rng.below(b.len())];
        }
        diffs.push(median(&rb)? - median(&ra)?);
    }
    diffs.sort_by(f64::total_cmp);
    Some((quantile(&diffs, 0.025), quantile(&diffs, 0.975)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantiles_match_r_type_7() {
        // R: quantile(c(1,2,3,4,10), c(.25,.5,.75)) = 2, 3, 4
        let v = [1.0, 2.0, 3.0, 4.0, 10.0];
        assert_eq!(quantile(&v, 0.25), 2.0);
        assert_eq!(quantile(&v, 0.5), 3.0);
        assert_eq!(quantile(&v, 0.75), 4.0);
        // R: quantile(c(1,2,3,4), .25) = 1.75
        assert_eq!(quantile(&[1.0, 2.0, 3.0, 4.0], 0.25), 1.75);
        assert_eq!(median(&[4.0, 1.0, 3.0, 2.0]), Some(2.5));
        assert_eq!(median(&[]), None);
    }

    #[test]
    fn wilson_known_values() {
        // 8/10: Wilson 95% ≈ (0.490, 0.943)
        let (lo, hi) = wilson(8, 10).unwrap();
        assert!(
            (lo - 0.4902).abs() < 1e-3 && (hi - 0.9433).abs() < 1e-3,
            "{lo} {hi}"
        );
        let (lo, hi) = wilson(0, 5).unwrap();
        assert_eq!(lo, 0.0);
        assert!(hi > 0.4);
        assert_eq!(wilson(0, 0), None);
    }

    #[test]
    fn bootstrap_is_reproducible_and_brackets_the_shift() {
        let a: Vec<f64> = (0..20).map(|i| 1000.0 + f64::from(i) * 10.0).collect();
        let b: Vec<f64> = a.iter().map(|x| x - 300.0).collect();
        let ci = bootstrap_median_diff(&a, &b, 2000, 9).unwrap();
        assert_eq!(Some(ci), bootstrap_median_diff(&a, &b, 2000, 9));
        assert!(
            ci.0 <= -300.0 + 1e-9 && ci.1 >= -300.0 - 1e-9 && ci.1 < 0.0,
            "{ci:?}"
        );
        assert_eq!(bootstrap_median_diff(&[], &b, 2000, 1), None);
    }
}

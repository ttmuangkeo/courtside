//! Small numeric helpers shared by the model.

/// Recency weights, index 0 = most recent: `w_i = 0.5^(i / half_life)`.
pub fn ewma_weights(n: usize, half_life: f64) -> Vec<f64> {
    (0..n).map(|i| 0.5_f64.powf(i as f64 / half_life)).collect()
}

/// Shrink a raw effect toward 0 by sample size: `raw * n / (n + k)`.
/// With no samples the result is 0 (also avoids 0/0 when `k == 0`).
pub fn shrink(raw: f64, n: u32, k: f64) -> f64 {
    if n == 0 {
        return 0.0;
    }
    let n = f64::from(n);
    raw * n / (n + k)
}

/// `num / den`, or `None` when `den <= 0` or the result is not finite.
pub fn ratio(num: f64, den: f64) -> Option<f64> {
    if den <= 0.0 {
        return None;
    }
    let r = num / den;
    r.is_finite().then_some(r)
}

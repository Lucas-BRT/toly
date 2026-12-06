/// Initial non-negative weights for `[uncached, cache_read, output]` per million tokens.
const INITIAL_WEIGHTS: [f64; 3] = [1.0, 0.15, 3.0];
/// Step size for projected gradient descent.
const LEARNING_RATE: f64 = 1e-4;
/// Fixed iteration budget for deterministic fitting.
const ITERATIONS: usize = 40_000;

#[derive(Debug, Clone, Copy)]
pub struct FitRow {
    pub quota_pct: f64,
    pub uncached_mtok: f64,
    pub cache_read_mtok: f64,
    pub output_mtok: f64,
}

/// Non-negative least squares (projected gradient descent) for `% quota / 1M tokens`.
#[allow(clippy::cast_precision_loss)]
pub fn fit_nnls_weights(rows: &[FitRow]) -> ([f64; 3], f64) {
    if rows.is_empty() {
        return ([0.0, 0.0, 0.0], 0.0);
    }
    let mut w = INITIAL_WEIGHTS;
    for _ in 0..ITERATIONS {
        let mut g = [0.0_f64; 3];
        for r in rows {
            let pred = w[0] * r.uncached_mtok + w[1] * r.cache_read_mtok + w[2] * r.output_mtok;
            let err = pred - r.quota_pct;
            g[0] += 2.0 * err * r.uncached_mtok;
            g[1] += 2.0 * err * r.cache_read_mtok;
            g[2] += 2.0 * err * r.output_mtok;
        }
        for i in 0..3 {
            w[i] = (w[i] - LEARNING_RATE * g[i]).max(0.0);
        }
    }
    let mae = rows
        .iter()
        .map(|r| {
            let pred = w[0] * r.uncached_mtok + w[1] * r.cache_read_mtok + w[2] * r.output_mtok;
            (pred - r.quota_pct).abs()
        })
        .sum::<f64>()
        / rows.len() as f64;
    (w, mae)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_rows_yield_zero_weights() {
        assert_eq!(fit_nnls_weights(&[]), ([0.0, 0.0, 0.0], 0.0));
    }
}

/// Below this, a system of normal equations counts as singular: those token kinds cannot
/// be told apart in the data.
const SINGULAR: f64 = 1e-12;

#[derive(Debug, Clone, Copy)]
pub struct FitRow {
    pub quota_pct: f64,
    pub uncached_mtok: f64,
    pub cache_read_mtok: f64,
    pub output_mtok: f64,
}

impl FitRow {
    const fn features(&self) -> [f64; 3] {
        [self.uncached_mtok, self.cache_read_mtok, self.output_mtok]
    }
}

/// Exact non-negative least squares for `% quota / 1M tokens` of
/// `[uncached, cache_read, output]`, with the mean absolute error of the fit.
///
/// With three weights every set of weights allowed to be non-zero can be tried: each is
/// solved by its normal equations, solutions with a negative weight are dropped, and the
/// one with the smallest squared error wins. The all-zero fit is always a candidate.
#[allow(clippy::cast_precision_loss)]
pub fn fit_nnls_weights(rows: &[FitRow]) -> ([f64; 3], f64) {
    if rows.is_empty() {
        return ([0.0, 0.0, 0.0], 0.0);
    }
    // Normal equations: gram = XᵀX, moment = Xᵀy.
    let mut gram = [[0.0_f64; 3]; 3];
    let mut moment = [0.0_f64; 3];
    for row in rows {
        let x = row.features();
        for i in 0..3 {
            moment[i] += x[i] * row.quota_pct;
            for j in 0..3 {
                gram[i][j] += x[i] * x[j];
            }
        }
    }
    let squared_error = |w: &[f64; 3]| -> f64 {
        rows.iter()
            .map(|row| {
                let x = row.features();
                let err = w[0] * x[0] + w[1] * x[1] + w[2] * x[2] - row.quota_pct;
                err * err
            })
            .sum()
    };
    let mut best = ([0.0; 3], squared_error(&[0.0; 3]));
    for mask in 1_u8..8 {
        let active: Vec<usize> = (0..3).filter(|i| mask & (1 << i) != 0).collect();
        let Some(solved) = solve(&gram, &moment, &active) else {
            continue;
        };
        if solved.iter().any(|w| *w < 0.0) {
            continue;
        }
        let mut w = [0.0; 3];
        for (&i, value) in active.iter().zip(solved) {
            w[i] = value;
        }
        let error = squared_error(&w);
        if error < best.1 {
            best = (w, error);
        }
    }
    let w = best.0;
    let mae = rows
        .iter()
        .map(|row| {
            let x = row.features();
            (w[0] * x[0] + w[1] * x[1] + w[2] * x[2] - row.quota_pct).abs()
        })
        .sum::<f64>()
        / rows.len() as f64;
    (w, mae)
}

/// Solves the normal equations restricted to `active` by Gaussian elimination with partial
/// pivoting; `None` when they are singular.
fn solve(gram: &[[f64; 3]; 3], moment: &[f64; 3], active: &[usize]) -> Option<Vec<f64>> {
    let n = active.len();
    let mut a: Vec<Vec<f64>> = active
        .iter()
        .map(|&i| {
            let mut row: Vec<f64> = active.iter().map(|&j| gram[i][j]).collect();
            row.push(moment[i]);
            row
        })
        .collect();
    let scale = a
        .iter()
        .flat_map(|row| row[..n].iter())
        .fold(0.0_f64, |max, v| max.max(v.abs()));
    if scale == 0.0 {
        return None;
    }
    for col in 0..n {
        let pivot = (col..n).max_by(|&x, &y| a[x][col].abs().total_cmp(&a[y][col].abs()))?;
        if a[pivot][col].abs() <= SINGULAR * scale {
            return None;
        }
        a.swap(col, pivot);
        for row in col + 1..n {
            let factor = a[row][col] / a[col][col];
            for k in col..=n {
                a[row][k] -= factor * a[col][k];
            }
        }
    }
    let mut x = vec![0.0; n];
    for row in (0..n).rev() {
        let tail: f64 = (row + 1..n).map(|k| a[row][k] * x[k]).sum();
        x[row] = (a[row][n] - tail) / a[row][row];
    }
    Some(x)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(weights: [f64; 3], x: [f64; 3]) -> FitRow {
        FitRow {
            quota_pct: weights[0] * x[0] + weights[1] * x[1] + weights[2] * x[2],
            uncached_mtok: x[0],
            cache_read_mtok: x[1],
            output_mtok: x[2],
        }
    }

    #[test]
    fn empty_rows_yield_zero_weights() {
        assert_eq!(fit_nnls_weights(&[]), ([0.0, 0.0, 0.0], 0.0));
    }

    #[test]
    fn exact_data_gives_back_its_weights_whatever_their_scale() {
        // An output weight far from any starting guess, which gradient descent never reached.
        let truth = [2.0, 0.1, 150.0];
        let rows: Vec<_> = [
            [0.5, 8.0, 0.02],
            [1.2, 3.0, 0.05],
            [0.1, 12.0, 0.01],
            [2.0, 1.0, 0.08],
        ]
        .into_iter()
        .map(|x| row(truth, x))
        .collect();
        let (w, mae) = fit_nnls_weights(&rows);
        for (got, want) in w.iter().zip(truth) {
            assert!((got - want).abs() < 1e-6 * want.max(1.0), "{w:?}");
        }
        assert!(mae < 1e-9, "{mae}");
    }

    #[test]
    fn a_weight_the_data_wants_negative_is_held_at_zero() {
        let rows: Vec<_> = [[1.0, 1.0, 0.0], [2.0, 1.0, 0.0], [3.0, 4.0, 0.0]]
            .into_iter()
            .map(|x| row([1.0, -0.5, 0.0], x))
            .collect();
        let (w, _) = fit_nnls_weights(&rows);
        assert!(w.iter().all(|v| *v >= 0.0), "{w:?}");
        assert_eq!(w[1], 0.0, "{w:?}");
    }

    #[test]
    fn a_token_kind_that_never_occurs_gets_no_weight() {
        let rows: Vec<_> = [[1.0, 2.0, 0.0], [2.0, 1.0, 0.0], [0.5, 4.0, 0.0]]
            .into_iter()
            .map(|x| row([3.0, 0.2, 0.0], x))
            .collect();
        let (w, mae) = fit_nnls_weights(&rows);
        assert_eq!(w[2], 0.0, "{w:?}");
        assert!(mae < 1e-9, "{mae}");
    }
}

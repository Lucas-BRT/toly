/// Ratios above this multiple of the weighted median are excluded as outliers
/// (e.g. quota burned outside toly, which adds quota drop without local tokens).
pub const OUTLIER_MEDIAN_MULTIPLIER: f64 = 3.0;

/// Scale converting quota hundredths of a percent into whole percent.
const HUNDREDTHS_PER_PCT: f64 = 100.0;

#[derive(Debug, Clone, Copy)]
pub struct FactorRow {
    pub quota_delta_hundredths: i64,
    pub api_cost_usd: f64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FactorFit {
    /// Weighted median of `quota_delta_hundredths / api_cost_usd` on inlier samples.
    pub quota_hundredths_per_usd: Option<f64>,
    /// Priced samples kept after excluding `> 3x median` outliers.
    pub factor_samples: usize,
    /// Priced samples excluded because their ratio exceeded `3x` the weighted median.
    pub outliers_excluded: usize,
    /// Mean absolute error in quota percent across inlier samples.
    pub mae_pct: f64,
}

#[derive(Debug, Clone, Copy)]
struct WeightedRatio {
    ratio: f64,
    weight: f64,
    quota_hundredths: f64,
}

/// Fits one factor (`quota_delta_hundredths / api_cost_usd`) per model group as the
/// cost-weighted median of sample ratios, excluding samples with ratio `> 3x` the median.
pub fn fit_quota_factor(rows: &[FactorRow]) -> FactorFit {
    let items: Vec<WeightedRatio> = rows
        .iter()
        .filter_map(|row| {
            let quota_u32 = u32::try_from(row.quota_delta_hundredths)
                .ok()
                .filter(|&q| q > 0)?;
            if !row.api_cost_usd.is_finite() || row.api_cost_usd <= 0.0 {
                return None;
            }
            let quota = f64::from(quota_u32);
            Some(WeightedRatio {
                ratio: quota / row.api_cost_usd,
                weight: row.api_cost_usd,
                quota_hundredths: quota,
            })
        })
        .collect();

    let Some(initial_median) = weighted_median(&items) else {
        return FactorFit::default();
    };
    let cutoff = initial_median * OUTLIER_MEDIAN_MULTIPLIER;
    let mut inliers = Vec::with_capacity(items.len());
    let mut outliers_excluded = 0_usize;
    for item in items {
        if item.ratio > cutoff {
            outliers_excluded += 1;
        } else {
            inliers.push(item);
        }
    }
    let Some(factor) = weighted_median(&inliers) else {
        return FactorFit {
            outliers_excluded,
            ..FactorFit::default()
        };
    };
    let inlier_count = f64::from(u32::try_from(inliers.len()).unwrap_or(u32::MAX));
    let mae_pct = inliers
        .iter()
        .map(|item| (factor * item.weight - item.quota_hundredths).abs() / HUNDREDTHS_PER_PCT)
        .sum::<f64>()
        / inlier_count;

    FactorFit {
        quota_hundredths_per_usd: Some(factor),
        factor_samples: inliers.len(),
        outliers_excluded,
        mae_pct,
    }
}

fn weighted_median(items: &[WeightedRatio]) -> Option<f64> {
    if items.is_empty() {
        return None;
    }
    let mut sorted = items.to_vec();
    sorted.sort_by(|a, b| a.ratio.total_cmp(&b.ratio));
    let total_weight: f64 = sorted.iter().map(|it| it.weight).sum();
    if !total_weight.is_finite() || total_weight <= 0.0 {
        return None;
    }
    let half = total_weight * 0.5;
    let eps = f64::EPSILON * total_weight;
    let mut cumulative = 0.0;
    for (idx, item) in sorted.iter().enumerate() {
        cumulative += item.weight;
        if (cumulative - half).abs() <= eps {
            return match sorted.get(idx + 1) {
                Some(next) => Some(f64::midpoint(item.ratio, next.ratio)),
                None => Some(item.ratio),
            };
        }
        if cumulative > half {
            return Some(item.ratio);
        }
    }
    sorted.last().map(|it| it.ratio)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_or_unpriced_rows_yield_no_factor() {
        assert_eq!(fit_quota_factor(&[]), FactorFit::default());
        assert_eq!(
            fit_quota_factor(&[FactorRow {
                quota_delta_hundredths: 100,
                api_cost_usd: 0.0,
            }]),
            FactorFit::default()
        );
    }

    #[test]
    fn exact_proportional_samples_recover_factor_with_zero_mae() {
        // 250 hundredths (2.5%) per API dollar.
        let rows = [
            FactorRow {
                quota_delta_hundredths: 250,
                api_cost_usd: 1.0,
            },
            FactorRow {
                quota_delta_hundredths: 500,
                api_cost_usd: 2.0,
            },
            FactorRow {
                quota_delta_hundredths: 125,
                api_cost_usd: 0.5,
            },
        ];
        let fit = fit_quota_factor(&rows);
        assert_eq!(fit.factor_samples, 3);
        assert_eq!(fit.outliers_excluded, 0);
        assert!((fit.quota_hundredths_per_usd.unwrap() - 250.0).abs() < 1e-9);
        assert!(fit.mae_pct < 1e-9);
    }

    #[test]
    fn weighted_median_favors_higher_cost_intervals() {
        let rows = [
            FactorRow {
                quota_delta_hundredths: 100,
                api_cost_usd: 1.0, // ratio 100, weight 1
            },
            FactorRow {
                quota_delta_hundredths: 2_000,
                api_cost_usd: 10.0, // ratio 200, weight 10
            },
            FactorRow {
                quota_delta_hundredths: 300,
                api_cost_usd: 1.0, // ratio 300, weight 1
            },
        ];
        let fit = fit_quota_factor(&rows);
        assert!((fit.quota_hundredths_per_usd.unwrap() - 200.0).abs() < 1e-9);
        assert_eq!(fit.outliers_excluded, 0);
    }

    #[test]
    fn excludes_ratios_above_three_times_median_and_counts_them() {
        let rows = [
            FactorRow {
                quota_delta_hundredths: 100,
                api_cost_usd: 1.0, // ratio 100
            },
            FactorRow {
                quota_delta_hundredths: 120,
                api_cost_usd: 1.0, // ratio 120
            },
            FactorRow {
                quota_delta_hundredths: 110,
                api_cost_usd: 1.0, // ratio 110
            },
            // Usage outside toly inflated quota drop -> ratio 1000 > 3 * 115
            FactorRow {
                quota_delta_hundredths: 1_000,
                api_cost_usd: 1.0,
            },
        ];
        let fit = fit_quota_factor(&rows);
        assert_eq!(fit.outliers_excluded, 1);
        assert_eq!(fit.factor_samples, 3);
        assert!((fit.quota_hundredths_per_usd.unwrap() - 110.0).abs() < 1e-9);
    }
}

//! What a provider reports about usage beyond the percentage windows that limit it.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::num::NonZeroU64;

/// An amount of money in the smallest unit of its currency.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Money {
    /// The amount in minor units, such as cents.
    pub minor: u64,
    /// Currency code, such as `USD`.
    pub currency: String,
    /// Decimal places of the minor unit.
    pub exponent: u8,
}

impl fmt::Display for Money {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Some(unit) = 10_u64.checked_pow(self.exponent.into()) else {
            return write!(formatter, "{} {} minor units", self.currency, self.minor);
        };
        write!(formatter, "{} {}", self.currency, self.minor / unit)?;
        if self.exponent > 0 {
            let width = usize::from(self.exponent);
            write!(formatter, ".{:0width$}", self.minor % unit)?;
        }
        Ok(())
    }
}

/// What a metric is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetricScope {
    Account,
}

/// The span a metric counts over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetricPeriod {
    Month,
}

/// The provider's request allowance shown next to its percentage quota.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequestQuota {
    OpenRouterFree,
    CopilotPremium,
    CopilotChat,
}

impl RequestQuota {
    const fn label(self) -> &'static str {
        match self {
            Self::OpenRouterFree => "OpenRouter free daily requests",
            Self::CopilotPremium => "Copilot premium requests",
            Self::CopilotChat => "Copilot chat requests",
        }
    }

    const fn compact_label(self) -> &'static str {
        match self {
            Self::OpenRouterFree => "free daily",
            Self::CopilotPremium => "premium",
            Self::CopilotChat => "chat",
        }
    }
}

/// An exact count reported by the provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequestCount {
    Remaining(u64),
    Used(u64),
}

/// What was read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetricReading {
    /// Money spent, with the most that may be spent when the provider states one.
    Spend { used: Money, limit: Option<Money> },
    /// Prepaid credits. The balance is in the provider's own unit, which it does not
    /// state.
    Credits {
        balance: Option<String>,
        unlimited: bool,
    },
    /// What was used of a cap, both in the provider's own unit.
    Allowance {
        used: String,
        limit: String,
        resets_at: Option<DateTime<Utc>>,
    },
    /// A finite request allowance with an optional exact count.
    Requests {
        meter: RequestQuota,
        limit: NonZeroU64,
        count: Option<RequestCount>,
        resets_at: Option<DateTime<Utc>>,
    },
}

/// How a metric bears on routing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetricRole {
    /// Shown alongside quota windows. Routing uses the windows themselves.
    Informational,
    /// Pays for use beyond the included limits, at a cost to the user.
    Reserve {
        /// Whether it could pay right now.
        usable: bool,
    },
    /// Bounds what may be spent.
    Cap {
        /// Whether it is used up.
        reached: bool,
    },
}

/// One thing a provider reports about the usage of an account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Metric {
    pub scope: MetricScope,
    /// Absent when the reading is a current state or the span is not stated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub period: Option<MetricPeriod>,
    pub reading: MetricReading,
    pub role: MetricRole,
}

impl Metric {
    /// Whether a reported request count belongs to a quota period that has ended.
    #[must_use]
    pub fn request_quota_expired_at(&self, now: DateTime<Utc>) -> bool {
        matches!(
            self.reading,
            MetricReading::Requests { resets_at: Some(reset), .. } if reset <= now
        )
    }

    /// Formats a human-readable summary line shared by `ls` and `dash` detail views.
    #[must_use]
    pub fn summary_line(&self, stale: bool) -> String {
        let period = match self.period {
            Some(MetricPeriod::Month) => " (month)",
            None => "",
        };
        let role_note = match self.role {
            MetricRole::Cap { reached: true } => " (cap reached)",
            MetricRole::Reserve { usable: false } => " (exhausted)",
            MetricRole::Cap { reached: false }
            | MetricRole::Reserve { usable: true }
            | MetricRole::Informational => "",
        };
        let freshness = if stale { " (stale)" } else { "" };
        let body = match &self.reading {
            MetricReading::Spend {
                used,
                limit: Some(limit),
            } => format!("Paid usage {used} / {limit}"),
            MetricReading::Spend { used, limit: None } => format!("Paid usage {used}"),
            MetricReading::Credits {
                unlimited: true, ..
            } => "Credits unlimited".to_owned(),
            MetricReading::Credits {
                balance: Some(balance),
                unlimited: false,
            } => format!("Credits {balance}"),
            MetricReading::Credits {
                balance: None,
                unlimited: false,
            } => "Credits".to_owned(),
            MetricReading::Allowance { used, limit, .. } => format!("Allowance {used} / {limit}"),
            MetricReading::Requests {
                meter,
                limit,
                count,
                ..
            } => {
                let label = meter.label();
                match count {
                    Some(RequestCount::Remaining(remaining)) => {
                        format!("{label}: {remaining} of {limit} remaining")
                    }
                    Some(RequestCount::Used(used)) => format!("{label}: {used} of {limit} used"),
                    None => format!("{label}: {limit} included"),
                }
            }
        };
        format!("{body}{period}{role_note}{freshness}")
    }

    /// Formats a compact label for summary columns.
    #[must_use]
    pub fn compact_label(&self, stale: bool) -> String {
        let freshness = if stale { " stale" } else { "" };
        match &self.reading {
            MetricReading::Spend {
                used,
                limit: Some(limit),
            } => format!("spend:{used}/{limit}{freshness}"),
            MetricReading::Spend { used, limit: None } => format!("spend:{used}{freshness}"),
            MetricReading::Credits {
                unlimited: true, ..
            } => format!("credits:unlimited{freshness}"),
            MetricReading::Credits {
                balance: Some(balance),
                unlimited: false,
            } => format!("credits:{balance}{freshness}"),
            MetricReading::Credits {
                balance: None,
                unlimited: false,
            } => {
                let tag = match self.role {
                    MetricRole::Reserve { usable: true } => "ok",
                    _ => "none",
                };
                format!("credits:{tag}{freshness}")
            }
            MetricReading::Allowance { used, limit, .. } => {
                format!("cap:{used}/{limit}{freshness}")
            }
            MetricReading::Requests {
                meter,
                limit,
                count,
                ..
            } => {
                let label = meter.compact_label();
                match count {
                    Some(RequestCount::Remaining(remaining)) => {
                        format!("{label}:{remaining}/{limit} left{freshness}")
                    }
                    Some(RequestCount::Used(used)) => {
                        format!("{label}:{used}/{limit} used{freshness}")
                    }
                    None => format!("{label}:{limit} included{freshness}"),
                }
            }
        }
    }
}

/// An account whose included limit is used up and that could go on at the user's cost.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaidUsageOffer {
    /// What the reserve read at the last probe.
    pub reading: MetricReading,
    /// When the included limit comes back, if known.
    pub resets_at: Option<DateTime<Utc>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metric_formats_summary_and_compact_labels() {
        let allowance = Metric {
            scope: MetricScope::Account,
            period: None,
            reading: MetricReading::Allowance {
                used: "18.50".to_owned(),
                limit: "25.00".to_owned(),
                resets_at: None,
            },
            role: MetricRole::Cap { reached: false },
        };
        assert_eq!(allowance.summary_line(false), "Allowance 18.50 / 25.00");
        assert_eq!(allowance.compact_label(true), "cap:18.50/25.00 stale");

        let credits = Metric {
            scope: MetricScope::Account,
            period: None,
            reading: MetricReading::Credits {
                balance: Some("4.20".to_owned()),
                unlimited: false,
            },
            role: MetricRole::Reserve { usable: true },
        };
        assert_eq!(credits.summary_line(true), "Credits 4.20 (stale)");
        assert_eq!(credits.compact_label(false), "credits:4.20");

        let spend = Metric {
            scope: MetricScope::Account,
            period: Some(MetricPeriod::Month),
            reading: MetricReading::Spend {
                used: Money {
                    minor: 1250,
                    currency: "USD".to_owned(),
                    exponent: 2,
                },
                limit: Some(Money {
                    minor: 5000,
                    currency: "USD".to_owned(),
                    exponent: 2,
                }),
            },
            role: MetricRole::Cap { reached: true },
        };
        assert_eq!(
            spend.summary_line(false),
            "Paid usage USD 12.50 / USD 50.00 (month) (cap reached)"
        );
        assert_eq!(spend.compact_label(false), "spend:USD 12.50/USD 50.00");
    }
}

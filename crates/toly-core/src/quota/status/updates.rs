//! How new facts change what is recorded.

use crate::account::{ModelBucket, ProviderKind};
use crate::quota::cooldown::{
    AGY_PROBE_COOLDOWN_REASON_PREFIX, CooldownEntry, DEFAULT_FALLBACK_COOLDOWN_SECS,
    PASSIVE_COOLDOWN_REASON_PREFIX,
};
use crate::quota::failure::ProbeFailure;
use crate::quota::status::{AGY_MODEL_FAMILIES, AccountStatus, bucket_covers};
use crate::quota::window::{QuotaWindow, SAME_RESET_TOLERANCE};
use chrono::{DateTime, TimeDelta, Utc};
use std::collections::BTreeMap;

impl AccountStatus {
    /// Records a failed probe.
    pub fn set_probe_failure(&mut self, failure: ProbeFailure) {
        self.last_probe_error = Some(failure);
    }

    /// Clears any recorded probe failure after a successful probe.
    pub fn clear_probe_failure(&mut self) {
        self.last_probe_error = None;
    }

    /// Records a cooldown on its model bucket. It takes the place of those on that
    /// bucket, except that a detected limit only takes the place of detected ones: a
    /// reading may remove it, which must not lift a hold set by hand.
    pub fn set_cooldown(&mut self, entry: CooldownEntry) {
        let detected = entry.is_detected();
        self.cooldowns.retain(|existing| {
            existing.bucket != entry.bucket || (detected && !existing.is_detected())
        });
        self.cooldowns.push(entry);
    }

    /// Copies from `other` the rate limits detected by agent runs, keeping the later reset.
    pub fn adopt_passive_cooldowns(&mut self, other: &Self) {
        for entry in &other.cooldowns {
            let is_news = entry.is_detected()
                && !self.cooldowns.iter().any(|known| {
                    known.bucket == entry.bucket && known.resets_at >= entry.resets_at
                });
            if is_news {
                self.set_cooldown(entry.clone());
            }
        }
    }

    /// Removes any recorded cooldown for `bucket`. Returns `true` if an entry was removed.
    pub fn clear_cooldown(&mut self, bucket: &ModelBucket) -> bool {
        let before = self.cooldowns.len();
        self.cooldowns.retain(|entry| &entry.bucket != bucket);
        self.cooldowns.len() < before
    }

    /// Reconciles probe-derived cooldowns with a new successful provider snapshot.
    pub fn refresh_probe_windows(
        &mut self,
        windows: Vec<QuotaWindow>,
        cooldowns: Vec<CooldownEntry>,
        now: DateTime<Utc>,
    ) {
        self.windows = windows;
        self.prune_expired(now);
        self.cooldowns
            .retain(|entry| !entry.reason.starts_with(AGY_PROBE_COOLDOWN_REASON_PREFIX));
        // A probe reads every window anew.
        self.clear_contradicted_passive_cooldowns(|_| true);
        for cooldown in cooldowns {
            match self
                .cooldowns
                .iter_mut()
                .find(|entry| entry.bucket == cooldown.bucket)
            {
                None => self.cooldowns.push(cooldown),
                Some(entry)
                    if entry.reason.starts_with(AGY_PROBE_COOLDOWN_REASON_PREFIX)
                        && entry.resets_at < cooldown.resets_at =>
                {
                    *entry = cooldown;
                }
                Some(_) => {}
            }
        }
    }

    /// Takes in readings that carry no time of their own and so may be old.
    ///
    /// A reading is used only if it moved forward from the recorded window: the recorded
    /// one has reset, the reading resets later, or it has less left before the same
    /// reset. Other windows are kept. The probe time moves only when nothing recorded
    /// was left unread, so that those windows are still probed. Returns whether anything
    /// changed.
    pub fn advance_windows(&mut self, readings: Vec<QuotaWindow>, now: DateTime<Utc>) -> bool {
        let covers_all = self.windows.iter().all(|window| {
            readings
                .iter()
                .any(|reading| reading.is_same_window(window))
        });
        let mut read = Vec::new();
        let mut advanced = Vec::new();
        for reading in readings {
            if reading.has_reset_at(now) {
                continue;
            }
            read.push(reading.clone());
            match self
                .windows
                .iter_mut()
                .find(|window| reading.is_same_window(window))
            {
                None => self.windows.push(reading.clone()),
                Some(window) if reading.is_after(window, now) => *window = reading.clone(),
                Some(_) => continue,
            }
            advanced.push(reading);
        }
        if advanced.is_empty() {
            return false;
        }
        if covers_all {
            self.last_probed_at = Some(now);
            // Only a signed-in session reports new usage.
            self.clear_probe_failure();
        }
        // A window left out of these readings may be older than the limit it would
        // lift, and so may all of them unless one of them moved forward.
        let among = |windows: &[QuotaWindow], wanted: &QuotaWindow| {
            windows.iter().any(|window| wanted.is_same_window(window))
        };
        self.clear_contradicted_passive_cooldowns(|judged| {
            judged.iter().all(|window| among(&read, window))
                && judged.iter().any(|window| among(&advanced, window))
        });
        true
    }

    /// Applies live status-line `readings`, advancing quota windows and recording detected
    /// cooldowns for any exhausted, not-yet-reset windows.
    ///
    /// Returns `true` if either windows or cooldowns changed.
    pub fn apply_live_windows(
        &mut self,
        provider: ProviderKind,
        readings: &[QuotaWindow],
        now: DateTime<Utc>,
    ) -> bool {
        let advanced = self.advance_windows(readings.to_vec(), now);
        let limited = self.record_exhausted_cooldowns(provider, readings, now);
        advanced || limited
    }

    /// Records detected cooldowns for exhausted windows present in `readings`.
    ///
    /// Inspects the post-update windows in `self.windows` that match `readings`, so stale
    /// readings rejected by [`Self::advance_windows`] cannot trigger a cooldown. Skips
    /// buckets already covered by an active cooldown lasting at least as long.
    pub fn record_exhausted_cooldowns(
        &mut self,
        provider: ProviderKind,
        readings: &[QuotaWindow],
        now: DateTime<Utc>,
    ) -> bool {
        let mut exhausted_by_bucket: BTreeMap<ModelBucket, Option<DateTime<Utc>>> = BTreeMap::new();
        for window in &self.windows {
            if !readings
                .iter()
                .any(|reading| reading.is_same_window(window))
                || !window.is_exhausted_at(now)
            {
                continue;
            }
            exhausted_by_bucket
                .entry(window.bucket.clone())
                .and_modify(|latest| {
                    if let Some(reset) = window.resets_at {
                        *latest = Some(latest.map_or(reset, |known| known.max(reset)));
                    }
                })
                .or_insert(window.resets_at);
        }
        let mut changed = false;
        for (bucket, reported_reset) in exhausted_by_bucket {
            let already_covered = self.cooldowns.iter().any(|entry| {
                entry.bucket == bucket
                    && entry.is_active(now)
                    && reported_reset
                        .is_none_or(|reset| entry.resets_at + SAME_RESET_TOLERANCE >= reset)
            });
            if already_covered {
                continue;
            }
            let resets_at = reported_reset
                .unwrap_or_else(|| now + TimeDelta::seconds(DEFAULT_FALLBACK_COOLDOWN_SECS));
            self.set_cooldown(CooldownEntry {
                bucket,
                resets_at,
                reason: format!("{PASSIVE_COOLDOWN_REASON_PREFIX}:{provider}"),
                ran_model: None,
            });
            changed = true;
        }
        changed
    }

    /// Removes passively detected cooldowns contradicted by fresh windows that still show quota.
    ///
    /// No `agy` window covers its default model, which a limit may have been recorded
    /// on. That one is contradicted once any model family has quota in all its windows,
    /// as the account is only exhausted when every family is. A family that is spent
    /// stays held by its own windows.
    ///
    /// `settles` says whether the windows a cooldown is judged by are recent enough to
    /// lift it.
    fn clear_contradicted_passive_cooldowns(&mut self, settles: impl Fn(&[&QuotaWindow]) -> bool) {
        let measured: Vec<&QuotaWindow> = self
            .windows
            .iter()
            .filter(|window| window.remaining.is_some())
            .collect();
        let all_left = |judged: &[&QuotaWindow]| {
            !judged.is_empty()
                && judged
                    .iter()
                    .all(|window| window.remaining.is_some_and(|left| !left.is_exhausted()))
                && settles(judged)
        };
        let agy_has_quota = AGY_MODEL_FAMILIES.into_iter().any(|family| {
            let of_family: Vec<_> = measured
                .iter()
                .copied()
                .filter(|window| window.bucket.as_str() == family)
                .collect();
            all_left(&of_family)
        });
        let model_buckets = &self.model_buckets;
        self.cooldowns.retain(|entry| {
            if !entry.is_detected() {
                return true;
            }
            if agy_has_quota && entry.is_on_agy_default_model() {
                return false;
            }
            if let Some(serving) = entry.serving_default_bucket(model_buckets) {
                let of_integration: Vec<_> = measured
                    .iter()
                    .copied()
                    .filter(|window| window.bucket == *serving)
                    .collect();
                if all_left(&of_integration) {
                    return false;
                }
            }
            let covering: Vec<_> = measured
                .iter()
                .copied()
                .filter(|window| bucket_covers(model_buckets, &window.bucket, &entry.bucket))
                .collect();
            !all_left(&covering)
        });
    }

    /// Drops cooldown entries that have already expired at `now`.
    pub fn prune_expired(&mut self, now: DateTime<Utc>) {
        self.cooldowns.retain(|entry| entry.is_active(now));
    }
}

#[cfg(test)]
mod advance_tests {
    use super::*;
    use crate::RemainingPercent;
    use chrono::TimeDelta;

    fn now() -> DateTime<Utc> {
        DateTime::from_timestamp(1_800_000_000, 0).expect("time")
    }

    fn window(name: &str, left: u8, resets_in: Option<i64>) -> QuotaWindow {
        QuotaWindow {
            window_name: name.to_owned(),
            bucket: ModelBucket::default_bucket(),
            remaining: Some(RemainingPercent::try_from(left).expect("percent")),
            resets_at: resets_in.map(|seconds| now() + TimeDelta::seconds(seconds)),
            remaining_hundredths: None,
        }
    }

    fn recorded(windows: Vec<QuotaWindow>) -> AccountStatus {
        let mut status = AccountStatus::empty("work".parse().expect("id"));
        status.windows = windows;
        status
    }

    #[test]
    fn an_undated_reading_is_used_only_when_it_moved_forward() {
        let mut status = recorded(vec![
            window("session", 50, Some(3600)),
            window("opus", 70, Some(9000)),
        ]);
        let before = status.clone();

        // The same, more left, an earlier window and one already reset: all may be old.
        for stale in [
            window("session", 50, Some(3600)),
            window("session", 60, Some(3630)),
            window("session", 10, Some(600)),
            window("session", 10, Some(-1)),
        ] {
            assert!(!status.advance_windows(vec![stale], now()));
        }
        assert_eq!(status, before);

        let used = window("session", 40, Some(3570));
        assert!(status.advance_windows(vec![used.clone()], now()));
        assert_eq!(status.windows[0], used);
        assert!(status.advance_windows(vec![window("session", 100, Some(21_600))], now()));
        assert_eq!(status.windows[1], window("opus", 70, Some(9000)));
        // `opus` was not read, so the account is still due for a probe.
        assert_eq!(status.last_probed_at, None);
    }

    #[test]
    fn a_reading_of_every_recorded_window_counts_as_a_probe() {
        let mut status = recorded(vec![window("session", 5, Some(-1))]);
        status.set_probe_failure(ProbeFailure::other("offline"));

        assert!(status.advance_windows(vec![window("session", 100, Some(3600))], now()));

        assert_eq!(status.last_probed_at, Some(now()));
        assert_eq!(status.last_probe_error, None);
        status.windows = vec![window("session", 30, None)];
        assert!(!status.advance_windows(vec![window("session", 30, Some(60))], now()));
        assert!(status.advance_windows(vec![window("session", 29, Some(60))], now()));
    }

    #[test]
    fn live_windows_record_cooldown_once_and_reject_stale_exhaustion() {
        let mut status = recorded(vec![window("current session", 25, Some(3600))]);
        let exhausted = vec![window("current session", 0, Some(3600))];

        assert!(status.apply_live_windows(ProviderKind::Claude, &exhausted, now()));
        assert_eq!(status.cooldowns.len(), 1);
        assert_eq!(
            status.cooldowns[0].reason,
            format!("{PASSIVE_COOLDOWN_REASON_PREFIX}:claude")
        );
        assert_eq!(
            status.cooldowns[0].resets_at,
            now() + TimeDelta::seconds(3600)
        );

        // Same reading again or within reset tolerance does not signal a change.
        assert!(!status.apply_live_windows(ProviderKind::Claude, &exhausted, now()));
        let slightly_shifted = vec![window("current session", 0, Some(3630))];
        assert!(!status.apply_live_windows(ProviderKind::Claude, &slightly_shifted, now()));

        // A second exhausted window with a later reset extends the cooldown.
        let weekly_exhausted = vec![window("current week (all models)", 0, Some(86_400))];
        assert!(status.apply_live_windows(ProviderKind::Claude, &weekly_exhausted, now()));
        assert_eq!(status.cooldowns.len(), 1);
        assert_eq!(
            status.cooldowns[0].resets_at,
            now() + TimeDelta::seconds(86_400)
        );

        // A stale exhausted reading rejected by `advance_windows` never adds a cooldown.
        let mut healthy = recorded(vec![window("current session", 80, Some(7200))]);
        let stale_zero = vec![window("current session", 0, Some(3600))];
        assert!(!healthy.apply_live_windows(ProviderKind::Claude, &stale_zero, now()));
        assert_eq!(healthy.cooldowns, Vec::new());

        // Fresh post-reset readings lift the detected cooldown.
        let reset = vec![
            window("current session", 100, Some(21_600)),
            window("current week (all models)", 100, Some(604_800)),
        ];
        assert!(status.apply_live_windows(ProviderKind::Claude, &reset, now()));
        assert_eq!(status.cooldowns, Vec::new());
    }
}

#[cfg(test)]
mod tests;

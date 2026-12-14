//! Account readings and single-mascot coat/posture resolution for Launch.

use crate::tui::home::model::{HomeData, JUST_CONNECTED, LaunchMascot, Reading};
use toly_core::{AccountConfig, AccountHealth, AccountStatus, ModelBucket, StatusLookup};
use toly_mascot::{Coat, Posture};

impl<'a> HomeData<'a> {
    pub(in crate::tui::home::model) fn readings(&self) -> Vec<Reading<'a>> {
        let bucket = ModelBucket::default_bucket();
        let mut accounts: Vec<&AccountConfig> = self.accounts.iter().collect();
        // Accounts from before connection times were recorded come first, in file order.
        accounts.sort_by_key(|account| account.connected_at);
        accounts
            .into_iter()
            .map(|account| {
                let status = self.statuses.status_for(&account.id);
                Reading {
                    account,
                    status,
                    health: AccountStatus::classify(account, status, &bucket, self.now),
                }
            })
            .collect()
    }

    /// Coat and posture for the single Launch mascot representing `account`.
    pub(in crate::tui::home::model) fn mascot_for(
        &self,
        account: Option<&AccountConfig>,
        readings: &[Reading<'_>],
    ) -> Option<LaunchMascot> {
        let target = account?;
        let enabled: Vec<_> = readings
            .iter()
            .filter(|reading| reading.account.enabled)
            .collect();
        let providers: Vec<_> = enabled.iter().map(|r| r.account.provider).collect();
        let (position, reading) = enabled
            .iter()
            .enumerate()
            .find(|(_, reading)| reading.account.id == target.id)?;
        let by_position = Coat::for_connected(&providers).into_iter().nth(position)?;
        let coat = match target.shade {
            Some(shade) if position > 0 => {
                Coat::companion(target.provider, usize::from(shade.index()))
            }
            _ => by_position,
        };
        let (posture, has_alert) = self.posture(reading);
        Some(LaunchMascot {
            coat,
            posture,
            has_alert,
        })
    }

    fn posture(&self, reading: &Reading<'_>) -> (Posture, bool) {
        if self
            .probed
            .is_some_and(|done| !done.contains(&reading.account.id))
        {
            return (Posture::Trot, true);
        }
        match reading.health {
            AccountHealth::AuthRequired => (Posture::Peeking, true),
            AccountHealth::Cooling(_) | AccountHealth::Exhausted => (Posture::Ball, true),
            AccountHealth::ProbeError | AccountHealth::Disabled => (Posture::Open, true),
            AccountHealth::Unknown | AccountHealth::Partial | AccountHealth::Ready => {
                let just_connected = reading
                    .account
                    .connected_at
                    .is_some_and(|at| self.now.signed_duration_since(at) < JUST_CONNECTED);
                if just_connected {
                    (Posture::Rolling, false)
                } else {
                    (Posture::Open, false)
                }
            }
        }
    }
}

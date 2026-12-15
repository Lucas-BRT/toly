//! Reading and saving settings and routing.

use crate::ops::tools::ToolChange;
use crate::tui::routing::RoutingChange;
use crate::tui::run::Interface;
use crate::tui::run::feed::Feed;
use crate::tui::run::host::{Host, Surroundings};
use crate::tui::run::settings_jobs::SettingsMutation;
use crate::tui::settings::PreferenceChange;
use crate::tui::terminal::TerminalGuard;
use anyhow::Result;
use toly_core::AutocompactPreset;
use toly_store::RuntimeState;

macro_rules! settings_effects {
    ($self:ident) => {
        $crate::tui::run::settings_jobs::SettingsEffects {
            settings: &mut $self.settings,
            theme: &mut $self.theme,
            mascot: &mut $self.mascot,
            restyled: &mut $self.restyled,
            redescribe: &mut $self.redescribe,
            status: &mut $self.status,
        }
    };
}
pub(in crate::tui::run) use settings_effects;

impl Interface {
    pub(in crate::tui::run) fn read_preferences(&mut self, host: &mut impl Host) {
        self.settings_jobs.start_all(host, &mut self.settings);
    }

    pub(in crate::tui::run) fn change_tool(&mut self, host: &mut impl Host, change: &ToolChange) {
        let mut effects = settings_effects!(self);
        self.settings_jobs.enqueue_mutation(
            SettingsMutation::Tool(change.clone()),
            host,
            &mut effects,
        );
    }

    pub(in crate::tui::run) fn prefer(&mut self, host: &mut impl Host, change: PreferenceChange) {
        let mut effects = settings_effects!(self);
        self.settings_jobs
            .enqueue_mutation(SettingsMutation::Prefer(change), host, &mut effects);
    }

    pub(in crate::tui::run) fn calibrate_autocompact(
        &mut self,
        host: &mut impl Host,
        preset: AutocompactPreset,
    ) {
        let mut effects = settings_effects!(self);
        self.settings_jobs.enqueue_mutation(
            SettingsMutation::Calibrate(preset),
            host,
            &mut effects,
        );
    }

    pub(in crate::tui::run) fn poll_settings_jobs(&mut self, host: &mut impl Host) {
        let mut effects = settings_effects!(self);
        self.settings_jobs.poll(host, &mut effects);
    }

    pub(in crate::tui::run) fn flush_settings_mutations(&mut self, host: &mut impl Host) {
        let mut effects = settings_effects!(self);
        self.settings_jobs.flush_mutations(host, &mut effects);
    }

    /// Passes on to the terminal and the refresh what a saved preference changed.
    pub(in crate::tui::run) fn restyle(
        &mut self,
        guard: &mut TerminalGuard,
        feed: &mut Feed<'_>,
    ) -> Result<()> {
        if let Some(options) = self.restyled.take() {
            guard.set_mouse(options.mouse)?;
            feed.schedule.follow(options.refresh);
        }
        Ok(())
    }

    /// Reads the surroundings again after the settings behind them changed.
    pub(in crate::tui::run) fn describe(
        &mut self,
        host: &impl Host,
        surroundings: &mut Surroundings<'_>,
    ) {
        if let Some(tag) = &self.discovered_update {
            surroundings.update = Some(tag.clone());
        }
        if std::mem::take(&mut self.redescribe) {
            (
                surroundings.project,
                surroundings.default_policy,
                surroundings.chains,
            ) = host.describe_project();
        }
    }

    pub(in crate::tui::run) fn read_routing(&mut self, host: &mut impl Host, state: &RuntimeState) {
        match host.routing(state) {
            Ok(view) => self.routing.show(view),
            Err(error) => self
                .routing
                .set_notice(format!("Could not read the settings: {error:#}")),
        }
    }

    pub(in crate::tui::run) fn route(
        &mut self,
        host: &mut impl Host,
        state: &RuntimeState,
        change: &RoutingChange,
    ) {
        let saved = match host.set_routing(change.clone()) {
            Ok(()) => {
                self.routing.saved(change);
                self.routing.set_notice(change.saved_notice());
                self.redescribe = true;
                true
            }
            Err(error) => {
                self.routing
                    .set_notice(format!("Could not save: {error:#}"));
                false
            }
        };
        // What is on disk is shown, saved or not.
        self.read_routing(host, state);
        if let (true, RoutingChange::SaveChain { name, .. }) = (saved, change) {
            self.routing.select_chain(name);
        }
    }
}

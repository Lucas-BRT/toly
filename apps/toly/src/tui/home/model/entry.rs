//! A line of the home or menu that can be chosen, and what choosing it does.

use crate::run::agents::AgentTarget;
use crate::tui::maintenance::MaintenanceStart;
use toly_core::AccountId;

/// What choosing a line of Launch or Menu does.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code)]
pub(in crate::tui) enum Action {
    /// Return to Launch (`Home`).
    Home,
    /// Leave the interface and run the agent.
    Run(AgentTarget),
    /// Run one account's agent on that account.
    RunOn(AccountId),
    /// Open the sessions browser, optionally filtered to one account.
    Sessions(Option<AccountId>),
    /// Open the telemetry observer, optionally focused on one account.
    Telemetry(Option<AccountId>),
    /// Continue the most recent session of one account in the current folder.
    ResumeLast(AccountId),
    /// Open the run options on a specific account.
    Options(AccountId),
    /// Open the run options on a routing target (or the recommended route when `None`).
    OptionsTarget(Option<AgentTarget>),
    /// Leave the interface and sign the account in.
    Login(AccountId),
    Probe,
    /// Open the accounts screen, on one account when named.
    Accounts(Option<AccountId>),
    /// Open the form that adds an account.
    Add,
    /// Open the checklist of logins to import.
    Import,
    /// Open the routing settings.
    Routing,
    /// Open the global preferences.
    Settings,
    /// Open the checks of binaries, profiles and permissions.
    Doctor,
    /// Open the maintenance screen (updates, setup, or read-only uninstall preview).
    Maintenance(MaintenanceStart),
    /// Put this text in the Menu find box.
    Search(String),
    /// Say why nothing can be done.
    Explain(String),
    Help,
    Quit,
}

impl Action {
    /// Short verb for the footer's `Enter` hint when this action is selected.
    pub(in crate::tui) const fn enter_label(&self) -> &'static str {
        match self {
            Self::Run(_) | Self::RunOn(_) => "Run",
            Self::Login(_) => "Log in",
            Self::ResumeLast(_) => "Continue",
            Self::Probe => "Probe",
            Self::Add => "Add",
            Self::Import => "Import",
            Self::Help => "Help",
            Self::Quit => "Quit",
            Self::Search(_) => "Filter",
            Self::Explain(_) => "Details",
            Self::Home
            | Self::Sessions(_)
            | Self::Telemetry(_)
            | Self::Options(_)
            | Self::OptionsTarget(_)
            | Self::Accounts(_)
            | Self::Routing
            | Self::Settings
            | Self::Doctor
            | Self::Maintenance(_) => "Open",
        }
    }
}

/// One selectable line shared by Launch, Menu, and universal search (`N`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::tui) struct Entry {
    /// Heading the line is listed under in Menu / search results.
    pub(in crate::tui) section: &'static str,
    pub(in crate::tui) label: String,
    pub(in crate::tui) detail: String,
    /// Extra searchable keywords that match this entry.
    pub(in crate::tui) aliases: &'static [&'static str],
    pub(in crate::tui) action: Action,
}

impl Entry {
    pub(in crate::tui::home::model) fn new(
        label: impl Into<String>,
        detail: impl Into<String>,
        action: Action,
    ) -> Self {
        Self {
            section: "ACTIONS",
            label: label.into(),
            detail: detail.into(),
            aliases: &[],
            action,
        }
    }

    pub(in crate::tui::home::model) fn with_aliases(
        mut self,
        aliases: &'static [&'static str],
    ) -> Self {
        self.aliases = aliases;
        self
    }

    pub(in crate::tui::home::model) const fn in_section(mut self, section: &'static str) -> Self {
        self.section = section;
        self
    }
}

pub(in crate::tui::home::model) fn login_entry(id: AccountId) -> Entry {
    Entry::new(
        format!("Log in to {id}"),
        "re-authenticate (leaves toly)",
        Action::Login(id),
    )
    .with_aliases(&["auth", "signin", "sign in", "reauth"])
}

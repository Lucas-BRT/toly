//! The screens and what a key asks the event loop to do.

use crate::ops::import::Imported;
use crate::ops::setup::SetupOperation;
use crate::run::agents::{AgentRoute, AgentTarget};
use crate::run::decision::RunPlan;
use crate::run::routing::RunRequest;
use crate::tui::accounts::{AccountChange, AccountsData, Addition, Removal};
use crate::tui::home::{HomeModel, HomeState};
use crate::tui::launch::{SessionEnd, SummaryState};
use crate::tui::options::{OptionsData, OptionsState};
use crate::tui::routing::RoutingChange;
use crate::tui::run::host::{Host, Surroundings};
use crate::tui::settings::{PreferenceChange, Tab as SettingsTab};
use crate::tui::welcome::WelcomeEffect;
use anyhow::Result;
use crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers, MouseEventKind};
use std::collections::HashSet;
use std::fmt;
use toly_core::{AccountConfig, AccountId, AutocompactPreset, ChainName, ProviderKind};
use toly_store::RuntimeState;

/// The key a terminal event stands for. The wheel moves the selection like the arrows.
pub(in crate::tui::run) fn key_of(event: &Event) -> Option<(KeyCode, KeyModifiers)> {
    match event {
        Event::Key(key) if key.kind == KeyEventKind::Press => Some((key.code, key.modifiers)),
        Event::Mouse(mouse) => match mouse.kind {
            MouseEventKind::ScrollDown => Some((KeyCode::Down, KeyModifiers::NONE)),
            MouseEventKind::ScrollUp => Some((KeyCode::Up, KeyModifiers::NONE)),
            _ => None,
        },
        _ => None,
    }
}

/// Quits from the small-terminal notice. `Esc` never quits the app, matching every other screen.
pub(in crate::tui) fn is_quit(code: KeyCode, modifiers: KeyModifiers) -> bool {
    (code == KeyCode::Char('q') && !modifiers.contains(KeyModifiers::CONTROL))
        || (code == KeyCode::Char('c') && modifiers.contains(KeyModifiers::CONTROL))
}

/// Maximum number of contextual shortcuts included after the primary action hint.
const MAX_CONTEXTUAL_HINTS: usize = 2;

/// Which screen is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::tui::run) enum Screen {
    Home,
    Accounts,
    Options,
    Summary,
    Routing,
    Settings,
    Doctor,
    Sessions,
    Telemetry,
    Welcome,
}

impl Screen {
    /// Human-readable destination label used in breadcrumbs.
    #[allow(dead_code)]
    pub(in crate::tui::run) const fn label(self) -> &'static str {
        match self {
            Self::Home => "Launch",
            Self::Accounts => "Accounts",
            Self::Options => "Run options",
            Self::Summary => "Run result",
            Self::Routing => "Routing",
            Self::Settings => "Settings",
            Self::Doctor => "Doctor",
            Self::Sessions => "Sessions",
            Self::Telemetry => "Usage",
            Self::Welcome => "Welcome",
        }
    }
}

/// Who currently owns terminal keyboard input and signals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(in crate::tui::run) enum InputOwner {
    /// The dashboard event loop owns keyboard input.
    #[default]
    Dashboard,
    /// A child agent, login flow, or updater owns the terminal and its interrupts.
    Child,
}

/// Input ownership classification for the active screen state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::tui::run) enum CaptureMode {
    /// Normal screen navigation: global browse shortcuts (`q`, `Esc`, `1`-`6`, `/`, `?`) apply.
    Browse,
    /// A dirty unsaved draft is active in browse rows: `1`-`6` jumps and `/` Menu are blocked.
    Draft,
    /// A modal overlay, confirmation, or onboarding step owns `q`, `Esc`, `?` and blocks jumps.
    Modal,
    /// An active text editor or search field owns printable characters (`q`, digits, `/`, `?`, space).
    TextEdit,
}

impl CaptureMode {
    /// Whether global `1`-`6` jumps and `/` Menu are blocked in this mode.
    pub(in crate::tui::run) const fn blocks_jumps(self) -> bool {
        !matches!(self, Self::Browse)
    }

    /// Whether modal or text capture owns keys before browse globals run.
    pub(in crate::tui::run) const fn captures_browse_globals(self) -> bool {
        matches!(self, Self::Modal | Self::TextEdit)
    }
}

/// Ordered footer or help binding hint owned by a screen adapter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::tui::run) struct ActionHint {
    pub(in crate::tui::run) key: &'static str,
    pub(in crate::tui::run) label: &'static str,
}

impl ActionHint {
    /// Creates an action hint pairing a key binding with a short verb.
    pub(in crate::tui::run) const fn new(key: &'static str, label: &'static str) -> Self {
        Self { key, label }
    }
}

/// Orders browse footer hints: selected primary verb, up to two contextual shortcuts,
/// `Esc Back` on secondary screens, `/ Menu` when available, `? Help`, and `q Quit`.
pub(in crate::tui::run) fn ordered_browse_hints(
    primary: ActionHint,
    contextual: &[ActionHint],
    secondary: bool,
    include_menu: bool,
) -> Vec<ActionHint> {
    let mut hints = Vec::with_capacity(MAX_CONTEXTUAL_HINTS + 5);
    hints.push(primary);
    hints.extend(contextual.iter().copied().take(MAX_CONTEXTUAL_HINTS));
    if secondary {
        hints.push(ActionHint::new("Esc", "Back"));
    }
    if include_menu {
        hints.push(ActionHint::new("/", "Menu"));
    }
    hints.push(ActionHint::new("?", "Help"));
    hints.push(ActionHint::new("q", "Quit"));
    hints
}

/// Stable identity of the subject selected or invoked in a visit.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code)]
pub(in crate::tui::run) enum SubjectId {
    Account(AccountId),
    Chain(ChainName),
    Provider(ProviderKind),
    SettingsTab(SettingsTab),
    Action(String),
}

impl fmt::Display for SubjectId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Account(id) => id.fmt(formatter),
            Self::Chain(name) => name.fmt(formatter),
            Self::Provider(provider) => provider.fmt(formatter),
            Self::SettingsTab(tab) => formatter.write_str(settings_tab_label(*tab)),
            Self::Action(label) => formatter.write_str(label),
        }
    }
}

const fn settings_tab_label(tab: SettingsTab) -> &'static str {
    match tab {
        SettingsTab::Interface => "Interface",
        SettingsTab::Statusline => "Status line",
        SettingsTab::Quota => "Quota checks",
        SettingsTab::Autocompact => "Autocompact",
        SettingsTab::Routing => "Routing",
        SettingsTab::Profiles => "Profiles",
        SettingsTab::Tools => "Tools",
        SettingsTab::Privacy => "Privacy",
        SettingsTab::Updates => "Updates",
        SettingsTab::Background => "Background",
        SettingsTab::Advanced => "Advanced",
    }
}

/// One screen visit on the dashboard focus stack, carrying its invoking subject.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::tui::run) struct Visit {
    pub(in crate::tui::run) screen: Screen,
    pub(in crate::tui::run) subject: Option<SubjectId>,
}

impl Visit {
    /// Creates a visit record for `screen` with an optional stable `subject`.
    pub(in crate::tui::run) const fn new(screen: Screen, subject: Option<SubjectId>) -> Self {
        Self { screen, subject }
    }
}

/// Single dashboard visit stack rooted at `Screen::Home` (or `Screen::Welcome` during first run).
#[derive(Debug, Clone)]
pub(in crate::tui::run) struct VisitStack {
    entries: Vec<Visit>,
}

impl VisitStack {
    /// Creates a visit stack starting at `root`.
    pub(in crate::tui::run) fn new(root: Screen) -> Self {
        Self {
            entries: vec![Visit::new(root, None)],
        }
    }

    /// Returns the active top visit.
    pub(in crate::tui::run) fn current(&self) -> &Visit {
        self.entries
            .last()
            .expect("visit stack always retains a root visit")
    }

    /// Returns all active visits from root to top.
    #[allow(dead_code)]
    pub(in crate::tui::run) fn entries(&self) -> &[Visit] {
        &self.entries
    }

    /// Returns `true` when the stack is at the root screen.
    pub(in crate::tui::run) const fn is_at_root(&self) -> bool {
        self.entries.len() <= 1
    }

    /// Aligns the stack when test code mutates `Interface::screen` directly.
    pub(in crate::tui::run) fn sync_screen(&mut self, screen: Screen) {
        if self.current().screen == screen {
            return;
        }
        if screen == Screen::Welcome {
            self.reset_to_root(Visit::new(Screen::Welcome, None));
        } else {
            self.jump_from_root(Visit::new(screen, None));
        }
    }

    /// Records the invoking subject on the current visit before pushing a child visit.
    pub(in crate::tui::run) fn push(&mut self, origin_subject: Option<SubjectId>, next: Visit) {
        if let Some(subject) = origin_subject
            && let Some(top) = self.entries.last_mut()
        {
            top.subject = Some(subject);
        }
        if self.current().screen == next.screen {
            if let Some(top) = self.entries.last_mut() {
                top.subject = next.subject;
            }
            return;
        }
        self.entries.push(next);
    }

    /// Replaces any prior non-root visit so `Screen::Home` (`Launch`) is the parent of `dest`.
    pub(in crate::tui::run) fn jump_from_root(&mut self, dest: Visit) {
        let root_subject = self
            .entries
            .first()
            .filter(|visit| visit.screen == Screen::Home)
            .and_then(|visit| visit.subject.clone());
        self.entries.clear();
        self.entries.push(Visit::new(Screen::Home, root_subject));
        if dest.screen != Screen::Home {
            self.entries.push(dest);
        }
    }

    /// Pops one visit off the stack, returning the restored parent visit, or `None` at root.
    pub(in crate::tui::run) fn pop(&mut self) -> Option<Visit> {
        if self.entries.len() <= 1 {
            return None;
        }
        self.entries.pop();
        Some(self.current().clone())
    }

    /// Clears the stack to a single root visit.
    pub(in crate::tui::run) fn reset_to_root(&mut self, root: Visit) {
        self.entries.clear();
        self.entries.push(root);
    }

    /// Formats the navigation breadcrumb trail for display and snapshot verification.
    #[allow(dead_code)]
    pub(in crate::tui::run) fn breadcrumb(&self) -> String {
        let mut parts = vec!["Toly".to_owned()];
        let mut prev_subject: Option<&SubjectId> = None;
        for (index, visit) in self.entries.iter().enumerate() {
            if index == 0 && visit.screen == Screen::Home && self.entries.len() > 1 {
                // Secondary paths read `Toly / <Destination> ...` while Launch is shown at root.
                if let Some(subject) = &visit.subject {
                    parts.push(format!("{} ({subject})", visit.screen.label()));
                    prev_subject = Some(subject);
                }
                continue;
            }
            parts.push(visit.screen.label().to_owned());
            if let Some(subject) = &visit.subject
                && prev_subject != Some(subject)
            {
                parts.push(subject.to_string());
                prev_subject = Some(subject);
            }
        }
        parts.join(" / ")
    }
}

/// Transient origin saved when `/` opens the Menu (legacy Home palette) from any screen.
#[derive(Debug, Clone)]
pub(in crate::tui::run) struct MenuOrigin {
    pub(in crate::tui::run) origin: Visit,
    pub(in crate::tui::run) saved_home: HomeState,
}

/// What a key asks of the event loop.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::tui::run) enum Step {
    Stay,
    Probe,
    LoadSessions,
    LoadTelemetry(Option<AccountId>),
    Manage(Manage),
    Add(Box<Addition>),
    /// Install the release with this tag, which takes the terminal.
    Update(String),
    /// Run native self-updaters for provider CLIs, which takes the terminal.
    UpdateProviders(Option<ProviderKind>),
    Quit,
    /// Run an agent: what it is called and what is asked.
    Launch(Box<(String, RunRequest)>),
    Login(AccountId),
}

/// What an import did, naming the accounts that still have to be signed in.
pub(in crate::tui::run) fn import_notice(imported: &[Imported]) -> String {
    let names = |needs_login: Option<bool>| {
        imported
            .iter()
            .filter(|account| needs_login.is_none_or(|needs| account.needs_login == needs))
            .map(|account| account.id.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    if imported.is_empty() {
        return "Nothing was imported.".to_owned();
    }
    let signed_out = names(Some(true));
    if signed_out.is_empty() {
        format!("Imported {}.", names(None))
    } else {
        format!("Imported {}. Log in: {signed_out}.", names(None))
    }
}

/// A change to the accounts, or something to read for one, done without leaving the
/// interface.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::tui::run) enum Manage {
    SetEnabled(AccountId, bool),
    Edit(AccountChange),
    MeasureProfile(AccountId),
    Remove(Removal),
    PreviewAdd(ProviderKind, Option<AccountId>),
    ReadImport,
    Import(Vec<ProviderKind>),
    ReadRouting,
    Route(RoutingChange),
    ReadPreferences,
    Prefer(PreferenceChange),
    CalibrateAutocompact(AutocompactPreset),
    Check,
    ApplySetup(SetupOperation),
    Tool(crate::ops::tools::ToolChange),
    SearchRelease,
    Welcome(WelcomeEffect),
}

/// What one frame shows, and what its keys act on.
#[derive(Clone, Copy)]
pub(in crate::tui::run) struct Shown<'a> {
    pub(in crate::tui::run) model: &'a HomeModel,
    pub(in crate::tui::run) routes: &'a [AgentRoute],
    pub(in crate::tui::run) data: AccountsData<'a>,
    pub(in crate::tui::run) probed: Option<&'a HashSet<AccountId>>,
    pub(in crate::tui::run) profile: &'a dyn Fn(&AccountConfig) -> String,
    pub(in crate::tui::run) surroundings: &'a Surroundings<'a>,
    /// What the open options would launch.
    pub(in crate::tui::run) preview: Option<&'a Preview>,
}

impl<'a> Shown<'a> {
    pub(in crate::tui::run) fn options_data(&self) -> OptionsData<'a> {
        OptionsData {
            accounts: self.data.accounts,
            statuses: self.data.statuses,
            chains: &self.surroundings.chains,
        }
    }
}

/// The run the options ask for, and what it would launch.
pub(in crate::tui::run) struct Preview {
    pub(in crate::tui::run) request: Result<RunRequest, String>,
    pub(in crate::tui::run) plan: Result<RunPlan, String>,
}

impl Preview {
    pub(in crate::tui::run) fn new(
        options: &OptionsState,
        host: &impl Host,
        state: &RuntimeState,
    ) -> Self {
        let request = options.request();
        let plan = request.clone().and_then(|request| {
            // A plan is a dry run: routing must not announce what it is not doing.
            let asked = RunRequest {
                dry_run: true,
                ..request
            };
            host.plan(&asked, state)
                .map_err(|error| format!("{error:#}"))
        });
        Self { request, plan }
    }

    /// The request to launch, or why it cannot be. A run that measures quota first may
    /// find an account the recorded readings do not offer.
    pub(in crate::tui::run) fn launchable(&self) -> Result<RunRequest, String> {
        let request = self.request.clone()?;
        match &self.plan {
            Err(reason) if !request.require_quota => Err(reason.clone()),
            _ => Ok(request),
        }
    }
}

/// A finished run and what is needed to repeat it.
pub(in crate::tui::run) struct Ended {
    pub(in crate::tui::run) end: SessionEnd,
    pub(in crate::tui::run) request: RunRequest,
    pub(in crate::tui::run) choice: SummaryState,
}

/// Runs the agent of account `id` on it, named after its provider.
pub(in crate::tui::run) fn run_on(id: AccountId, accounts: &[AccountConfig]) -> Step {
    let asked = accounts
        .iter()
        .find(|account| account.id == id)
        .map_or_else(|| id.to_string(), |account| account.provider.to_string());
    Step::Launch(Box::new((asked, RunRequest::on_account(id))))
}

pub(in crate::tui::run) fn launch_of(target: &AgentTarget) -> Step {
    Step::Launch(Box::new((target.name(), target.request(false))))
}

//! The options of a run: what can be chosen, the request the choices make and the
//! command line that makes the same one.

#[cfg(test)]
mod tests;
pub(super) mod view;

use crate::run::agents::AgentTarget;
use crate::run::routing::RunRequest;
use crate::tui::view::{SELECTION_POLICIES, TextInput, TextKeyOutcome, cycled, is_ctrl_c, stepped};
use crossterm::event::{KeyCode, KeyModifiers};
use std::borrow::Cow;
use std::collections::BTreeSet;
use toly_core::{
    AccountConfig, AccountId, AccountStatus, ChainName, ModelBucket, ProviderKind, SelectionPolicy,
    StatusLookup,
};

/// What there is to choose from.
#[derive(Debug, Clone, Copy)]
pub(super) struct OptionsData<'a> {
    pub(super) accounts: &'a [AccountConfig],
    pub(super) statuses: &'a [AccountStatus],
    /// The fallback chains of the configuration, by name.
    pub(super) chains: &'a [ChainName],
}

impl OptionsData<'_> {
    /// The providers with an account that may run.
    fn agents(&self) -> Vec<ProviderKind> {
        let mut agents = Vec::new();
        for account in self.accounts.iter().filter(|account| account.enabled) {
            if !agents.contains(&account.provider) {
                agents.push(account.provider);
            }
        }
        agents
    }

    fn targets(&self, agent: ProviderKind) -> Vec<Target> {
        let accounts = self
            .accounts
            .iter()
            .filter(|account| account.enabled && account.provider == agent)
            .map(|account| Target::Account(account.id.clone()));
        let chains = self.chains.iter().cloned().map(Target::Chain);
        std::iter::once(Target::Automatic)
            .chain(accounts)
            .chain(chains)
            .collect()
    }

    /// The default bucket, then every other one measured on the accounts `target` allows.
    fn models(&self, agent: ProviderKind, target: &Target) -> Vec<Option<ModelBucket>> {
        let measured: BTreeSet<&ModelBucket> = self
            .accounts
            .iter()
            .filter(|account| match target {
                Target::Automatic => account.enabled && account.provider == agent,
                Target::Account(id) => &account.id == id,
                Target::Chain(_) => false,
            })
            .filter_map(|account| {
                self.statuses
                    .iter()
                    .find(|status| status.account_id == account.id)
            })
            .flat_map(|status| status.windows.iter().map(|window| &window.bucket))
            .collect();
        let default = ModelBucket::default_bucket();
        std::iter::once(None)
            .chain(
                measured
                    .into_iter()
                    .filter(|bucket| **bucket != default)
                    .map(|bucket| Some(bucket.clone())),
            )
            .collect()
    }
}

/// Which accounts a run may use.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) enum Target {
    /// Routing chooses among the agent's accounts.
    #[default]
    Automatic,
    Account(AccountId),
    /// A fallback chain, which names its own agents and models.
    Chain(ChainName),
}

/// A line or button that can have the focus, in the order the keys visit them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Field {
    #[default]
    Agent,
    Target,
    Model,
    Policy,
    Arguments,
    RequireQuota,
    Launch,
    Cancel,
}

impl Field {
    const ORDER: [Self; 8] = [
        Self::Agent,
        Self::Target,
        Self::Model,
        Self::Policy,
        Self::Arguments,
        Self::RequireQuota,
        Self::Launch,
        Self::Cancel,
    ];

    const BUTTONS: [Self; 2] = [Self::Launch, Self::Cancel];

    fn neighbour(self, forward: bool) -> Self {
        let at = Self::ORDER.iter().position(|&f| f == self).unwrap_or(0);
        Self::ORDER[stepped(at, Self::ORDER.len(), forward)]
    }

    fn button_neighbour(self, forward: bool) -> Self {
        let at = Self::BUTTONS.iter().position(|&f| f == self).unwrap_or(0);
        Self::BUTTONS[stepped(at, Self::BUTTONS.len(), forward)]
    }

    const fn is_button(self) -> bool {
        matches!(self, Self::Launch | Self::Cancel)
    }

    const fn is_selector(self) -> bool {
        matches!(
            self,
            Self::Agent | Self::Target | Self::Model | Self::Policy
        )
    }

    const fn is_toggle(self) -> bool {
        matches!(self, Self::RequireQuota)
    }
}

/// Snapshot of selector values taken when a selector field is locked for editing.
#[derive(Debug, Clone)]
struct LockedOptions {
    agent: ProviderKind,
    target: Target,
    model: Option<ModelBucket>,
    policy: Option<SelectionPolicy>,
}

/// What a key on the options asks the event loop to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum OptionsEffect {
    None,
    Back,
    Quit,
    Launch,
    Login(AccountId),
}

/// The choices of one run.
#[derive(Debug, Clone)]
pub(super) struct OptionsState {
    agent: ProviderKind,
    target: Target,
    model: Option<ModelBucket>,
    /// `None` leaves the policy to the project or the global configuration.
    policy: Option<SelectionPolicy>,
    arguments: TextInput,
    require_quota: bool,
    focus: Field,
    locked: Option<LockedOptions>,
    help: bool,
    /// Why the last choice could not be carried out.
    notice: Option<String>,
}

impl OptionsState {
    /// Options that start on `asked`. `None` when no account may run.
    pub(super) fn open(asked: Option<&AgentTarget>, data: OptionsData<'_>) -> Option<Self> {
        let agents = data.agents();
        let first = *agents.first()?;
        let (agent, target) = match asked {
            Some(AgentTarget::Provider(provider)) if agents.contains(provider) => {
                (*provider, Target::Automatic)
            }
            Some(AgentTarget::Chain(name)) => (first, Target::Chain(name.clone())),
            _ => (first, Target::Automatic),
        };
        Some(Self {
            agent,
            target,
            model: None,
            policy: None,
            arguments: TextInput::default(),
            require_quota: false,
            focus: Field::default(),
            locked: None,
            help: false,
            notice: None,
        })
    }

    /// Whether `field` is currently locked for inline cycling.
    pub(super) fn is_locked(&self, field: Field) -> bool {
        self.locked.is_some() && self.focus == field
    }

    /// Labels and active index for the currently locked selector field, if any.
    pub(super) fn locked_options(&self, data: OptionsData<'_>) -> Option<(Vec<String>, usize)> {
        self.locked.as_ref()?;
        match self.focus {
            Field::Agent => {
                let agents = data.agents();
                let cur = agents.iter().position(|a| *a == self.agent).unwrap_or(0);
                Some((agents.into_iter().map(|a| a.to_string()).collect(), cur))
            }
            Field::Target => {
                let targets = data.targets(self.agent);
                let cur = targets.iter().position(|t| *t == self.target).unwrap_or(0);
                let labels = targets
                    .into_iter()
                    .map(|t| match t {
                        Target::Automatic => "automatic".to_owned(),
                        Target::Account(id) => id.to_string(),
                        Target::Chain(name) => format!("chain:{name}"),
                    })
                    .collect();
                Some((labels, cur))
            }
            Field::Model => {
                let models = data.models(self.agent, &self.target);
                let cur = models.iter().position(|m| *m == self.model).unwrap_or(0);
                let labels = models
                    .into_iter()
                    .map(|m| m.map_or_else(|| "default".to_owned(), |b| b.to_string()))
                    .collect();
                Some((labels, cur))
            }
            Field::Policy => {
                let policies: Vec<_> = std::iter::once(None)
                    .chain(SELECTION_POLICIES.map(Some))
                    .collect();
                let cur = policies.iter().position(|p| *p == self.policy).unwrap_or(0);
                let labels = policies
                    .into_iter()
                    .map(|p| p.map_or_else(|| "default".to_owned(), |v| v.as_str().to_owned()))
                    .collect();
                Some((labels, cur))
            }
            _ => None,
        }
    }

    /// Account to offer quick login for when an account under the current target needs login.
    pub(super) fn login_fix_account(&self, data: OptionsData<'_>) -> Option<AccountId> {
        let needs_login = |id: &AccountId| {
            data.statuses
                .status_for(id)
                .is_some_and(AccountStatus::needs_login)
        };
        match &self.target {
            Target::Account(id) => needs_login(id).then(|| id.clone()),
            Target::Automatic => data
                .accounts
                .iter()
                .find(|a| a.enabled && a.provider == self.agent && needs_login(&a.id))
                .map(|a| a.id.clone()),
            Target::Chain(_) => None,
        }
    }

    /// Aims the run at `account`.
    pub(super) fn choose_account(&mut self, account: AccountId) {
        self.target = Target::Account(account);
    }

    pub(super) fn set_notice(&mut self, notice: impl Into<String>) {
        self.notice = Some(notice.into());
    }

    pub(in crate::tui) const fn captures_digits(&self) -> bool {
        self.help || self.locked.is_some() || matches!(self.focus, Field::Arguments)
    }

    /// The raw argument string being edited.
    #[cfg(test)]
    pub(super) fn arguments(&self) -> &str {
        self.arguments.as_str()
    }

    /// Context-sensitive footer key hints for the currently focused field.
    pub(super) fn footer_keys(&self) -> Vec<(&'static str, &'static str)> {
        if self.locked.is_some() {
            return vec![("←→", "cycle"), ("enter", "save"), ("esc", "cancel")];
        }
        if self.focus.is_button() {
            let enter = match self.focus {
                Field::Launch => "launch",
                Field::Cancel => "cancel",
                _ => "confirm",
            };
            return vec![
                ("←→", "button"),
                ("enter", enter),
                ("?", "help"),
                ("esc", "back"),
            ];
        }
        if self.not_applicable(self.focus).is_some() {
            return vec![
                ("↑↓", "move"),
                ("enter", "next"),
                ("?", "help"),
                ("esc", "back"),
            ];
        }
        if self.focus == Field::Arguments {
            return vec![
                ("type", "edit"),
                ("←→", "cursor"),
                ("ctrl+u", "clear"),
                ("enter", "next"),
                ("esc", "back"),
            ];
        }
        if self.focus.is_toggle() {
            return vec![
                ("↑↓", "move"),
                ("space/enter", "toggle"),
                ("?", "help"),
                ("esc", "back"),
            ];
        }
        vec![
            ("↑↓", "move"),
            ("space/enter", "edit"),
            ("?", "help"),
            ("esc", "back"),
        ]
    }

    /// Why `field` cannot be changed for the chosen target.
    pub(super) fn not_applicable(&self, field: Field) -> Option<&'static str> {
        match (&self.target, field) {
            (Target::Account(_), Field::Policy) => Some("a named account is not ranked"),
            (Target::Account(_), Field::RequireQuota) => Some("not available for a named account"),
            (Target::Chain(_), Field::Agent) => Some("the chain names its agents"),
            (Target::Chain(_), Field::Model) => Some("the chain names its model quota groups"),
            _ => None,
        }
    }

    /// The arguments for the agent, split as a shell would.
    fn split_arguments(&self) -> Result<Vec<String>, String> {
        shlex::split(self.arguments.as_str())
            .ok_or_else(|| "Arguments: a quote or escape is not closed.".to_owned())
    }

    /// The request the choices make. A choice that does not apply is left out.
    ///
    /// # Errors
    ///
    /// Returns what is wrong with the typed arguments.
    pub(super) fn request(&self) -> Result<RunRequest, String> {
        let args = self.split_arguments()?;
        let applies = |field| self.not_applicable(field).is_none();
        let (account, provider, chain) = match &self.target {
            Target::Automatic => (None, Some(self.agent), None),
            Target::Account(id) => (Some(id.clone()), Some(self.agent), None),
            Target::Chain(name) => (None, None, Some(name.clone())),
        };
        Ok(RunRequest {
            account,
            provider,
            chain,
            model: self.model.clone().filter(|_| applies(Field::Model)),
            policy: self.policy.filter(|_| applies(Field::Policy)),
            autocompact: None,
            dry_run: false,
            require_quota: self.require_quota && applies(Field::RequireQuota),
            resume: None,
            args,
        })
    }

    /// What the run is called in the handoff and the summary.
    pub(super) fn asked(&self) -> String {
        match &self.target {
            Target::Chain(name) => AgentTarget::Chain(name.clone()).name(),
            Target::Automatic | Target::Account(_) => self.agent.to_string(),
        }
    }

    fn change(&mut self, forward: bool, data: OptionsData<'_>) {
        if self.not_applicable(self.focus).is_some() {
            return;
        }
        match self.focus {
            Field::Agent => {
                self.agent = cycled(&data.agents(), &self.agent, forward);
                self.target = Target::Automatic;
                self.model = None;
            }
            Field::Target => {
                self.target = cycled(&data.targets(self.agent), &self.target, forward);
                self.model = None;
            }
            Field::Model => {
                let models = data.models(self.agent, &self.target);
                self.model = cycled(&models, &self.model, forward);
            }
            Field::Policy => {
                let policies: Vec<_> = std::iter::once(None)
                    .chain(SELECTION_POLICIES.map(Some))
                    .collect();
                self.policy = cycled(&policies, &self.policy, forward);
            }
            Field::RequireQuota => self.require_quota = !self.require_quota,
            Field::Launch | Field::Cancel => {
                self.focus = self.focus.button_neighbour(forward);
            }
            Field::Arguments => {}
        }
    }

    fn handle_locked_key(
        &mut self,
        code: KeyCode,
        modifiers: KeyModifiers,
        saved: LockedOptions,
        data: OptionsData<'_>,
    ) {
        if modifiers.contains(KeyModifiers::CONTROL) {
            return;
        }
        match code {
            KeyCode::Left | KeyCode::Char('h' | 'k') | KeyCode::Up => self.change(false, data),
            KeyCode::Right | KeyCode::Char('l' | 'j') | KeyCode::Down => self.change(true, data),
            KeyCode::Enter => self.locked = None,
            KeyCode::Esc => {
                self.agent = saved.agent;
                self.target = saved.target;
                self.model = saved.model;
                self.policy = saved.policy;
                self.locked = None;
            }
            _ => {}
        }
    }

    /// Handles one key. `q`, `?`, and `j k h l` act as shortcuts except while typing arguments.
    pub(super) fn handle_key(
        &mut self,
        code: KeyCode,
        modifiers: KeyModifiers,
        data: OptionsData<'_>,
    ) -> OptionsEffect {
        if is_ctrl_c(code, modifiers) {
            return OptionsEffect::Quit;
        }
        if self.help {
            if matches!(code, KeyCode::Char('?' | 'q') | KeyCode::Esc) {
                self.help = false;
            }
            return OptionsEffect::None;
        }
        if let Some(saved) = self.locked.clone() {
            self.handle_locked_key(code, modifiers, saved, data);
            return OptionsEffect::None;
        }
        let typing = self.focus == Field::Arguments;
        if typing {
            if self.arguments.handle_key(code, modifiers) != TextKeyOutcome::Ignored {
                self.notice = None;
                return OptionsEffect::None;
            }
            if modifiers.contains(KeyModifiers::CONTROL) {
                return OptionsEffect::None;
            }
        } else if modifiers.contains(KeyModifiers::CONTROL) {
            return OptionsEffect::None;
        }
        if !typing && code == KeyCode::Char('?') {
            self.help = true;
            return OptionsEffect::None;
        }
        if !typing
            && self.locked.is_none()
            && (code == KeyCode::Char('L')
                || (code == KeyCode::Char('l')
                    && !matches!(self.focus, Field::Launch | Field::Cancel)))
            && let Some(id) = self.login_fix_account(data)
        {
            return OptionsEffect::Login(id);
        }
        let code = match code {
            KeyCode::Char('j') if !typing => KeyCode::Down,
            KeyCode::Char('k') if !typing => KeyCode::Up,
            KeyCode::Char('h') if !typing => KeyCode::Left,
            KeyCode::Char('l') if !typing => KeyCode::Right,
            KeyCode::Char('q') if !typing => KeyCode::Esc,
            other => other,
        };
        self.notice = None;
        match code {
            KeyCode::Esc => return OptionsEffect::Back,
            KeyCode::Down | KeyCode::Tab => self.focus = self.focus.neighbour(true),
            KeyCode::Up | KeyCode::BackTab => self.focus = self.focus.neighbour(false),
            KeyCode::Left if !typing && self.focus.is_button() => {
                self.focus = self.focus.button_neighbour(false);
            }
            KeyCode::Right if !typing && self.focus.is_button() => {
                self.focus = self.focus.button_neighbour(true);
            }
            KeyCode::Char(' ') if !typing && !self.focus.is_button() => {
                if self.focus.is_toggle() && self.not_applicable(self.focus).is_none() {
                    self.require_quota = !self.require_quota;
                } else if self.focus.is_selector() && self.not_applicable(self.focus).is_none() {
                    self.locked = Some(LockedOptions {
                        agent: self.agent,
                        target: self.target.clone(),
                        model: self.model.clone(),
                        policy: self.policy,
                    });
                }
            }
            KeyCode::Enter => match self.focus {
                Field::Launch => return OptionsEffect::Launch,
                Field::Cancel => return OptionsEffect::Back,
                field if field.is_toggle() && self.not_applicable(field).is_none() => {
                    self.require_quota = !self.require_quota;
                }
                field if field.is_selector() && self.not_applicable(field).is_none() => {
                    self.locked = Some(LockedOptions {
                        agent: self.agent,
                        target: self.target.clone(),
                        model: self.model.clone(),
                        policy: self.policy,
                    });
                }
                _ => self.focus = self.focus.neighbour(true),
            },
            _ => {}
        }
        OptionsEffect::None
    }
}

/// The command line that asks for the same run as `request`.
pub(super) fn shell_command(request: &RunRequest) -> String {
    let mut words = vec!["toly".to_owned(), "run".to_owned()];
    if let Some(provider) = request.provider {
        words.push(provider.to_string());
    }
    let named = [
        (
            "--account",
            request.account.as_ref().map(ToString::to_string),
        ),
        ("--chain", request.chain.as_ref().map(ToString::to_string)),
        ("--model", request.model.as_ref().map(ToString::to_string)),
        ("--policy", request.policy.map(|p| p.as_str().to_owned())),
    ];
    for (option, value) in named {
        if let Some(value) = value {
            words.extend([option.to_owned(), value]);
        }
    }
    // A named account does not take it.
    if request.account.is_none() && request.require_quota {
        words.push("--require-quota".to_owned());
    }
    if !request.args.is_empty() {
        words.push("--".to_owned());
        words.extend(request.args.iter().cloned());
    }
    let quoted: Vec<_> = words
        .iter()
        .map(|word| {
            // Only a NUL byte cannot be quoted, and no terminal key types one.
            shlex::try_quote(word).map_or_else(|_| word.clone(), Cow::into_owned)
        })
        .collect();
    quoted.join(" ")
}

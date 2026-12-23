//! The state of an account on these screens, and how the list is sorted and filtered.

use toly_core::ProviderKind;

/// Health of an account as the list sorts and filters it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::tui) enum AccountState {
    /// Account is disabled in `config.toml`.
    Disabled,
    /// Last probe failed because the profile needs a fresh login.
    AuthRequired,
    /// Last probe failed for another reason.
    ProbeError,
    /// Account has an active cooldown on the evaluated bucket.
    Cooling(Option<chrono::TimeDelta>),
    /// Account has no remaining quota on the evaluated bucket.
    Exhausted,
    /// Account is available on the default bucket but has a sub-bucket cooldown.
    Partial,
    /// No current quota measurement is available.
    Unknown,
    /// Account is fully available.
    Ready,
}

impl AccountState {
    /// Sort severity, with the most actionable states first.
    pub(in crate::tui::accounts) const fn severity(self) -> u8 {
        match self {
            Self::AuthRequired => 0,
            Self::ProbeError => 1,
            Self::Cooling(_) => 2,
            Self::Exhausted => 3,
            Self::Partial => 4,
            Self::Unknown => 5,
            Self::Ready => 6,
            Self::Disabled => 7,
        }
    }

    /// Plain-language state label shown in Accounts list and details.
    pub(in crate::tui::accounts) const fn label(self) -> &'static str {
        match self {
            Self::Disabled => "Disabled",
            Self::AuthRequired => "Login required",
            Self::ProbeError => "Probe error",
            Self::Cooling(_) => "Cooldown",
            Self::Exhausted => "Exhausted",
            Self::Partial => "Partial",
            Self::Unknown => "Unknown",
            Self::Ready => "Ready",
        }
    }

    /// Single-glyph state indicator matching the prototype (`●`, `◐`, `◷`, `○`, `!`, `×`, `–`).
    pub(in crate::tui::accounts) const fn mark(self) -> &'static str {
        match self {
            Self::Ready => "●",
            Self::Partial => "◐",
            Self::Cooling(_) => "◷",
            Self::Exhausted | Self::Unknown => "○",
            Self::AuthRequired => "!",
            Self::ProbeError => "×",
            Self::Disabled => "–",
        }
    }

    /// Marked state text (`● Ready`, `◐ Partial`, `◷ Cooldown`, etc.).
    pub(in crate::tui::accounts) fn marked_label(self) -> String {
        format!("{} {}", self.mark(), self.label())
    }
}

/// Compact provider name for table columns.
pub(in crate::tui::accounts) const fn provider_short_name(provider: ProviderKind) -> &'static str {
    match provider {
        ProviderKind::Agy => "Agy",
        ProviderKind::Claude => "Claude",
        ProviderKind::Codex => "Codex",
        ProviderKind::Copilot => "Copilot",
        ProviderKind::Opencode => "OpenCode",
    }
}

/// Human-readable agent name for table columns and detail headers.
pub(in crate::tui::accounts) const fn provider_display_name(
    provider: ProviderKind,
) -> &'static str {
    match provider {
        ProviderKind::Agy => "Antigravity",
        ProviderKind::Claude => "Claude Code",
        ProviderKind::Codex => "Codex",
        ProviderKind::Copilot => "Copilot",
        ProviderKind::Opencode => "OpenCode",
    }
}

/// Ordering applied to the list.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::tui) enum SortMode {
    /// Most actionable state first.
    #[default]
    State,
    /// Original order from `config.toml`.
    Configured,
    /// Lowest priority value first.
    Priority,
    /// Provider name, then priority.
    Provider,
}

impl SortMode {
    /// All sort orders in display order inside the Filters sheet.
    pub(in crate::tui::accounts) const ALL: [Self; 4] = [
        Self::State,
        Self::Priority,
        Self::Provider,
        Self::Configured,
    ];

    pub(in crate::tui::accounts) const fn next(self) -> Self {
        match self {
            Self::State => Self::Configured,
            Self::Configured => Self::Priority,
            Self::Priority => Self::Provider,
            Self::Provider => Self::State,
        }
    }

    pub(in crate::tui::accounts) const fn label(self) -> &'static str {
        match self {
            Self::State => "Problems first",
            Self::Configured => "Configured order",
            Self::Priority => "Priority",
            Self::Provider => "Provider",
        }
    }
}

/// Row filter applied to the list.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::tui) enum FilterMode {
    /// Show every account.
    #[default]
    All,
    /// Show only accounts that need attention.
    Problems,
    /// Show only fully ready accounts.
    Ready,
}

impl FilterMode {
    /// All state filters in display order inside the Filters sheet.
    pub(in crate::tui::accounts) const ALL: [Self; 3] = [Self::All, Self::Problems, Self::Ready];

    pub(in crate::tui::accounts) const fn label(self) -> &'static str {
        match self {
            Self::All => "All states",
            Self::Problems => "Problems only",
            Self::Ready => "Ready only",
        }
    }

    pub(in crate::tui::accounts) const fn matches(self, state: AccountState) -> bool {
        match self {
            Self::All => true,
            Self::Problems => !matches!(state, AccountState::Ready | AccountState::Unknown),
            Self::Ready => matches!(state, AccountState::Ready),
        }
    }
}

//! Menu destinations, slash commands, and searching accounts, actions, routes, and aliases.

use crate::tui::home::PALETTE_PREFIX;
use crate::tui::home::model::{Action, Entry, HomeModel};
use crate::tui::maintenance::MaintenanceStart;

/// Minimum query length for substring matches against entry descriptions.
const MIN_DETAIL_QUERY_LEN: usize = 2;

/// Match quality rank; smaller values sort first within a section.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum MatchRank {
    LabelPrefix,
    LabelContains,
    AliasPrefix,
    AliasContains,
    DetailContains,
    Subsequence,
}

impl HomeModel {
    /// Primary and secondary destinations shown first in empty Menu (`/`).
    pub(in crate::tui::home::model) fn destinations() -> Vec<Entry> {
        let specs: [(&str, &str, &[&str], Action); 7] = [
            (
                "Launch",
                "Recommended agent, account and status",
                &["home", "start"],
                Action::Home,
            ),
            (
                "Accounts",
                "Quotas, cooldowns, logins and profiles",
                &["profiles", "quotas", "list", "status", "cooldowns"],
                Action::Accounts(None),
            ),
            (
                "Sessions",
                "Continue a saved or active session",
                &["resume", "continue", "last", "reopen", "history", "recent"],
                Action::Sessions(None),
            ),
            (
                "Usage",
                "Cache hits, tokens, reported vs estimated cost",
                &[
                    "telemetry",
                    "metrics",
                    "tokens",
                    "cache",
                    "latency",
                    "cost",
                    "stats",
                ],
                Action::Telemetry(None),
            ),
            (
                "Settings",
                "Preferences, theme, mascot and autocompact",
                &[
                    "prefs",
                    "preferences",
                    "config",
                    "theme",
                    "mascot",
                    "animations",
                    "autocompact",
                ],
                Action::Settings,
            ),
            (
                "Routing",
                "Project pins, chains and selection policy",
                &["route", "pin", "policy", "chain", "chains"],
                Action::Routing,
            ),
            (
                "Doctor",
                "Check binaries, profiles and permissions",
                &["diagnose", "health", "permissions", "verify"],
                Action::Doctor,
            ),
        ];
        specs
            .into_iter()
            .map(|(name, description, aliases, action)| {
                Entry::new(name, description, action)
                    .in_section("DESTINATIONS")
                    .with_aliases(aliases)
            })
            .collect()
    }

    /// Every slash command of the Menu palette, with searchable aliases.
    #[allow(clippy::too_many_lines)]
    pub(in crate::tui::home::model) fn palette(logins: &[Entry], has_accounts: bool) -> Vec<Entry> {
        let login = if !logins.is_empty() || has_accounts {
            Action::Search("log in ".to_owned())
        } else {
            Action::Add
        };
        let specs: [(&str, &str, &[&str], Action); 15] = [
            (
                "/run",
                "Route to the best account and run its CLI",
                &["launch", "start", "exec", "agent"],
                Action::Search("run ".to_owned()),
            ),
            (
                "/resume",
                "Continue a saved or active session",
                &[
                    "sessions", "continue", "last", "reopen", "history", "recent",
                ],
                Action::Sessions(None),
            ),
            (
                "/accounts",
                "Quotas, cooldowns, logins and profiles",
                &["profiles", "quotas", "list", "status", "cooldowns"],
                Action::Accounts(None),
            ),
            (
                "/usage",
                "Usage, cache hits, reported vs estimated cost",
                &[
                    "telemetry",
                    "metrics",
                    "tokens",
                    "cache",
                    "latency",
                    "cost",
                    "stats",
                ],
                Action::Telemetry(None),
            ),
            (
                "/add",
                "Create an isolated profile and log in",
                &["new", "register", "create", "connect"],
                Action::Add,
            ),
            (
                "/import",
                "Copy installed CLI logins into profiles",
                &["copy", "migrate", "discover", "credentials"],
                Action::Import,
            ),
            (
                "/login",
                "Authenticate or re-login an account",
                &["auth", "signin", "sign-in", "authenticate", "reauth"],
                login,
            ),
            (
                "/probe",
                "Refresh quota windows",
                &["refresh", "check", "quota", "sync", "poll"],
                Action::Probe,
            ),
            (
                "/routing",
                "Settings > Routing: pins, chains and policy",
                &["route", "pin", "policy", "chain", "chains"],
                Action::Routing,
            ),
            (
                "/doctor",
                "Check binaries, profiles and permissions",
                &["diagnose", "health", "permissions", "verify"],
                Action::Doctor,
            ),
            (
                "/settings",
                "Preferences, theme, mascot and autocompact",
                &[
                    "prefs",
                    "preferences",
                    "config",
                    "theme",
                    "mascot",
                    "animations",
                    "autocompact",
                ],
                Action::Settings,
            ),
            (
                "/setup",
                "Background probe timer and shell setup",
                &["shell", "completion", "daemon", "background", "systemd"],
                Action::Maintenance(MaintenanceStart::Setup),
            ),
            (
                "/update",
                "Update toly and provider CLIs, or uninstall",
                &[
                    "upgrade",
                    "release",
                    "version",
                    "uninstall",
                    "remove",
                    "purge",
                ],
                Action::Maintenance(MaintenanceStart::Menu),
            ),
            (
                "/help",
                "Keys of this screen",
                &["keys", "shortcuts", "keybindings"],
                Action::Help,
            ),
            (
                "/quit",
                "Leave toly",
                &["exit", "bye", "close", "leave"],
                Action::Quit,
            ),
        ];
        specs
            .into_iter()
            .map(|(name, description, aliases, action)| Entry {
                section: "COMMANDS",
                label: name.to_owned(),
                detail: description.to_owned(),
                aliases,
                action,
            })
            .collect()
    }

    /// The entries matching `query`: slash commands after `/`, destinations first when empty,
    /// otherwise destinations, accounts, and actions (matching labels, aliases, and details).
    pub(in crate::tui) fn search(&self, query: &str) -> Vec<&Entry> {
        let raw = query.to_lowercase();
        let palette_only = raw.starts_with(PALETTE_PREFIX);
        let needle = raw.strip_prefix(PALETTE_PREFIX).unwrap_or(&raw).trim_end();
        if needle.is_empty() {
            return if palette_only {
                self.commands.iter().collect()
            } else {
                self.destinations
                    .iter()
                    .chain(&self.actions)
                    .chain(&self.accounts)
                    .collect()
            };
        }
        let pool: Vec<&Entry> = if palette_only && !needle.contains(' ') {
            self.commands.iter().collect()
        } else {
            self.destinations
                .iter()
                .chain(&self.accounts)
                .chain(&self.actions)
                .chain(&self.commands)
                .collect()
        };
        let mut matches: Vec<(MatchRank, &Entry)> = pool
            .into_iter()
            .filter_map(|entry| Self::rank_match(entry, needle).map(|rank| (rank, entry)))
            .collect();
        // Keep sections contiguous while lifting COMMANDS when the query exactly matches one.
        let has_exact_command = matches.iter().any(|(_, entry)| {
            entry.section == "COMMANDS" && entry.label.strip_prefix(PALETTE_PREFIX) == Some(needle)
        });
        matches.sort_by_key(|(rank, entry)| {
            let exact_command = entry.section == "COMMANDS"
                && entry.label.strip_prefix(PALETTE_PREFIX) == Some(needle);
            let section = if has_exact_command && entry.section == "COMMANDS" {
                0
            } else {
                Self::section_order(entry.section) + u8::from(has_exact_command)
            };
            (section, !exact_command, *rank)
        });
        matches.into_iter().map(|(_, entry)| entry).collect()
    }

    fn section_order(section: &str) -> u8 {
        match section {
            "DESTINATIONS" => 0,
            "ACCOUNTS" => 1,
            "ACTIONS" => 2,
            "COMMANDS" => 3,
            _ => 4,
        }
    }

    fn rank_match(entry: &Entry, needle: &str) -> Option<MatchRank> {
        let label = entry.label.to_lowercase();
        if let Some(target) = needle.strip_prefix("login ")
            && matches!(entry.action, Action::Login(_))
            && label.contains(target.trim())
        {
            return Some(MatchRank::LabelPrefix);
        }
        let bare = label.strip_prefix(PALETTE_PREFIX).unwrap_or(&label);
        if label.starts_with(needle) || bare.starts_with(needle) {
            return Some(MatchRank::LabelPrefix);
        }
        if label.contains(needle) {
            return Some(MatchRank::LabelContains);
        }
        if entry
            .aliases
            .iter()
            .any(|alias| alias.to_lowercase().starts_with(needle))
        {
            return Some(MatchRank::AliasPrefix);
        }
        if entry
            .aliases
            .iter()
            .any(|alias| alias.to_lowercase().contains(needle))
        {
            return Some(MatchRank::AliasContains);
        }
        if needle.chars().count() >= MIN_DETAIL_QUERY_LEN
            && entry.detail.to_lowercase().contains(needle)
        {
            return Some(MatchRank::DetailContains);
        }
        if Self::is_subsequence(needle, bare) {
            return Some(MatchRank::Subsequence);
        }
        None
    }

    fn is_subsequence(needle: &str, haystack: &str) -> bool {
        let mut letters = haystack.chars();
        needle
            .chars()
            .filter(|letter| !letter.is_whitespace())
            .all(|wanted| letters.any(|letter| letter == wanted))
    }
}

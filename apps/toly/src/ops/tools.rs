//! The dashboard's Tools settings: MCP servers and skills × CLI, changed one cell at a time
//! with what `toly mcp` and `toly skill` do (#201).

use crate::app::App;
use crate::ops::skill::Presence;
use anyhow::{Context, Result, bail};
use toly_core::ProviderKind;
use toly_providers::mcp_manage::{host_servers, server_from_entry};

/// What one CLI has of one server or skill.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ToolCell {
    On,
    Off,
    /// A skill of the CLI's own under that name, which toly leaves alone.
    Own,
}

/// One server or skill and what each CLI of [`ToolsView::providers`] has of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ToolRow {
    pub(crate) name: String,
    pub(crate) cells: Vec<ToolCell>,
}

/// MCP servers in your home's files and skills in toly's store, × the CLIs with an account.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ToolsView {
    pub(crate) providers: Vec<ProviderKind>,
    pub(crate) servers: Vec<ToolRow>,
    pub(crate) skills: Vec<ToolRow>,
}

/// Which list a change is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ToolKind {
    Server,
    Skill,
}

impl ToolKind {
    /// The command whose `add` the typed words go to.
    pub(crate) const fn command(self) -> &'static str {
        match self {
            Self::Server => "toly mcp add",
            Self::Skill => "toly skill add",
        }
    }
}

/// A change asked from the Tools settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ToolChange {
    /// Install (`on`) or remove a server or skill for one CLI, its home file and profiles.
    Toggle {
        kind: ToolKind,
        name: String,
        provider: ProviderKind,
        on: bool,
    },
    /// `toly mcp add <words>` or `toly skill add <words>`.
    Add { kind: ToolKind, words: String },
    /// `toly mcp sync --apply`.
    Sync,
}

/// Reads Tools state from owned config and paths without borrowing `&App`.
///
/// # Errors
///
/// Returns an error if the config or skills store cannot be read.
pub(crate) fn read_owned(
    paths: &toly_store::XdgPaths,
    fallback_config: &toly_store::AppConfig,
) -> Result<ToolsView> {
    let config =
        toly_store::AppConfig::load(&paths.config_file).unwrap_or_else(|_| fallback_config.clone());
    let app = App {
        paths: paths.clone(),
        config,
        state: toly_store::RuntimeState::default(),
    };
    read(&app)
}

/// The Tools settings as they are on disk now.
pub(crate) fn read(app: &App) -> Result<ToolsView> {
    let providers: Vec<ProviderKind> = crate::ops::mcp::PROVIDERS
        .into_iter()
        .filter(|provider| {
            app.config
                .accounts
                .iter()
                .any(|account| account.provider == *provider)
        })
        .collect();
    let home = &app.paths.home_dir;
    let files: Vec<_> = providers
        .iter()
        .map(|provider| host_servers(home, *provider))
        .collect();
    let mut names: std::collections::BTreeSet<&String> =
        files.iter().flat_map(|servers| servers.keys()).collect();
    // toly adds its own status line server to codex profiles while the bridge is on.
    names.retain(|name| *name != toly_usage::CODEX_STATUSLINE_MCP_SERVER);
    let servers = names
        .into_iter()
        .map(|name| ToolRow {
            name: name.clone(),
            cells: files
                .iter()
                .map(|servers| {
                    if servers.contains_key(name) {
                        ToolCell::On
                    } else {
                        ToolCell::Off
                    }
                })
                .collect(),
        })
        .collect();
    let skills = crate::ops::skill::stored(app, &providers)?
        .into_iter()
        .map(|(name, presence)| ToolRow {
            name,
            cells: presence
                .into_iter()
                .map(|cell| match cell {
                    Presence::Linked => ToolCell::On,
                    Presence::Own => ToolCell::Own,
                    Presence::Absent => ToolCell::Off,
                })
                .collect(),
        })
        .collect();
    Ok(ToolsView {
        providers,
        servers,
        skills,
    })
}

/// Carries out `change` and returns one line saying what happened.
pub(crate) fn apply(app: &App, change: &ToolChange) -> Result<String> {
    let mut out = Vec::new();
    match change {
        ToolChange::Toggle {
            kind: ToolKind::Server,
            name,
            provider,
            on: true,
        } => {
            let home = &app.paths.home_dir;
            let server = crate::ops::mcp::PROVIDERS
                .into_iter()
                .find_map(|from| {
                    let entry = host_servers(home, from).remove(name)?;
                    server_from_entry(from, &entry)
                })
                .with_context(|| format!("no CLI defines '{name}' in a shape toly can copy"))?;
            crate::ops::mcp::add(app, name, &server, &[], &[*provider], &[], &mut out)?;
        }
        ToolChange::Toggle {
            kind: ToolKind::Server,
            name,
            provider,
            on: false,
        } => crate::ops::mcp::remove(app, name, &[*provider], &[], &mut out)?,
        ToolChange::Toggle {
            kind: ToolKind::Skill,
            name,
            provider,
            on: true,
        } => crate::ops::skill::link(app, name, *provider, &mut out)?,
        ToolChange::Toggle {
            kind: ToolKind::Skill,
            name,
            provider,
            on: false,
        } => crate::ops::skill::remove(app, name, &[*provider], &mut out)?,
        // The words go through the command line's parser, which only the dashboard reaches.
        ToolChange::Add { .. } => bail!("an Add is run by the dashboard"),
        ToolChange::Sync => crate::ops::config_sync::sync(app, true, None, &mut out)?,
    }
    Ok(summary(&String::from_utf8_lossy(&out)))
}

/// The words typed after `toly mcp add` or `toly skill add`, as that command's arguments.
pub(crate) fn add_words(kind: ToolKind, typed: &str) -> Result<Vec<String>> {
    let Some(mut words) = shlex::split(typed) else {
        bail!("a quote is not closed");
    };
    if words.is_empty() {
        bail!("type what follows `{}`", kind.command());
    }
    words.insert(0, "add".to_owned());
    Ok(words)
}

/// Words that start a line saying a file or folder changed.
const CHANGED: [&str; 8] = [
    "added", "removed", "linked", "unlinked", "stored", "updated", "deleted", "update",
];

/// One line for the notice: how many things changed, and the first thing to know.
pub(crate) fn summary(output: &str) -> String {
    let lines: Vec<&str> = output.lines().map(str::trim).collect();
    let changed = lines
        .iter()
        .filter(|line| {
            line.split_whitespace()
                .next()
                .is_some_and(|word| CHANGED.contains(&word))
        })
        .count();
    let heads_up = lines
        .iter()
        .find(|line| line.starts_with("skipped") || line.starts_with("note:"));
    let last = lines
        .iter()
        .rev()
        .find(|line| !line.is_empty())
        .copied()
        .unwrap_or("Nothing to do.");
    match (changed, heads_up) {
        (0, Some(heads_up)) => (*heads_up).to_owned(),
        (0, None) => last.to_owned(),
        (count, Some(heads_up)) => format!("{count} change(s) · {heads_up}"),
        (count, None) => format!("{count} change(s). Running sessions see them when restarted."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_summary_counts_changes_and_keeps_the_first_heads_up() {
        let output = "added    mem in ~/.codex/config.toml\nadded    mem in codex-a (~/x)\nnote: codex-a running; restart them to load the change\n";
        assert_eq!(
            summary(output),
            "2 change(s) · note: codex-a running; restart them to load the change"
        );
        assert_eq!(
            summary("skipped  codex: ~/.codex/skills/pdf is not toly's\n"),
            "skipped  codex: ~/.codex/skills/pdf is not toly's"
        );
        assert_eq!(
            summary("Profiles already have your home's MCP servers.\n"),
            "Profiles already have your home's MCP servers."
        );
    }
}

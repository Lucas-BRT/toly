//! MCP server definitions that differ between files that should agree.
//!
//! Profiles get MCP servers from the real home through an add-only merge, so an edit or a
//! removal on the host never reaches them (#194). And each CLI keeps its own MCP file, so the
//! same server can run one way in one CLI and another way in the next (#202).
//! [`profile_drift`] and [`host_conflicts`] only report; [`sync_profile`] brings a profile's
//! servers in line with the real home, keeping the ones only the profile has.

use crate::error::ProviderError;
use crate::isolation::{ProfileEnvironment, write_bytes_atomic};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use toly_core::RelativeLink;

/// JSON keys whose entries are MCP servers, by name.
const JSON_MCP_KEYS: &[&str] = &["mcpServers", "mcp"];

/// TOML key whose entries are MCP servers (`codex`).
const TOML_MCP_KEY: &str = "mcp_servers";

/// Object below `mcp` holding the servers in `opencode` v2.
const NESTED_SERVERS_KEY: &str = "servers";

/// Real-home files where a CLI keeps MCP servers, and the key that holds them.
const HOST_MCP_FILES: &[(&str, &str)] = &[
    (".claude.json", "mcpServers"),
    (".claude/settings.json", "mcpServers"),
    (".codex/config.toml", TOML_MCP_KEY),
    (".copilot/mcp-config.json", "mcpServers"),
    (".gemini/config/mcp_config.json", "mcpServers"),
    (".gemini/antigravity-cli/mcp_config.json", "mcpServers"),
    (".gemini/antigravity-cli/settings.json", "mcpServers"),
    (".gemini/settings.json", "mcpServers"),
    (".config/opencode/opencode.json", "mcp"),
];

/// How a profile's MCP server differs from the one in the real home.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileDriftKind {
    /// Both have it, with different definitions: the host edit did not reach the profile.
    Changed,
    /// Only the profile has it: removed from the host, or added inside a session.
    OnlyInProfile,
}

/// One MCP server of a profile that does not match the real home.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileDrift {
    /// Server name.
    pub server: String,
    /// The profile file holding it.
    pub profile_file: PathBuf,
    /// The real-home file it is merged from.
    pub host_file: PathBuf,
    /// How it differs.
    pub kind: ProfileDriftKind,
}

/// What [`sync_profile`] does, or would do, with one MCP server of a profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncAction {
    /// The profile's definition is replaced by the real home's.
    Update,
    /// The real home has it and the profile does not: it is added.
    Add,
    /// Only the profile has it: it stays, since it may have been added on purpose.
    Keep,
}

/// One MCP server that [`sync_profile`] touches or keeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncChange {
    /// Server name.
    pub server: String,
    /// The profile file holding it.
    pub profile_file: PathBuf,
    /// The real-home file it comes from.
    pub host_file: PathBuf,
    /// What is done with it.
    pub action: SyncAction,
}

/// Suffix of the copy [`sync_profile`] keeps of a profile file before rewriting it. Unlike
/// the mirror's `.toly-backup`, it is replaced by the next sync rather than reported.
pub const SYNC_BACKUP_SUFFIX: &str = ".toly-sync-backup";

/// One MCP server name that the real-home files of the CLIs define in more than one way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostConflict {
    /// Server name.
    pub server: String,
    /// The files, grouped by definition: files in one group agree with each other.
    pub groups: Vec<Vec<PathBuf>>,
}

/// What starts or reaches an MCP server, the part every CLI writes alike.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Launch {
    Command { command: String, args: Vec<String> },
    Url(String),
}

/// MCP servers of `env`'s profile that differ from, or are missing in, the real home files
/// they are merged from. Merges that share nothing between accounts are skipped, since the
/// profile is then meant to differ.
#[must_use]
pub fn profile_drift(env: &ProfileEnvironment, real_home: &Path) -> Vec<ProfileDrift> {
    let mut drift = Vec::new();
    if !env.share_between_accounts.enabled {
        return drift;
    }
    let state_root = env.state_root();
    for merge in &env.json_merges {
        let host_file = real_home.join(RelativeLink::declared(merge.source_rel));
        let profile_file = state_root.join(RelativeLink::declared(merge.dest_rel));
        let (Some(host), Some(own)) = (read_json(&host_file), read_regular_json(&profile_file))
        else {
            continue;
        };
        for &key in merge.keys {
            if !JSON_MCP_KEYS.contains(&key) || !env.share_between_accounts.allows_key(key) {
                continue;
            }
            compare(
                &json_servers(&host, key),
                &json_servers(&own, key),
                &host_file,
                &profile_file,
                &mut drift,
            );
        }
    }
    for merge in &env.toml_merges {
        if !merge.keys.contains(&TOML_MCP_KEY)
            || !env.share_between_accounts.allows_key(TOML_MCP_KEY)
        {
            continue;
        }
        let host_file = real_home.join(RelativeLink::declared(merge.source_rel));
        let profile_file = state_root.join(RelativeLink::declared(merge.dest_rel));
        let (Some(host), Some(own)) = (read_toml(&host_file), read_regular_toml(&profile_file))
        else {
            continue;
        };
        compare(
            &toml_servers(&host),
            &toml_servers(&own),
            &host_file,
            &profile_file,
            &mut drift,
        );
    }
    drift
}

/// MCP server names that the CLIs' files in `real_home` define in more than one way. Only the
/// command and its arguments, or the URL, are compared: the rest is written differently by
/// each CLI.
#[must_use]
pub fn host_conflicts(real_home: &Path) -> Vec<HostConflict> {
    let mut by_server: BTreeMap<String, BTreeMap<Launch, Vec<PathBuf>>> = BTreeMap::new();
    for &(rel, key) in HOST_MCP_FILES {
        let path = real_home.join(RelativeLink::declared(rel));
        let servers: Vec<(String, Option<Launch>)> = if key == TOML_MCP_KEY {
            read_toml(&path).map_or_else(Vec::new, |table| {
                toml_servers(&table)
                    .into_iter()
                    .map(|(name, value)| (name, toml_launch(&value)))
                    .collect()
            })
        } else {
            read_json(&path).map_or_else(Vec::new, |value| {
                json_servers(&value, key)
                    .into_iter()
                    .map(|(name, value)| (name, json_launch(&value)))
                    .collect()
            })
        };
        for (name, launch) in servers {
            if let Some(launch) = launch {
                let files = by_server
                    .entry(name)
                    .or_default()
                    .entry(launch)
                    .or_default();
                if !files.contains(&path) {
                    files.push(path.clone());
                }
            }
        }
    }
    by_server
        .into_iter()
        .filter(|(_, launches)| launches.len() > 1)
        .map(|(server, launches)| HostConflict {
            server,
            groups: launches.into_values().collect(),
        })
        .collect()
}

/// Brings the MCP servers of `env`'s profile in line with the real home files they are merged
/// from: a server the host defines differently is replaced, one the profile lacks is added,
/// and one only the profile has is kept. With `apply` false nothing is written. A rewritten
/// file is first copied next to itself with [`SYNC_BACKUP_SUFFIX`]. Linked files, and merges
/// that share nothing between accounts, are left alone, as in [`profile_drift`].
///
/// # Errors
///
/// Returns [`ProviderError`] if the profile lock, the backup, or the write fails.
pub fn sync_profile(
    env: &ProfileEnvironment,
    real_home: &Path,
    apply: bool,
) -> Result<Vec<SyncChange>, ProviderError> {
    let mut changes = Vec::new();
    if !env.share_between_accounts.enabled || !env.profile_dir.is_dir() {
        return Ok(changes);
    }
    let _lock = env.lock()?;
    let state_root = env.state_root();
    for merge in &env.json_merges {
        let host_file = real_home.join(RelativeLink::declared(merge.source_rel));
        let profile_file = state_root.join(RelativeLink::declared(merge.dest_rel));
        let (Some(host), Some(mut own)) = (read_json(&host_file), read_regular_json(&profile_file))
        else {
            continue;
        };
        let before = changes.len();
        for &key in merge.keys {
            if !JSON_MCP_KEYS.contains(&key) || !env.share_between_accounts.allows_key(key) {
                continue;
            }
            let theirs = json_servers(&host, key);
            let mine = json_servers(&own, key);
            let nested = key == "mcp" && (is_nested(&host) || is_nested(&own));
            for (server, action) in plan(&theirs, &mine) {
                if action != SyncAction::Keep
                    && let Some(container) = json_container(&mut own, key, nested)
                {
                    container.insert(server.clone(), theirs[&server].clone());
                }
                changes.push(SyncChange {
                    server,
                    profile_file: profile_file.clone(),
                    host_file: host_file.clone(),
                    action,
                });
            }
        }
        if apply && writes(&changes[before..]) {
            let body = serde_json::to_vec_pretty(&own).map_err(|error| ProviderError::Io {
                path: profile_file.clone(),
                source: error.into(),
            })?;
            replace_with_backup(&profile_file, &body)?;
        }
    }
    for merge in &env.toml_merges {
        if !merge.keys.contains(&TOML_MCP_KEY)
            || !env.share_between_accounts.allows_key(TOML_MCP_KEY)
        {
            continue;
        }
        let host_file = real_home.join(RelativeLink::declared(merge.source_rel));
        let profile_file = state_root.join(RelativeLink::declared(merge.dest_rel));
        let (Some(host), Some(mut own)) = (read_toml(&host_file), read_regular_toml(&profile_file))
        else {
            continue;
        };
        let theirs = toml_servers(&host);
        let before = changes.len();
        for (server, action) in plan(&theirs, &toml_servers(&own)) {
            if action != SyncAction::Keep
                && let toml::Value::Table(container) = own
                    .entry(TOML_MCP_KEY)
                    .or_insert_with(|| toml::Value::Table(toml::Table::new()))
            {
                container.insert(server.clone(), theirs[&server].clone());
            }
            changes.push(SyncChange {
                server,
                profile_file: profile_file.clone(),
                host_file: host_file.clone(),
                action,
            });
        }
        if apply && writes(&changes[before..]) {
            let body = toml::to_string_pretty(&own).map_err(|error| ProviderError::Io {
                path: profile_file.clone(),
                source: std::io::Error::other(error),
            })?;
            replace_with_backup(&profile_file, body.as_bytes())?;
        }
    }
    Ok(changes)
}

/// What a sync does with each server, by name: the host's servers first, then the profile's own.
fn plan<V: PartialEq>(
    theirs: &BTreeMap<String, V>,
    mine: &BTreeMap<String, V>,
) -> Vec<(String, SyncAction)> {
    let mut plan = Vec::new();
    for (server, value) in theirs {
        match mine.get(server) {
            Some(own) if own == value => {}
            Some(_) => plan.push((server.clone(), SyncAction::Update)),
            None => plan.push((server.clone(), SyncAction::Add)),
        }
    }
    for server in mine.keys().filter(|server| !theirs.contains_key(*server)) {
        plan.push((server.clone(), SyncAction::Keep));
    }
    plan
}

fn writes(changes: &[SyncChange]) -> bool {
    changes
        .iter()
        .any(|change| change.action != SyncAction::Keep)
}

/// Whether a settings file keeps its `mcp` servers under `mcp.servers` (`opencode` v2).
pub(crate) fn is_nested(settings: &Value) -> bool {
    settings
        .get("mcp")
        .and_then(|mcp| mcp.get(NESTED_SERVERS_KEY))
        .is_some_and(Value::is_object)
}

/// The object that holds the servers under `key`, created when missing. `None` when a value
/// on the way is not an object, which is then left alone.
pub(crate) fn json_container<'v>(
    settings: &'v mut Value,
    key: &str,
    nested: bool,
) -> Option<&'v mut serde_json::Map<String, Value>> {
    let mut container = settings
        .as_object_mut()?
        .entry(key)
        .or_insert_with(|| Value::Object(serde_json::Map::new()))
        .as_object_mut()?;
    if nested {
        container = container
            .entry(NESTED_SERVERS_KEY)
            .or_insert_with(|| Value::Object(serde_json::Map::new()))
            .as_object_mut()?;
    }
    Some(container)
}

/// Copies `path` next to itself with [`SYNC_BACKUP_SUFFIX`], then replaces it with `body`,
/// keeping the file's mode (some CLIs' files are `644`, others `600`).
pub(crate) fn replace_with_backup(path: &Path, body: &[u8]) -> Result<(), ProviderError> {
    let io_error = |source| ProviderError::Io {
        path: path.to_path_buf(),
        source,
    };
    let mut backup = path.as_os_str().to_owned();
    backup.push(SYNC_BACKUP_SUFFIX);
    let backup = PathBuf::from(backup);
    let current = fs::read(path).map_err(io_error)?;
    let permissions = fs::metadata(path).map_err(io_error)?.permissions();
    write_bytes_atomic(&backup, &current)?;
    write_bytes_atomic(path, body)?;
    fs::set_permissions(path, permissions).map_err(io_error)
}

fn compare<V: PartialEq>(
    host: &BTreeMap<String, V>,
    own: &BTreeMap<String, V>,
    host_file: &Path,
    profile_file: &Path,
    drift: &mut Vec<ProfileDrift>,
) {
    for (server, mine) in own {
        let kind = match host.get(server) {
            Some(theirs) if theirs == mine => continue,
            Some(_) => ProfileDriftKind::Changed,
            None => ProfileDriftKind::OnlyInProfile,
        };
        drift.push(ProfileDrift {
            server: server.clone(),
            profile_file: profile_file.to_path_buf(),
            host_file: host_file.to_path_buf(),
            kind,
        });
    }
}

/// The servers under `key` of a JSON settings file. For `mcp`, `opencode` v2 nests them
/// under `servers`; otherwise only entries that look like a server count, since other CLIs
/// use `mcp` for other settings.
pub(crate) fn json_servers(settings: &Value, key: &str) -> BTreeMap<String, Value> {
    let Some(entries) = settings.get(key).and_then(Value::as_object) else {
        return BTreeMap::new();
    };
    if key == "mcp" {
        if let Some(nested) = entries.get(NESTED_SERVERS_KEY).and_then(Value::as_object) {
            return nested.clone().into_iter().collect();
        }
        return entries
            .iter()
            .filter(|(_, value)| json_launch(value).is_some())
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
    }
    entries.clone().into_iter().collect()
}

pub(crate) fn toml_servers(table: &toml::Table) -> BTreeMap<String, toml::Value> {
    table
        .get(TOML_MCP_KEY)
        .and_then(toml::Value::as_table)
        .map_or_else(BTreeMap::new, |servers| {
            servers.clone().into_iter().collect()
        })
}

/// A JSON server's command and arguments (`opencode` writes both in one `command` list) or
/// its URL.
fn json_launch(server: &Value) -> Option<Launch> {
    for key in ["url", "httpUrl", "serverUrl"] {
        if let Some(url) = server.get(key).and_then(Value::as_str) {
            return Some(Launch::Url(url.to_owned()));
        }
    }
    let strings = |value: &Value| -> Option<Vec<String>> {
        value
            .as_array()?
            .iter()
            .map(|item| item.as_str().map(str::to_owned))
            .collect()
    };
    let (command, mut args) = match server.get("command")? {
        Value::String(command) => (command.clone(), Vec::new()),
        list @ Value::Array(_) => {
            let mut all = strings(list)?;
            if all.is_empty() {
                return None;
            }
            let command = all.remove(0);
            (command, all)
        }
        _ => return None,
    };
    if let Some(more) = server.get("args") {
        args.extend(strings(more)?);
    }
    Some(Launch::Command { command, args })
}

fn toml_launch(server: &toml::Value) -> Option<Launch> {
    if let Some(url) = server.get("url").and_then(toml::Value::as_str) {
        return Some(Launch::Url(url.to_owned()));
    }
    let command = server.get("command")?.as_str()?.to_owned();
    let args = match server.get("args") {
        Some(list) => list
            .as_array()?
            .iter()
            .map(|item| item.as_str().map(str::to_owned))
            .collect::<Option<Vec<_>>>()?,
        None => Vec::new(),
    };
    Some(Launch::Command { command, args })
}

pub(crate) fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_str(&fs::read_to_string(path).ok()?)
        .ok()
        .filter(Value::is_object)
}

/// Like [`read_json`], but a link is not the profile's own file: it shows the host's.
pub(crate) fn read_regular_json(path: &Path) -> Option<Value> {
    path.symlink_metadata()
        .is_ok_and(|meta| meta.is_file())
        .then(|| read_json(path))
        .flatten()
}

pub(crate) fn read_toml(path: &Path) -> Option<toml::Table> {
    toml::from_str(&fs::read_to_string(path).ok()?).ok()
}

pub(crate) fn read_regular_toml(path: &Path) -> Option<toml::Table> {
    path.symlink_metadata()
        .is_ok_and(|meta| meta.is_file())
        .then(|| read_toml(path))
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapter::{AgyAdapter, CodexAdapter, OpencodeAdapter, ProviderAdapter};
    use tempfile::TempDir;
    use toly_core::{AccountConfig, ProviderKind};

    fn write(root: &Path, rel: &str, body: &str) {
        let path = root.join(rel);
        fs::create_dir_all(path.parent().expect("parent")).expect("directory");
        fs::write(path, body).expect("write");
    }

    fn account(id: &str, provider: ProviderKind) -> AccountConfig {
        AccountConfig::new(
            id.parse().expect("id"),
            provider,
            id.parse().expect("label"),
        )
    }

    #[test]
    fn opencode_profile_reports_edited_and_removed_servers() {
        let home = TempDir::new().expect("home");
        let profiles = TempDir::new().expect("profiles");
        let env = OpencodeAdapter.build_environment(
            &account("opencode-main", ProviderKind::Opencode),
            profiles.path(),
        );
        write(
            home.path(),
            ".config/opencode/opencode.json",
            r#"{"mcp":{"servers":{"same":{"command":["a"]},"edited":{"command":["new"]}}}}"#,
        );
        write(
            &env.state_root(),
            ".config/opencode/opencode.json",
            r#"{"mcp":{"servers":{"same":{"command":["a"]},"edited":{"command":["old"]},"gone":{}}}}"#,
        );

        let drift = profile_drift(&env, home.path());

        let found: Vec<_> = drift.iter().map(|d| (d.server.as_str(), d.kind)).collect();
        assert_eq!(
            found,
            [
                ("edited", ProfileDriftKind::Changed),
                ("gone", ProfileDriftKind::OnlyInProfile)
            ]
        );
    }

    #[test]
    fn codex_profile_toml_servers_are_compared() {
        let home = TempDir::new().expect("home");
        let profiles = TempDir::new().expect("profiles");
        let env = CodexAdapter
            .build_environment(&account("codex-main", ProviderKind::Codex), profiles.path());
        write(
            home.path(),
            ".codex/config.toml",
            "[mcp_servers.mem]\ncommand = \"/bin/sh\"\n",
        );
        write(
            &env.state_root(),
            "config.toml",
            "[mcp_servers.mem]\ncommand = \"mise\"\n",
        );

        let drift = profile_drift(&env, home.path());

        assert_eq!(drift.len(), 1);
        assert_eq!(drift[0].server, "mem");
        assert_eq!(drift[0].kind, ProfileDriftKind::Changed);
    }

    #[test]
    fn a_profile_that_matches_or_shares_nothing_has_no_drift() {
        let home = TempDir::new().expect("home");
        let profiles = TempDir::new().expect("profiles");
        let mut account = account("agy-main", ProviderKind::Agy);
        let body = r#"{"mcpServers":{"mem":{"command":"x"}}}"#;
        write(home.path(), ".gemini/settings.json", body);
        let env = AgyAdapter.build_environment(&account, profiles.path());
        write(&env.state_root(), ".gemini/settings.json", body);
        assert_eq!(profile_drift(&env, home.path()), []);

        write(
            &env.state_root(),
            ".gemini/settings.json",
            r#"{"mcpServers":{"own":{}}}"#,
        );
        account.share_between_accounts.enabled = false;
        let env = AgyAdapter.build_environment(&account, profiles.path());
        assert_eq!(profile_drift(&env, home.path()), []);
    }

    #[test]
    fn sync_updates_and_adds_keeps_profile_only_servers_and_backs_up() {
        let home = TempDir::new().expect("home");
        let profiles = TempDir::new().expect("profiles");
        let env = OpencodeAdapter.build_environment(
            &account("opencode-main", ProviderKind::Opencode),
            profiles.path(),
        );
        write(
            home.path(),
            ".config/opencode/opencode.json",
            r#"{"mcp":{"servers":{"edited":{"command":["new"]},"added":{"command":["b"]}}}}"#,
        );
        let mine = r#"{"theme":"x","mcp":{"servers":{"edited":{"command":["old"]},"own":{"command":["o"]}}}}"#;
        let file = env.state_root().join(".config/opencode/opencode.json");
        write(&env.state_root(), ".config/opencode/opencode.json", mine);

        let planned = sync_profile(&env, home.path(), false).expect("plan");
        let actions: Vec<_> = planned
            .iter()
            .map(|c| (c.server.as_str(), c.action))
            .collect();
        assert_eq!(
            actions,
            [
                ("added", SyncAction::Add),
                ("edited", SyncAction::Update),
                ("own", SyncAction::Keep)
            ]
        );
        assert_eq!(fs::read_to_string(&file).expect("unchanged"), mine);

        assert_eq!(
            sync_profile(&env, home.path(), true).expect("apply"),
            planned
        );
        let synced: Value =
            serde_json::from_str(&fs::read_to_string(&file).expect("synced")).expect("json");
        assert_eq!(
            synced,
            serde_json::json!({"theme":"x","mcp":{"servers":{
                "edited":{"command":["new"]},"added":{"command":["b"]},"own":{"command":["o"]}
            }}})
        );
        let backup = file.with_file_name(format!("opencode.json{SYNC_BACKUP_SUFFIX}"));
        assert_eq!(fs::read_to_string(backup).expect("backup"), mine);
        assert_eq!(
            profile_drift(&env, home.path()).len(),
            1,
            "only `own` is left"
        );
    }

    #[test]
    fn sync_rewrites_codex_toml_servers_and_leaves_a_file_with_only_kept_servers() {
        let home = TempDir::new().expect("home");
        let profiles = TempDir::new().expect("profiles");
        let env = CodexAdapter
            .build_environment(&account("codex-main", ProviderKind::Codex), profiles.path());
        write(
            home.path(),
            ".codex/config.toml",
            "[mcp_servers.mem]\ncommand = \"/bin/sh\"\n",
        );
        write(
            &env.state_root(),
            "config.toml",
            "model = \"m\"\n[mcp_servers.mem]\ncommand = \"mise\"\n",
        );

        sync_profile(&env, home.path(), true).expect("apply");

        let synced = read_toml(&env.state_root().join("config.toml")).expect("toml");
        assert_eq!(
            synced["mcp_servers"]["mem"]["command"].as_str(),
            Some("/bin/sh")
        );
        assert_eq!(synced["model"].as_str(), Some("m"));

        let only_own = "[mcp_servers.own]\ncommand = \"o\"\n";
        write(&env.state_root(), "config.toml", only_own);
        write(home.path(), ".codex/config.toml", "model = \"m\"\n");
        let kept = sync_profile(&env, home.path(), true).expect("apply");
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].action, SyncAction::Keep);
        assert_eq!(
            fs::read_to_string(env.state_root().join("config.toml")).expect("kept"),
            only_own,
            "nothing to write, so the file is not rewritten"
        );
    }

    /// #202: `ai-memory` updated for claude and codex, stale for copilot and opencode.
    #[test]
    fn host_files_defining_a_server_differently_are_grouped() {
        let home = TempDir::new().expect("home");
        write(
            home.path(),
            ".claude.json",
            r#"{"mcpServers":{"ai-memory":{"type":"stdio","command":"/bin/sh","args":["-c","run"]},
                "solo":{"command":"x"}}}"#,
        );
        write(
            home.path(),
            ".codex/config.toml",
            "[mcp_servers.ai-memory]\ncommand = \"/bin/sh\"\nargs = [\"-c\", \"run\"]\n",
        );
        write(
            home.path(),
            ".copilot/mcp-config.json",
            r#"{"mcpServers":{"ai-memory":{"command":"mise","args":["exec"]}}}"#,
        );
        write(
            home.path(),
            ".config/opencode/opencode.json",
            r#"{"mcp":{"servers":{"ai-memory":{"type":"local","command":["mise","exec"]}}}}"#,
        );
        write(
            home.path(),
            ".gemini/settings.json",
            r#"{"mcp":{"allowed":["ai-memory"]}}"#,
        );

        let conflicts = host_conflicts(home.path());

        assert_eq!(conflicts.len(), 1, "{conflicts:?}");
        assert_eq!(conflicts[0].server, "ai-memory");
        let rel = |path: &PathBuf| {
            path.strip_prefix(home.path())
                .expect("in home")
                .display()
                .to_string()
        };
        let groups: Vec<Vec<String>> = conflicts[0]
            .groups
            .iter()
            .map(|group| group.iter().map(rel).collect())
            .collect();
        assert_eq!(
            groups,
            [
                vec![".claude.json", ".codex/config.toml"],
                vec![".copilot/mcp-config.json", ".config/opencode/opencode.json"],
            ]
        );
    }
}

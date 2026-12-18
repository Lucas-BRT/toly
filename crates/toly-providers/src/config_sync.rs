//! Profiles' settings kept in line with the real home without losing what a profile changed
//! itself (#194).
//!
//! The merge that prepares a profile only adds what is missing, so edits and removals in the
//! real home never reached an existing profile. A sync is a three-way merge instead: each
//! profile remembers the real home's value of every synced key as of its last sync (its
//! *base*). A value the profile still has as it was then takes the real home's new value,
//! removals included; a value only the profile changed stays; where both changed, objects and
//! lists are merged entry by entry, and anything else keeps the profile's value and is
//! reported as a conflict.
//!
//! A profile with no base yet (synced for the first time) only records one, except for MCP
//! servers, where the real home's definition replaces the profile's as `toly config sync`
//! always did.

use crate::error::ProviderError;
use crate::isolation::{ProfileEnvironment, write_bytes_atomic};
use crate::mcp_drift::{
    is_nested, json_container, json_servers, read_json, read_regular_json, read_regular_toml,
    read_toml, replace_with_backup,
};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use toly_core::RelativeLink;

/// File in a profile holding its base: the real home's synced values as of the last sync.
pub const BASE_FILE: &str = ".toly-sync-base.json";

/// Mode of [`BASE_FILE`]: it holds what the settings files hold, MCP tokens included.
#[cfg(unix)]
const BASE_MODE: u32 = 0o600;

/// Below this many keys, objects are merged entry by entry: a key's entries (servers, hook
/// events, permission lists) are what a decision names.
const ENTRY_DEPTH: usize = 2;

/// Where `opencode` v2 keeps its servers, one level deeper than the others.
const NESTED_MCP_PATH: &str = "mcp.servers";

/// Keys whose entries are MCP servers, which a first sync takes from the real home.
const MCP_KEYS: &[&str] = &["mcpServers", "mcp", "mcp_servers"];

/// What a sync does, or would do, at one place of a profile's settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncAction {
    /// The profile's value is replaced by the real home's.
    Update,
    /// The real home has it and the profile does not: it is added.
    Add,
    /// The real home removed it and the profile still had it unchanged: it goes.
    Remove,
    /// Only the profile has it, or only the profile changed it: it stays.
    Keep,
    /// The profile and the real home both changed it, differently: the profile's stays.
    Conflict,
}

impl SyncAction {
    /// Whether the profile's file changes for it.
    #[must_use]
    pub const fn writes(self) -> bool {
        matches!(self, Self::Update | Self::Add | Self::Remove)
    }
}

/// One place of a profile's settings that a sync touches or keeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncChange {
    /// Where, as dotted keys: `hooks`, `permissions.allow`, `mcpServers.mem`.
    pub path: String,
    /// The profile file.
    pub profile_file: PathBuf,
    /// The real-home file it is synced from.
    pub host_file: PathBuf,
    /// What is done.
    pub action: SyncAction,
}

/// The base of every synced file of a profile, by the file's place in the profile.
type Base = BTreeMap<String, Map<String, Value>>;

/// Brings the settings of `env`'s profile in line with the real home, as the module says.
/// With `apply` false nothing is written. A rewritten settings file is first copied next to
/// itself with [`crate::mcp_drift::SYNC_BACKUP_SUFFIX`]. Linked or missing files, keys an
/// account does not share, and the CLI's own state (`seed_only`) are left alone.
///
/// # Errors
///
/// Returns [`ProviderError`] if the profile lock, a backup, or a write fails.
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
    let base_path = env.profile_dir.join(BASE_FILE);
    let mut base: Base = fs::read(&base_path)
        .ok()
        .and_then(|raw| serde_json::from_slice(&raw).ok())
        .unwrap_or_default();
    let before = base.clone();
    let state_root = env.state_root();
    let synced = |keys: &[&'static str], seed_only: &[&str]| -> Vec<&'static str> {
        keys.iter()
            .copied()
            .filter(|key| !seed_only.contains(key) && env.share_between_accounts.allows_key(key))
            .collect()
    };
    for merge in &env.json_merges {
        let host_file = real_home.join(RelativeLink::declared(merge.source_rel));
        let profile_file = state_root.join(RelativeLink::declared(merge.dest_rel));
        let (Some(host), Some(own)) = (read_json(&host_file), read_regular_json(&profile_file))
        else {
            continue;
        };
        let keys = synced(merge.keys, merge.seed_only);
        let file = FileSync {
            keys: &keys,
            host_file: &host_file,
            profile_file: &profile_file,
        };
        let (merged, file_changes) = file.merge(base.get(merge.dest_rel), &host, &own);
        if apply && file_changes.iter().any(|change| change.action.writes()) {
            let body = serde_json::to_vec_pretty(&merged).map_err(|error| ProviderError::Io {
                path: profile_file.clone(),
                source: error.into(),
            })?;
            replace_with_backup(&profile_file, &body)?;
        }
        base.insert(merge.dest_rel.to_owned(), file.base_of(&host));
        changes.extend(file_changes);
    }
    for merge in &env.toml_merges {
        let host_file = real_home.join(RelativeLink::declared(merge.source_rel));
        let profile_file = state_root.join(RelativeLink::declared(merge.dest_rel));
        let (Some(host), Some(mut own)) = (read_toml(&host_file), read_regular_toml(&profile_file))
        else {
            continue;
        };
        let keys = synced(merge.keys, &[]);
        let file = FileSync {
            keys: &keys,
            host_file: &host_file,
            profile_file: &profile_file,
        };
        let (host_json, own_json) = (toml_as_json(&host), toml_as_json(&own));
        let (merged, file_changes) = file.merge(base.get(merge.dest_rel), &host_json, &own_json);
        if apply && file_changes.iter().any(|change| change.action.writes()) {
            for key in &keys {
                if merged.get(key) == own_json.get(key) {
                    continue;
                }
                match merged
                    .get(key)
                    .and_then(|value| toml::Value::try_from(value).ok())
                {
                    Some(value) => own.insert((*key).to_owned(), value),
                    None => own.remove(*key),
                };
            }
            let body = toml::to_string_pretty(&own).map_err(|error| ProviderError::Io {
                path: profile_file.clone(),
                source: std::io::Error::other(error),
            })?;
            replace_with_backup(&profile_file, body.as_bytes())?;
        }
        base.insert(merge.dest_rel.to_owned(), file.base_of(&host_json));
        changes.extend(file_changes);
    }
    if apply && base != before {
        write_base(&base_path, &base)?;
    }
    Ok(changes)
}

/// The synced keys of one settings file, and where it is.
struct FileSync<'a> {
    keys: &'a [&'static str],
    host_file: &'a Path,
    profile_file: &'a Path,
}

impl FileSync<'_> {
    /// The real home's synced values, to remember as the base.
    fn base_of(&self, host: &Value) -> Map<String, Value> {
        self.keys
            .iter()
            .filter_map(|key| Some(((*key).to_owned(), host.get(key)?.clone())))
            .collect()
    }

    /// The profile's settings after a sync, and what changed on the way.
    fn merge(
        &self,
        base: Option<&Map<String, Value>>,
        host: &Value,
        own: &Value,
    ) -> (Value, Vec<SyncChange>) {
        let mut merged = own.clone();
        let mut decided = Vec::new();
        for &key in self.keys {
            match base {
                Some(base) => {
                    let value = merge3(
                        key.to_owned(),
                        1,
                        base.get(key),
                        own.get(key),
                        host.get(key),
                        &mut decided,
                    );
                    if let Some(settings) = merged.as_object_mut() {
                        match value {
                            Some(value) => settings.insert(key.to_owned(), value),
                            None => settings.remove(key),
                        };
                    }
                }
                None if MCP_KEYS.contains(&key) => {
                    first_mcp_sync(key, host, &mut merged, &mut decided);
                }
                None => {}
            }
        }
        let changes = decided
            .into_iter()
            .map(|(path, action)| SyncChange {
                path,
                profile_file: self.profile_file.to_path_buf(),
                host_file: self.host_file.to_path_buf(),
                action,
            })
            .collect();
        (merged, changes)
    }
}

/// A first sync of MCP servers: the real home's definitions replace the profile's, and the
/// profile's own servers stay.
fn first_mcp_sync(
    key: &str,
    host: &Value,
    own: &mut Value,
    decided: &mut Vec<(String, SyncAction)>,
) {
    let theirs = json_servers(host, key);
    let mine = json_servers(own, key);
    let nested = key == "mcp" && (is_nested(host) || is_nested(own));
    let prefix = if nested {
        format!("{key}.servers")
    } else {
        key.to_owned()
    };
    for (server, value) in &theirs {
        let action = match mine.get(server) {
            Some(current) if current == value => continue,
            Some(_) => SyncAction::Update,
            None => SyncAction::Add,
        };
        if let Some(container) = json_container(own, key, nested) {
            container.insert(server.clone(), value.clone());
            decided.push((format!("{prefix}.{server}"), action));
        }
    }
    for server in mine.keys().filter(|server| !theirs.contains_key(*server)) {
        decided.push((format!("{prefix}.{server}"), SyncAction::Keep));
    }
}

/// The value at `path` after a three-way merge of the profile's (`ours`) and the real home's
/// (`theirs`) against the base; `None` when it goes. Each decision is pushed on `decided`.
/// `depth` counts the keys in `path`: objects near the top are merged entry by entry even
/// when one side kept them, so each decision names the entry (`mcpServers.mem`).
fn merge3(
    path: String,
    depth: usize,
    base: Option<&Value>,
    ours: Option<&Value>,
    theirs: Option<&Value>,
    decided: &mut Vec<(String, SyncAction)>,
) -> Option<Value> {
    if ours == theirs {
        return ours.cloned();
    }
    let both_objects = matches!(
        (ours, theirs),
        (Some(Value::Object(_)), Some(Value::Object(_)))
    );
    let by_entry = depth < ENTRY_DEPTH || path == NESTED_MCP_PATH;
    if both_objects && by_entry {
        return merge_entries(&path, depth, base, ours, theirs, decided);
    }
    if ours == base {
        let action = match (ours, theirs) {
            (None, _) => SyncAction::Add,
            (_, None) => SyncAction::Remove,
            _ => SyncAction::Update,
        };
        decided.push((path, action));
        return theirs.cloned();
    }
    if theirs == base {
        decided.push((path, SyncAction::Keep));
        return ours.cloned();
    }
    match (ours, theirs) {
        (Some(Value::Object(_)), Some(Value::Object(_))) => {
            merge_entries(&path, depth, base, ours, theirs, decided)
        }
        (Some(Value::Array(mine)), Some(Value::Array(host))) => {
            let base = base
                .and_then(Value::as_array)
                .map_or(&[][..], Vec::as_slice);
            // What the real home removed goes, what it added comes, the profile's own stay.
            let mut merged: Vec<Value> = mine
                .iter()
                .filter(|item| !base.contains(item) || host.contains(item))
                .cloned()
                .collect();
            for item in host {
                if !base.contains(item) && !merged.contains(item) {
                    merged.push(item.clone());
                }
            }
            let action = if merged == *mine {
                SyncAction::Keep
            } else {
                SyncAction::Update
            };
            decided.push((path, action));
            Some(Value::Array(merged))
        }
        _ => {
            decided.push((path, SyncAction::Conflict));
            ours.cloned()
        }
    }
}

/// Two objects merged entry by entry, the profile's order kept and new entries last.
fn merge_entries(
    path: &str,
    depth: usize,
    base: Option<&Value>,
    ours: Option<&Value>,
    theirs: Option<&Value>,
    decided: &mut Vec<(String, SyncAction)>,
) -> Option<Value> {
    let (Some(Value::Object(mine)), Some(Value::Object(host))) = (ours, theirs) else {
        return ours.cloned();
    };
    let base = base.and_then(Value::as_object);
    let names: BTreeSet<&String> = mine
        .keys()
        .chain(host.keys())
        .chain(base.into_iter().flat_map(Map::keys))
        .collect();
    let mut merged = mine.clone();
    for name in names {
        let value = merge3(
            format!("{path}.{name}"),
            depth + 1,
            base.and_then(|base| base.get(name)),
            mine.get(name),
            host.get(name),
            decided,
        );
        match value {
            Some(value) => merged.insert(name.clone(), value),
            None => merged.remove(name),
        };
    }
    Some(Value::Object(merged))
}

/// A TOML table as JSON, to merge it the same way.
fn toml_as_json(table: &toml::Table) -> Value {
    serde_json::to_value(table).unwrap_or_else(|_| Value::Object(Map::new()))
}

/// Writes the base, readable by its owner only.
fn write_base(path: &Path, base: &Base) -> Result<(), ProviderError> {
    let body = serde_json::to_vec_pretty(base).map_err(|error| ProviderError::Io {
        path: path.to_path_buf(),
        source: error.into(),
    })?;
    write_bytes_atomic(path, &body)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(BASE_MODE)).map_err(|source| {
            ProviderError::Io {
                path: path.to_path_buf(),
                source,
            }
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapter::{ClaudeAdapter, CodexAdapter, OpencodeAdapter, ProviderAdapter};
    use crate::mcp_drift::SYNC_BACKUP_SUFFIX;
    use serde_json::json;
    use tempfile::TempDir;
    use toly_core::{AccountConfig, ProviderKind};

    fn write(root: &Path, rel: &str, body: &str) {
        let path = root.join(rel);
        fs::create_dir_all(path.parent().expect("parent")).expect("directory");
        fs::write(path, body).expect("write");
    }

    fn read(path: &Path) -> Value {
        serde_json::from_str(&fs::read_to_string(path).expect("read")).expect("json")
    }

    fn account(id: &str, provider: ProviderKind) -> AccountConfig {
        AccountConfig::new(
            id.parse().expect("id"),
            provider,
            id.parse().expect("label"),
        )
    }

    fn actions(changes: &[SyncChange]) -> Vec<(&str, SyncAction)> {
        changes
            .iter()
            .map(|change| (change.path.as_str(), change.action))
            .collect()
    }

    #[test]
    fn a_first_sync_updates_and_adds_mcp_servers_keeps_own_ones_and_backs_up() {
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
        assert_eq!(
            actions(&planned),
            [
                ("mcp.servers.added", SyncAction::Add),
                ("mcp.servers.edited", SyncAction::Update),
                ("mcp.servers.own", SyncAction::Keep)
            ]
        );
        assert_eq!(fs::read_to_string(&file).expect("unchanged"), mine);
        assert!(
            !env.profile_dir.join(BASE_FILE).exists(),
            "a plan writes nothing"
        );

        assert_eq!(
            sync_profile(&env, home.path(), true).expect("apply"),
            planned
        );
        assert_eq!(
            read(&file),
            json!({"theme":"x","mcp":{"servers":{
                "edited":{"command":["new"]},"added":{"command":["b"]},"own":{"command":["o"]}
            }}})
        );
        let backup = file.with_file_name(format!("opencode.json{SYNC_BACKUP_SUFFIX}"));
        assert_eq!(fs::read_to_string(backup).expect("backup"), mine);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(env.profile_dir.join(BASE_FILE))
                .expect("base")
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600, "the base holds what the settings hold");
        }
    }

    /// #194: once a base exists, edits and removals in the real home reach the profile, and
    /// what the profile added or changed itself stays.
    #[test]
    fn edits_and_removals_reach_the_profile_and_its_own_changes_stay() {
        let home = TempDir::new().expect("home");
        let profiles = TempDir::new().expect("profiles");
        let env = ClaudeAdapter.build_environment(
            &account("claude-main", ProviderKind::Claude),
            profiles.path(),
        );
        let settings = env.state_root().join("settings.json");
        let host_settings = |hooks: Value, allow: Value, auto: &str| {
            json!({
                "hooks": hooks,
                "permissions": {"allow": allow},
                "autoMode": auto
            })
            .to_string()
        };
        let lint = json!({"matcher": "Edit", "hooks": [{"type": "command", "command": "lint"}]});
        let fmt = json!({"matcher": "Write", "hooks": [{"type": "command", "command": "fmt"}]});
        write(
            home.path(),
            ".claude/settings.json",
            &host_settings(
                json!({"PostToolUse": [lint, fmt]}),
                json!(["Bash(ls)", "Bash(git status)"]),
                "a",
            ),
        );
        write(
            &env.state_root(),
            "settings.json",
            &host_settings(
                json!({"PostToolUse": [lint, fmt]}),
                json!(["Bash(ls)", "Bash(git status)"]),
                "a",
            ),
        );
        // A first sync with nothing to change records the base.
        assert_eq!(
            sync_profile(&env, home.path(), true).expect("first"),
            Vec::new()
        );

        // Inside a session, the profile approved one more command and chose its own mode.
        let mut own = read(&settings);
        own["permissions"]["allow"]
            .as_array_mut()
            .expect("allow")
            .push(json!("Bash(cargo test)"));
        own["autoMode"] = json!("mine");
        fs::write(&settings, own.to_string()).expect("profile edit");
        // On the host, the fmt hook went, lint changed, and `git status` is no longer allowed.
        let lint2 =
            json!({"matcher": "Edit", "hooks": [{"type": "command", "command": "lint --fix"}]});
        write(
            home.path(),
            ".claude/settings.json",
            &host_settings(
                json!({"PostToolUse": [lint2]}),
                json!(["Bash(ls)", "Bash(rg)"]),
                "a",
            ),
        );

        let changes = sync_profile(&env, home.path(), true).expect("sync");
        assert_eq!(
            actions(&changes),
            [
                ("hooks.PostToolUse", SyncAction::Update),
                ("permissions.allow", SyncAction::Update),
                ("autoMode", SyncAction::Keep),
            ]
        );
        let synced = read(&settings);
        assert_eq!(synced["hooks"], json!({"PostToolUse": [lint2]}));
        assert_eq!(
            synced["permissions"]["allow"],
            json!(["Bash(ls)", "Bash(cargo test)", "Bash(rg)"])
        );
        assert_eq!(synced["autoMode"], json!("mine"));

        // Both change the mode now: the profile's stays, reported as a conflict.
        let mut host = read(&home.path().join(".claude/settings.json"));
        host["autoMode"] = json!("b");
        fs::write(home.path().join(".claude/settings.json"), host.to_string()).expect("host");
        let conflict = sync_profile(&env, home.path(), true).expect("sync");
        assert_eq!(
            actions(&conflict),
            [
                ("permissions.allow", SyncAction::Keep),
                ("autoMode", SyncAction::Conflict)
            ],
            "the profile's own approval keeps being reported as kept"
        );
        assert_eq!(read(&settings)["autoMode"], json!("mine"));
    }

    /// A first sync of other settings only records the base: a difference already there may
    /// be the profile's own choice.
    #[test]
    fn a_first_sync_leaves_settings_other_than_mcp_servers_alone() {
        let home = TempDir::new().expect("home");
        let profiles = TempDir::new().expect("profiles");
        let env = ClaudeAdapter.build_environment(
            &account("claude-main", ProviderKind::Claude),
            profiles.path(),
        );
        write(
            home.path(),
            ".claude/settings.json",
            r#"{"autoMode":"host"}"#,
        );
        write(&env.state_root(), "settings.json", r#"{"autoMode":"mine"}"#);
        assert_eq!(
            sync_profile(&env, home.path(), true).expect("sync"),
            Vec::new()
        );
        assert_eq!(
            read(&env.state_root().join("settings.json"))["autoMode"],
            json!("mine")
        );
        let base = read(&env.profile_dir.join(BASE_FILE));
        assert_eq!(base["settings.json"]["autoMode"], json!("host"));
    }

    /// claude's `projects` is the CLI's own state: never synced.
    #[test]
    fn the_clis_own_state_is_never_synced() {
        let home = TempDir::new().expect("home");
        let profiles = TempDir::new().expect("profiles");
        let env = ClaudeAdapter.build_environment(
            &account("claude-main", ProviderKind::Claude),
            profiles.path(),
        );
        write(
            home.path(),
            ".claude.json",
            r#"{"projects":{"/a":{"n":1}}}"#,
        );
        write(
            &env.state_root(),
            ".claude.json",
            r#"{"projects":{"/a":{"n":1}}}"#,
        );
        sync_profile(&env, home.path(), true).expect("first");
        write(
            home.path(),
            ".claude.json",
            r#"{"projects":{"/a":{"n":2}}}"#,
        );
        assert_eq!(
            sync_profile(&env, home.path(), true).expect("sync"),
            Vec::new()
        );
        assert_eq!(
            read(&env.state_root().join(".claude.json"))["projects"]["/a"]["n"],
            json!(1)
        );
    }

    #[test]
    fn codex_toml_settings_are_synced_and_a_file_with_nothing_to_change_is_not_rewritten() {
        let home = TempDir::new().expect("home");
        let profiles = TempDir::new().expect("profiles");
        let env = CodexAdapter
            .build_environment(&account("codex-main", ProviderKind::Codex), profiles.path());
        let config = env.state_root().join("config.toml");
        write(
            home.path(),
            ".codex/config.toml",
            "model = \"m\"\n[mcp_servers.mem]\ncommand = \"/bin/sh\"\n",
        );
        write(
            &env.state_root(),
            "config.toml",
            "model = \"m\"\n[mcp_servers.mem]\ncommand = \"mise\"\n",
        );
        sync_profile(&env, home.path(), true).expect("first");
        let synced = read_toml(&config).expect("toml");
        assert_eq!(
            synced["mcp_servers"]["mem"]["command"].as_str(),
            Some("/bin/sh")
        );

        // The host drops the server and changes the model; the profile changed neither.
        write(home.path(), ".codex/config.toml", "model = \"n\"\n");
        let changes = sync_profile(&env, home.path(), true).expect("sync");
        assert_eq!(
            actions(&changes),
            [
                ("mcp_servers", SyncAction::Remove),
                ("model", SyncAction::Update)
            ]
        );
        let synced = read_toml(&config).expect("toml");
        assert_eq!(synced["model"].as_str(), Some("n"));
        assert!(synced.get("mcp_servers").is_none());

        let before = fs::read_to_string(&config).expect("read");
        assert_eq!(
            sync_profile(&env, home.path(), true).expect("again"),
            Vec::new()
        );
        assert_eq!(fs::read_to_string(&config).expect("read"), before);
    }
}

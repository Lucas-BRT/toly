//! One MCP server definition, written in each CLI's own format (#201).
//!
//! Every provider keeps its MCP servers in its own file and shape. [`McpServer`] is the one
//! definition; [`set_host_server`] and [`set_profile_server`] write it (or remove it) where a
//! provider, and a profile's own copy of that file, keep it.

use crate::error::ProviderError;
use crate::isolation::{ProfileEnvironment, write_bytes_atomic};
use crate::mcp_drift::{
    is_nested, json_container, json_servers, replace_with_backup, toml_servers,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use toly_core::{ProviderKind, RelativeLink};

/// What starts an MCP server, or where it is reached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpServer {
    /// A local process speaking MCP on its standard input and output.
    Stdio {
        /// Program to run.
        command: String,
        /// Its arguments.
        args: Vec<String>,
        /// Environment variables set for it.
        env: BTreeMap<String, String>,
    },
    /// A remote server reached over HTTP.
    Http {
        /// Server URL.
        url: String,
        /// Headers sent with each request.
        headers: BTreeMap<String, String>,
    },
}

/// Where a provider keeps its MCP servers in the real home.
#[derive(Debug, Clone, Copy)]
struct Location {
    /// The file, relative to the home.
    rel: &'static str,
    /// The key holding the servers by name.
    key: &'static str,
    /// Whether the file is TOML (`codex`) rather than JSON.
    toml: bool,
}

/// Where `provider` keeps its MCP servers. `agy`'s file is linked into its profiles.
const fn location(provider: ProviderKind) -> Location {
    match provider {
        ProviderKind::Claude => Location {
            rel: ".claude.json",
            key: "mcpServers",
            toml: false,
        },
        ProviderKind::Codex => Location {
            rel: ".codex/config.toml",
            key: "mcp_servers",
            toml: true,
        },
        ProviderKind::Agy => Location {
            rel: ".gemini/config/mcp_config.json",
            key: "mcpServers",
            toml: false,
        },
        ProviderKind::Copilot => Location {
            rel: ".copilot/mcp-config.json",
            key: "mcpServers",
            toml: false,
        },
        ProviderKind::Opencode => Location {
            rel: ".config/opencode/opencode.json",
            key: "mcp",
            toml: false,
        },
    }
}

/// The real-home file where `provider` keeps its MCP servers.
#[must_use]
pub fn host_file(real_home: &Path, provider: ProviderKind) -> PathBuf {
    real_home.join(RelativeLink::declared(location(provider).rel))
}

/// `server` in `provider`'s own JSON shape.
fn json_entry(provider: ProviderKind, server: &McpServer) -> Value {
    match (provider, server) {
        (ProviderKind::Opencode, McpServer::Stdio { command, args, env }) => {
            let mut entry = json!({
                "type": "local",
                "command": std::iter::once(command).chain(args).collect::<Vec<_>>(),
            });
            if !env.is_empty() {
                entry["environment"] = json!(env);
            }
            entry
        }
        (ProviderKind::Opencode, McpServer::Http { url, headers }) => {
            with_map(json!({"type": "remote", "url": url}), "headers", headers)
        }
        (_, McpServer::Stdio { command, args, env }) => {
            let mut entry = json!({"command": command, "args": args});
            match provider {
                ProviderKind::Claude => entry["type"] = json!("stdio"),
                ProviderKind::Copilot => {
                    entry["type"] = json!("local");
                    entry["tools"] = json!(["*"]);
                }
                _ => {}
            }
            with_map(entry, "env", env)
        }
        (_, McpServer::Http { url, headers }) => {
            let mut entry = json!({"url": url});
            match provider {
                ProviderKind::Claude => entry["type"] = json!("http"),
                ProviderKind::Copilot => {
                    entry["type"] = json!("http");
                    entry["tools"] = json!(["*"]);
                }
                _ => {}
            }
            with_map(entry, "headers", headers)
        }
    }
}

fn with_map(mut entry: Value, key: &str, map: &BTreeMap<String, String>) -> Value {
    if !map.is_empty() {
        entry[key] = json!(map);
    }
    entry
}

/// `server` as a `codex` `[mcp_servers.<name>]` table.
fn toml_entry(server: &McpServer) -> toml::Value {
    let strings = |map: &BTreeMap<String, String>| {
        toml::Value::Table(
            map.iter()
                .map(|(key, value)| (key.clone(), toml::Value::String(value.clone())))
                .collect(),
        )
    };
    let mut table = toml::Table::new();
    match server {
        McpServer::Stdio { command, args, env } => {
            table.insert("command".to_owned(), toml::Value::String(command.clone()));
            table.insert(
                "args".to_owned(),
                toml::Value::Array(args.iter().cloned().map(toml::Value::String).collect()),
            );
            if !env.is_empty() {
                table.insert("env".to_owned(), strings(env));
            }
        }
        McpServer::Http { url, headers } => {
            table.insert("url".to_owned(), toml::Value::String(url.clone()));
            if !headers.is_empty() {
                table.insert("http_headers".to_owned(), strings(headers));
            }
        }
    }
    toml::Value::Table(table)
}

/// The server an entry of `provider`'s file describes, as [`host_servers`] gives it: the
/// opposite of how toly writes one. `None` for a shape toly does not know.
#[must_use]
pub fn server_from_entry(provider: ProviderKind, entry: &Value) -> Option<McpServer> {
    let strings = |value: &Value| -> BTreeMap<String, String> {
        value.as_object().map_or_default(|map| {
            map.iter()
                .filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_owned())))
                .collect()
        })
    };
    if let Some(url) = entry["url"].as_str() {
        let headers = if provider == ProviderKind::Codex {
            &entry["http_headers"]
        } else {
            &entry["headers"]
        };
        return Some(McpServer::Http {
            url: url.to_owned(),
            headers: strings(headers),
        });
    }
    let words = |value: &Value| -> Option<Vec<String>> {
        value
            .as_array()?
            .iter()
            .map(|word| word.as_str().map(str::to_owned))
            .collect()
    };
    let (command, args, env) = if provider == ProviderKind::Opencode {
        let mut words = words(&entry["command"])?.into_iter();
        (
            words.next()?,
            words.collect(),
            strings(&entry["environment"]),
        )
    } else {
        (
            entry["command"].as_str()?.to_owned(),
            words(&entry["args"]).unwrap_or_default(),
            strings(&entry["env"]),
        )
    };
    Some(McpServer::Stdio { command, args, env })
}

/// Writes `server` as `name` in `provider`'s file in the real home, or removes `name` when
/// `server` is `None`. A missing file is created only to add. Returns whether it changed.
///
/// # Errors
///
/// Returns [`ProviderError`] if the file is not valid JSON or TOML, or cannot be written.
pub fn set_host_server(
    real_home: &Path,
    provider: ProviderKind,
    name: &str,
    server: Option<&McpServer>,
) -> Result<bool, ProviderError> {
    edit(&host_file(real_home, provider), provider, name, server)
}

/// What [`set_profile_server`] found and did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileWrite {
    /// The profile's own copy changed.
    Changed(PathBuf),
    /// The profile's own copy already was as asked.
    Unchanged,
    /// The profile links the home's file (`agy`), so only a change there reaches it.
    Shared(PathBuf),
    /// The profile has no copy yet: it gets the home's servers when it is next prepared.
    NoCopy,
}

/// Writes `server` as `name` in the profile's own copy of `provider`'s MCP file, or removes
/// it when `server` is `None`. A linked or missing file is left alone (see [`ProfileWrite`]).
///
/// # Errors
///
/// Returns [`ProviderError`] if the profile lock fails, or the file cannot be read as JSON or
/// TOML or written.
pub fn set_profile_server(
    env: &ProfileEnvironment,
    provider: ProviderKind,
    name: &str,
    server: Option<&McpServer>,
) -> Result<ProfileWrite, ProviderError> {
    let path = profile_file(env, provider);
    match path.symlink_metadata() {
        Ok(meta) if meta.is_file() => {}
        Ok(meta) if meta.is_symlink() => return Ok(ProfileWrite::Shared(path)),
        _ => return Ok(ProfileWrite::NoCopy),
    }
    let _lock = env.lock()?;
    Ok(if edit(&path, provider, name, server)? {
        ProfileWrite::Changed(path)
    } else {
        ProfileWrite::Unchanged
    })
}

/// The servers `provider`'s real-home file defines, each as JSON for comparison.
#[must_use]
pub fn host_servers(real_home: &Path, provider: ProviderKind) -> BTreeMap<String, Value> {
    servers_in(&host_file(real_home, provider), provider).unwrap_or_default()
}

/// The servers of the profile's own copy of `provider`'s MCP file, each as JSON. `None` when
/// the profile has no own copy, so it sees the host's.
#[must_use]
pub fn profile_servers(
    env: &ProfileEnvironment,
    provider: ProviderKind,
) -> Option<BTreeMap<String, Value>> {
    let path = profile_file(env, provider);
    path.symlink_metadata()
        .is_ok_and(|meta| meta.is_file())
        .then(|| servers_in(&path, provider))
        .flatten()
}

/// The profile's own copy of `provider`'s MCP file: where the merge from the host writes it.
fn profile_file(env: &ProfileEnvironment, provider: ProviderKind) -> PathBuf {
    let source = location(provider).rel;
    let dest = env
        .json_merges
        .iter()
        .find(|merge| merge.source_rel == source)
        .map(|merge| merge.dest_rel)
        .or_else(|| {
            env.toml_merges
                .iter()
                .find(|merge| merge.source_rel == source)
                .map(|merge| merge.dest_rel)
        })
        .unwrap_or(source);
    env.state_root().join(RelativeLink::declared(dest))
}

fn servers_in(path: &Path, provider: ProviderKind) -> Option<BTreeMap<String, Value>> {
    let place = location(provider);
    let raw = fs::read_to_string(path).ok()?;
    if place.toml {
        let table: toml::Table = toml::from_str(&raw).ok()?;
        Some(
            toml_servers(&table)
                .into_iter()
                .filter_map(|(name, value)| Some((name, serde_json::to_value(value).ok()?)))
                .collect(),
        )
    } else {
        let value: Value = serde_json::from_str(&raw).ok()?;
        Some(json_servers(&value, place.key))
    }
}

fn edit(
    path: &Path,
    provider: ProviderKind,
    name: &str,
    server: Option<&McpServer>,
) -> Result<bool, ProviderError> {
    let io_error = |source| ProviderError::Io {
        path: path.to_path_buf(),
        source,
    };
    let invalid = |what: &str| {
        io_error(std::io::Error::new(
            ErrorKind::InvalidData,
            format!("not valid {what}; left alone"),
        ))
    };
    let place = location(provider);
    let raw = match fs::read_to_string(path) {
        Ok(raw) => Some(raw),
        Err(error) if error.kind() == ErrorKind::NotFound => None,
        Err(error) => return Err(io_error(error)),
    };
    if raw.is_none() && server.is_none() {
        return Ok(false);
    }
    let body = if place.toml {
        let mut table: toml::Table = match &raw {
            Some(raw) => toml::from_str(raw).map_err(|_| invalid("TOML"))?,
            None => toml::Table::new(),
        };
        let servers = table
            .entry(place.key)
            .or_insert_with(|| toml::Value::Table(toml::Table::new()));
        let toml::Value::Table(servers) = servers else {
            return Err(invalid("TOML"));
        };
        let changed = match server {
            Some(server) => {
                let entry = toml_entry(server);
                servers.insert(name.to_owned(), entry.clone()) != Some(entry)
            }
            None => servers.remove(name).is_some(),
        };
        if !changed {
            return Ok(false);
        }
        toml::to_string_pretty(&table)
            .map_err(|error| io_error(std::io::Error::other(error)))?
            .into_bytes()
    } else {
        let mut value: Value = match &raw {
            Some(raw) => serde_json::from_str(raw).map_err(|_| invalid("JSON"))?,
            None => json!({}),
        };
        // opencode v2 nests servers under `mcp.servers`; a new file starts that way too.
        let nested = provider == ProviderKind::Opencode && (is_nested(&value) || raw.is_none());
        let changed = match server {
            Some(server) => {
                let entry = json_entry(provider, server);
                let servers =
                    json_container(&mut value, place.key, nested).ok_or_else(|| invalid("JSON"))?;
                servers.insert(name.to_owned(), entry.clone()) != Some(entry)
            }
            None => json_container(&mut value, place.key, nested)
                .is_some_and(|servers| servers.remove(name).is_some()),
        };
        if !changed {
            return Ok(false);
        }
        serde_json::to_vec_pretty(&value).map_err(|error| io_error(error.into()))?
    };
    if raw.is_some() {
        replace_with_backup(path, &body)?;
    } else {
        write_bytes_atomic(path, &body)?;
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapter::{AgyAdapter, ClaudeAdapter, ProviderAdapter};
    use tempfile::TempDir;
    use toly_core::AccountConfig;

    /// Every entry toly writes reads back as the server it came from, in every provider.
    #[test]
    fn entries_read_back_as_the_server_they_came_from() {
        let servers = [
            McpServer::Stdio {
                command: "/bin/mem".to_owned(),
                args: vec!["--fast".to_owned()],
                env: BTreeMap::from([("LEVEL".to_owned(), "1".to_owned())]),
            },
            McpServer::Stdio {
                command: "npx".to_owned(),
                args: Vec::new(),
                env: BTreeMap::new(),
            },
            McpServer::Http {
                url: "https://x.test/mcp".to_owned(),
                headers: BTreeMap::from([("X-Key".to_owned(), "v".to_owned())]),
            },
        ];
        for provider in [
            ProviderKind::Claude,
            ProviderKind::Codex,
            ProviderKind::Agy,
            ProviderKind::Copilot,
            ProviderKind::Opencode,
        ] {
            for server in &servers {
                let entry = if provider == ProviderKind::Codex {
                    serde_json::to_value(toml_entry(server)).expect("toml as json")
                } else {
                    json_entry(provider, server)
                };
                assert_eq!(
                    server_from_entry(provider, &entry).as_ref(),
                    Some(server),
                    "{provider}"
                );
            }
        }
    }

    const ALL: [ProviderKind; 5] = [
        ProviderKind::Claude,
        ProviderKind::Codex,
        ProviderKind::Agy,
        ProviderKind::Copilot,
        ProviderKind::Opencode,
    ];

    fn stdio() -> McpServer {
        McpServer::Stdio {
            command: "/bin/mem".to_owned(),
            args: vec!["serve".to_owned()],
            env: BTreeMap::from([("LEVEL".to_owned(), "1".to_owned())]),
        }
    }

    fn http() -> McpServer {
        McpServer::Http {
            url: "https://example.test/mcp".to_owned(),
            headers: BTreeMap::new(),
        }
    }

    fn read(path: &Path) -> String {
        fs::read_to_string(path).expect("read")
    }

    #[test]
    fn each_provider_gets_its_own_shape() {
        let home = TempDir::new().expect("home");
        for provider in ALL {
            assert!(set_host_server(home.path(), provider, "mem", Some(&stdio())).expect("add"));
            assert!(set_host_server(home.path(), provider, "web", Some(&http())).expect("add"));
        }
        let json = |rel: &str| -> Value {
            serde_json::from_str(&read(&home.path().join(rel))).expect("json")
        };
        assert_eq!(
            json(".claude.json")["mcpServers"],
            json!({
                "mem": {"type": "stdio", "command": "/bin/mem", "args": ["serve"], "env": {"LEVEL": "1"}},
                "web": {"type": "http", "url": "https://example.test/mcp"}
            })
        );
        assert_eq!(
            json(".copilot/mcp-config.json")["mcpServers"]["mem"],
            json!({"type": "local", "command": "/bin/mem", "args": ["serve"], "env": {"LEVEL": "1"}, "tools": ["*"]})
        );
        assert_eq!(
            json(".gemini/config/mcp_config.json")["mcpServers"],
            json!({
                "mem": {"command": "/bin/mem", "args": ["serve"], "env": {"LEVEL": "1"}},
                "web": {"url": "https://example.test/mcp"}
            })
        );
        assert_eq!(
            json(".config/opencode/opencode.json")["mcp"]["servers"],
            json!({
                "mem": {"type": "local", "command": ["/bin/mem", "serve"], "environment": {"LEVEL": "1"}},
                "web": {"type": "remote", "url": "https://example.test/mcp"}
            })
        );
        let codex: toml::Table =
            toml::from_str(&read(&home.path().join(".codex/config.toml"))).expect("toml");
        assert_eq!(
            codex["mcp_servers"]["mem"]["command"].as_str(),
            Some("/bin/mem")
        );
        assert_eq!(
            codex["mcp_servers"]["mem"]["env"]["LEVEL"].as_str(),
            Some("1")
        );
        assert_eq!(
            codex["mcp_servers"]["web"]["url"].as_str(),
            Some("https://example.test/mcp")
        );

        // The drift report reads every one of them as the same server.
        assert_eq!(crate::mcp_drift::host_conflicts(home.path()), []);
    }

    #[test]
    fn adding_again_changes_nothing_and_removing_keeps_the_rest_mode_and_a_backup() {
        let home = TempDir::new().expect("home");
        let path = home.path().join(".gemini/config/mcp_config.json");
        fs::create_dir_all(path.parent().expect("parent")).expect("dir");
        let mine = r#"{"mcpServers":{"other":{"command":"o"}},"theme":"x"}"#;
        fs::write(&path, mine).expect("write");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).expect("mode");
        }

        assert!(
            set_host_server(home.path(), ProviderKind::Agy, "mem", Some(&stdio())).expect("add")
        );
        assert!(
            !set_host_server(home.path(), ProviderKind::Agy, "mem", Some(&stdio())).expect("again")
        );
        assert!(set_host_server(home.path(), ProviderKind::Agy, "mem", None).expect("rm"));
        assert!(!set_host_server(home.path(), ProviderKind::Agy, "mem", None).expect("rm again"));

        let left: Value = serde_json::from_str(&read(&path)).expect("json");
        assert_eq!(
            left,
            json!({"mcpServers":{"other":{"command":"o"}},"theme":"x"})
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&path).expect("meta").permissions().mode() & 0o777,
                0o644
            );
        }
        assert!(
            path.with_file_name("mcp_config.json.toly-sync-backup")
                .is_file()
        );
    }

    #[test]
    fn an_invalid_file_is_left_alone_and_removing_from_nothing_creates_nothing() {
        let home = TempDir::new().expect("home");
        let path = home.path().join(".claude.json");
        fs::write(&path, "{").expect("write");
        assert!(set_host_server(home.path(), ProviderKind::Claude, "mem", Some(&stdio())).is_err());
        assert_eq!(read(&path), "{");
        assert!(!set_host_server(home.path(), ProviderKind::Codex, "mem", None).expect("rm"));
        assert!(!home.path().join(".codex/config.toml").exists());
    }

    #[test]
    fn profiles_with_their_own_copy_are_written_and_linked_ones_are_left_to_the_host() {
        let home = TempDir::new().expect("home");
        let profiles = TempDir::new().expect("profiles");
        let claude = ClaudeAdapter.build_environment(
            &AccountConfig::new(
                "claude-a".parse().expect("id"),
                ProviderKind::Claude,
                "a".parse().expect("label"),
            ),
            profiles.path(),
        );
        assert_eq!(
            set_profile_server(&claude, ProviderKind::Claude, "mem", Some(&stdio())).expect("none"),
            ProfileWrite::NoCopy
        );
        let own = claude.state_root().join(".claude.json");
        fs::create_dir_all(own.parent().expect("parent")).expect("dir");
        fs::write(&own, r#"{"oauthAccount":{"k":1}}"#).expect("write");
        assert_eq!(
            set_profile_server(&claude, ProviderKind::Claude, "mem", Some(&stdio())).expect("add"),
            ProfileWrite::Changed(own.clone())
        );
        let servers = profile_servers(&claude, ProviderKind::Claude).expect("own copy");
        assert_eq!(servers["mem"]["command"], "/bin/mem");
        let kept: Value = serde_json::from_str(&read(&own)).expect("json");
        assert_eq!(kept["oauthAccount"], json!({"k": 1}));

        let agy = AgyAdapter.build_environment(
            &AccountConfig::new(
                "agy-a".parse().expect("id"),
                ProviderKind::Agy,
                "a".parse().expect("label"),
            ),
            profiles.path(),
        );
        set_host_server(home.path(), ProviderKind::Agy, "mem", Some(&stdio())).expect("host");
        agy.prepare(home.path()).expect("prepare");
        assert!(matches!(
            set_profile_server(&agy, ProviderKind::Agy, "mem", None).expect("linked"),
            ProfileWrite::Shared(_)
        ));
        assert_eq!(profile_servers(&agy, ProviderKind::Agy), None);
        assert!(host_servers(home.path(), ProviderKind::Agy).contains_key("mem"));
    }
}

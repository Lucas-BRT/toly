//! `toly mcp add --secret`: secrets read from a private file when the server starts, so no
//! CLI's config ever holds them (#201).
//!
//! toly writes a small wrapper per server that exports each secret from its file and then
//! runs the server's command, which the configs pass to it as arguments.

use crate::app::App;
use anyhow::{Context, Result, anyhow, bail};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use toly_core::ProviderKind;
use toly_providers::mcp_manage::{McpServer, host_servers};

/// Directory below toly's data directory holding the wrappers.
const WRAPPER_DIR: &str = "mcp";

/// Mode of a wrapper: run and read by its owner only.
#[cfg(unix)]
const WRAPPER_MODE: u32 = 0o700;

/// Permission bits a secret file must not have: any access by group or others.
#[cfg(unix)]
const GROUP_OTHER_PERM_MASK: u32 = 0o077;

/// One environment variable whose value is read from a file when the server starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Secret {
    key: String,
    file: PathBuf,
}

impl Secret {
    /// Parses `KEY=FILE`.
    pub(crate) fn parse(raw: &str) -> Result<Self> {
        let (key, file) = raw
            .split_once('=')
            .ok_or_else(|| anyhow!("--secret '{raw}' must look like KEY=FILE"))?;
        let valid_key = key
            .chars()
            .next()
            .is_some_and(|ch| ch.is_ascii_alphabetic() || ch == '_')
            && key
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '_');
        if !valid_key {
            bail!("--secret '{raw}': '{key}' is not an environment variable name");
        }
        if file.is_empty() {
            bail!("--secret '{raw}' has no file");
        }
        Ok(Self {
            key: key.to_owned(),
            file: PathBuf::from(file),
        })
    }

    pub(crate) fn key(&self) -> &str {
        &self.key
    }
}

/// The folder of the wrappers.
fn wrapper_dir(app: &App) -> Result<PathBuf> {
    let data = app
        .paths
        .profiles_dir
        .parent()
        .context("toly's data directory is unknown")?;
    Ok(data.join(WRAPPER_DIR))
}

/// Where the wrapper of server `name` lives.
fn wrapper_path(app: &App, name: &str) -> Result<PathBuf> {
    Ok(wrapper_dir(app)?.join(name))
}

/// Checks each secret file, writes the wrapper of server `name`, and returns `server` run
/// through it. Only a local server can have secrets.
pub(crate) fn install(
    app: &App,
    name: &str,
    secrets: &[Secret],
    server: &McpServer,
) -> Result<McpServer> {
    let McpServer::Stdio { command, args, env } = server else {
        bail!("--secret is for local servers; a remote server has no process to give it to");
    };
    let mut checked = Vec::with_capacity(secrets.len());
    for secret in secrets {
        if env.contains_key(&secret.key) {
            bail!("'{}' is given both with -e and with --secret", secret.key);
        }
        checked.push(Secret {
            key: secret.key.clone(),
            file: private_file(&crate::ops::expand_home(&secret.file, &app.paths.home_dir))?,
        });
    }
    let wrapper = wrapper_path(app, name)?;
    let wrapper_text = wrapper_path_text(&wrapper)?;
    toly_providers::isolation::write_bytes_atomic(&wrapper, script(name, &checked).as_bytes())
        .with_context(|| format!("failed to write {}", wrapper.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&wrapper, fs::Permissions::from_mode(WRAPPER_MODE))
            .with_context(|| format!("failed to make {} executable", wrapper.display()))?;
    }
    Ok(McpServer::Stdio {
        command: wrapper_text,
        args: std::iter::once(command.clone())
            .chain(args.iter().cloned())
            .collect(),
        env: env.clone(),
    })
}

/// Deletes the wrapper of server `name`, if there is one. Returns whether there was.
pub(crate) fn forget(app: &App, name: &str) -> Result<bool> {
    let wrapper = wrapper_path(app, name)?;
    match fs::remove_file(&wrapper) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error).with_context(|| format!("failed to delete {}", wrapper.display())),
    }
}

/// Servers in your home's files that run one of toly's wrappers: deleting toly's data would
/// leave them starting a command that is gone.
pub(crate) fn wrapped_servers(app: &App) -> Result<Vec<(ProviderKind, String)>> {
    let dir = wrapper_dir(app)?;
    let mut found = Vec::new();
    for provider in crate::ops::mcp::PROVIDERS {
        for (name, entry) in host_servers(&app.paths.home_dir, provider) {
            let command = entry["command"]
                .as_str()
                .or_else(|| entry["command"][0].as_str());
            if command.is_some_and(|command| Path::new(command).parent() == Some(dir.as_path())) {
                found.push((provider, name));
            }
        }
    }
    Ok(found)
}

/// `file` as an absolute path, refused unless it is a regular file only its owner can read.
fn private_file(file: &Path) -> Result<PathBuf> {
    let absolute = fs::canonicalize(file)
        .with_context(|| format!("secret file {} cannot be read", file.display()))?;
    let meta = fs::metadata(&absolute)
        .with_context(|| format!("secret file {} cannot be read", absolute.display()))?;
    if !meta.is_file() {
        bail!("secret file {} is not a regular file", absolute.display());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & GROUP_OTHER_PERM_MASK != 0 {
            bail!(
                "secret file {} can be read by other users; run `chmod 600 {}` first",
                absolute.display(),
                absolute.display()
            );
        }
    }
    Ok(absolute)
}

fn wrapper_path_text(wrapper: &Path) -> Result<String> {
    wrapper
        .to_str()
        .map(str::to_owned)
        .ok_or_else(|| anyhow!("{} is not valid UTF-8", wrapper.display()))
}

/// The wrapper: exports each secret from its file (trailing newlines dropped), then runs the
/// command and arguments it is given.
fn script(name: &str, secrets: &[Secret]) -> String {
    let mut text = format!(
        "#!/bin/sh\n# Written by `toly mcp add {name} --secret`: reads secrets from their files,\n# then runs the server given as arguments. Changed by toly; edits are lost.\n"
    );
    for Secret { key, file } in secrets {
        let file = quote(&file.display().to_string());
        let _ = write!(
            text,
            "{key}=$(cat -- {file}) || {{ echo \"toly: cannot read secret {key} from \"{file} >&2; exit 1; }}\nexport {key}\n"
        );
    }
    text.push_str("exec \"$@\"\n");
    text
}

/// `text` as one single-quoted shell word.
fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_parse_only_as_variable_name_and_file() {
        assert_eq!(
            Secret::parse("API_TOKEN=/run/tok").expect("valid"),
            Secret {
                key: "API_TOKEN".to_owned(),
                file: PathBuf::from("/run/tok")
            }
        );
        for bad in ["API_TOKEN", "1KEY=/f", "MY-KEY=/f", "=/f", "KEY="] {
            assert!(Secret::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_script_quotes_paths_and_runs_its_arguments() {
        let secrets = [Secret {
            key: "TOKEN".to_owned(),
            file: PathBuf::from("/home/o'neil/tok en"),
        }];
        let text = script("mem", &secrets);
        assert!(text.starts_with("#!/bin/sh\n"));
        assert!(
            text.contains(r"TOKEN=$(cat -- '/home/o'\''neil/tok en')"),
            "{text}"
        );
        assert!(text.contains("export TOKEN\n"));
        assert!(text.ends_with("exec \"$@\"\n"));
    }
}

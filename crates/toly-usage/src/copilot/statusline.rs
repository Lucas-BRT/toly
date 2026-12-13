//! The status line entry of a Copilot profile.
//!
//! Copilot CLI reads `statusLine` from `$COPILOT_HOME/settings.json` and has no
//! per-launch flag for it, so toly edits the profile's settings and keeps the
//! previous entry to restore when disabled.

use serde_json::{Map, Value, json};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use toly_providers::ProviderError;
use toly_providers::isolation::write_bytes_atomic;
use toly_providers::profile_files::{STATUSLINE_SAVED_FILE, toly_file};

/// Settings file of Copilot CLI, relative to `$COPILOT_HOME` (`profile_dir`).
const SETTINGS_FILE: &str = "settings.json";
const STATUS_LINE_KEY: &str = "statusLine";
const SAVED_KEY: &str = "previous";

/// The status line of one Copilot profile.
#[derive(Debug, Clone)]
pub struct CopilotStatusLine {
    settings: PathBuf,
    saved: PathBuf,
    marker: &'static str,
}

impl CopilotStatusLine {
    /// `profile_dir` is the account's `COPILOT_HOME` directory and `marker` is text
    /// only toly's own command contains.
    #[must_use]
    pub fn new(profile_dir: &Path, marker: &'static str) -> Self {
        Self {
            settings: profile_dir.join(SETTINGS_FILE),
            saved: toly_file(profile_dir, STATUSLINE_SAVED_FILE),
            marker,
        }
    }

    /// Makes `command` the status line, keeping the other options of the user's entry
    /// (such as `padding` or `refreshInterval`).
    ///
    /// Returns `false` when the settings file is a link or not a JSON object, and so is
    /// left alone.
    ///
    /// # Errors
    ///
    /// Returns [`ProviderError::Io`] if a file cannot be read or written.
    pub fn install(&self, command: &str) -> Result<bool, ProviderError> {
        let Some(mut settings) = self.read_settings()? else {
            return Ok(false);
        };
        let current = settings.get(STATUS_LINE_KEY);
        let previous = if self.is_ours(current) {
            self.saved_entry()
        } else {
            let previous = current.cloned().unwrap_or_default();
            // Saved first, so that the user's entry is never only in memory.
            write_json(&self.saved, &json!({ SAVED_KEY: previous }))?;
            previous
        };
        let mut entry = previous.as_object().cloned().unwrap_or_default();
        entry.insert("type".to_owned(), json!("command"));
        entry.insert("command".to_owned(), json!(command));
        let entry = Value::Object(entry);
        if current != Some(&entry) {
            settings.insert(STATUS_LINE_KEY.to_owned(), entry);
            write_json(&self.settings, &Value::Object(settings))?;
        }
        Ok(true)
    }

    /// Gives back the entry that [`Self::install`] replaced. An entry changed since
    /// then is the user's, and stays.
    ///
    /// # Errors
    ///
    /// Returns [`ProviderError::Io`] if a file cannot be read or written.
    pub fn restore(&self) -> Result<(), ProviderError> {
        if !self.saved.exists() {
            return Ok(());
        }
        let Some(mut settings) = self.read_settings()? else {
            return Ok(());
        };
        if self.is_ours(settings.get(STATUS_LINE_KEY)) {
            match self.saved_entry() {
                Value::Null => settings.remove(STATUS_LINE_KEY),
                previous => settings.insert(STATUS_LINE_KEY.to_owned(), previous),
            };
            write_json(&self.settings, &Value::Object(settings))?;
        }
        fs::remove_file(&self.saved).map_err(|source| ProviderError::Io {
            path: self.saved.clone(),
            source,
        })
    }

    /// The command of the user's own status line, if any.
    #[must_use]
    pub fn users_command(&self) -> Option<String> {
        let settings = self.read_settings().ok().flatten()?;
        let current = settings.get(STATUS_LINE_KEY).cloned().unwrap_or_default();
        let entry = if self.is_ours(Some(&current)) {
            self.saved_entry()
        } else {
            current
        };
        let command = entry
            .as_object()?
            .get("command")?
            .as_str()
            .filter(|cmd| !cmd.trim().is_empty())?;
        (!command.contains(self.marker)).then(|| command.to_owned())
    }

    fn is_ours(&self, entry: Option<&Value>) -> bool {
        entry
            .and_then(|entry| entry["command"].as_str())
            .is_some_and(|command| command.contains(self.marker))
    }

    /// The replaced entry; null when there was none.
    fn saved_entry(&self) -> Value {
        fs::read(&self.saved)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .map_or_default(|saved| saved[SAVED_KEY].clone())
    }

    /// The settings, empty when there is no file; `None` when toly must not touch it.
    fn read_settings(&self) -> Result<Option<Map<String, Value>>, ProviderError> {
        let io_err = |source| ProviderError::Io {
            path: self.settings.clone(),
            source,
        };
        match self.settings.symlink_metadata() {
            Ok(meta) if !meta.is_file() => return Ok(None),
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Some(Map::new())),
            Err(error) => return Err(io_err(error)),
        }
        let bytes = fs::read(&self.settings).map_err(io_err)?;
        Ok(serde_json::from_slice(&bytes).ok())
    }
}

fn write_json(path: &Path, value: &Value) -> Result<(), ProviderError> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|error| ProviderError::Io {
        path: path.to_path_buf(),
        source: error.into(),
    })?;
    write_bytes_atomic(path, &bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    const MARKER: &str = "__mine";
    const OURS: &str = "toly __mine work";

    struct Profile {
        dir: TempDir,
        line: CopilotStatusLine,
    }

    impl Profile {
        fn new(settings: Option<&Value>) -> Self {
            let dir = TempDir::new().expect("temp dir");
            let line = CopilotStatusLine::new(dir.path(), MARKER);
            if let Some(settings) = settings {
                write_json(&line.settings, settings).expect("settings");
            }
            Self { dir, line }
        }

        fn settings(&self) -> Value {
            serde_json::from_slice(&fs::read(&self.line.settings).expect("read")).expect("json")
        }
    }

    #[test]
    fn copilot_users_line_keeps_its_options_and_restores_cleanly() {
        let before = json!({
            "theme": "github",
            "statusLine": {"command": "mine.sh", "padding": 2, "refreshInterval": 5}
        });
        let profile = Profile::new(Some(&before));

        assert!(profile.line.install(OURS).expect("install"));
        assert!(profile.line.install(OURS).expect("idempotent reinstall"));

        let installed = profile.settings();
        assert_eq!(installed["theme"], "github");
        assert_eq!(
            installed["statusLine"],
            json!({
                "type": "command",
                "command": OURS,
                "padding": 2,
                "refreshInterval": 5
            })
        );
        assert_eq!(profile.line.users_command().as_deref(), Some("mine.sh"));
        profile.line.restore().expect("restore");
        assert_eq!(profile.settings(), before);
        assert!(!toly_file(profile.dir.path(), STATUSLINE_SAVED_FILE).exists());
    }

    #[test]
    fn copilot_install_without_existing_settings_adds_and_removes_statusline() {
        let profile = Profile::new(None);

        assert!(profile.line.install(OURS).expect("install"));
        assert_eq!(
            profile.settings()["statusLine"],
            json!({"type": "command", "command": OURS})
        );
        assert_eq!(profile.line.users_command(), None);

        profile.line.restore().expect("restore");
        assert_eq!(profile.settings(), json!({}));
        assert!(!toly_file(profile.dir.path(), STATUSLINE_SAVED_FILE).exists());
    }

    #[test]
    fn copilot_entry_changed_by_user_since_install_stays() {
        let profile = Profile::new(None);
        assert!(profile.line.install(OURS).expect("install"));
        let changed = json!({"statusLine": {"type": "command", "command": "new.sh"}});
        write_json(&profile.line.settings, &changed).expect("change");

        assert_eq!(profile.line.users_command().as_deref(), Some("new.sh"));
        profile.line.restore().expect("restore");

        assert_eq!(profile.settings(), changed);
    }

    #[cfg(unix)]
    #[test]
    fn copilot_links_and_unreadable_settings_are_left_alone() {
        use std::os::unix::fs::symlink;

        let profile = Profile::new(None);
        let outside = profile.dir.path().join("outside.json");
        fs::write(&outside, "{}").expect("outside");
        symlink(&outside, &profile.line.settings).expect("symlink");
        assert!(!profile.line.install(OURS).expect("symlink skipped"));
        assert_eq!(fs::read_to_string(&outside).expect("read"), "{}");

        let broken = Profile::new(None);
        fs::write(&broken.line.settings, "not json").expect("broken");
        assert!(!broken.line.install(OURS).expect("broken skipped"));
        assert_eq!(
            fs::read_to_string(&broken.line.settings).expect("read"),
            "not json"
        );
    }
}

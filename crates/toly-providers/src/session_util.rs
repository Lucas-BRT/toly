//! Shared helpers for reading per-provider session catalogs.

use crate::provider::ProviderSession;
use chrono::{DateTime, Utc};
use std::fs;
use std::path::Path;

/// Maximum characters kept in a normalized session title.
const MAX_TITLE_CHARS: usize = 80;

/// Internal XML wrapper tags injected by CLIs around non-prompt command metadata.
const INTERNAL_WRAPPER_TAGS: &[&str] = &[
    "local-command-caveat",
    "command-name",
    "command-message",
    "command-args",
    "local-command-stdout",
    "local-command-stderr",
];

/// Strips leading internal CLI XML wrapper blocks (e.g. `<local-command-caveat>...</local-command-caveat>`).
fn strip_caveat_tags(mut text: &str) -> &str {
    loop {
        let trimmed = text.trim_start();
        let mut stripped = false;
        for tag in INTERNAL_WRAPPER_TAGS {
            let open = format!("<{tag}>");
            if let Some(rest) = trimmed.strip_prefix(&open) {
                let close = format!("</{tag}>");
                if let Some(end) = rest.find(&close) {
                    text = &rest[end + close.len()..];
                    stripped = true;
                    break;
                }
                return "";
            }
        }
        if !stripped {
            return trimmed;
        }
    }
}

/// Normalizes whitespace and caps a session title at [`MAX_TITLE_CHARS`].
pub(crate) fn clean_title(raw: &str) -> Option<String> {
    let cleaned = strip_caveat_tags(raw);
    let collapsed: String = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        return None;
    }
    let mut chars = collapsed.chars();
    let truncated: String = chars.by_ref().take(MAX_TITLE_CHARS).collect();
    if chars.next().is_some() {
        Some(format!("{truncated}..."))
    } else {
        Some(truncated)
    }
}

/// Modification timestamp of `path`, falling back to `Utc::UNIX_EPOCH` when unreadable.
pub(crate) fn mtime_utc(path: &Path) -> DateTime<Utc> {
    fs::metadata(path)
        .and_then(|meta| meta.modified())
        .map_or(DateTime::<Utc>::UNIX_EPOCH, DateTime::<Utc>::from)
}

/// Whether `session_dir` matches `filter` (canonicalized when possible).
///
/// Sessions whose provider does not record a directory (`None`) are kept so they
/// remain discoverable in folder-scoped views.
pub(crate) fn matches_directory(session_dir: Option<&Path>, filter: Option<&Path>) -> bool {
    let Some(target) = filter else {
        return true;
    };
    let Some(actual) = session_dir else {
        return true;
    };
    if actual == target {
        return true;
    }
    match (fs::canonicalize(actual), fs::canonicalize(target)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// Sorts sessions newest-first and truncates to `limit`.
pub(crate) fn finalize_sessions(
    mut sessions: Vec<ProviderSession>,
    limit: usize,
) -> Vec<ProviderSession> {
    sessions.sort_by_key(|session| std::cmp::Reverse(session.updated_at));
    sessions.truncate(limit);
    sessions
}

#[cfg(test)]
pub(crate) struct TestCaller;

#[cfg(test)]
impl crate::process::Caller for TestCaller {
    fn cancelled(&self) -> bool {
        false
    }

    fn notice(&self, _message: &str) {}
}

#[cfg(test)]
mod tests {
    use super::clean_title;

    #[test]
    fn clean_title_strips_local_command_caveat_tags() {
        assert_eq!(
            clean_title(
                "<local-command-caveat>The command below was run directly in Claude</local-command-caveat> Fix bug"
            )
            .as_deref(),
            Some("Fix bug")
        );
        assert_eq!(
            clean_title("<local-command-caveat>The command below was run directly in Claude"),
            None
        );
        assert_eq!(
            clean_title("<local-command-caveat>caveat</local-command-caveat>"),
            None
        );
        assert_eq!(
            clean_title("Normal prompt").as_deref(),
            Some("Normal prompt")
        );
        assert_eq!(
            clean_title(
                "<local-command-caveat>caveat</local-command-caveat> <command-name>/model</command-name> <command-message>model</command-message> <command-args>opus</command-args>"
            ),
            None
        );
        assert_eq!(
            clean_title(
                "<command-name>/clear</command-name><command-message>clear</command-message> Real prompt"
            )
            .as_deref(),
            Some("Real prompt")
        );
    }
}

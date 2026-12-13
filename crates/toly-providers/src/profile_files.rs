//! Where toly keeps its own files inside an account profile.
//!
//! A profile is mostly the provider's own data, so everything toly writes for itself goes
//! into one `.toly/` directory instead of dotfiles among the provider's files.

use std::path::{Path, PathBuf};

/// Directory of a profile that holds only toly's own files.
pub const TOLY_DIR: &str = ".toly";

/// Manifest of the symlinks toly created in the profile.
pub const LINKS_FILE: &str = "links.json";

/// Advisory lock serializing changes to the profile.
pub const LOCK_FILE: &str = "profile.lock";

/// The real home's synced values as of the last config sync.
pub const SYNC_BASE_FILE: &str = "sync-base.json";

/// The status line entry toly replaced, kept so it can be restored.
pub const STATUSLINE_SAVED_FILE: &str = "statusline.json";

/// What toly added to the `OpenCode` status line configuration.
pub const OPENCODE_STATUSLINE_BACKUP_FILE: &str = "opencode-statusline-backup.json";

/// Path of the toly file `name` in the profile at `profile_dir`.
///
/// The directory is created by whatever writes into it.
#[must_use]
pub fn toly_file(profile_dir: &Path, name: &str) -> PathBuf {
    profile_dir.join(TOLY_DIR).join(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toly_files_sit_in_the_profile_toly_directory() {
        assert_eq!(
            toly_file(Path::new("/p/claude/a"), LINKS_FILE),
            Path::new("/p/claude/a/.toly/links.json")
        );
    }
}

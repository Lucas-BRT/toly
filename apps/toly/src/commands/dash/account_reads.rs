//! Read-only background discovery helpers executed inside [`DashHost`] worker jobs.

use crate::folder_size;
use crate::ops::account::profile_holds_login;
use crate::ops::import::{self, ImportCandidate};
use crate::tui;
use std::path::Path;
use toly_core::{AccountId, ProviderKind};
use toly_store::{AppConfig, XdgPaths};

/// Runs host CLI and saved-login candidate discovery from cloned snapshots.
pub(super) fn import_candidates(config: &AppConfig, paths: &XdgPaths) -> Vec<ImportCandidate> {
    import::candidates_for(config, paths)
}

/// Measures the on-disk size of an account profile directory.
pub(super) fn measure_profile(dir: &Path) -> tui::FolderSize {
    let (bytes, partial) = folder_size::measure(dir);
    tui::FolderSize { bytes, partial }
}

/// Checks whether adding `(provider, id)` would overwrite an existing leftover profile login.
pub(super) fn add_preview(
    provider: ProviderKind,
    default_id: AccountId,
    id: Option<AccountId>,
    already_registered: bool,
    profiles_dir: &Path,
) -> tui::AddPreview {
    let inspected_id = id.unwrap_or_else(|| default_id.clone());
    // An existing configured account name is refused on submit, so no leftover login is at stake.
    let saved_login =
        !already_registered && profile_holds_login(provider, inspected_id, profiles_dir);
    tui::AddPreview {
        default_id,
        saved_login,
    }
}

//! Maintenance types shared between Home shortcuts, Settings (`Updates` / `Background`), and the host.

/// Which maintenance target a Home shortcut (`/setup`, `/update`, `/uninstall`) opens inside Settings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::tui) enum MaintenanceStart {
    #[default]
    Menu,
    Setup,
}

/// What an update did to the running program.
#[derive(Debug)]
pub(crate) struct UpdateOutcome {
    /// The executable was replaced, even if something after that failed.
    pub(crate) replaced: bool,
    pub(crate) result: anyhow::Result<()>,
}

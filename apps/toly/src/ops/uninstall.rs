//! What uninstalling removes.

use crate::integrations::artifacts::{
    BinaryFile, ManagedArtifact, McpWrappers, ShellActivation, ShellCompletion, SkillLinks,
    SystemdTimer, UserData,
};
use crate::integrations::systemd::DEFAULT_PROBE_INTERVAL;

/// Everything `toly` installed, in the order it is removed. With `purge`, the user's data
/// comes last.
pub(crate) fn artifacts(purge: bool) -> Vec<Box<dyn ManagedArtifact>> {
    let mut items: Vec<Box<dyn ManagedArtifact>> = vec![
        Box::new(ShellActivation),
        Box::new(ShellCompletion),
        Box::new(SystemdTimer {
            interval: DEFAULT_PROBE_INTERVAL,
        }),
        Box::new(BinaryFile),
    ];
    if purge {
        items.push(Box::new(McpWrappers));
        items.push(Box::new(SkillLinks));
        items.push(Box::new(UserData));
    }
    items
}

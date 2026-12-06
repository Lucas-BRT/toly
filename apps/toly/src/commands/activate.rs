use crate::app::{App, Execute};
use crate::integrations::shell::{DEFAULT_SHELL_PROVIDERS, ShellKind};
use anyhow::{Context, Result};
use clap::Args;
use std::io::Write;
use toly_core::ProviderKind;

/// Print shell code that routes `claude`, `agy`, ... through toly and enables completion.
///
/// Use as `eval "$(toly activate bash)"`; `toly setup shell` adds this to your rc file.
#[derive(Debug, Args)]
pub struct Activate {
    /// Target shell.
    shell: ShellKind,
    /// Restrict wrappers to specific provider(s) (repeatable). Defaults to all built-in agents.
    #[arg(long = "provider")]
    providers: Vec<ProviderKind>,
    /// Accepted and ignored: toly no longer moves a run to another account. Startup files
    /// written for older versions may still pass it.
    #[arg(long, hide = true)]
    no_failover: bool,
}

impl Execute for Activate {
    fn execute(self, _app: &mut App, out: &mut dyn Write) -> Result<()> {
        let providers = if self.providers.is_empty() {
            DEFAULT_SHELL_PROVIDERS
        } else {
            &self.providers
        };
        let script = self.shell.shell().activation(providers);
        write!(out, "{script}").context("failed to write activation script")
    }
}

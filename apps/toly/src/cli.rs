use crate::commands::Command;
use clap::Parser;

const TOP_ABOUT: &str = "Choose an available account and start your coding agent.";

const TOP_HELP_EXAMPLES: &str = "\
Examples:
  toly                Open dashboard in a terminal; list accounts when piped
  toly where claude   Preview which Account is picked without launching
  toly run claude     Choose an Account and start the Claude Agent
  toly resume --last  Continue the most recent conversation in this folder";

/// Choose an available account and start your coding agent.
#[derive(Debug, Parser)]
#[command(
    name = "toly",
    version = env!("TOLY_DISPLAY_VERSION"),
    about = TOP_ABOUT,
    after_help = TOP_HELP_EXAMPLES
)]
pub struct Cli {
    /// Without a command, opens the dashboard in a terminal and runs `ls` otherwise.
    #[command(subcommand)]
    pub command: Option<Command>,
}

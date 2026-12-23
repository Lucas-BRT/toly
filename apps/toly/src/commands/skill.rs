use crate::app::{App, Execute};
use anyhow::{Result, anyhow};
use clap::{Args, Parser, Subcommand};
use std::io::Write;
use std::path::PathBuf;
use toly_core::ProviderKind;

/// Install skills for every CLI and account from one store.
#[derive(Debug, Args)]
pub struct Skill {
    #[command(subcommand)]
    action: SkillAction,
}

#[derive(Debug, Subcommand)]
enum SkillAction {
    /// Copy a skill into toly's store and link it into each CLI's skills folder.
    ///
    /// The source is a folder with a SKILL.md, or a git repository; `--path` picks a skill
    /// below its top. Adding it again updates toly's copy.
    Add {
        /// Folder of the skill, or the URL of a git repository.
        source: String,
        /// The skill's folder inside the source, such as `skills/pdf`.
        #[arg(long)]
        path: Option<PathBuf>,
        /// Only this CLI (repeatable). Default: every CLI that has an account.
        #[arg(long = "provider")]
        providers: Vec<ProviderKind>,
    },
    /// Unlink a skill from every CLI and delete toly's copy.
    Rm {
        /// Skill name, as `toly skill ls` shows it.
        name: String,
        /// Only unlink it from this CLI (repeatable); toly's copy is kept.
        #[arg(long = "provider")]
        providers: Vec<ProviderKind>,
    },
    /// Show which CLI sees which skill.
    Ls,
}

impl Execute for Skill {
    fn execute(self, app: &mut App, out: &mut dyn Write) -> Result<()> {
        match self.action {
            SkillAction::Add {
                source,
                path,
                providers,
            } => crate::ops::skill::add(app, &source, path.as_deref(), &providers, out),
            SkillAction::Rm { name, providers } => {
                crate::ops::skill::remove(app, &name, &providers, out)
            }
            SkillAction::Ls => crate::ops::skill::list(app, out),
        }
    }
}

/// `toly skill` words typed elsewhere than the shell, such as the dashboard's Tools settings.
#[derive(Debug, Parser)]
#[command(name = "toly skill", no_binary_name = true)]
struct Words {
    #[command(flatten)]
    skill: Skill,
}

/// Runs `toly skill <words>`, as if typed in the shell.
pub(crate) fn run_words(app: &mut App, words: &[String], out: &mut dyn Write) -> Result<()> {
    let parsed = Words::try_parse_from(words)
        .map_err(|error| anyhow!(crate::commands::mcp::first_line(&error)))?;
    parsed.skill.execute(app, out)
}

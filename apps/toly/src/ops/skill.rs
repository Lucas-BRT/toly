//! `toly skill`: one store of skills, linked into every CLI's skills folder (#201).
//!
//! A skill is a folder with a `SKILL.md`. toly keeps its own copy below its data directory
//! and links it into each CLI's skills folder in your home; profiles link those folders, so
//! every account of the CLI sees it. Skills a CLI's folder already has are left alone.

use crate::app::App;
use anyhow::{Context, Result, bail};
use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use toly_core::ProviderKind;
use toly_providers::skills::skills_dir;

/// Providers in the order their columns are listed.
const PROVIDERS: [ProviderKind; 5] = [
    ProviderKind::Claude,
    ProviderKind::Codex,
    ProviderKind::Agy,
    ProviderKind::Copilot,
    ProviderKind::Opencode,
];

/// Directory below toly's data directory holding the skills.
const STORE_DIR: &str = "skills";

/// File that makes a folder a skill.
const SKILL_FILE: &str = "SKILL.md";

/// Prefixes that make a source a git repository rather than a local folder.
const GIT_PREFIXES: [&str; 6] = ["https://", "http://", "ssh://", "git://", "file://", "git@"];

/// toly's own copies of the skills.
fn store(app: &App) -> Result<PathBuf> {
    let data = app
        .paths
        .profiles_dir
        .parent()
        .context("toly's data directory is unknown")?;
    Ok(data.join(STORE_DIR))
}

/// `providers`, or every provider with an account.
fn chosen(app: &App, providers: &[ProviderKind]) -> Vec<ProviderKind> {
    PROVIDERS
        .into_iter()
        .filter(|provider| {
            if providers.is_empty() {
                app.config
                    .accounts
                    .iter()
                    .any(|account| account.provider == *provider)
            } else {
                providers.contains(provider)
            }
        })
        .collect()
}

/// Rejects names that would not make a plain folder name.
fn check_name(name: &str) -> Result<()> {
    if name.is_empty()
        || name.starts_with('.')
        || !name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'))
    {
        bail!("skill names use letters, digits, '-', '_' and '.' only: '{name}'");
    }
    Ok(())
}

/// The `name:` of `SKILL.md`'s front matter, if it has one.
fn front_matter_name(skill_md: &str) -> Option<String> {
    let mut lines = skill_md.lines();
    if lines.next()?.trim() != "---" {
        return None;
    }
    lines
        .take_while(|line| line.trim() != "---")
        .find_map(|line| line.strip_prefix("name:"))
        .map(|value| value.trim().trim_matches(['"', '\'']).to_owned())
        .filter(|name| !name.is_empty())
}

/// Whether `source` names a git repository to clone.
fn is_git(source: &str) -> bool {
    !Path::new(source).exists()
        && (GIT_PREFIXES.iter().any(|prefix| source.starts_with(prefix))
            || Path::new(source)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("git")))
}

/// Copies `from` into `to`, keeping symbolic links as links and leaving out `.git`.
fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to).with_context(|| format!("failed to create {}", to.display()))?;
    for entry in fs::read_dir(from).with_context(|| format!("failed to read {}", from.display()))? {
        let entry = entry?;
        if entry.file_name() == ".git" {
            continue;
        }
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_tree(&source, &target)?;
        } else if kind.is_symlink() {
            #[cfg(unix)]
            std::os::unix::fs::symlink(fs::read_link(&source)?, &target)
                .with_context(|| format!("failed to copy {}", source.display()))?;
        } else {
            fs::copy(&source, &target)
                .with_context(|| format!("failed to copy {}", source.display()))?;
        }
    }
    Ok(())
}

/// Puts the skill at `path` inside `source` (a folder or a git URL), or at its top, into a new
/// folder below `store`, returning the folder and the skill's name.
fn fetch(source: &str, path: Option<&Path>, store: &Path) -> Result<(PathBuf, String)> {
    let pid = std::process::id();
    let staging = store.join(format!(".incoming-{pid}"));
    let clone = store.join(format!(".clone-{pid}"));
    for dir in [&staging, &clone] {
        if dir.exists() {
            fs::remove_dir_all(dir)?;
        }
    }
    let fetched = fetch_into(source, path, &clone, &staging);
    let _ = fs::remove_dir_all(&clone);
    if fetched.is_err() {
        let _ = fs::remove_dir_all(&staging);
    }
    fetched.map(|name| (staging, name))
}

fn fetch_into(source: &str, path: Option<&Path>, clone: &Path, staging: &Path) -> Result<String> {
    let (top, top_name) = if is_git(source) {
        // Never asks for a password: the dashboard owns the terminal, and so may a script.
        let mut git = Command::new("git");
        git.args(["clone", "--quiet", "--depth", "1", "--", source])
            .arg(clone)
            .env("GIT_TERMINAL_PROMPT", "0")
            .stdin(Stdio::null());
        if std::env::var_os("GIT_SSH_COMMAND").is_none() {
            git.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
        }
        let output = git.output().context("failed to run git")?;
        if !output.status.success() {
            let said = String::from_utf8_lossy(&output.stderr);
            let reason = said.lines().rev().find(|line| !line.trim().is_empty());
            bail!(
                "git could not clone {source}{}",
                reason.map_or_else(String::new, |line| format!(": {}", line.trim()))
            );
        }
        let repo = source
            .trim_end_matches('/')
            .rsplit(['/', ':'])
            .next()
            .unwrap_or_default();
        (
            clone.to_path_buf(),
            repo.trim_end_matches(".git").to_owned(),
        )
    } else {
        let folder = fs::canonicalize(source)
            .with_context(|| format!("{source} is neither a folder nor a git URL"))?;
        if !folder.is_dir() {
            bail!("{source} is not a folder");
        }
        let name = folder
            .file_name()
            .map_or_default(|name| name.to_string_lossy().into_owned());
        (folder, name)
    };
    if let Some(path) = path
        && !path
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_)))
    {
        bail!(
            "--path must be a folder inside {source}: {}",
            path.display()
        );
    }
    let folder = path.map_or_else(|| top.clone(), |path| top.join(path));
    let fallback = path
        .and_then(Path::file_name)
        .map_or(top_name, |name| name.to_string_lossy().into_owned());
    let Ok(skill_md) = fs::read_to_string(folder.join(SKILL_FILE)) else {
        let place = path.map_or_else(
            || source.to_owned(),
            |path| format!("{} in {source}", path.display()),
        );
        let found = skills_below(&top);
        if found.is_empty() {
            bail!("{place} has no {SKILL_FILE}; give the folder of one skill");
        }
        bail!(
            "{place} has no {SKILL_FILE}; pick one of its skills with --path: {}",
            found.join(", ")
        );
    };
    let name = front_matter_name(&skill_md).unwrap_or(fallback);
    check_name(&name)?;
    copy_tree(&folder, staging)?;
    Ok(name)
}

/// How deep [`skills_below`] looks, and how many folders it names at most.
const SEARCH_DEPTH: usize = 3;
const SEARCH_SHOWN: usize = 12;

/// Folders below `top` (relative to it) that hold a `SKILL.md`, to suggest for `--path`.
fn skills_below(top: &Path) -> Vec<String> {
    fn walk(top: &Path, dir: &Path, depth: usize, found: &mut Vec<String>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        let mut dirs: Vec<PathBuf> = entries
            .flatten()
            .filter(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .map(|entry| entry.path())
            .collect();
        dirs.sort();
        for sub in dirs {
            if found.len() >= SEARCH_SHOWN {
                return;
            }
            if sub.join(SKILL_FILE).is_file() {
                found.push(sub.strip_prefix(top).unwrap_or(&sub).display().to_string());
            } else if depth > 1 {
                walk(top, &sub, depth - 1, found);
            }
        }
    }
    let mut found = Vec::new();
    walk(top, top, SEARCH_DEPTH, &mut found);
    found
}

/// What a CLI's skills folder has under one name.
#[derive(Debug, PartialEq, Eq)]
enum Entry {
    /// Nothing.
    Absent,
    /// A link to toly's copy.
    Toly,
    /// Something else: the CLI's own skill.
    Own,
}

fn entry(path: &Path, ours: &Path) -> Entry {
    match fs::read_link(path) {
        Ok(target) if target == ours => Entry::Toly,
        Ok(_) => Entry::Own,
        Err(_) if path.symlink_metadata().is_ok() => Entry::Own,
        Err(_) => Entry::Absent,
    }
}

/// `toly skill add`.
pub(crate) fn add(
    app: &App,
    source: &str,
    path: Option<&Path>,
    providers: &[ProviderKind],
    out: &mut dyn Write,
) -> Result<()> {
    let providers = chosen(app, providers);
    if providers.is_empty() {
        bail!("no accounts to install it for; pass --provider to link it anyway");
    }
    let store = store(app)?;
    fs::create_dir_all(&store).with_context(|| format!("failed to create {}", store.display()))?;
    let local = crate::ops::expand_home(Path::new(source), &app.paths.home_dir);
    let source = if is_git(source) {
        source
    } else {
        local.to_str().unwrap_or(source)
    };
    let (staging, name) = fetch(source, path, &store)?;
    let ours = store.join(&name);
    let previous = store.join(format!(".previous-{name}"));
    let replaced = ours.exists();
    if replaced {
        fs::rename(&ours, &previous)?;
    }
    fs::rename(&staging, &ours).with_context(|| format!("failed to create {}", ours.display()))?;
    if replaced {
        fs::remove_dir_all(&previous)?;
    }
    writeln!(
        out,
        "{:<8} {name} in {}",
        if replaced { "updated" } else { "stored" },
        in_home(&ours, &app.paths.home_dir)
    )?;
    link_into(app, &name, &ours, &providers, out)
}

/// Links toly's copy of skill `name` into `providers`' skills folders.
fn link_into(
    app: &App,
    name: &str,
    ours: &Path,
    providers: &[ProviderKind],
    out: &mut dyn Write,
) -> Result<()> {
    let home = &app.paths.home_dir;
    // A new folder reaches profiles prepared before it only when they next run.
    let mut created = Vec::new();
    for &provider in providers {
        let dir = skills_dir(home, provider);
        let link = dir.join(name);
        match entry(&link, ours) {
            Entry::Toly => {}
            Entry::Own => writeln!(
                out,
                "skipped  {provider}: {} is not toly's; move it away to use this one",
                in_home(&link, home)
            )?,
            Entry::Absent => {
                if !dir.exists() {
                    created.push(provider);
                }
                fs::create_dir_all(&dir)
                    .with_context(|| format!("failed to create {}", dir.display()))?;
                #[cfg(unix)]
                std::os::unix::fs::symlink(ours, &link)
                    .with_context(|| format!("failed to link {}", link.display()))?;
                writeln!(out, "linked   {name} in {}", in_home(&link, home))?;
            }
        }
    }
    if !created.is_empty() {
        let names: Vec<_> = created.iter().map(ToString::to_string).collect();
        writeln!(
            out,
            "{} had no skills folder yet; its accounts see the skill from their next run.",
            names.join(", ")
        )?;
    }
    writeln!(out, "Running sessions may need a restart to see it.")?;
    Ok(())
}

/// Links a skill already in toly's store into `provider`'s skills folder.
pub(crate) fn link(
    app: &App,
    name: &str,
    provider: ProviderKind,
    out: &mut dyn Write,
) -> Result<()> {
    check_name(name)?;
    let ours = store(app)?.join(name);
    if !ours.is_dir() {
        bail!("no skill '{name}' in toly's store");
    }
    link_into(app, name, &ours, &[provider], out)
}

/// The skills in toly's store, and what each CLI of `providers` has under each name.
pub(crate) fn stored(
    app: &App,
    providers: &[ProviderKind],
) -> Result<Vec<(String, Vec<Presence>)>> {
    let store = store(app)?;
    Ok(names_in(&store)
        .into_iter()
        .map(|name| {
            let ours = store.join(&name);
            let cells = providers
                .iter()
                .map(|provider| {
                    match entry(
                        &skills_dir(&app.paths.home_dir, *provider).join(&name),
                        &ours,
                    ) {
                        Entry::Toly => Presence::Linked,
                        Entry::Own => Presence::Own,
                        Entry::Absent => Presence::Absent,
                    }
                })
                .collect();
            (name, cells)
        })
        .collect())
}

/// What a CLI's skills folder has under a name of toly's store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Presence {
    /// A link to toly's copy.
    Linked,
    /// The CLI's own skill, which toly leaves alone.
    Own,
    /// Nothing.
    Absent,
}

/// `toly skill rm`: unlinks the skill from `providers` (every CLI by default) and, without
/// `providers`, deletes toly's copy.
pub(crate) fn remove(
    app: &App,
    name: &str,
    providers: &[ProviderKind],
    out: &mut dyn Write,
) -> Result<()> {
    check_name(name)?;
    let home = &app.paths.home_dir;
    let ours = store(app)?.join(name);
    let targets = if providers.is_empty() {
        PROVIDERS.to_vec()
    } else {
        providers.to_vec()
    };
    let mut changed = false;
    let mut own = Vec::new();
    for provider in targets {
        let link = skills_dir(home, provider).join(name);
        match entry(&link, &ours) {
            Entry::Toly => {
                fs::remove_file(&link)
                    .with_context(|| format!("failed to remove {}", link.display()))?;
                writeln!(out, "unlinked {name} from {}", in_home(&link, home))?;
                changed = true;
            }
            Entry::Own => own.push(provider),
            Entry::Absent => {}
        }
    }
    if providers.is_empty() && ours.exists() {
        fs::remove_dir_all(&ours)
            .with_context(|| format!("failed to delete {}", ours.display()))?;
        writeln!(out, "deleted  {}", in_home(&ours, home))?;
        changed = true;
    }
    if !changed {
        if own.is_empty() {
            bail!("no skill '{name}' from toly");
        }
        let names: Vec<_> = own.iter().map(ToString::to_string).collect();
        bail!(
            "'{name}' is {}'s own skill, not toly's; it was left alone",
            names.join(", ")
        );
    }
    Ok(())
}

/// Folder names below `dir` that may be skills, hidden ones left out.
fn names_in(dir: &Path) -> BTreeSet<String> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().is_dir() || entry.path().is_symlink())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| !name.starts_with('.'))
        .collect()
}

/// `toly skill ls`: a table of skill × CLI.
pub(crate) fn list(app: &App, out: &mut dyn Write) -> Result<()> {
    let home = &app.paths.home_dir;
    let store = store(app)?;
    let mut providers = chosen(app, &[]);
    if providers.is_empty() {
        providers = PROVIDERS.to_vec();
    }
    let mut names = names_in(&store);
    for provider in &providers {
        names.extend(names_in(&skills_dir(home, *provider)));
    }
    if names.is_empty() {
        writeln!(
            out,
            "No skills. Add one with `toly skill add <folder-or-git-url>`."
        )?;
        return Ok(());
    }
    let first = names
        .iter()
        .map(String::len)
        .max()
        .unwrap_or(0)
        .max("SKILL".len());
    let widths: Vec<usize> = providers
        .iter()
        .map(|provider| provider.to_string().len().max("toly".len()))
        .collect();
    write!(out, "{:<first$}", "SKILL")?;
    for (provider, width) in providers.iter().zip(&widths) {
        write!(out, "  {:<width$}", provider.to_string())?;
    }
    writeln!(out)?;
    for name in &names {
        write!(out, "{name:<first$}")?;
        let ours = store.join(name);
        for (provider, width) in providers.iter().zip(&widths) {
            let cell = match entry(&skills_dir(home, *provider).join(name), &ours) {
                Entry::Toly => "toly",
                Entry::Own => "own",
                Entry::Absent => "-",
            };
            write!(out, "  {cell:<width$}")?;
        }
        writeln!(out)?;
    }
    writeln!(
        out,
        "\ntoly: linked from {} · own: the CLI's own copy, left alone · -: absent",
        in_home(&store, home)
    )?;
    Ok(())
}

/// Every link toly made in a CLI's skills folder: deleting the store would leave them
/// pointing nowhere.
pub(crate) fn links(app: &App) -> Result<Vec<PathBuf>> {
    let store = store(app)?;
    let mut found = Vec::new();
    for provider in PROVIDERS {
        let dir = skills_dir(&app.paths.home_dir, provider);
        for name in names_in(&dir) {
            let link = dir.join(&name);
            if entry(&link, &store.join(&name)) == Entry::Toly {
                found.push(link);
            }
        }
    }
    Ok(found)
}

/// `path` written from `~` when it is in `home`.
fn in_home(path: &Path, home: &Path) -> String {
    path.strip_prefix(home).map_or_else(
        |_| path.display().to_string(),
        |rel| format!("~/{}", rel.display()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_comes_from_front_matter_when_there_is_one() {
        let md = "---\nname: \"pdf-tools\"\ndescription: x\n---\n# Body\nname: not this\n";
        assert_eq!(front_matter_name(md).as_deref(), Some("pdf-tools"));
        assert_eq!(front_matter_name("# No front matter\nname: x\n"), None);
        assert_eq!(
            front_matter_name("---\ndescription: x\n---\nname: y\n"),
            None
        );
    }

    #[test]
    fn git_sources_are_urls_that_are_not_local_folders() {
        assert!(is_git("https://github.com/o/skill"));
        assert!(is_git("git@github.com:o/skill.git"));
        assert!(!is_git("./my-skill"));
        assert!(!is_git(env!("CARGO_MANIFEST_DIR")));
    }

    #[test]
    fn names_are_plain_folder_names() {
        assert!(check_name("pdf-tools_2.0").is_ok());
        for bad in ["", ".hidden", "a/b", "../x", "with space"] {
            assert!(check_name(bad).is_err(), "{bad}");
        }
    }
}

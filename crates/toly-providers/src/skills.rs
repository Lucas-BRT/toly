//! Each CLI's own skills folder in the real home (#201). Profiles link these folders, so a
//! skill placed in one reaches every account of that CLI.

use std::path::{Path, PathBuf};
use toly_core::ProviderKind;

/// The real-home folder where `provider` looks for skills, one folder with a `SKILL.md` each.
#[must_use]
pub fn skills_dir(real_home: &Path, provider: ProviderKind) -> PathBuf {
    real_home.join(match provider {
        ProviderKind::Claude => ".claude/skills",
        ProviderKind::Codex => ".codex/skills",
        ProviderKind::Agy => ".gemini/config/skills",
        ProviderKind::Copilot => ".copilot/skills",
        ProviderKind::Opencode => ".config/opencode/skills",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AdapterRegistry;

    /// Every skills folder is one the provider's profiles link, so a skill there reaches them.
    #[test]
    fn every_skills_dir_is_shared_with_profiles() {
        let home = Path::new("/h");
        for provider in [
            ProviderKind::Claude,
            ProviderKind::Codex,
            ProviderKind::Agy,
            ProviderKind::Copilot,
            ProviderKind::Opencode,
        ] {
            let account = toly_core::AccountConfig::new(
                format!("{provider}-a").parse().expect("id"),
                provider,
                "A".parse().expect("label"),
            );
            let env = AdapterRegistry
                .adapter_for(provider)
                .build_environment(&account, Path::new("/p"));
            let dir = skills_dir(home, provider);
            let rel = dir.strip_prefix(home).expect("in home");
            let shared = env
                .all_shared_links()
                .iter()
                .any(|link| link.source_rel.as_path() == rel);
            assert!(shared, "{provider}: {}", rel.display());
        }
    }
}

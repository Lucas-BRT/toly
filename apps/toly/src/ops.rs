//! What the command line and the dashboard both do. Nothing here knows about either.

pub(crate) mod account;
pub(crate) mod autocompact;
pub(crate) mod config_sync;
pub(crate) mod import;
pub(crate) mod login;
pub(crate) mod mcp;
pub(crate) mod mcp_secret;
pub(crate) mod providers;
pub(crate) mod release;
pub(crate) mod sessions;
pub(crate) mod setup;
pub(crate) mod skill;
pub(crate) mod telemetry;
pub(crate) mod tools;
pub(crate) mod uninstall;

/// `raw` with a leading `~/` (or a lone `~`) read as `home`. Shells expand it only in some
/// places, and the dashboard's typed words never.
pub(crate) fn expand_home(raw: &std::path::Path, home: &std::path::Path) -> std::path::PathBuf {
    if raw == std::path::Path::new("~") {
        return home.to_path_buf();
    }
    raw.strip_prefix("~")
        .map_or_else(|_| raw.to_path_buf(), |rest| home.join(rest))
}

#[cfg(test)]
mod tests {
    use super::expand_home;
    use std::path::{Path, PathBuf};

    #[test]
    fn a_leading_tilde_is_the_home() {
        let home = Path::new("/home/u");
        assert_eq!(
            expand_home(Path::new("~/tok"), home),
            PathBuf::from("/home/u/tok")
        );
        assert_eq!(expand_home(Path::new("~"), home), PathBuf::from("/home/u"));
        assert_eq!(
            expand_home(Path::new("/x/~/y"), home),
            PathBuf::from("/x/~/y")
        );
        assert_eq!(
            expand_home(Path::new("~other/x"), home),
            PathBuf::from("~other/x")
        );
    }
}

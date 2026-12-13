//! Keeps a provider CLI's browser launch out of an isolated profile.
//!
//! A provider run in a fake `HOME` (or without the desktop bus) hands its login URL to
//! `xdg-open`, which would inherit that environment. Firefox then fails to reach the
//! running instance. A single static shim, first on the child's `PATH`, restores the host
//! environment from `TOLY_HOST_*` variables before it runs the real `xdg-open`.

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Name of the shim, the program the provider CLIs look up.
pub(crate) const SHIM_NAME: &str = "xdg-open";

/// Prefix of the variables that carry the host environment to the shim.
const HOST_PREFIX: &str = "TOLY_HOST_";

/// Host variables the shim restores, besides `HOME` and `PATH`.
const RESTORED_VARS: [&str; 5] = [
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
    "XDG_CACHE_HOME",
    "DBUS_SESSION_BUS_ADDRESS",
];

/// Address `toly` gives the desktop bus when it cuts keyring access.
const ISOLATED_DBUS: &str = "disabled:";

/// File mode of the shim: owner may run and write it, others may only run it.
#[cfg(unix)]
const SHIM_MODE: u32 = 0o755;

/// The static shim. Each host variable is restored when its `TOLY_HOST_*` twin is set,
/// and unset otherwise, so a variable the host never had does not leak from the profile.
pub(crate) const SHIM_SCRIPT: &str = r#"#!/bin/sh
restore() {
    eval "if [ \"\${$2+set}\" = set ]; then export $1=\"\$$2\"; else unset $1; fi"
}
restore HOME TOLY_HOST_HOME
restore XDG_CONFIG_HOME TOLY_HOST_XDG_CONFIG_HOME
restore XDG_DATA_HOME TOLY_HOST_XDG_DATA_HOME
restore XDG_STATE_HOME TOLY_HOST_XDG_STATE_HOME
restore XDG_CACHE_HOME TOLY_HOST_XDG_CACHE_HOME
restore DBUS_SESSION_BUS_ADDRESS TOLY_HOST_DBUS_SESSION_BUS_ADDRESS
restore PATH TOLY_HOST_PATH
unset BROWSER
exec xdg-open "$@"
"#;

/// Writes the shim into `dir` unless it is already there, and returns its path.
pub(crate) fn install_shim(dir: &Path) -> io::Result<PathBuf> {
    let shim = dir.join(SHIM_NAME);
    if fs::read_to_string(&shim).is_ok_and(|current| current == SHIM_SCRIPT) {
        return Ok(shim);
    }
    fs::create_dir_all(dir)?;
    fs::write(&shim, SHIM_SCRIPT)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&shim, fs::Permissions::from_mode(SHIM_MODE))?;
    }
    Ok(shim)
}

/// The `TOLY_HOST_*` pairs that tell the shim what the host looked like.
///
/// `read` gives a host variable's value. Variables it does not have are left out, which
/// the shim reads as "unset". The XDG directories are only passed when this process still
/// runs in `real_home`; inside a profile they point into it.
pub(crate) fn host_pairs(
    real_home: &Path,
    read: impl Fn(&str) -> Option<String>,
) -> Vec<(String, String)> {
    let on_host = read("HOME").is_some_and(|home| Path::new(&home) == real_home);
    let mut pairs = vec![(
        format!("{HOST_PREFIX}HOME"),
        real_home.display().to_string(),
    )];
    for name in RESTORED_VARS.into_iter().chain(["PATH"]) {
        let is_xdg = name.starts_with("XDG_");
        if is_xdg && !on_host {
            continue;
        }
        if let Some(value) = read(name).filter(|value| value != ISOLATED_DBUS) {
            pairs.push((format!("{HOST_PREFIX}{name}"), value));
        }
    }
    pairs
}

/// [`host_pairs`] read from this process's environment.
pub(crate) fn host_pairs_from_process(real_home: &Path) -> Vec<(String, String)> {
    host_pairs(real_home, |name| env::var(name).ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn reader(vars: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = vars
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        move |name| map.get(name).cloned()
    }

    fn get<'a>(pairs: &'a [(String, String)], key: &str) -> Option<&'a str> {
        pairs
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    #[test]
    fn pairs_carry_the_real_home_and_host_values() {
        let pairs = host_pairs(
            Path::new("/home/real"),
            reader(&[
                ("HOME", "/home/real"),
                ("XDG_CONFIG_HOME", "/home/real/.cfg"),
                ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/bus"),
                ("PATH", "/usr/bin"),
            ]),
        );
        assert_eq!(get(&pairs, "TOLY_HOST_HOME"), Some("/home/real"));
        assert_eq!(
            get(&pairs, "TOLY_HOST_XDG_CONFIG_HOME"),
            Some("/home/real/.cfg")
        );
        assert_eq!(
            get(&pairs, "TOLY_HOST_DBUS_SESSION_BUS_ADDRESS"),
            Some("unix:path=/run/bus")
        );
        assert_eq!(get(&pairs, "TOLY_HOST_PATH"), Some("/usr/bin"));
        assert_eq!(get(&pairs, "TOLY_HOST_XDG_DATA_HOME"), None);
    }

    #[test]
    fn pairs_skip_xdg_when_running_inside_a_profile() {
        let pairs = host_pairs(
            Path::new("/home/real"),
            reader(&[
                ("HOME", "/profile/home"),
                ("XDG_CONFIG_HOME", "/profile/home/.config"),
                ("PATH", "/usr/bin"),
            ]),
        );
        assert_eq!(get(&pairs, "TOLY_HOST_HOME"), Some("/home/real"));
        assert_eq!(get(&pairs, "TOLY_HOST_XDG_CONFIG_HOME"), None);
    }

    #[test]
    fn pairs_drop_the_disabled_bus_toly_set_itself() {
        let pairs = host_pairs(
            Path::new("/home/real"),
            reader(&[
                ("HOME", "/home/real"),
                ("DBUS_SESSION_BUS_ADDRESS", "disabled:"),
            ]),
        );
        assert_eq!(get(&pairs, "TOLY_HOST_DBUS_SESSION_BUS_ADDRESS"), None);
    }

    #[cfg(unix)]
    #[test]
    fn install_is_idempotent_and_executable() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().expect("tempdir");
        let dir = tmp.path().join("bin");
        let shim = install_shim(&dir).expect("install");
        assert_eq!(shim.file_name().and_then(|n| n.to_str()), Some(SHIM_NAME));
        assert_eq!(fs::read_to_string(&shim).expect("read"), SHIM_SCRIPT);
        assert_eq!(
            fs::metadata(&shim).expect("meta").permissions().mode() & 0o777,
            0o755
        );
        let modified = fs::metadata(&shim)
            .expect("meta")
            .modified()
            .expect("mtime");
        install_shim(&dir).expect("install again");
        assert_eq!(
            fs::metadata(&shim)
                .expect("meta")
                .modified()
                .expect("mtime"),
            modified,
            "an unchanged shim must not be rewritten"
        );
    }

    #[cfg(unix)]
    #[test]
    fn shim_restores_the_host_environment_for_the_real_launcher() {
        use std::os::unix::fs::PermissionsExt;
        use std::process::Command;

        let tmp = tempfile::tempdir().expect("tempdir");
        let real_bin = tmp.path().join("real");
        fs::create_dir(&real_bin).expect("real bin dir");
        let real = real_bin.join(SHIM_NAME);
        fs::write(
            &real,
            "#!/bin/sh\necho \"$HOME|${XDG_DATA_HOME-unset}|${BROWSER-unset}|$1\"\n",
        )
        .expect("real");
        fs::set_permissions(&real, fs::Permissions::from_mode(0o755)).expect("chmod");
        let shim = install_shim(&tmp.path().join("bin")).expect("install");

        let out = Command::new(&shim)
            .arg("https://example.test/login")
            .env("HOME", "/fake")
            .env("XDG_DATA_HOME", "/fake/data")
            .env("BROWSER", "/fake/browser")
            .env("TOLY_HOST_HOME", "/home/real")
            .env("TOLY_HOST_PATH", real_bin.display().to_string())
            .output()
            .expect("run shim");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout).trim(),
            "/home/real|unset|unset|https://example.test/login"
        );
    }

    #[cfg(unix)]
    #[test]
    fn shim_passes_a_host_value_with_quotes_and_spaces_untouched() {
        use std::os::unix::fs::PermissionsExt;
        use std::process::Command;

        let tmp = tempfile::tempdir().expect("tempdir");
        let real_bin = tmp.path().join("real");
        fs::create_dir(&real_bin).expect("real bin dir");
        let real = real_bin.join(SHIM_NAME);
        fs::write(&real, "#!/bin/sh\nprintf '%s' \"$HOME\"\n").expect("real");
        fs::set_permissions(&real, fs::Permissions::from_mode(0o755)).expect("chmod");
        let shim = install_shim(&tmp.path().join("bin")).expect("install");

        let out = Command::new(&shim)
            .env("TOLY_HOST_HOME", "/home/o'neil $(x) \"y\"")
            .env("TOLY_HOST_PATH", real_bin.display().to_string())
            .output()
            .expect("run shim");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "/home/o'neil $(x) \"y\""
        );
    }
}

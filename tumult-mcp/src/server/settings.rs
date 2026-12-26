//! The settings of the server that its operator gives in the environment.

use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};

/// The setting that names the workspace: the folder the tools read and
/// write files in.
const WORKSPACE_ENV: &str = "TUMULT_MCP_WORKSPACE";

/// The bound that the setting `name` gives: see [`bound_from`].
pub(super) fn bound(name: &str, default: usize) -> usize {
    bound_from(std::env::var(name).ok().as_deref(), default)
}

/// The bound of the setting `value`: a number over 0, at most what a
/// semaphore holds, or `default`.
pub(super) fn bound_from(value: Option<&str>, default: usize) -> usize {
    value
        .and_then(|value| value.trim().parse::<usize>().ok())
        .filter(|bound| *bound > 0)
        .unwrap_or(default)
        .min(tokio::sync::Semaphore::MAX_PERMITS)
}

/// The workspace of the server: the folder `named` on the command line, else
/// the one of the setting, else the folder the server was started in.
///
/// It keeps the name its operator gave it. A folder behind a link has two
/// names: the resolved one follows from this one, but not this one from the
/// resolved one, and the tools have to know both.
///
/// # Errors
///
/// Returns an error that names the folder when it is not one the server can
/// open. The server does not fall back to another folder: its operator would
/// not know which files the tools reach.
pub(super) fn workspace(named: Option<PathBuf>) -> Result<PathBuf> {
    let setting = || std::env::var_os(WORKSPACE_ENV).filter(|value| !value.is_empty());
    let Some(folder) = named.or_else(|| setting().map(PathBuf::from)) else {
        let shell = std::env::var_os("PWD").map(PathBuf::from);
        return std::env::current_dir().map(|here| started_in(shell, here));
    };
    let refused = |kind, reason: String| {
        Error::new(
            kind,
            format!("MCP workspace {}: {reason}", folder.display()),
        )
    };
    let resolved = folder
        .canonicalize()
        .map_err(|e| refused(e.kind(), e.to_string()))?;
    if !resolved.is_dir() {
        return Err(refused(ErrorKind::NotADirectory, "not a folder".into()));
    }
    std::path::absolute(&folder)
}

/// The folder `here` that the server was started in, by the name that the
/// `shell` of its operator has for it, when that is a name of this folder. The
/// system itself knows only the one with each link followed.
fn started_in(shell: Option<PathBuf>, here: PathBuf) -> PathBuf {
    let is_here = |named: &Path| named.canonicalize().is_ok_and(|named| named == here);
    shell
        .filter(|named| named.is_absolute() && is_here(named))
        .unwrap_or(here)
}

/// The tool policy file of the operator: the one `named` on the command
/// line, else the one `TUMULT_TOOL_POLICY` names. The server reads it after
/// `/etc/tumult/tools.toon`; no call can name another.
pub(super) fn tool_policy(named: Option<PathBuf>) -> Option<PathBuf> {
    named.or_else(|| {
        std::env::var_os(tumult_core::tool_policy::POLICY_VARIABLE)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn the_name_of_the_shell_counts_only_for_the_folder_the_server_is_in() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().canonicalize().unwrap();
        let here = real.join("here");
        std::fs::create_dir(&here).unwrap();
        let linked = real.join("linked");
        std::os::unix::fs::symlink(&here, &linked).unwrap();
        for (shell, name) in [
            (Some(linked.clone()), &linked),
            (Some(here.clone()), &here),
            // Left from another folder, gone, or not a full path.
            (Some(real.clone()), &here),
            (Some(real.join("gone")), &here),
            (Some(PathBuf::from(".")), &here),
            (None, &here),
        ] {
            assert_eq!(&started_in(shell.clone(), here.clone()), name, "{shell:?}");
        }
    }
}

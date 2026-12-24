//! The settings of the server that its operator gives in the environment.

use std::io::{Error, ErrorKind, Result};
use std::path::PathBuf;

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
/// # Errors
///
/// Returns an error that names the folder when it is not one the server can
/// open. The server does not fall back to another folder: its operator would
/// not know which files the tools reach.
pub(super) fn workspace(named: Option<PathBuf>) -> Result<PathBuf> {
    let setting = || std::env::var_os(WORKSPACE_ENV).filter(|value| !value.is_empty());
    let Some(folder) = named.or_else(|| setting().map(PathBuf::from)) else {
        return std::env::current_dir();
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
    Ok(resolved)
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

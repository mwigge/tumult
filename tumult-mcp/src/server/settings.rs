//! The settings of the server that its operator gives in the environment.

use std::io::{Error, ErrorKind, Result};
use std::path::PathBuf;

use crate::handler::RunOptions;

/// The setting that names the workspace: the folder the tools read and
/// write files in.
const WORKSPACE_ENV: &str = "TUMULT_MCP_WORKSPACE";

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

/// The setting that names the options of a run that a caller over HTTP may
/// use, separated by commas: `never` (the rollback strategy) and `no_ingest`.
pub(crate) const HTTP_ALLOW_ENV: &str = "TUMULT_MCP_HTTP_ALLOW";

/// The options of a run the operator of the server allows over HTTP. None is
/// allowed when the setting does not name it: a caller on the network can
/// not leave a fault in place, nor run one that leaves no record.
///
/// # Errors
///
/// Returns an error that names the first name the setting does not know.
pub(super) fn http_run_options() -> Result<RunOptions> {
    let mut allowed = RunOptions::default();
    let setting = std::env::var_os(HTTP_ALLOW_ENV).unwrap_or_default();
    for name in setting.to_string_lossy().split(',').map(str::trim) {
        match name {
            "" => {}
            "never" => allowed.never = true,
            "no_ingest" => allowed.no_ingest = true,
            other => {
                return Err(Error::new(
                    ErrorKind::InvalidInput,
                    format!("{HTTP_ALLOW_ENV} names '{other}'; it takes never and no_ingest"),
                ))
            }
        }
    }
    Ok(allowed)
}

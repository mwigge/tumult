//! Windows: `taskkill` ends the proxy.

use std::path::Path;

use super::{not_stopped, Daemon, End, NetError};

pub(super) fn end(daemon: Daemon, _folder: &Path) -> Result<End, NetError> {
    let ended = std::process::Command::new("taskkill")
        .args(["/F", "/PID", &daemon.pid.to_string()])
        .output()?;
    if ended.status.success() {
        return Ok(End::Stopped);
    }
    Err(not_stopped(
        daemon.pid,
        &String::from_utf8_lossy(&ended.stderr),
    ))
}

//! `tumult rollback retry`: ask the daemon to run the stored rollback of a
//! run in `rollback_pending` once more, after the admin fixed what kept it
//! from running, such as a variable or a secret folder the tool policy of
//! the daemon no longer listed. The daemon runs it as a start of the daemon
//! would, names who asked in the audit trail of the run, and answers in
//! fixed words. An admin of the daemon only.

use anyhow::{bail, Result};

use super::manual::Daemon;

/// `tumult rollback retry <run_id>`: the rollback of `run_id` once more.
///
/// # Errors
///
/// Returns an error when the daemon refuses the request, or when the
/// rollback is still pending: a fault of the run may still be active.
pub async fn cmd_rollback_retry(daemon: &Daemon, run_id: &str, json: bool) -> Result<()> {
    let path = format!("/api/runs/{}/retry-rollback", urlencoding(run_id));
    let answer = daemon.post(&path, &serde_json::json!({})).await?;
    if json {
        crate::outln!("{}", serde_json::to_string_pretty(&answer)?);
    }
    match answer["rollback"].as_str() {
        Some("completed") => {
            if !json {
                crate::outln!("the rollback of run {run_id} ran to its end");
            }
            Ok(())
        }
        _ => bail!(
            "the rollback of run {run_id} is still pending: a fault may still be active; {}",
            answer["reason"]
                .as_str()
                .unwrap_or("the log of the daemon says why")
        ),
    }
}

/// `id` as one part of a URL path.
fn urlencoding(id: &str) -> String {
    id.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                char::from(byte).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

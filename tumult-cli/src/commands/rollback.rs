//! `tumult rollback retry`: ask the daemon to run the stored rollback of a
//! run in `rollback_pending` once more, after the admin fixed what kept it
//! from running, such as a variable or a secret folder the tool policy of
//! the daemon no longer listed. The daemon runs it as a start of the daemon
//! would, names who asked in the audit trail of the run, and answers in
//! fixed words. An admin of the daemon only.

use anyhow::{bail, Result};

use super::manual::Daemon;

/// `tumult rollback retry <run_id>`: the rollback of `run_id` once more.
/// With `close`, a run whose rollback can still not run to its end ends as
/// it is, and says so.
///
/// # Errors
///
/// Returns an error when the daemon refuses the request, or when the
/// rollback is still pending: a fault of the run may still be active.
pub async fn cmd_rollback_retry(
    daemon: &Daemon,
    run_id: &str,
    close: bool,
    json: bool,
) -> Result<()> {
    let path = format!(
        "/api/runs/{}/retry-rollback",
        super::gate::encode_segment(run_id)
    );
    let body = if close {
        serde_json::json!({"close": true})
    } else {
        serde_json::json!({})
    };
    let answer = daemon.post(&path, &body).await?;
    if json {
        crate::outln!("{}", serde_json::to_string_pretty(&answer)?);
    }
    match answer["rollback"].as_str() {
        Some("completed") => {
            if json {
                return Ok(());
            }
            match answer["note"].as_str() {
                Some(note) => crate::outln!("run {run_id} ended: {note}"),
                None => crate::outln!("the rollback of run {run_id} ran to its end"),
            }
            Ok(())
        }
        Some("closed") => {
            if !json {
                let note = answer["note"].as_str().unwrap_or_default();
                crate::outln!("run {run_id} ended: {note}");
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

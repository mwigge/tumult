use tokio::io::AsyncReadExt;
use tokio_util::sync::CancellationToken;
use tumult_core::runner::ActivityOutcome;
use tumult_core::sync_bridge::sync_await;

use super::{fired, timeout_of};
use crate::left_behind::Reader;

/// Per-stream capture limit. Excess bytes are drained to avoid pipe deadlock.
const OUTPUT_CAP: usize = 8 * 1024 * 1024;
const TRUNCATION_NOTE: &str = "[output truncated at 8 MiB]";

/// The reason in the error of a process that was ended by a stop.
const STOPPED: &str = "stopped before it finished";

/// How long a program has to end once its group got SIGKILL.
const ENDS_WITHIN: std::time::Duration = std::time::Duration::from_secs(5);

/// The programs of the `process` steps of a run that did not end when they
/// were told to: the look at the end of the run finds them.
pub(crate) struct StuckSteps {
    reader: Reader,
    pids: std::sync::Mutex<std::collections::BTreeSet<i32>>,
}

impl StuckSteps {
    pub(crate) fn new(reader: Reader) -> Self {
        Self {
            reader,
            pids: std::sync::Mutex::default(),
        }
    }

    pub(crate) fn pids(&self) -> std::collections::BTreeSet<i32> {
        self.pids
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Note that the program `pid` of a step still runs: the words for the
    /// reader of the step. The log has the pid and the name.
    pub(crate) fn note(&self, pid: Option<u32>) -> String {
        let pid = pid.and_then(|pid| i32::try_from(pid).ok()).unwrap_or(0);
        self.pids
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(pid);
        let name = crate::left_behind::program_of(pid);
        tracing::error!(
            name: "run.step.not_ended",
            target: tumult_core::tool_policy::SERVICE_ONLY,
            { process.pid = pid, process.executable.name = %name },
            "the program of a step did not end when it was told to; end it"
        );
        match self.reader {
            Reader::User => format!("its program still runs: {pid} ({name}). End it"),
            Reader::Caller => "its program still runs; the log of the service names it".into(),
        }
    }
}

/// Execute a process in the small environment `base` of its run, with the
/// values `env` of the step, and one timeout covering both exit and output
/// draining.
/// The shared bridge also supports the runner's plain background threads.
/// On Unix, a timeout or a `stop` that fires kills the process group,
/// including descendants whose parent already exited. Pipe readers are
/// cancelled rather than detached.
pub(super) fn execute_process(
    path: &str,
    arguments: &[String],
    env: &std::collections::HashMap<String, String>,
    base: &tumult_core::spawn::environment::StepEnvironment,
    timeout_s: Option<&f64>,
    stop: Option<&CancellationToken>,
    stuck: &StuckSteps,
) -> ActivityOutcome {
    let start = std::time::Instant::now();
    let timeout = match timeout_of(timeout_s) {
        Ok(timeout) => timeout,
        Err(reason) => return failure(path, &reason, start),
    };
    sync_await(async {
        let mut command = tokio::process::Command::new(path);
        // The small environment of the run, then the values of the step:
        // nothing of the environment of this process.
        command
            .args(arguments)
            .env_clear()
            .envs(base.pairs())
            .envs(env)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        #[cfg(unix)]
        command.process_group(0);
        let mut child = match tumult_core::spawn::alone(|| command.spawn()) {
            Ok(child) => child,
            Err(error) => return failure(path, &format!("failed to execute: {error}"), start),
        };
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        // The output is read to its end before the child is reaped. So a
        // child that exited while its output is still held keeps its pid,
        // and the signal to its process group reaches no other group.
        #[cfg(unix)]
        let process_group = child.id();
        let completion = Box::pin(async {
            let (stdout, stderr) = tokio::try_join!(read_optional(stdout), read_optional(stderr))?;
            Ok((child.wait().await?, stdout, stderr))
        });
        let within_timeout = async {
            match timeout {
                Some(duration) => match tokio::time::timeout(duration, completion).await {
                    Ok(result) => result,
                    Err(_) => Err(std::io::Error::new(
                        std::io::ErrorKind::TimedOut,
                        "timed out",
                    )),
                },
                None => completion.await,
            }
        };
        let result = tokio::select! {
            result = within_timeout => result,
            () = fired(stop) => Err(std::io::Error::other(STOPPED)),
        };
        let (status, stdout, stderr) = match result {
            Ok(result) => result,
            Err(error) => {
                #[cfg(unix)]
                if let Some(pid) = process_group {
                    kill_process_group(pid);
                }
                #[cfg(not(unix))]
                let _ = child.start_kill();
                // The child may already have exited while descendants held its pipes.
                let reason = match tokio::time::timeout(ENDS_WITHIN, child.wait()).await {
                    Ok(Ok(_)) => error.to_string(),
                    Ok(Err(reap_error)) => format!("{error}; reap failed: {reap_error}"),
                    // A program of another user, as behind sudo, takes no
                    // signal of this one.
                    Err(_) => format!("{error}; {}", stuck.note(child.id())),
                };
                return failure(path, &reason, start);
            }
        };
        let stdout = lossy_trimmed(&stdout.0, stdout.1);
        let stderr = lossy_trimmed(&stderr.0, stderr.1);
        ActivityOutcome {
            success: status.success(),
            output: (!stdout.is_empty()).then_some(stdout),
            error: if !stderr.is_empty() {
                Some(stderr)
            } else if !status.success() {
                Some(format!("process '{path}' exited with {status}"))
            } else {
                None
            },
            duration_ms: u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
        }
    })
}

fn failure(path: &str, reason: &str, start: std::time::Instant) -> ActivityOutcome {
    ActivityOutcome {
        success: false,
        output: None,
        error: Some(format!("process '{path}' {reason}")),
        duration_ms: u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
    }
}

async fn read_optional<R: tokio::io::AsyncRead + Unpin>(
    reader: Option<R>,
) -> std::io::Result<(Vec<u8>, bool)> {
    let Some(mut reader) = reader else {
        return Ok((Vec::new(), false));
    };
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 8192];
    let mut truncated = false;
    loop {
        let count = reader.read(&mut chunk).await?;
        if count == 0 {
            return Ok((bytes, truncated));
        }
        let remaining = OUTPUT_CAP.saturating_sub(bytes.len());
        bytes.extend_from_slice(&chunk[..count.min(remaining)]);
        truncated |= count > remaining;
    }
}

fn lossy_trimmed(bytes: &[u8], truncated: bool) -> String {
    let mut text = String::from_utf8_lossy(bytes).trim().to_string();
    if truncated {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(TRUNCATION_NOTE);
    }
    text
}

#[cfg(unix)]
fn kill_process_group(pid: u32) {
    let Ok(group_id) = i32::try_from(pid) else {
        return;
    };
    // Safety: the child was spawned with process_group(0), making its pid the
    // group id. ESRCH is expected if the whole group already exited.
    unsafe {
        libc::kill(-group_id, libc::SIGKILL);
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn a_program_that_did_not_end_is_named_to_the_user_and_kept_for_the_last_look() {
        let mut child = std::process::Command::new("sleep")
            .arg("60")
            .spawn()
            .unwrap();
        // sleep: the child execs a moment later.
        std::thread::sleep(std::time::Duration::from_millis(200));
        let pid = child.id();

        let mut said = Vec::new();
        for reader in [Reader::User, Reader::Caller] {
            let stuck = StuckSteps::new(reader);
            said.push(stuck.note(Some(pid)));
            assert_eq!(
                stuck.pids().into_iter().collect::<Vec<_>>(),
                [i32::try_from(pid).unwrap()]
            );
        }
        child.kill().unwrap();
        child.wait().unwrap();

        assert!(said[0].contains(&format!("{pid} (sleep)")), "{said:?}");
        assert!(!said[1].contains(&pid.to_string()), "{said:?}");
        assert!(said[1].contains("still runs"), "{said:?}");
    }
}

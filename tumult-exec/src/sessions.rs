//! The sessions a bundled script of a run left behind, ended with the run.
//!
//! A bundled script that starts a process to outlive its step, such as the
//! stand-in worker of `tumult-rehearsal`, starts it as the leader of a
//! session of its own and names that session with an empty file in
//! `sessions/` of the folder of the run: the file name is the pid of the
//! leader. When the run ends, Tumult ends every such session that is still
//! there: SIGCONT, so a stopped process can take the signal that follows,
//! then SIGKILL to the whole group.
//!
//! A file name is only a claim. Before it signals, Tumult checks that the
//! process leads its own session and that its command line names the
//! private copy of the plugins of this very run, so a stale or forged file
//! can not make it signal another process.

use std::path::Path;

/// End each session named in the folder `sessions` that a script of the
/// private copy `copy` started.
#[cfg(target_os = "linux")]
pub(crate) fn end_sessions(sessions: &Path, copy: &Path) {
    let Ok(entries) = std::fs::read_dir(sessions) else {
        return;
    };
    for entry in entries.flatten() {
        let Some(leader) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<i32>().ok())
            .filter(|pid| *pid > 1)
        else {
            continue;
        };
        if !started_from(leader, copy) {
            continue;
        }
        tracing::info!(
            name: "plugin.session.ended",
            target: tumult_core::tool_policy::SERVICE_ONLY,
            { process.pid = leader },
            "the run ended a session a bundled script left"
        );
        // Safety: `leader` leads its own session, so it is the id of its
        // process group; the signals reach only that group. ESRCH, when the
        // group just ended, is no error.
        unsafe {
            libc::kill(-leader, libc::SIGCONT);
            libc::kill(-leader, libc::SIGKILL);
        }
    }
}

/// Other systems keep no such sessions: the watchdog of the worker ends it
/// when its folder goes.
#[cfg(not(target_os = "linux"))]
pub(crate) fn end_sessions(_sessions: &Path, _copy: &Path) {}

/// Whether `leader` leads its own session and its command line names a
/// file of `copy`.
#[cfg(target_os = "linux")]
fn started_from(leader: i32, copy: &Path) -> bool {
    let Ok(stat) = std::fs::read_to_string(format!("/proc/{leader}/stat")) else {
        return false;
    };
    // After the name in parentheses: state, ppid, pgrp, session.
    let session = stat
        .rsplit_once(')')
        .and_then(|(_, rest)| rest.split_whitespace().nth(3))
        .and_then(|field| field.parse::<i32>().ok());
    if session != Some(leader) {
        return false;
    }
    let Ok(line) = std::fs::read(format!("/proc/{leader}/cmdline")) else {
        return false;
    };
    let copy = copy.as_os_str().as_encoded_bytes();
    line.split(|byte| *byte == 0)
        .any(|argument| argument.starts_with(copy) && argument.get(copy.len()) == Some(&b'/'))
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn a_process_that_names_no_file_of_the_copy_is_not_signalled() {
        let mut child = std::process::Command::new("setsid")
            .args(["sleep", "30"])
            .spawn()
            .expect("a sleep in a session of its own");
        let pid = i32::try_from(child.id()).expect("a pid");
        let sessions = tempfile::tempdir().expect("sessions");
        let copy = tempfile::tempdir().expect("copy");
        std::fs::write(sessions.path().join(pid.to_string()), "").expect("a claim");
        // sleep: setsid execs sleep, which then leads its session.
        std::thread::sleep(std::time::Duration::from_millis(200));

        end_sessions(sessions.path(), copy.path());
        let still = child.try_wait().expect("ask").is_none();
        let _ = child.kill();
        let _ = child.wait();

        assert!(still, "a session the copy did not start was ended");
    }
}

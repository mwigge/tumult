//! The claim of a load driver, for a service that may crash.
//!
//! A service stores the private folder of a run before its first step, and
//! after a crash its next start ends every session claimed there. The
//! bundled scripts claim theirs with `claim_session`
//! (`plugins/lib/session.sh`). The k6 or the oha of a `load:` block is
//! started here and claimed the same way: it leads a session of its own, and
//! a file named for its pid in the folder of the claims holds its start time.
//! It also gets a path in the private folder in its environment, so one that
//! was started and not claimed yet is found too.
//!
//! The claim goes when the load ended. A driver without a folder for its
//! claim, as on the CLI, starts as before.

use std::path::{Path, PathBuf};

/// The variable that names the folder of the run to a script step. A load
/// driver that is claimed gets it too.
const RUN_DIR: &str = "TUMULT_RUN_DIR";

/// Make `command` start a process that leads a session of its own, with the
/// folder of the run of `sessions` in its environment.
pub(crate) fn lead_a_session(command: &mut std::process::Command, sessions: &Path) {
    command.env(RUN_DIR, sessions.parent().unwrap_or(sessions));
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        // SAFETY: setsid is async-signal-safe and touches no memory. The new
        // process leads no group yet, so it can not fail for that.
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }
}

/// The claim of one running load driver.
#[derive(Debug)]
pub(crate) struct Claim {
    file: PathBuf,
    pid: u32,
    start: Option<u64>,
}

impl Claim {
    /// Claim the session that the process `pid` leads, in the folder
    /// `sessions`. The caller has not reaped the process yet.
    ///
    /// # Errors
    ///
    /// Why the claim can not be written, in words that name no folder.
    pub(crate) fn write(sessions: &Path, pid: u32) -> Result<Self, String> {
        let start = start_of(pid);
        let file = sessions.join(pid.to_string());
        let text = start.map_or_else(String::new, |start| start.to_string());
        crate::spawn::folder::replace_file(&file, &format!("{text}\n"))
            .map_err(|error| format!("the load could not be claimed for its run: {error}"))?;
        Ok(Self { file, pid, start })
    }

    /// Remove the claim of a load that ended. A process that still runs
    /// keeps it: the end of the run, or the next start of the service, ends
    /// it then.
    pub(crate) fn release(self) {
        if self.start.is_some() && start_of(self.pid) == self.start {
            return;
        }
        if let Err(error) = std::fs::remove_file(&self.file) {
            tracing::warn!(
                name: "load.claim.not_removed",
                target: crate::tool_policy::SERVICE_ONLY,
                { error.message = %error },
                "the claim of a load that ended stays; its start time keeps it from another process"
            );
        }
    }
}

/// The start time of the process `pid`, in clock ticks since boot. `None`
/// where there is no `/proc`, or no such process.
fn start_of(pid: u32) -> Option<u64> {
    crate::spawn::proc::start_of(i32::try_from(pid).ok()?)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// A step can write in the folder of its run: what it put under the name
    /// of the claim is replaced, and what that led to stays as it is.
    #[test]
    fn a_link_under_the_name_of_a_claim_is_never_written_through() {
        let outside = tempfile::tempdir().unwrap();
        let file = outside.path().join("file");
        std::fs::write(&file, "data").unwrap();
        for hard in [false, true] {
            let sessions = tempfile::tempdir().unwrap();
            let at = sessions.path().join("4242");
            if hard {
                std::fs::hard_link(&file, &at).unwrap();
            } else {
                std::os::unix::fs::symlink(&file, &at).unwrap();
            }

            Claim::write(sessions.path(), 4242).unwrap();

            assert_eq!(std::fs::read_to_string(&file).unwrap(), "data", "{hard}");
            assert!(std::fs::symlink_metadata(&at).unwrap().is_file());
        }
    }
}

//! The end of the daemon of a proxy: it is over only when the process is.

use std::time::Duration;

use crate::error::NetError;
use crate::owner::{Daemon, RunFolder};

/// How long a daemon has to end after SIGTERM, and then after SIGKILL.
const ENDS_WITHIN: [Duration; 2] = [Duration::from_secs(3), Duration::from_secs(3)];

/// What the end of a daemon came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum End {
    /// It ran, and it ended now.
    Stopped,
    /// It was not there any more. Its pid may be of another process.
    WasOver,
}

/// End `daemon`, the proxy of `run`, and wait for its end.
///
/// # Errors
///
/// It still runs, or nothing shows whether the process is the proxy.
pub(crate) async fn end(daemon: Daemon, run: RunFolder<'_>) -> Result<End, NetError> {
    let folder = run.path().to_path_buf();
    tokio::task::spawn_blocking(move || system::end(daemon, &folder))
        .await
        .map_err(std::io::Error::other)?
}

/// [`NetError::NotStopped`] of the daemon `pid`, because of `why`.
fn not_stopped(pid: u32, why: &str) -> NetError {
    NetError::NotStopped {
        pid,
        why: why.to_string(),
    }
}

/// Linux: the daemon is held by a pidfd before it is checked, and the signal
/// goes to the one that is held.
#[cfg(target_os = "linux")]
mod system {
    use std::os::fd::OwnedFd;
    use std::os::unix::ffi::OsStrExt as _;
    use std::path::Path;
    use std::time::{Duration, Instant};

    use rustix::event::{poll, PollFd, PollFlags};
    use rustix::io::Errno;
    use rustix::process::{pidfd_open, pidfd_send_signal, Pid, PidfdFlags, Signal};

    use super::{not_stopped, Daemon, End, NetError, ENDS_WITHIN};
    use crate::owner::RUN_DIR;

    pub(super) fn end(daemon: Daemon, folder: &Path) -> Result<End, NetError> {
        let Some(pid) = i32::try_from(daemon.pid).ok().and_then(Pid::from_raw) else {
            return Ok(End::WasOver);
        };
        // Held from here on: the number may be given again, the process not.
        let held = match pidfd_open(pid, PidfdFlags::empty()) {
            Ok(held) => held,
            Err(Errno::SRCH) => return Ok(End::WasOver),
            Err(error) => return Err(std::io::Error::from(error).into()),
        };
        if !is_the_proxy(daemon, folder)? {
            return Ok(End::WasOver);
        }
        for (signal, within) in [Signal::TERM, Signal::KILL].into_iter().zip(ENDS_WITHIN) {
            match pidfd_send_signal(&held, signal) {
                Ok(()) => {}
                Err(Errno::SRCH) => return Ok(End::Stopped),
                Err(error) => {
                    let why = std::io::Error::from(error).to_string();
                    return Err(not_stopped(daemon.pid, &why));
                }
            }
            if ends(&held, within)? {
                return Ok(End::Stopped);
            }
        }
        Err(not_stopped(daemon.pid, "it did not end after SIGKILL"))
    }

    /// Whether the process with the pid of `daemon` is that daemon: it
    /// started then, and its own environment names the run.
    fn is_the_proxy(daemon: Daemon, folder: &Path) -> Result<bool, NetError> {
        let now = Daemon::that_runs(daemon.pid);
        if now.start.is_none() || now != daemon {
            return Ok(false);
        }
        let environment = match std::fs::read(format!("/proc/{}/environ", daemon.pid)) {
            Ok(environment) => environment,
            Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
                return Err(not_stopped(daemon.pid, "its environment can not be read"))
            }
            Err(_) => return Ok(false),
        };
        let mut named = format!("{RUN_DIR}=").into_bytes();
        named.extend_from_slice(folder.as_os_str().as_bytes());
        Ok(environment
            .split(|byte| *byte == 0)
            .any(|entry| entry == named))
    }

    /// Whether the held process ends within `within`.
    fn ends(held: &OwnedFd, within: Duration) -> Result<bool, NetError> {
        let begun = Instant::now();
        loop {
            let left = within.saturating_sub(begun.elapsed());
            let timeout = left.try_into().map_err(std::io::Error::other)?;
            // A pidfd can be read once its process ended.
            match poll(&mut [PollFd::new(held, PollFlags::IN)], Some(&timeout)) {
                Ok(ready) => return Ok(ready > 0),
                Err(Errno::INTR) => {}
                Err(error) => return Err(std::io::Error::from(error).into()),
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use std::process::{Child, Command};

        use super::*;

        fn sleeper(folder: Option<&Path>) -> (Child, Daemon) {
            let mut command = Command::new("sleep");
            command.arg("60").env_remove(RUN_DIR);
            if let Some(folder) = folder {
                command.env(RUN_DIR, folder);
            }
            let child = command.spawn().unwrap();
            // sleep: the child execs a moment later.
            std::thread::sleep(Duration::from_millis(200));
            let daemon = Daemon::that_runs(child.id());
            (child, daemon)
        }

        /// Whether `child` ended by now. It is ended after that.
        fn ended(mut child: Child) -> bool {
            let ended = child.try_wait().unwrap().is_some();
            child.kill().unwrap();
            child.wait().unwrap();
            ended
        }

        #[test]
        fn only_the_daemon_that_started_then_and_names_the_run_is_ended() {
            let (ours, another) = (Path::new("/tmp/run-ab"), Path::new("/tmp/run-abc"));
            for (named, later, want) in [
                (Some(ours), 0, true),
                (Some(ours), 1, false),
                (Some(another), 0, false),
                (None, 0, false),
            ] {
                let (child, mut daemon) = sleeper(named);
                daemon.start = daemon.start.map(|start| start - later);

                let said = end(daemon, ours).unwrap();

                assert_eq!(ended(child), want, "{named:?} {later}");
                let wanted = if want { End::Stopped } else { End::WasOver };
                assert_eq!(said, wanted, "{named:?} {later}");
            }
        }

        /// A program that may not be read may be the proxy or another one: it
        /// gets no signal, and the stop does not say that it is done.
        #[test]
        fn a_process_that_hides_its_environment_does_not_tell() {
            const HIDES: &str = "import ctypes, time\n\
                ctypes.CDLL(None).prctl(4, 0)\n\
                print('hidden', flush=True)\n\
                time.sleep(60)";
            let mut child = Command::new("python3")
                .args(["-c", HIDES])
                .stdout(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            let mut line = String::new();
            let output = child.stdout.take().unwrap();
            std::io::BufRead::read_line(&mut std::io::BufReader::new(output), &mut line).unwrap();
            let daemon = Daemon::that_runs(child.id());

            let said = end(daemon, Path::new("/tmp/run-ab"));

            assert!(!ended(child), "it was signalled");
            assert!(matches!(said, Err(NetError::NotStopped { .. })), "{said:?}");
        }

        #[test]
        fn a_daemon_that_is_gone_was_over() {
            let (child, daemon) = sleeper(Some(Path::new("/tmp/run-ab")));
            ended(child);
            assert_eq!(end(daemon, Path::new("/tmp/run-ab")).unwrap(), End::WasOver);
            let unknown = Daemon {
                start: None,
                ..daemon
            };
            assert_eq!(end(unknown, Path::new("/")).unwrap(), End::WasOver);
        }

        #[test]
        fn a_process_that_runs_on_did_not_end() {
            let (child, daemon) = sleeper(None);
            let pid = Pid::from_raw(i32::try_from(daemon.pid).unwrap()).unwrap();
            let held = pidfd_open(pid, PidfdFlags::empty()).unwrap();

            let begun = Instant::now();
            assert!(!ends(&held, Duration::from_millis(100)).unwrap());
            assert!(begun.elapsed() >= Duration::from_millis(100));
            ended(child);
            assert!(ends(&held, Duration::from_secs(5)).unwrap());
        }
    }
}

/// Another Unix. Linux compiles it for the tests.
#[cfg(all(unix, any(test, not(target_os = "linux"))))]
mod other_unix;
#[cfg(all(unix, not(target_os = "linux")))]
use other_unix as system;

#[cfg(not(unix))]
#[path = "ending/not_unix.rs"]
mod system;

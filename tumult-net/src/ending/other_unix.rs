//! A Unix without a hold on a process: `ps` tells the proxy by its name.

use std::path::Path;
use std::time::{Duration, Instant};

use rustix::process::{kill_process, Pid, Signal};

use super::{not_stopped, Daemon, End, NetError, ENDS_WITHIN};
use crate::actions::ps_shows_proxyd;

/// Whether `ps` shows the proxy. A `ps` that does not run tells nothing.
fn shows(pid: u32) -> Result<bool, NetError> {
    ps_shows_proxyd(pid).map_err(|error| not_stopped(pid, &format!("ps does not run: {error}")))
}

pub(super) fn end(daemon: Daemon, _folder: &Path) -> Result<End, NetError> {
    let Some(pid) = i32::try_from(daemon.pid).ok().and_then(Pid::from_raw) else {
        return Ok(End::WasOver);
    };
    if !shows(daemon.pid)? {
        return Ok(End::WasOver);
    }
    for (signal, within) in [Signal::TERM, Signal::KILL].into_iter().zip(ENDS_WITHIN) {
        if let Err(error) = kill_process(pid, signal) {
            let why = std::io::Error::from(error).to_string();
            return Err(not_stopped(daemon.pid, &why));
        }
        let begun = Instant::now();
        loop {
            if !shows(daemon.pid)? {
                return Ok(End::Stopped);
            }
            if begun.elapsed() >= within {
                break;
            }
            // sleep: an ended process is gone a moment later.
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    Err(not_stopped(daemon.pid, "it did not end after SIGKILL"))
}

#[cfg(test)]
mod tests {
    use std::os::unix::process::CommandExt as _;
    use std::process::{Child, Command};

    use super::*;

    /// `program` under the name `name`, once `ps` shows it.
    fn named(name: &str, program: &str, arguments: &[&str]) -> (Child, Daemon) {
        let child = Command::new(program)
            .arg0(name)
            .args(arguments)
            .spawn()
            .unwrap();
        // sleep: the child execs a moment later.
        std::thread::sleep(Duration::from_millis(300));
        let daemon = Daemon {
            pid: child.id(),
            start: None,
        };
        (child, daemon)
    }

    /// Whether `child` ended by now. It is ended after that.
    fn ended(mut child: Child) -> bool {
        let ended = child.try_wait().unwrap().is_some();
        let _ = child.kill();
        child.wait().unwrap();
        ended
    }

    #[test]
    fn only_a_process_with_the_name_of_the_proxy_is_ended() {
        for (name, want) in [("tumult-net-proxyd", true), ("sleep", false)] {
            let (child, daemon) = named(name, "sleep", &["60"]);

            let said = end(daemon, Path::new("/nowhere")).unwrap();

            assert_eq!(ended(child), want, "{name}");
            let wanted = if want { End::Stopped } else { End::WasOver };
            assert_eq!(said, wanted, "{name}");
        }
    }

    #[test]
    fn a_proxy_that_takes_no_sigterm_gets_sigkill_after_a_while() {
        // A shell keeps the name it is given. The python3 of macOS may start
        // itself again under its own.
        let ignores = "trap '' TERM; while :; do sleep 1; done";
        let (child, daemon) = named("tumult-net-proxyd", "/bin/sh", &["-c", ignores]);
        let begun = Instant::now();

        let said = end(daemon, Path::new("/nowhere")).unwrap();

        assert!(ended(child));
        assert_eq!(said, End::Stopped);
        assert!(begun.elapsed() >= ENDS_WITHIN[0]);
    }
}

//! The interrupt signal for tests whose stand-in program traps it.

/// Lets the programs this process starts take an interrupt (`SIGINT`).
///
/// A shell that starts a job with `&` starts it with `SIGINT` ignored. The
/// test binary of such a job hands that on to each program it starts, and a
/// `sh` script that starts with a signal ignored cannot trap it: a stand-in
/// that has to print its result on `SIGINT` never does. A test with such a
/// stand-in calls this before it starts the program.
///
/// It changes nothing when `SIGINT` is not ignored.
///
/// # Panics
///
/// When the system refuses to read or set the signal.
pub fn take_interrupts() {
    // SAFETY: `signal` only sets what `SIGINT` does in this process. A
    // handler that somebody set is put back at once.
    unsafe {
        let before = libc::signal(libc::SIGINT, libc::SIG_DFL);
        assert_ne!(before, libc::SIG_ERR, "read what SIGINT does");
        if before != libc::SIG_IGN && before != libc::SIG_DFL {
            assert_ne!(libc::signal(libc::SIGINT, before), libc::SIG_ERR);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::process::{Command, Stdio};

    use super::*;

    /// What a script says that traps `SIGINT` and then sends it to itself.
    fn said_on_an_interrupt() -> String {
        let mut script = Command::new("/bin/sh");
        script
            .args([
                "-c",
                "trap 'echo trapped; exit 0' INT; kill -INT $$; echo ignored",
            ])
            .stdout(Stdio::piped());
        let output = tumult_spawn::alone(|| script.spawn())
            .and_then(std::process::Child::wait_with_output)
            .unwrap();
        String::from_utf8(output.stdout).unwrap()
    }

    #[test]
    fn a_script_of_a_background_job_can_trap_an_interrupt_again() {
        // SAFETY: what a shell does to a job it starts with `&`.
        unsafe { libc::signal(libc::SIGINT, libc::SIG_IGN) };
        let before = said_on_an_interrupt();

        take_interrupts();

        assert_eq!(before, "ignored\n");
        assert_eq!(said_on_an_interrupt(), "trapped\n");
    }
}

//! What a run left, on a system other than Linux: no `/proc` shows the
//! processes, and there is no hold on one, so Tumult signals nobody.

use std::path::{Path, PathBuf};

use tumult_core::runner::{NotEnded, PidPlace, RunTraces};

use super::{not_known, Reader};

/// No clock of start times to compare with.
#[cfg(not(target_os = "linux"))]
pub(crate) fn now() -> Option<u64> {
    None
}

/// Other systems have no `/proc` to ask.
#[cfg(not(target_os = "linux"))]
pub(super) fn pid_place() -> Option<PidPlace> {
    None
}

/// Without `/proc` and a hold on a process, Tumult signals nobody. A claimed
/// session whose leader and whose group are gone is over; for any other,
/// nothing tells.
pub(super) fn end_from(
    traces: &RunTraces,
    _now: Option<&PidPlace>,
    _reader: Reader,
    _own: Option<&std::collections::BTreeSet<i32>>,
) -> Result<(), NotEnded> {
    if !traces.folder.is_dir() {
        return Err(not_known("the private folder of the run is gone"));
    }
    if claimed_pids(&traces.folder).into_iter().any(is_there) {
        return Err(not_known(
            "a step of the run claimed a session that may run",
        ));
    }
    Ok(())
}

/// The pids that name a claim in the private folder `folder`.
fn claimed_pids(folder: &Path) -> Vec<i32> {
    let names = |folder: PathBuf| std::fs::read_dir(folder).into_iter().flatten().flatten();
    names(folder.to_path_buf())
        .flat_map(|part| names(part.path().join("run/sessions")))
        .filter_map(|claim| claim.file_name().to_str()?.parse::<i32>().ok())
        .filter(|pid| *pid > 1)
        .collect()
}

/// Whether a process or a group may have the number `pid`: also one that
/// this user may not signal. Signal 0 only asks.
#[cfg(unix)]
fn is_there(pid: i32) -> bool {
    [pid, -pid].into_iter().any(|target| {
        // SAFETY: signal 0 is sent to nobody.
        let asked = unsafe { libc::kill(target, 0) };
        may_be_there(asked, std::io::Error::last_os_error().raw_os_error())
    })
}

/// What `asked`, the answer to signal 0, and its `error` tell: only "no such
/// process" says that nothing is there.
#[cfg(unix)]
fn may_be_there(asked: i32, error: Option<i32>) -> bool {
    asked == 0 || error != Some(libc::ESRCH)
}

#[cfg(not(unix))]
fn is_there(_pid: i32) -> bool {
    true
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn said(folder: &Path) -> Result<(), NotEnded> {
        let traces = super::super::traces_of(folder, None, None);
        end_from(&traces, None, Reader::Caller, None)
    }

    #[test]
    fn only_the_answer_that_there_is_no_such_process_says_that_it_is_gone() {
        // After a success the error is one of an older call.
        assert!(may_be_there(0, Some(libc::ESRCH)));
        assert!(may_be_there(-1, Some(libc::EPERM)));
        assert!(!may_be_there(-1, Some(libc::ESRCH)));
    }

    #[test]
    fn a_group_is_there_after_its_leader_ended() {
        use std::os::unix::process::CommandExt as _;
        let mut leader = std::process::Command::new("sh")
            .args(["-c", "sleep 60 >/dev/null 2>&1 &"])
            .process_group(0)
            .spawn()
            .unwrap();
        leader.wait().unwrap();
        let group = i32::try_from(leader.id()).unwrap();

        let there = is_there(group);
        // SAFETY: the group is the one this test made, and its `sleep` keeps
        // the number from being given again.
        unsafe { libc::kill(-group, libc::SIGKILL) };

        assert!(there);
    }

    #[test]
    fn a_claimed_session_that_may_run_is_not_signalled_and_nothing_tells() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(said(folder.path()), Ok(()), "no claim");
        let claims = folder.path().join("0/run/sessions");
        std::fs::create_dir_all(&claims).unwrap();
        let mut leader = std::process::Command::new("sleep")
            .arg("60")
            .spawn()
            .unwrap();
        std::fs::write(claims.join(leader.id().to_string()), "").unwrap();
        // Pid 1 is there, belongs to another user, and is no claim.
        std::fs::write(claims.join("1"), "").unwrap();

        let while_it_runs = said(folder.path());
        let signalled = leader.try_wait().unwrap().is_some();
        leader.kill().unwrap();
        leader.wait().unwrap();

        assert!(matches!(while_it_runs, Err(NotEnded::Unknown(_))));
        assert!(!signalled);
        assert_eq!(said(folder.path()), Ok(()), "its session is over");
        assert!(is_there(1), "a process of another user is there");
        folder.close().unwrap();
        assert!(matches!(
            said(Path::new("/no/such/folder")),
            Err(NotEnded::Unknown(_))
        ));
    }
}

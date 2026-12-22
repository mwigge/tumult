//! What a run of an earlier process of the service left on this host.
//!
//! The end of a run ends the sessions its scripts claimed
//! ([`crate::sessions`]). A service that crashed did not come to that end,
//! so the next one does it: the service stores the private folder of each
//! run, and where its pids count ([`RunTraces`]), before the first step.
//!
//! The rules of the sessions stay: a session gets a signal only by its
//! claim, in a folder that is still private to this user, and only on the
//! same boot and in the same pid space, as a pid means another process
//! elsewhere. Then Tumult looks for what is left: a claimed session that
//! still has a process, and every process whose environment names the
//! private folder. Its name is random and each script step gets it
//! (`TUMULT_RUN_DIR`), and a process inherits its environment, so such a
//! process comes from the run. It gets no signal: Tumult says that it runs.

use std::path::Path;

use tumult_core::runner::{NotEnded, PidPlace, RunTraces};

use crate::sessions::claims_in;

/// How long the processes of a run have to end.
#[cfg(target_os = "linux")]
const END_WITHIN: std::time::Duration = std::time::Duration::from_secs(5);

/// The pause between two looks at the processes of a run.
#[cfg(target_os = "linux")]
const LOOK_AGAIN: std::time::Duration = std::time::Duration::from_millis(50);

/// What the caller is told when a process of the run is still there.
const STILL_RUNS: &str = "a process that a step of the run started still runs on the host of the \
     service; the log of the service names it";

/// What the caller is told when nothing shows whether one is.
const NOT_KNOWN: &str = "the service can not tell whether a process that a step of the run \
     started still runs on its host; the log of the service says why";

/// The traces of a run whose private folder is `folder`, and whose steps
/// have their `HOME` in `home`.
pub(crate) fn traces_of(folder: &Path, home: Option<std::path::PathBuf>) -> RunTraces {
    RunTraces {
        folder: folder.to_path_buf(),
        home,
        pids: pid_place(),
    }
}

/// The boot and the pid space of this process.
#[cfg(target_os = "linux")]
fn pid_place() -> Option<PidPlace> {
    use std::os::unix::fs::MetadataExt as _;
    /// The inode of the pid space of a Linux host itself: the kernel gives
    /// it this fixed number.
    const HOST_PIDS: u64 = 0xEFFF_FFFC;
    let boot = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?;
    let space = std::fs::metadata("/proc/self/ns/pid").ok()?;
    Some(PidPlace {
        boot: boot.trim().to_string(),
        init_start: crate::sessions::start_of(1),
        container: space.ino() != HOST_PIDS,
    })
}

/// Other systems have no `/proc` to ask.
#[cfg(not(target_os = "linux"))]
fn pid_place() -> Option<PidPlace> {
    None
}

/// End what the run with `traces` left on this host.
///
/// # Errors
///
/// [`STILL_RUNS`] or [`NOT_KNOWN`]; the log of the service says more.
pub(crate) fn end(traces: &RunTraces) -> Result<(), NotEnded> {
    end_from(traces, pid_place().as_ref())
}

/// Where the run ran, as seen from here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
enum Ran {
    /// On this boot and in this pid space.
    Here,
    /// In a boot or a container that ended, and its processes with it.
    Gone,
    /// Nothing tells, or its processes can not be seen from here.
    Unknown,
}

/// Where a run whose pids counted in `then` ran, seen from `now`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn ran(then: Option<&PidPlace>, now: Option<&PidPlace>) -> Ran {
    let (Some(then), Some(now)) = (then, now) else {
        return Ran::Unknown;
    };
    if then.boot != now.boot {
        return Ran::Gone;
    }
    if then == now {
        return Ran::Here;
    }
    // Another pid space on the same boot. The images of Tumult end their
    // container with the service, and the processes of the container with
    // it. A run on the host itself did not end so.
    if then.container {
        Ran::Gone
    } else {
        Ran::Unknown
    }
}

#[cfg(target_os = "linux")]
fn end_from(traces: &RunTraces, now: Option<&PidPlace>) -> Result<(), NotEnded> {
    let ran = ran(traces.pids.as_ref(), now);
    if ran == Ran::Unknown {
        return Err(not_known("the run ran where this service sees no process"));
    }
    let folder = (ran == Ran::Here && is_private(&traces.folder)).then_some(&traces.folder);
    let begun = std::time::Instant::now();
    loop {
        if let Some(folder) = folder {
            for sessions in claims_in(folder) {
                crate::sessions::end_sessions(&sessions, folder);
            }
        }
        let left = still_there(traces, folder.is_some())?;
        if left.is_empty() {
            return Ok(());
        }
        if begun.elapsed() >= END_WITHIN {
            tracing::error!(
                name: "run.left_behind.still_runs",
                target: tumult_core::tool_policy::SERVICE_ONLY,
                { processes = ?left, folder = %traces.folder.display() },
                "processes a run of an earlier service process started still run; end them, then \
                 retry its rollback"
            );
            return Err(NotEnded::StillRuns(STILL_RUNS.to_string()));
        }
        // sleep: an ended process is gone a moment later; no event says when.
        std::thread::sleep(LOOK_AGAIN);
    }
}

/// Without `/proc` only the folder of the run tells: no claim in it, no
/// session left.
#[cfg(not(target_os = "linux"))]
fn end_from(traces: &RunTraces, _now: Option<&PidPlace>) -> Result<(), NotEnded> {
    if !traces.folder.is_dir() {
        return Err(not_known("the private folder of the run is gone"));
    }
    let claimed = claims_in(&traces.folder)
        .iter()
        .any(|sessions| std::fs::read_dir(sessions).is_ok_and(|mut found| found.next().is_some()));
    if claimed {
        return Err(not_known("a step of the run claimed a session"));
    }
    Ok(())
}

/// [`NOT_KNOWN`], with `why` in the log of the service.
fn not_known(why: &str) -> NotEnded {
    tracing::error!(
        name: "run.left_behind.not_known",
        target: tumult_core::tool_policy::SERVICE_ONLY,
        { reason = %why },
        "nothing tells whether a process of a run of an earlier service process still runs"
    );
    NotEnded::Unknown(NOT_KNOWN.to_string())
}

/// Whether `folder` is still the private folder that Tumult made: a folder,
/// no link, that only this user may use. A claim in any other is not one of
/// the run.
#[cfg(target_os = "linux")]
fn is_private(folder: &Path) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    // SAFETY: geteuid takes nothing and can not fail.
    let own = unsafe { libc::geteuid() };
    std::fs::symlink_metadata(folder)
        .is_ok_and(|found| found.is_dir() && found.uid() == own && found.mode() & 0o777 == 0o700)
}

/// The pids of the processes that the run of `traces` left: those whose
/// environment names one of its folders and, when `claims` count, the
/// groups of its claimed sessions.
///
/// # Errors
///
/// [`NOT_KNOWN`], when `/proc` can not be listed.
#[cfg(target_os = "linux")]
fn still_there(
    traces: &RunTraces,
    claims: bool,
) -> Result<std::collections::BTreeSet<i32>, NotEnded> {
    let folders: Vec<&Path> = std::iter::once(&traces.folder)
        .chain(&traces.home)
        .map(std::path::PathBuf::as_path)
        .collect();
    let entries =
        std::fs::read_dir("/proc").map_err(|error| not_known(&format!("/proc: {error}")))?;
    let mut left: std::collections::BTreeSet<i32> = entries
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse::<i32>().ok())
        .filter(|pid| folders.iter().any(|folder| names_the_folder(*pid, folder)))
        .collect();
    if claims {
        for sessions in claims_in(&traces.folder) {
            left.extend(crate::sessions::groups_left(&sessions));
        }
    }
    Ok(left)
}

/// Whether the environment of the process `pid` names a path in `folder`.
/// The environment of a process of another user, and of a zombie, can not
/// be read: neither is a step of this service.
#[cfg(target_os = "linux")]
fn names_the_folder(pid: i32, folder: &Path) -> bool {
    let Ok(environment) = std::fs::read(format!("/proc/{pid}/environ")) else {
        return false;
    };
    let mut inside = folder.as_os_str().as_encoded_bytes().to_vec();
    inside.push(b'/');
    environment
        .windows(inside.len())
        .any(|window| window == inside)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(boot: &str, init_start: u64, container: bool) -> PidPlace {
        PidPlace {
            boot: boot.into(),
            init_start: Some(init_start),
            container,
        }
    }

    #[test]
    fn a_run_is_here_only_on_the_same_boot_and_in_the_same_pid_space() {
        let host = place("one", 1, false);
        let container = place("one", 700, true);
        for (then, now, want) in [
            (Some(&host), Some(&host), Ran::Here),
            (Some(&container), Some(&container), Ran::Here),
            (Some(&host), Some(&place("two", 1, false)), Ran::Gone),
            (Some(&container), Some(&place("one", 900, true)), Ran::Gone),
            (Some(&container), Some(&host), Ran::Gone),
            (Some(&host), Some(&container), Ran::Unknown),
            (None, Some(&host), Ran::Unknown),
            (Some(&host), None, Ran::Unknown),
        ] {
            assert_eq!(ran(then, now), want, "{then:?} {now:?}");
        }
    }

    /// A folder that only this user may use, as the one of a run.
    #[cfg(target_os = "linux")]
    fn private_folder() -> tempfile::TempDir {
        tempfile::Builder::new()
            .permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700))
            .tempdir()
            .expect("a private folder")
    }

    /// A process in a session of its own, claimed in the private folder of
    /// a run with its true start time. `named` puts the folder in its
    /// environment, as a step does.
    #[cfg(target_os = "linux")]
    struct Left {
        folder: tempfile::TempDir,
        process: std::process::Child,
    }

    #[cfg(target_os = "linux")]
    impl Left {
        fn new(named: bool) -> Self {
            let folder = private_folder();
            let mut command = std::process::Command::new("setsid");
            command.args(["sleep", "60"]);
            if named {
                command.env("TUMULT_RUN_DIR", folder.path().join("0/run"));
            }
            let process = command.spawn().expect("a process");
            // sleep: setsid execs sleep, which then leads its session.
            std::thread::sleep(std::time::Duration::from_millis(200));
            let pid = i32::try_from(process.id()).expect("a pid");
            let sessions = folder.path().join("0/run/sessions");
            std::fs::create_dir_all(&sessions).expect("the claims");
            let start = crate::sessions::start_of(pid).expect("a start time");
            std::fs::write(sessions.join(pid.to_string()), format!("{start}\n")).expect("a claim");
            Self { folder, process }
        }

        fn traces(&self) -> RunTraces {
            traces_of(self.folder.path(), None)
        }

        /// Whether the process ended by now. It is ended after that.
        fn ended(&mut self) -> bool {
            let ended = self.process.try_wait().expect("ask").is_some();
            let _ = self.process.kill();
            let _ = self.process.wait();
            ended
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_claimed_session_is_ended_from_the_traces_of_its_run() {
        let mut left = Left::new(false);

        let said = end(&left.traces());

        assert!(left.ended(), "the session still runs");
        assert_eq!(said, Ok(()));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_claim_of_another_boot_or_pid_space_is_not_signalled() {
        let here = pid_place().expect("the place of this test");
        let another_boot = PidPlace {
            boot: "another".into(),
            ..here.clone()
        };
        let a_container = PidPlace {
            init_start: Some(u64::MAX),
            container: true,
            ..here.clone()
        };
        for pids in [another_boot, a_container] {
            let mut left = Left::new(false);

            let said = end(&RunTraces {
                pids: Some(pids.clone()),
                ..left.traces()
            });

            assert!(!left.ended(), "{pids:?}");
            assert_eq!(said, Ok(()), "{pids:?}");
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_run_whose_pids_can_not_be_seen_is_not_known_to_have_ended() {
        let mut left = Left::new(false);

        let said = end(&RunTraces {
            pids: None,
            ..left.traces()
        });

        assert!(!left.ended());
        assert_eq!(said, Err(NotEnded::Unknown(NOT_KNOWN.to_string())));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_claim_in_a_folder_others_may_use_is_not_signalled_and_what_it_names_is_found() {
        use std::os::unix::fs::PermissionsExt as _;
        let mut left = Left::new(true);
        let open = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(left.folder.path(), open).expect("a mode");

        let said = end(&left.traces());

        assert!(!left.ended(), "a claim of nobody was signalled");
        assert_eq!(said, Err(NotEnded::StillRuns(STILL_RUNS.to_string())));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_run_without_its_folder_and_without_a_process_left_nothing() {
        let folder = tempfile::tempdir().expect("a folder");
        let traces = traces_of(folder.path(), None);
        folder.close().expect("the folder goes");

        assert_eq!(end(&traces), Ok(()));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_link_to_a_private_folder_is_not_the_folder_of_the_run() {
        let folder = private_folder();
        let link = folder.path().join("link");
        std::os::unix::fs::symlink(folder.path(), &link).expect("a link");

        assert!(is_private(folder.path()));
        assert!(!is_private(&link));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_process_that_ends_by_itself_in_a_moment_leaves_nothing() {
        let folder = private_folder();
        let mut process = std::process::Command::new("sleep")
            .arg("1")
            .env("TUMULT_RUN_DIR", folder.path().join("0/run"))
            .spawn()
            .expect("a process that names the folder");

        let said = end(&traces_of(folder.path(), None));

        let ended = process.try_wait().expect("ask").is_some();
        let _ = process.kill();
        let _ = process.wait();
        assert_eq!(said, Ok(()));
        assert!(ended, "the process still ran");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_place_of_the_pids_is_the_boot_the_process_one_and_the_host_or_a_container() {
        let place = pid_place().expect("the place of this test");

        let boot = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").expect("a boot id");
        assert_eq!(place.boot, boot.trim());
        assert_eq!(place.init_start, crate::sessions::start_of(1));
        let space = std::fs::read_link("/proc/self/ns/pid").expect("the pid space");
        assert_eq!(
            place.container,
            space != Path::new("pid:[4026531836]"),
            "{space:?}"
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_groups_a_claim_still_has_are_those_of_its_own_session_only() {
        let mut left = Left::new(false);
        let pid = i32::try_from(left.process.id()).expect("a pid");
        let sessions = left.folder.path().join("0/run/sessions");

        let claimed = crate::sessions::groups_left(&sessions);
        // The pid as a later process that got it: another start time.
        std::fs::write(sessions.join(pid.to_string()), "1\n").expect("a claim");
        let given_again = crate::sessions::groups_left(&sessions);

        assert!(!left.ended(), "a look is no signal");
        assert_eq!(claimed, std::collections::BTreeSet::from([pid]));
        assert!(given_again.is_empty(), "{given_again:?}");
    }

    /// A `process` step has no folder of claims. The folder of its `HOME`
    /// shows that it comes from the run.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_process_step_that_still_runs_is_found_by_the_folder_of_its_home() {
        let folder = private_folder();
        let home = private_folder();
        let mut process = std::process::Command::new("sleep")
            .arg("60")
            .env("HOME", home.path().join("home"))
            .spawn()
            .expect("a process step");

        let said = end(&traces_of(folder.path(), Some(home.path().to_path_buf())));

        let ended = process.try_wait().expect("ask").is_some();
        let _ = process.kill();
        let _ = process.wait();
        assert!(!ended, "a process without a claim was signalled");
        assert_eq!(said, Err(NotEnded::StillRuns(STILL_RUNS.to_string())));
    }
}

//! Ending what a run left on this host, and saying what is still there.
//!
//! Every end of a run comes here, and so does the next start of a service
//! that crashed: the service stores the folders of each run, and where its
//! pids count ([`RunTraces`]), before the first step. [`crate::reach`] says
//! whom Tumult may signal; this file says when a run left nothing.
//!
//! "Can not tell" is never "gone". One thing can not be seen: a process that
//! empties its own environment and is in no claimed session.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use tumult_core::runner::{NotEnded, PidPlace, RunTraces};

// Compiled for the tests on Linux too.
#[cfg(any(test, not(target_os = "linux")))]
mod elsewhere;
#[cfg(not(target_os = "linux"))]
pub(crate) use elsewhere::now;
#[cfg(not(target_os = "linux"))]
use elsewhere::{end_from, pid_place};

/// How long the processes of a run have to end.
#[cfg(target_os = "linux")]
const END_WITHIN: std::time::Duration = std::time::Duration::from_secs(5);

/// The pause between two looks at the processes of a run.
#[cfg(target_os = "linux")]
const LOOK_AGAIN: std::time::Duration = std::time::Duration::from_millis(50);

/// What the caller of a service is told when a process of the run is there.
#[cfg(target_os = "linux")]
const STILL_RUNS: &str = "a process that a step of the run started still runs on the host of the \
     service; the log of the service names it";

/// What the caller of a service is told when nothing shows whether one is.
const NOT_KNOWN: &str = "the service can not tell whether a process that a step of the run \
     started still runs on its host; the log of the service says why";

/// What the reader of an answer may learn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) enum Reader {
    /// The user of the CLI: the pid and the program of a process.
    User,
    /// A caller of a service: neither. The log of the service has both.
    Caller,
}

/// When this process looks: in clock ticks since boot, as the start time of
/// a process.
#[cfg(target_os = "linux")]
pub(crate) fn now() -> Option<u64> {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `time` is a valid place for the answer.
    if unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &raw mut time) } != 0 {
        return None;
    }
    // SAFETY: sysconf takes a name and gives a number.
    let ticks = u64::try_from(unsafe { libc::sysconf(libc::_SC_CLK_TCK) }).ok()?;
    let seconds = u64::try_from(time.tv_sec).ok()?;
    let part = u64::try_from(time.tv_nsec).ok()? * ticks / 1_000_000_000;
    Some(seconds * ticks + part)
}

/// The traces of a run that began at `since`, whose private folder is
/// `folder` and whose steps have their `HOME` in `home`.
pub(crate) fn traces_of(folder: &Path, home: Option<PathBuf>, since: Option<u64>) -> RunTraces {
    RunTraces {
        folder: folder.to_path_buf(),
        home,
        since,
        open_claims: None,
        pids: pid_place(),
    }
}

/// The boot, the machine, the pid space and the control group of this process.
#[cfg(target_os = "linux")]
fn pid_place() -> Option<PidPlace> {
    use std::os::unix::fs::MetadataExt as _;
    /// The inode of the pid space of a Linux host itself: the kernel gives
    /// it this fixed number.
    const HOST_PIDS: u64 = 0xEFFF_FFFC;
    let boot = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?;
    let space = std::fs::metadata("/proc/self/ns/pid").ok()?;
    let machine = std::fs::read_to_string("/etc/machine-id").unwrap_or_default();
    Some(PidPlace {
        boot: boot.trim().to_string(),
        machine: Some(machine.trim().to_string()).filter(|id| !id.is_empty()),
        init_start: tumult_core::spawn::proc::start_of(1),
        space: Some(space.ino()),
        container: space.ino() != HOST_PIDS,
        ends_with_it: crate::init::ends_with_this_process(),
        control_group: crate::reach::control_group_of("self"),
    })
}

/// End what the run with `traces` left on this host, and say to `reader`
/// what is still there.
///
/// # Errors
///
/// Something is, or nothing tells; the log says more.
pub(crate) fn end(traces: &RunTraces, reader: Reader) -> Result<(), NotEnded> {
    end_from(traces, pid_place().as_ref(), reader, None)
}

/// [`end`] for the run that this process runs itself. `stuck` are the programs
/// of its steps that did not end when they were told to.
///
/// # Errors
///
/// As [`end`].
pub(crate) fn end_own(
    traces: &RunTraces,
    reader: Reader,
    stuck: &BTreeSet<i32>,
) -> Result<(), NotEnded> {
    end_from(traces, traces.pids.as_ref(), reader, Some(stuck))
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
        // Another machine that has the lake of this one now, on a shared disk,
        // has another boot too. The first one may be up.
        let another = matches!((&then.machine, &now.machine), (Some(a), Some(b)) if a != b);
        return if another { Ran::Unknown } else { Ran::Gone };
    }
    let same_one = then.init_start == now.init_start;
    if same_one && then.space == now.space && then.container == now.container {
        return Ran::Here;
    }
    // Another pid space on the same boot. A pid space ends with its process
    // 1, and every process in it. When that one ended with the service, it
    // ended: a service starts only once the one before it is gone. A process
    // 1 that can not be read may still be the same.
    let read = then.init_start.is_some() && now.init_start.is_some();
    if then.container && then.ends_with_it && read {
        return Ran::Gone;
    }
    Ran::Unknown
}

#[cfg(target_os = "linux")]
fn end_from(
    traces: &RunTraces,
    now: Option<&PidPlace>,
    reader: Reader,
    own: Option<&BTreeSet<i32>>,
) -> Result<(), NotEnded> {
    let here = match ran(traces.pids.as_ref(), now) {
        Ran::Unknown => return Err(not_known("the run ran where no process of it can be seen")),
        ran => ran == Ran::Here,
    };
    let known = crate::kept::is_of_a_run(&traces.folder);
    let sought = crate::reach::Sought {
        folder: Some(&traces.folder),
        claims: here && known,
        home: traces.home.as_deref(),
        since: traces.since.filter(|_| here),
        group: traces
            .pids
            .as_ref()
            .and_then(|place| place.control_group.as_deref()),
        own: own.is_some(),
        stuck: own,
    };
    let mut look = clean_twice(|| crate::reach::end_and_look(sought), END_WITHIN)
        .map_err(|error| not_known(&format!("/proc: {error}")))?;
    // Nothing tells a claim that its script removed at its end from one that a
    // cleaner took, so of a run that waits each one that is gone counts.
    let counted = traces.open_claims.filter(|_| here).unwrap_or(0);
    if crate::kept::count_claims(&traces.folder) < counted {
        look.odd = look.odd.or(Some("claims of the run are gone"));
    }
    if here && !known {
        look.odd = look.odd.or(Some("its folder is no folder of a run here"));
    }
    if look.is_clean() {
        return Ok(());
    }
    Err(told(&look, traces, reader))
}

/// Look until two looks in a row found nothing, or until something is left
/// after `within`. One clean look does not tell: a process that starts another
/// and ends can be between the two pids that a look lists.
#[cfg(target_os = "linux")]
fn clean_twice(
    mut look: impl FnMut() -> std::io::Result<crate::reach::Look>,
    within: std::time::Duration,
) -> std::io::Result<crate::reach::Look> {
    let begun = std::time::Instant::now();
    let mut clean_before = false;
    loop {
        let seen = look()?;
        let clean = seen.is_clean();
        let only_odd = seen.named.is_empty() && seen.unclear.is_empty() && !clean;
        let over = !clean && begun.elapsed() >= within;
        if (clean && clean_before) || only_odd || over {
            return Ok(seen);
        }
        clean_before = clean;
        // sleep: an ended process is gone a moment later; no event says when.
        std::thread::sleep(LOOK_AGAIN);
    }
}

/// What `reader` is told of `look`. The log gets the pids and the programs.
#[cfg(target_os = "linux")]
fn told(look: &crate::reach::Look, traces: &RunTraces, reader: Reader) -> NotEnded {
    let listed = |pids: &std::collections::BTreeSet<i32>| -> String {
        let named: Vec<String> = pids
            .iter()
            .map(|pid| format!("{pid} ({})", crate::reach::program_of(*pid)))
            .collect();
        named.join(", ")
    };
    let (named, unclear) = (listed(&look.named), listed(&look.unclear));
    tracing::error!(
        name: "run.left_behind",
        target: tumult_core::tool_policy::SERVICE_ONLY,
        {
            processes = %named,
            unclear = %unclear,
            reason = look.odd,
            folder = %traces.folder.display()
        },
        "a run may have left processes: those that name its folder still run; the unclear ones \
         may come from it; end them, then retry its rollback"
    );
    if !look.named.is_empty() {
        return NotEnded::StillRuns(match reader {
            Reader::Caller => STILL_RUNS.into(),
            Reader::User => format!(
                "a step of the run started a process that still runs: {named}. End it, and undo \
                 its fault by hand"
            ),
        });
    }
    NotEnded::Unknown(match (reader, look.odd) {
        (Reader::Caller, _) => NOT_KNOWN.into(),
        (Reader::User, _) if !look.unclear.is_empty() => format!(
            "Tumult can not tell whether these processes come from the run: {unclear}. End those \
             that do, and undo their fault by hand"
        ),
        (Reader::User, odd) => format!(
            "Tumult can not tell whether a process of the run still runs: {}",
            odd.unwrap_or("nothing shows it")
        ),
    })
}

/// End the sessions that a run claimed in `folder`, when its executor goes
/// without a look at what it left: a run that failed to start its load, or
/// that panicked.
pub(crate) fn end_claims(folder: &Path) {
    #[cfg(target_os = "linux")]
    {
        let sought = crate::reach::Sought {
            folder: Some(folder),
            claims: true,
            home: None,
            since: None,
            group: None,
            own: true,
            stuck: None,
        };
        // A member may start another while it is ended.
        for _ in 0..3 {
            if crate::reach::end_and_look(sought).map_or(true, |look| look.named.is_empty()) {
                return;
            }
            // sleep: an ended process is gone a moment later.
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = folder;
}

/// The name of the program of the process `pid`, where the system shows it.
pub(crate) fn program_of(pid: i32) -> String {
    #[cfg(target_os = "linux")]
    return crate::reach::program_of(pid);
    #[cfg(not(target_os = "linux"))]
    {
        let _ = pid;
        "a program".into()
    }
}

/// Warn once, when a service starts, of a `/proc` that hides the processes of
/// other users (`hidepid`): a process that a step started as another user can
/// not be seen then, and no look can tell that it is left.
#[cfg(target_os = "linux")]
pub(crate) fn warn_of_hidden_processes() {
    let mounts = std::fs::read("/proc/self/mountinfo").unwrap_or_default();
    if !hides_processes(&String::from_utf8_lossy(&mounts)) {
        return;
    }
    tracing::warn!(
        name: "run.left_behind.proc_hides",
        target: tumult_core::tool_policy::SERVICE_ONLY,
        "/proc is mounted with hidepid: a process that a step starts as another user, as with \
         sudo, can not be seen after its run"
    );
}

/// Whether the last mount on `/proc` in `mountinfo` hides the processes of
/// other users.
#[cfg(target_os = "linux")]
fn hides_processes(mountinfo: &str) -> bool {
    mountinfo
        .lines()
        .rfind(|line| line.split(' ').nth(4) == Some("/proc"))
        .and_then(|line| line.rsplit(' ').next())
        .is_some_and(|options| {
            options
                .split(',')
                .filter_map(|option| option.strip_prefix("hidepid="))
                .any(|hidepid| !matches!(hidepid, "0" | "off"))
        })
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn warn_of_hidden_processes() {}

/// [`NOT_KNOWN`], with `why` in the log.
fn not_known(why: &str) -> NotEnded {
    tracing::error!(
        name: "run.left_behind.not_known",
        target: tumult_core::tool_policy::SERVICE_ONLY,
        { reason = %why },
        "nothing tells whether a process of a run still runs"
    );
    NotEnded::Unknown(NOT_KNOWN.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(boot: &str, init_start: u64, container: bool, ends_with_it: bool) -> PidPlace {
        PidPlace {
            boot: boot.into(),
            machine: None,
            init_start: Some(init_start),
            space: Some(5),
            container,
            ends_with_it,
            control_group: None,
        }
    }

    #[test]
    fn a_run_is_gone_only_with_its_boot_or_with_a_place_that_ended_with_the_service() {
        let host = place("one", 1, false, false);
        let container = place("one", 700, true, false);
        let ended_with_it = place("one", 700, true, true);
        let in_another_space = PidPlace {
            space: Some(6),
            ..ended_with_it.clone()
        };
        let unread = PidPlace {
            init_start: None,
            ..in_another_space.clone()
        };
        let on = |machine: &str, boot: &str| PidPlace {
            machine: Some(machine.into()),
            ..place(boot, 1, false, false)
        };
        let (first, rebooted, second) = (on("a", "one"), on("a", "two"), on("b", "two"));
        for (then, now, want) in [
            // Another boot id is of a reboot, or of another machine.
            (Some(&first), Some(&rebooted), Ran::Gone),
            (Some(&first), Some(&second), Ran::Unknown),
            (Some(&host), Some(&second), Ran::Gone),
            (
                Some(&first),
                Some(&place("two", 1, false, false)),
                Ran::Gone,
            ),
            (Some(&host), Some(&host), Ran::Here),
            (Some(&container), Some(&container), Ran::Here),
            (Some(&ended_with_it), Some(&container), Ran::Here),
            (Some(&host), Some(&place("two", 1, false, false)), Ran::Gone),
            (
                Some(&ended_with_it),
                Some(&place("one", 900, true, true)),
                Ran::Gone,
            ),
            (Some(&ended_with_it), Some(&host), Ran::Gone),
            // Two containers that started in the same moment.
            (Some(&ended_with_it), Some(&in_another_space), Ran::Gone),
            // Nothing shows whether process 1 is another one.
            (Some(&ended_with_it), Some(&unread), Ran::Unknown),
            (Some(&unread), Some(&ended_with_it), Ran::Unknown),
            // Its process 1 does not end with the service.
            (
                Some(&container),
                Some(&place("one", 900, true, false)),
                Ran::Unknown,
            ),
            (Some(&container), Some(&host), Ran::Unknown),
            (Some(&host), Some(&container), Ran::Unknown),
            (None, Some(&host), Ran::Unknown),
            (Some(&host), None, Ran::Unknown),
        ] {
            assert_eq!(ran(then, now), want, "{then:?} {now:?}");
        }
    }

    /// What `clean_twice` says of looks that find these pids in turn, and how
    /// many it took.
    #[cfg(target_os = "linux")]
    fn looks(found: &[&[i32]]) -> (bool, usize) {
        let mut taken = 0;
        let look = clean_twice(
            || {
                let named = found[taken].iter().copied().collect();
                taken += 1;
                Ok(crate::reach::Look {
                    named,
                    ..crate::reach::Look::default()
                })
            },
            std::time::Duration::from_millis(120),
        );
        (look.expect("a look").is_clean(), taken)
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_run_left_nothing_only_when_two_looks_in_a_row_are_clean() {
        assert_eq!(looks(&[&[], &[]]), (true, 2));
        // A daemon was between two pids in the first look.
        assert_eq!(looks(&[&[], &[7], &[], &[]]), (true, 4));
        let (clean, taken) = looks(&[&[], &[7], &[7], &[7], &[7], &[7]]);
        assert!(!clean && taken > 2, "{clean} {taken}");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_proc_that_hides_processes_is_known_by_its_mount_options() {
        let line = |at: &str, options: &str| {
            format!("22 1 0:21 / {at} rw,nosuid shared:5 - proc proc {options}\n")
        };
        for (mounts, want) in [
            (line("/proc", "rw"), false),
            (line("/proc", "rw,hidepid=0"), false),
            (line("/proc", "rw,hidepid=off"), false),
            (line("/proc", "rw,gid=3,hidepid=invisible"), true),
            (line("/proc", "rw,hidepid=1"), true),
            (line("/proc", "rw,hidepid=2"), true),
            (line("/other/proc", "rw,hidepid=2"), false),
            // The last mount on a place is the one that is seen.
            (line("/proc", "rw,hidepid=2") + &line("/proc", "rw"), false),
            (String::new(), false),
        ] {
            assert_eq!(hides_processes(&mounts), want, "{mounts}");
        }
    }

    /// A run whose claims counted at the last look and are gone now.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_folder_that_is_gone_tells_nothing_of_a_run_that_waits() {
        let folder = private_folder();
        let traces = traces_of(folder.path(), None, now());
        folder.close().expect("the folder goes");
        let open = RunTraces {
            open_claims: Some(1),
            ..traces.clone()
        };
        let of_another_boot = RunTraces {
            pids: traces.pids.clone().map(|pids| PidPlace {
                boot: "another".into(),
                ..pids
            }),
            ..open.clone()
        };

        assert_eq!(end(&open, Reader::Caller), not_told());
        assert_eq!(end(&of_another_boot, Reader::Caller), Ok(()));
        assert_eq!(end(&traces, Reader::Caller), Ok(()));
    }

    /// A folder that only this user may use, as the one of a run.
    #[cfg(target_os = "linux")]
    fn private_folder() -> tempfile::TempDir {
        tempfile::Builder::new()
            .prefix("tumult-run-")
            .permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700))
            .tempdir()
            .expect("a private folder")
    }

    /// A process in a session of its own that is claimed in the private
    /// folder of a run. `named` puts the folder in its environment, as a
    /// step does.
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
            let start = tumult_core::spawn::proc::start_of(pid).expect("a start time");
            std::fs::write(sessions.join(pid.to_string()), format!("{start}\n")).expect("a claim");
            Self { folder, process }
        }

        fn traces(&self) -> RunTraces {
            traces_of(self.folder.path(), None, now())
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
    fn still_runs() -> Result<(), NotEnded> {
        Err(NotEnded::StillRuns(STILL_RUNS.to_string()))
    }

    #[cfg(target_os = "linux")]
    fn not_told() -> Result<(), NotEnded> {
        Err(NotEnded::Unknown(NOT_KNOWN.to_string()))
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_claimed_session_of_the_run_is_ended() {
        let mut left = Left::new(true);

        let said = end(&left.traces(), Reader::Caller);

        assert!(left.ended(), "the session still runs");
        assert_eq!(said, Ok(()));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_claimed_session_that_does_not_show_the_run_is_not_ended_and_nothing_tells() {
        let mut left = Left::new(false);

        let said = end(&left.traces(), Reader::Caller);
        let to_the_user = end(&left.traces(), Reader::User);

        let pid = left.process.id();
        assert!(!left.ended(), "a session of somebody else was ended");
        assert_eq!(said, not_told());
        let Err(NotEnded::Unknown(text)) = to_the_user else {
            panic!("{to_the_user:?}");
        };
        assert!(text.contains(&format!("{pid} (sleep)")), "{text}");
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
        for (pids, want) in [
            (Some(another_boot), Ok(())),
            (Some(a_container), not_told()),
            (None, not_told()),
        ] {
            let mut left = Left::new(false);

            let said = end(
                &RunTraces {
                    pids: pids.clone(),
                    ..left.traces()
                },
                Reader::Caller,
            );

            assert!(!left.ended(), "{pids:?}");
            assert_eq!(said, want, "{pids:?}");
        }
    }

    /// The plan in the lake names a folder. Only one in the temp folder with
    /// the name of a folder of a run is read; of another one nothing tells.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_folder_that_is_not_of_a_run_is_not_read() {
        let private = |builder: &mut tempfile::Builder<'_, '_>| {
            let mode = std::os::unix::fs::PermissionsExt::from_mode(0o700);
            builder.permissions(mode).tempdir().expect("a folder")
        };
        let of_somebody = private(tempfile::Builder::new().prefix("another-"));
        let deeper = of_somebody.path().join("tumult-run-deeper");
        std::fs::create_dir(&deeper).expect("a folder");
        let of_a_run = private_folder();

        let said = [of_somebody.path(), &deeper, of_a_run.path()]
            .map(|folder| end(&traces_of(folder, None, now()), Reader::Caller));

        assert!(matches!(said[0], Err(NotEnded::Unknown(_))), "{said:?}");
        assert!(matches!(said[1], Err(NotEnded::Unknown(_))), "{said:?}");
        assert_eq!(said[2], Ok(()));
    }

    /// The claims of a folder that others may use are of nobody. What names
    /// the folder is found all the same, and without it nothing tells.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_claim_in_a_folder_others_may_use_is_not_signalled_and_nothing_tells() {
        use std::os::unix::fs::PermissionsExt as _;
        for (named, want) in [(true, still_runs()), (false, not_told())] {
            let mut left = Left::new(named);
            let open = std::fs::Permissions::from_mode(0o755);
            std::fs::set_permissions(left.folder.path(), open).expect("a mode");

            let said = end(&left.traces(), Reader::Caller);

            let to_the_user = end(&left.traces(), Reader::User);

            assert!(!left.ended(), "a claim of nobody was signalled");
            assert_eq!(said, want);
            let Err(NotEnded::StillRuns(text) | NotEnded::Unknown(text)) = to_the_user else {
                panic!("{to_the_user:?}");
            };
            assert_eq!(text.contains("another owner or mode"), !named, "{text}");
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_run_without_its_folder_and_without_a_process_left_nothing() {
        let folder = private_folder();
        let traces = traces_of(folder.path(), None, now());
        folder.close().expect("the folder goes");

        assert_eq!(end(&traces, Reader::Caller), Ok(()));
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

        let said = end(&traces_of(folder.path(), None, now()), Reader::Caller);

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
        assert_eq!(place.init_start, tumult_core::spawn::proc::start_of(1));
        let space = std::fs::read_link("/proc/self/ns/pid").expect("the pid space");
        assert_eq!(
            place.container,
            space != Path::new("pid:[4026531836]"),
            "{space:?}"
        );
        assert!(!place.ends_with_it, "nothing ends with a test");
        let machine = std::fs::read_to_string("/etc/machine-id").unwrap_or_default();
        assert_eq!(place.machine.unwrap_or_default(), machine.trim());
        let group = std::fs::read_to_string("/proc/self/cgroup").expect("a control group");
        assert_eq!(place.control_group, Some(group));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_time_of_a_look_is_on_the_clock_of_the_start_times() {
        let before = now().expect("a time");
        let mut process = std::process::Command::new("sleep")
            .arg("60")
            .spawn()
            .expect("a process");
        let start = tumult_core::spawn::proc::start_of(i32::try_from(process.id()).expect("a pid"));
        let after = now().expect("a time");
        let _ = process.kill();
        let _ = process.wait();

        let start = start.expect("a start time");
        assert!(
            (before..=after).contains(&start),
            "{before} {start} {after}"
        );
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
        let traces = traces_of(folder.path(), Some(home.path().to_path_buf()), now());

        let said = end(&traces, Reader::Caller);
        let to_the_user = end(&traces, Reader::User);

        let pid = process.id();
        let ended = process.try_wait().expect("ask").is_some();
        let _ = process.kill();
        let _ = process.wait();
        assert!(!ended, "a process without a claim was signalled");
        assert_eq!(said, still_runs());
        let Err(NotEnded::StillRuns(text)) = to_the_user else {
            panic!("{to_the_user:?}");
        };
        assert!(text.contains(&format!("{pid} (sleep)")), "{text}");
        assert!(!text.contains(&folder.path().display().to_string()));
    }
}

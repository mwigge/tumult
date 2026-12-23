//! The private folder of a run that waits for a person.
//!
//! The claims of a run are files in its private folder. A run whose last look
//! was not clean keeps them, so a later look finds the claimed sessions too.
//! Of the folder only the claims stay: at most [`MOST`] short files. It goes
//! when a later look is clean or a person closes the run
//! ([`forget`]).
//!
//! A step can write to that folder, so it is read and removed as the folder
//! of somebody else: each part is opened from the one it is in, and no link
//! is followed and no mount entered ([`tumult_core::spawn::open_folder`]).
//!
//! What is trusted: the plan in the lake names the folder. Who can write the
//! lake can name the folder of another run of this user, and its claims are
//! then ended, or it is removed. Nothing else can be named: claims are read
//! and a folder is removed only when it is private to this user, has the name
//! of a folder of a run, and is directly in the temp folder of this process.

/// The most claims that are kept for one run: one more than a look reads, so
/// too many stay too many.
const MOST: usize = 1025;

#[cfg(not(unix))]
pub(crate) use elsewhere::{count_claims, forget, keep_claims_only};
#[cfg(target_os = "linux")]
pub(crate) use on_unix::is_of_a_run;
#[cfg(unix)]
pub(crate) use on_unix::{count_claims, forget, keep_claims_only};

#[cfg(unix)]
mod on_unix {
    use std::ffi::CStr;
    use std::io;
    use std::path::Path;

    use rustix::fs::{ftruncate, Mode};

    use tumult_core::spawn::folder::{not_removed, temp_folder};
    use tumult_core::spawn::open_folder::{both, OpenFolder};

    use super::MOST;

    /// How the name of each folder of a run starts.
    const PREFIX: &str = "tumult-run-";

    /// The most bytes of a claim that a look reads.
    const CLAIM_BYTES: u64 = 32;

    const RUN: &CStr = c"run";
    const SESSIONS: &CStr = c"sessions";

    /// Whether `name` is that of a claim: the pid of a session.
    fn is_claim(name: &CStr) -> bool {
        !name.is_empty() && name.to_bytes().iter().all(u8::is_ascii_digit)
    }

    /// How many claims the private folder `folder` holds, at most [`MOST`]. A
    /// folder of claims that can not be read counts as one.
    pub(crate) fn count_claims(folder: &Path) -> usize {
        let Ok(folder) = OpenFolder::at(folder) else {
            return 0;
        };
        let mut claims = 0;
        for part in folder.names().unwrap_or_default() {
            let sessions = folder
                .folder(&part)
                .and_then(|part| part.folder(RUN))
                .and_then(|run| run.folder(SESSIONS));
            claims += match sessions.map(|sessions| sessions.names()) {
                Ok(Ok(names)) => names.iter().filter(|name| is_claim(name)).count(),
                Ok(Err(_)) => 1,
                Err(error) if can_not_be_read(&error) => 1,
                Err(_) => 0,
            };
        }
        claims.min(MOST)
    }

    /// Whether `error` of an open says that something is there that this user,
    /// or Tumult, may not enter.
    fn can_not_be_read(error: &io::Error) -> bool {
        matches!(
            error.kind(),
            io::ErrorKind::PermissionDenied | io::ErrorKind::CrossesDevices
        )
    }

    /// Remove everything of the private folder `path` but its claims.
    pub(crate) fn keep_claims_only(path: &Path) {
        let kept = OpenFolder::at(path).and_then(|folder| {
            each(&folder, |part| {
                let Ok(open) = folder.folder(part) else {
                    return folder.remove(part);
                };
                each(&open, |name| {
                    match open.folder(name).ok().filter(|_| name == RUN) {
                        Some(run) => keep_sessions_only(&run),
                        None => open.remove(name),
                    }
                })
            })
        });
        if let Err(error) = kept {
            not_removed(path, &error);
        }
    }

    fn keep_sessions_only(run: &OpenFolder) -> io::Result<()> {
        each(run, |name| {
            let Some(sessions) = run.folder(name).ok().filter(|_| name == SESSIONS) else {
                return run.remove(name);
            };
            let mut kept = 0;
            each(&sessions, |claim| {
                if !is_claim(claim) || kept >= MOST {
                    return sessions.remove(claim);
                }
                kept += 1;
                shorten(&sessions, claim)
            })
        })
    }

    /// Do `act` for each name in `folder`. One that fails does not keep the
    /// others.
    fn each(folder: &OpenFolder, mut act: impl FnMut(&CStr) -> io::Result<()>) -> io::Result<()> {
        let mut all = Ok(());
        for name in folder.names()? {
            all = both(all, act(&name));
        }
        all
    }

    /// A claim is read up to its first bytes only: no more of it stays. What
    /// is no file of its own, such as a link or a second name of another file,
    /// is not cut: an empty folder takes its place, which no look can read
    /// either. One that is gone was removed by the script whose session ended,
    /// and nothing takes its place.
    pub(super) fn shorten(sessions: &OpenFolder, claim: &CStr) -> io::Result<()> {
        let (file, found) = match sessions.only_file(claim) {
            Ok(own) => own,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(_) => {
                sessions.remove(claim)?;
                return sessions.make(claim);
            }
        };
        if u64::try_from(found.st_size).is_ok_and(|size| size > CLAIM_BYTES) {
            ftruncate(&file, CLAIM_BYTES)?;
        }
        Ok(())
    }

    /// Remove the folder `path` of a run that is over: only one that Tumult
    /// made for this user in the temp folder of this process.
    pub(crate) fn forget(path: &Path) {
        forget_in(&temp_folder(), path);
    }

    /// Whether `path` is where this process makes the folder of a run:
    /// directly in its temp folder, with such a name.
    #[cfg(target_os = "linux")]
    pub(crate) fn is_of_a_run(path: &Path) -> bool {
        is_of_a_run_in(&temp_folder(), path)
    }

    fn is_of_a_run_in(temp: &Path, path: &Path) -> bool {
        let named = path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with(PREFIX));
        // Both without their links: the temp folder itself may be one.
        let place = path.parent().map(Path::canonicalize);
        named
            && matches!((place, temp.canonicalize()), (Some(Ok(place)), Ok(temp)) if place == temp)
    }

    pub(super) fn forget_in(temp: &Path, path: &Path) {
        if std::fs::symlink_metadata(path).is_err() {
            return;
        }
        if !is_of_a_run_in(temp, path) {
            return not_removed(path, &io::Error::other("it is no folder of a run here"));
        }
        let removed = match OpenFolder::at(path) {
            Ok(folder) if is_private(&folder) => folder.empty().and_then(|()| {
                // Only an empty folder goes by its name.
                std::fs::remove_dir(path)
            }),
            Ok(_) => Err(io::Error::other("it has another owner or mode")),
            Err(error) => Err(error),
        };
        if let Err(error) = removed {
            not_removed(path, &error);
        }
    }

    /// Whether only this user may use `folder`.
    fn is_private(folder: &OpenFolder) -> bool {
        folder.stat().is_ok_and(|found| {
            found.st_uid == rustix::process::geteuid().as_raw()
                && Mode::from_raw_mode(found.st_mode) == Mode::RWXU
        })
    }
}

/// Without a Unix no script runs, so no run has a claim.
#[cfg(not(unix))]
mod elsewhere {
    use std::path::Path;

    use super::MOST;

    pub(crate) fn count_claims(_folder: &Path) -> usize {
        0.min(MOST)
    }

    pub(crate) fn keep_claims_only(_folder: &Path) {}

    pub(crate) fn forget(_folder: &Path) {}
}

#[cfg(all(test, unix))]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt as _;

    use std::path::Path;

    use super::on_unix::{forget_in, shorten};
    use super::*;

    const PREFIX: &str = "tumult-run-";

    fn folder(prefix: &str) -> tempfile::TempDir {
        tempfile::Builder::new()
            .prefix(prefix)
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap()
    }

    fn names_in(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_run_that_waits_keeps_its_claims_and_nothing_else() {
        let kept = folder(PREFIX);
        let sessions = kept.path().join("0/run/sessions");
        fs::create_dir_all(&sessions).unwrap();
        fs::create_dir_all(kept.path().join("0/plugin/tree")).unwrap();
        fs::write(kept.path().join("0/plugin/tree/a.sh"), "x").unwrap();
        fs::write(kept.path().join("0/run/k6.log"), "x").unwrap();
        fs::create_dir_all(kept.path().join("0/run/timewarp")).unwrap();
        fs::create_dir_all(kept.path().join("1/run")).unwrap();
        fs::write(kept.path().join("1/run/sessions"), "no folder").unwrap();
        fs::write(kept.path().join("a-file"), "x").unwrap();
        fs::write(sessions.join("4242"), "99\n").unwrap();
        fs::write(sessions.join("4243"), "9".repeat(100)).unwrap();
        fs::write(sessions.join("word"), "x").unwrap();

        keep_claims_only(kept.path());

        assert_eq!(count_claims(kept.path()), 2);
        assert_eq!(names_in(&sessions), ["4242", "4243"]);
        assert_eq!(fs::read_to_string(sessions.join("4242")).unwrap(), "99\n");
        assert_eq!(fs::metadata(sessions.join("4243")).unwrap().len(), 32);
        assert_eq!(names_in(kept.path()), ["0", "1"]);
        assert_eq!(names_in(&kept.path().join("0")), ["run"]);
        assert_eq!(names_in(&kept.path().join("0/run")), ["sessions"]);
        assert!(names_in(&kept.path().join("1/run")).is_empty());
    }

    /// A link or a second name of another file is not cut. What takes its
    /// place still counts, and no look can read it.
    #[test]
    fn a_claim_that_is_no_file_of_its_own_becomes_an_empty_folder() {
        let kept = folder(PREFIX);
        let sessions = kept.path().join("0/run/sessions");
        fs::create_dir_all(&sessions).unwrap();
        let outside = tempfile::tempdir().unwrap();
        let file = outside.path().join("file");
        fs::write(&file, "9".repeat(5000)).unwrap();
        fs::hard_link(&file, sessions.join("4242")).unwrap();
        std::os::unix::fs::symlink(&file, sessions.join("4243")).unwrap();

        keep_claims_only(kept.path());

        assert_eq!(fs::metadata(&file).unwrap().len(), 5000);
        assert_eq!(names_in(&sessions), ["4242", "4243"]);
        for claim in ["4242", "4243"] {
            let found = fs::symlink_metadata(sessions.join(claim)).unwrap();
            assert!(found.is_dir(), "{claim}");
        }
        assert_eq!(count_claims(kept.path()), 2);
    }

    #[test]
    fn too_many_claims_stay_too_many_and_are_bounded() {
        let kept = folder(PREFIX);
        let sessions = kept.path().join("0/run/sessions");
        fs::create_dir_all(&sessions).unwrap();
        for pid in 0..MOST + 50 {
            fs::write(sessions.join((100_000 + pid).to_string()), "").unwrap();
        }

        keep_claims_only(kept.path());

        assert_eq!(names_in(&sessions).len(), MOST);
        assert_eq!(count_claims(kept.path()), MOST);
    }

    #[test]
    fn the_claims_of_each_part_are_counted_and_no_link_is_one() {
        let run = folder(PREFIX);
        assert_eq!(count_claims(run.path()), 0, "no folder of claims");
        for (part, claims) in [("0", 2), ("1", 0), ("load", 1)] {
            let sessions = run.path().join(part).join("run/sessions");
            fs::create_dir_all(&sessions).unwrap();
            fs::write(sessions.join("word"), "").unwrap();
            for claim in 0..claims {
                fs::write(sessions.join((4242 + claim).to_string()), "").unwrap();
            }
        }
        std::os::unix::fs::symlink(run.path().join("0"), run.path().join("2")).unwrap();
        assert_eq!(count_claims(run.path()), 3);

        let closed = run.path().join("1/run/sessions");
        fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).unwrap();
        let with_a_closed_one = count_claims(run.path());
        fs::set_permissions(&closed, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(with_a_closed_one, 4, "what can not be read may be one");
        assert_eq!(count_claims(Path::new("/no/such/folder")), 0);
    }

    #[test]
    fn only_a_private_folder_of_a_run_in_the_temp_folder_is_forgotten() {
        let of_a_run = folder(PREFIX);
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("kept"), "x").unwrap();
        fs::create_dir(of_a_run.path().join("a")).unwrap();
        std::os::unix::fs::symlink(outside.path(), of_a_run.path().join("a/link")).unwrap();
        let of_somebody = folder("another-");
        let open = folder(PREFIX);
        fs::set_permissions(open.path(), fs::Permissions::from_mode(0o755)).unwrap();
        let deeper = of_somebody.path().join("tumult-run-deeper");
        fs::create_dir(&deeper).unwrap();
        fs::set_permissions(&deeper, fs::Permissions::from_mode(0o700)).unwrap();
        let link = std::env::temp_dir().join(format!("tumult-run-link-{}", std::process::id()));
        std::os::unix::fs::symlink(&deeper, &link).unwrap();

        for path in [
            of_a_run.path(),
            of_somebody.path(),
            open.path(),
            &deeper,
            &link,
        ] {
            forget(path);
        }
        let link_stays = fs::symlink_metadata(&link).is_ok();
        fs::remove_file(&link).unwrap();

        assert!(!of_a_run.path().exists());
        assert!(outside.path().join("kept").exists(), "a link was followed");
        assert!(of_somebody.path().exists() && open.path().exists());
        assert!(deeper.exists(), "it is not directly in the temp folder");
        assert!(link_stays);
        forget_in(of_somebody.path(), &deeper);
        assert!(!deeper.exists(), "that is its temp folder now");
    }

    /// A script removes its own claim when it ends, also between the list of
    /// the claims and the look at one.
    #[test]
    fn a_claim_that_is_gone_gets_nothing_in_its_place() {
        let sessions = folder(PREFIX);
        let open = tumult_core::spawn::open_folder::OpenFolder::at(sessions.path()).unwrap();

        shorten(&open, c"4242").expect("it is over");

        assert!(names_in(sessions.path()).is_empty());
    }

    /// What is gone already is removed; what stays is said in the log.
    #[test]
    fn only_a_folder_that_stays_is_a_warning() {
        let gone = folder(PREFIX);
        let path = gone.path().to_path_buf();
        gone.close().unwrap();
        let stays = folder(PREFIX);
        let locked = stays.path().join("locked");
        fs::create_dir(&locked).unwrap();
        fs::write(locked.join("a"), "x").unwrap();
        fs::write(stays.path().join("b"), "x").unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o500)).unwrap();

        let logs = tumult_otel::logging::testing::capture_json(tracing::Level::DEBUG, || {
            forget(&path);
            forget(stays.path());
        });

        fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(logs.events.len(), 1, "{}", logs.raw);
        let event = &logs.named("run.folder.not_removed")[0];
        assert_eq!(event["file.path"], stays.path().display().to_string());
        assert_eq!(names_in(stays.path()), ["locked"], "the others go");
    }

    /// A step can change the mode of the folder of its run: it stays then, and
    /// the log says so.
    #[test]
    fn a_folder_that_is_not_forgotten_is_in_the_log() {
        let open = folder(PREFIX);
        fs::set_permissions(open.path(), fs::Permissions::from_mode(0o755)).unwrap();

        let logs = tumult_otel::logging::testing::capture_json(tracing::Level::DEBUG, || {
            forget(open.path());
        });

        let said = logs.named("run.folder.not_removed");
        assert_eq!(said.len(), 1, "{}", logs.raw);
        assert_eq!(said[0]["file.path"], open.path().display().to_string());
    }

    /// What a step mounted in the folder of its run, on the folder itself, or
    /// on a claim is not of the run: nothing in it goes or is cut.
    #[cfg(target_os = "linux")]
    #[test]
    fn what_is_mounted_in_the_folder_of_a_run_stays_whole() {
        use tumult_test_utils::{bind, in_a_mount_space};
        if !in_a_mount_space("kept::tests::what_is_mounted_in_the_folder_of_a_run_stays_whole") {
            return;
        }
        for act in [keep_claims_only, forget] {
            for at in [
                "",
                "0",
                "0/run",
                "0/run/sessions",
                "0/run/x",
                "0/run/sessions/4242",
            ] {
                let outside = folder("another-");
                for data in ["run/sessions/4243", "sessions/4243", "4243"] {
                    let file = outside.path().join(data);
                    fs::create_dir_all(file.parent().unwrap()).unwrap();
                    fs::write(file, "9".repeat(100)).unwrap();
                }
                let run = folder(PREFIX).keep();
                fs::create_dir_all(run.join("0/run/sessions")).unwrap();
                fs::create_dir_all(run.join("0/run/x")).unwrap();
                fs::write(run.join("0/run/sessions/4242"), "1").unwrap();
                let of_a_file = at.ends_with("4242");
                let what = if of_a_file { "4243" } else { "" };
                bind(&outside.path().join(what), &run.join(at));

                let logs =
                    tumult_otel::logging::testing::capture_json(tracing::Level::DEBUG, || {
                        act(&run);
                    });

                for data in ["run/sessions/4243", "sessions/4243", "4243"] {
                    let left = fs::metadata(outside.path().join(data)).map(|found| found.len());
                    assert_eq!(left.ok(), Some(100), "{at:?} {data}");
                }
                assert!(run.exists());
                let said = logs.named("run.folder.not_removed");
                assert_eq!(said.len(), 1, "{at:?}: {}", logs.raw);
                assert_eq!(said[0]["file.path"], run.display().to_string());
                let why = said[0]["error.message"].as_str().unwrap();
                assert!(why.contains("something is mounted"), "{at:?}: {why}");
            }
        }
    }
}

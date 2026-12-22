//! The private folder of a run that waits for a person.
//!
//! The claims of a run are files in its private folder. A run whose last look
//! was not clean keeps them, so a later look finds the claimed sessions too.
//! Of the folder only the claims stay: at most [`MOST`] short files. It goes
//! when a later look is clean or a person closes the run
//! ([`forget`]).

use std::fs;
use std::io;
use std::path::Path;

/// How the name of each folder of a run starts.
const PREFIX: &str = "tumult-run-";

/// The most claims that are kept for one run: one more than a look reads, so
/// too many stay too many.
const MOST: usize = 1025;

/// The most bytes of a claim that a look reads.
const CLAIM_BYTES: u64 = 32;

/// The folders of claims in the private folder `folder`.
fn claims_in(folder: &Path) -> Vec<std::path::PathBuf> {
    names_in(folder)
        .into_iter()
        .map(|part| part.join("run/sessions"))
        .filter(|sessions| is_folder(sessions))
        .collect()
}

fn names_in(folder: &Path) -> Vec<std::path::PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries.map(|entry| entry.path()).collect()
}

/// Whether `path` is a folder itself, and no link to one.
fn is_folder(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|found| found.is_dir())
}

/// Whether the private folder `folder` holds a claim, or claims that can not
/// be read.
pub(crate) fn holds_claims(folder: &Path) -> bool {
    claims_in(folder)
        .iter()
        .any(|sessions| fs::read_dir(sessions).map_or(true, |mut names| names.next().is_some()))
}

/// Remove everything of the private folder `folder` but its claims.
pub(crate) fn keep_claims_only(folder: &Path) {
    for part in names_in(folder) {
        for entry in names_in(&part) {
            if entry.file_name().is_some_and(|name| name == "run") && is_folder(&entry) {
                remove_all_but_the_claims(&entry);
            } else {
                remove(&entry);
            }
        }
    }
}

fn remove_all_but_the_claims(run: &Path) {
    for entry in names_in(run) {
        if entry.file_name().is_none_or(|name| name != "sessions") || !is_folder(&entry) {
            remove(&entry);
            continue;
        }
        let mut kept = 0;
        for claim in names_in(&entry) {
            let named = claim.file_name().and_then(|name| name.to_str());
            let is_claim = named.is_some_and(|name| name.bytes().all(|byte| byte.is_ascii_digit()));
            if is_claim && kept < MOST {
                kept += 1;
                shorten(&claim);
            } else {
                remove(&claim);
            }
        }
    }
}

/// A claim is read up to its first bytes only: no more of it stays.
fn shorten(claim: &Path) {
    let long =
        fs::symlink_metadata(claim).is_ok_and(|found| found.is_file() && found.len() > CLAIM_BYTES);
    if !long {
        return;
    }
    let cut = fs::File::options()
        .write(true)
        .open(claim)
        .and_then(|file| file.set_len(CLAIM_BYTES));
    if let Err(error) = cut {
        not_removed(claim, &error);
    }
}

fn remove(path: &Path) {
    let removed = if is_folder(path) {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    };
    match removed {
        Err(error) if error.kind() != io::ErrorKind::NotFound => not_removed(path, &error),
        _ => {}
    }
}

/// Remove the folder `folder` of a run that is over: only one that Tumult
/// made for this user. No link is followed.
pub(crate) fn forget(folder: &Path) {
    let ours = folder
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with(PREFIX));
    if ours && is_folder(folder) && is_private(folder) {
        remove(folder);
    }
}

/// Whether only this user may use `folder`, where the system has such a mode.
fn is_private(folder: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        // SAFETY: geteuid takes nothing and can not fail.
        let user = unsafe { libc::geteuid() };
        fs::symlink_metadata(folder)
            .is_ok_and(|found| found.uid() == user && found.mode() & 0o777 == 0o700)
    }
    #[cfg(not(unix))]
    is_folder(folder)
}

fn not_removed(path: &Path, error: &io::Error) {
    tracing::warn!(
        name: "run.folder.not_removed",
        target: tumult_core::tool_policy::SERVICE_ONLY,
        { file.path = %path.display(), error.message = %error },
        "a file of a run that ended could not be removed"
    );
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    fn folder(prefix: &str) -> tempfile::TempDir {
        tempfile::Builder::new()
            .prefix(prefix)
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap()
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
        fs::write(sessions.join("4242"), "99\n").unwrap();
        fs::write(sessions.join("4243"), "9".repeat(100)).unwrap();
        fs::write(sessions.join("word"), "x").unwrap();
        std::os::unix::fs::symlink("/etc/hostname", sessions.join("4244")).unwrap();

        keep_claims_only(kept.path());

        assert!(holds_claims(kept.path()));
        let mut names: Vec<_> = names_in(&sessions)
            .iter()
            .map(|claim| claim.file_name().unwrap().to_owned())
            .collect();
        names.sort();
        assert_eq!(names, ["4242", "4243", "4244"]);
        assert_eq!(fs::read_to_string(sessions.join("4242")).unwrap(), "99\n");
        assert_eq!(fs::metadata(sessions.join("4243")).unwrap().len(), 32);
        assert_eq!(names_in(&kept.path().join("0/run")).len(), 1);
        assert_eq!(names_in(&kept.path().join("0")).len(), 1);
        assert!(names_in(&kept.path().join("1/run")).is_empty());
    }

    /// What is gone already is removed; what stays is said in the log.
    #[test]
    fn only_a_file_that_stays_is_a_warning() {
        let dir = folder(PREFIX);
        let locked = dir.path().join("locked");
        fs::create_dir(&locked).unwrap();
        fs::write(locked.join("a"), "x").unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o500)).unwrap();

        let logs = tumult_otel::logging::testing::capture_json(tracing::Level::DEBUG, || {
            remove(&dir.path().join("nothing"));
            remove(&locked.join("a"));
        });

        fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(logs.events.len(), 1, "{}", logs.raw);
        let event = &logs.named("run.folder.not_removed")[0];
        assert_eq!(event["file.path"], locked.join("a").display().to_string());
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
    }

    #[test]
    fn only_a_claim_is_a_claim() {
        let run = folder(PREFIX);
        assert!(!holds_claims(run.path()), "no folder of claims");
        let sessions = run.path().join("0/run/sessions");
        fs::create_dir_all(&sessions).unwrap();
        assert!(!holds_claims(run.path()), "no claim");
        fs::set_permissions(&sessions, fs::Permissions::from_mode(0o000)).unwrap();
        let unread = holds_claims(run.path());
        fs::set_permissions(&sessions, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(unread, "claims that can not be read may be some");
        fs::write(sessions.join("4242"), "").unwrap();
        assert!(holds_claims(run.path()));
    }

    #[test]
    fn only_a_private_folder_of_a_run_is_forgotten() {
        let of_a_run = folder(PREFIX);
        fs::write(of_a_run.path().join("a"), "x").unwrap();
        let of_somebody = folder("another-");
        let open = folder(PREFIX);
        fs::set_permissions(open.path(), fs::Permissions::from_mode(0o755)).unwrap();
        let link = of_somebody.path().join("tumult-run-link");
        std::os::unix::fs::symlink(open.path(), &link).unwrap();

        for path in [of_a_run.path(), of_somebody.path(), open.path(), &link] {
            forget(path);
        }

        assert!(!of_a_run.path().exists());
        assert!(of_somebody.path().exists() && open.path().exists());
        assert!(fs::symlink_metadata(&link).is_ok(), "the link stays");
    }
}

//! A test that mounts something, where no mount of the machine is touched.

use std::io::Write as _;
use std::path::Path;
use std::process::Command;

/// Set for the test that runs in its own mount space.
const INSIDE: &str = "TUMULT_TEST_OWN_MOUNT_SPACE";

/// Runs the test `name` of the calling binary again in a user, mount and pid
/// space of its own, where `true` comes back. Outside, `false` comes back
/// once that run passed.
///
/// The pid space hides what other tests start meanwhile: from a user space of
/// its own the test could see those processes and not read them, and the end of
/// a run says of such a one that nothing tells whose it is.
///
/// Where the machine gives no user namespace the test says on stderr that it
/// did not run, and why. In CI that is a failure.
///
/// # Panics
///
/// When the run in the space of its own fails.
#[must_use]
pub fn in_a_mount_space(name: &str) -> bool {
    if std::env::var_os(INSIDE).is_some() {
        return true;
    }
    let unshare = || {
        let mut command = Command::new("unshare");
        command.args(["--user", "--map-root-user", "--pid", "--fork"]);
        command.args(["--mount-proc", "--kill-child"]);
        command
    };
    let given = unshare().arg("true").output().expect("run unshare");
    if !given.status.success() {
        let said = String::from_utf8_lossy(&given.stderr).into_owned();
        assert!(
            std::env::var_os("CI").is_none(),
            "this runner gives no user namespace, so {name} can not run: {said}"
        );
        let _ = writeln!(
            std::io::stderr(),
            "NOT RUN: {name} needs a user namespace: {said}"
        );
        return false;
    }
    let ran = unshare()
        .arg(std::env::current_exe().expect("this test"))
        .args(["--exact", name, "--nocapture"])
        .env(INSIDE, "1")
        .output()
        .expect("run unshare");
    let said = String::from_utf8_lossy(&ran.stdout);
    let told = String::from_utf8_lossy(&ran.stderr);
    assert!(
        ran.status.success() && said.contains("1 passed"),
        "{said}{told}"
    );
    false
}

/// Shows `what`, a file or a folder, at `at` too, as `mount --bind` does.
///
/// # Panics
///
/// When it can not be mounted, as outside of [`in_a_mount_space`].
pub fn bind(what: &Path, at: &Path) {
    assert!(std::env::var_os(INSIDE).is_some(), "not in its own space");
    let mount = Command::new("mount")
        .arg("--bind")
        .args([what, at])
        .status();
    assert!(mount.expect("run mount").success(), "{}", at.display());
}

//! Whether the space of the pids ends when this process does.
//!
//! The kernel ends every process of a pid space with its process 1. That is
//! this process, or a small init that ends with the one child it started. An
//! init also gets processes that lost their parent, and it does not wait for
//! those. The child it waits for is its first one, and lives as long as the
//! init does. So this process is that child only when no other child of
//! process 1 is as old.

use std::path::Path;

use crate::reach::stat_in;

/// The programs that, as process 1, end with the child they started.
const ENDS_WITH_ITS_CHILD: [&str; 4] = ["tini", "docker-init", "dumb-init", "catatonit"];

/// Whether the space of the pids ends with this process, as it is now.
pub(crate) fn ends_with_this_process() -> bool {
    i32::try_from(std::process::id()).is_ok_and(|pid| ends_with(Path::new("/proc"), pid))
}

fn ends_with(proc: &Path, pid: i32) -> bool {
    pid == 1 || (ends_with_its_child(proc) && is_first_child(proc, pid))
}

/// Whether process 1 is a known init. One that is not known, such as a
/// shell, systemd or the pause of a pod, may live on.
fn ends_with_its_child(proc: &Path) -> bool {
    let name = name_of_process_one(proc);
    let known = name.is_some_and(|name| ENDS_WITH_ITS_CHILD.contains(&name.as_str()));
    known && !starts_no_child(proc)
}

/// The file name of the program of process 1, or the name it has when its
/// program may not be read.
fn name_of_process_one(proc: &Path) -> Option<String> {
    let one = proc.join("1");
    match std::fs::read_link(one.join("exe")) {
        Ok(program) => Some(program.file_name()?.to_str()?.to_string()),
        Err(_) => std::fs::read_to_string(one.join("comm"))
            .ok()
            .map(|name| name.trim().to_string()),
    }
}

/// Whether process 1 only holds the space open, as `catatonit -P` does in a
/// pod. Its arguments that can not be read do not tell, so they count.
fn starts_no_child(proc: &Path) -> bool {
    std::fs::read(proc.join("1/cmdline")).map_or(true, |arguments| {
        arguments
            .split(|byte| *byte == 0)
            .skip(1)
            .take_while(|argument| argument.starts_with(b"-") && *argument != b"--")
            .any(|argument| argument == b"-P")
    })
}

/// Whether process 1 is the parent of `pid` and has no other child that is
/// as old.
fn is_first_child(proc: &Path, pid: i32) -> bool {
    let Some(own) = stat_in(proc, pid).filter(|own| own.parent == 1) else {
        return false;
    };
    let Ok(entries) = std::fs::read_dir(proc) else {
        return false;
    };
    !entries
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse::<i32>().ok())
        .filter(|other| *other != pid)
        .filter_map(|other| stat_in(proc, other))
        .any(|other| other.parent == 1 && other.start <= own.start)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `/proc` with a process 1 of the program `exe`, or none that may be
    /// read, whose name is `comm`, started with `arguments`.
    fn proc_with(exe: Option<&str>, comm: &str, arguments: &str) -> tempfile::TempDir {
        let proc = tempfile::tempdir().unwrap();
        process(proc.path(), 1, 0, 100);
        let one = proc.path().join("1");
        if let Some(exe) = exe {
            std::os::unix::fs::symlink(exe, one.join("exe")).unwrap();
        }
        std::fs::write(one.join("comm"), format!("{comm}\n")).unwrap();
        std::fs::write(one.join("cmdline"), arguments).unwrap();
        proc
    }

    /// A process that `parent` started at `start`.
    fn process(proc: &Path, pid: i32, parent: i32, start: u64) {
        let folder = proc.join(pid.to_string());
        std::fs::create_dir(&folder).unwrap();
        let zeros = "0 ".repeat(15);
        let line = format!("{pid} (a name) S {parent} {pid} {pid} {zeros}{start} 0 0\n");
        std::fs::write(folder.join("stat"), line).unwrap();
        assert_eq!(stat_in(proc, pid).unwrap().start, start);
    }

    #[test]
    fn only_a_known_init_ends_with_the_child_it_started() {
        for (exe, comm, arguments, want) in [
            (
                Some("/usr/bin/tini"),
                "x",
                "/usr/bin/tini\0--\0tumultd\0",
                true,
            ),
            (
                Some("/sbin/docker-init"),
                "x",
                "/sbin/docker-init\0--\0x\0",
                true,
            ),
            (Some("/usr/bin/dumb-init"), "x", "dumb-init\0x\0", true),
            (
                Some("/usr/bin/catatonit"),
                "x",
                "catatonit\0--\0x\0-P\0",
                true,
            ),
            (None, "tini", "tini\0x\0", true),
            // The program counts, not the name a process gave itself.
            (Some("/usr/bin/bash"), "tini", "tini\0", false),
            (
                Some("/usr/lib/systemd/systemd"),
                "systemd",
                "/sbin/init\0",
                false,
            ),
            (Some("/usr/bin/not-tini"), "x", "x\0", false),
            (Some("/pause"), "pause", "/pause\0", false),
            (None, "sh", "sh\0", false),
            (Some("/usr/bin/catatonit"), "x", "catatonit\0-P\0", false),
        ] {
            let proc = proc_with(exe, comm, arguments);
            process(proc.path(), 7, 1, 101);

            assert_eq!(
                ends_with(proc.path(), 7),
                want,
                "{exe:?} {comm} {arguments:?}"
            );
        }
    }

    #[test]
    fn the_service_is_the_first_child_of_the_init_or_process_one_itself() {
        let init = || proc_with(Some("/usr/bin/tini"), "tini", "tini\0--\0x\0");
        let of_a_shell = init();
        process(of_a_shell.path(), 6, 1, 101);
        process(of_a_shell.path(), 7, 6, 102);
        assert!(!ends_with(of_a_shell.path(), 7), "a child of a shell");

        let joined = init();
        process(joined.path(), 7, 0, 102);
        assert!(!ends_with(joined.path(), 7), "it came in from outside");

        for (start, want) in [(101, false), (102, false), (103, true)] {
            let with_another = init();
            process(with_another.path(), 6, 1, start);
            process(with_another.path(), 7, 1, 102);
            assert_eq!(ends_with(with_another.path(), 7), want, "{start}");
        }

        let itself = proc_with(Some("/usr/local/bin/tumultd"), "tumultd", "tumultd\0");
        assert!(ends_with(itself.path(), 1));
        assert!(!ends_with(itself.path(), 7), "no such process");
    }

    #[test]
    fn arguments_that_can_not_be_read_do_not_tell() {
        let proc = proc_with(Some("/usr/bin/tini"), "tini", "");
        process(proc.path(), 7, 1, 101);
        std::fs::remove_file(proc.path().join("1/cmdline")).unwrap();

        assert!(!ends_with(proc.path(), 7));
    }
}

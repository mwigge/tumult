//! What Linux shows of a process in `/proc`.
//!
//! A program can have any bytes in its name, and the kernel keeps 15 bytes
//! of it, so it can cut a letter in two. Each text here is read as bytes: a
//! name that is no text hides no process. On another system there is no
//! `/proc`, and nothing is found.

use std::path::Path;

/// What `/proc/<pid>/stat` says of a process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stat {
    /// The pid of its parent.
    pub parent: i32,
    /// The pid of the leader of its session.
    pub session: i32,
    /// When it started, in clock ticks since boot.
    pub start: u64,
    /// Whether it ended and waits for its parent. A program whose main thread
    /// ended while others work on looks the same but for the number of its
    /// threads: it did not end.
    pub ended: bool,
}

/// The process `pid` in the `/proc` of this system.
#[must_use]
pub fn stat_of(pid: i32) -> Option<Stat> {
    stat_in(Path::new("/proc"), pid)
}

/// The process `pid` in `proc`, a `/proc`.
#[must_use]
pub fn stat_in(proc: &Path, pid: i32) -> Option<Stat> {
    stat_from(&std::fs::read(proc.join(format!("{pid}/stat"))).ok()?)
}

fn stat_from(stat: &[u8]) -> Option<Stat> {
    // The name is in parentheses and can hold one: the last one ends it.
    let name_ends = stat.iter().rposition(|byte| *byte == b')')?;
    let rest = std::str::from_utf8(&stat[name_ends + 1..]).ok()?;
    // state, ppid, pgrp, session, ..., the number of threads as the 18th
    // field, and the start time as the 20th.
    let fields: Vec<&str> = rest.split_whitespace().collect();
    let threads: i64 = fields.get(17)?.parse().ok()?;
    Some(Stat {
        ended: match *fields.first()? {
            "X" => true,
            "Z" => threads <= 1,
            _ => false,
        },
        parent: fields.get(1)?.parse().ok()?,
        session: fields.get(3)?.parse().ok()?,
        start: fields.get(19)?.parse().ok()?,
    })
}

/// When the process `pid` started, in clock ticks since boot.
#[must_use]
pub fn start_of(pid: i32) -> Option<u64> {
    stat_of(pid).map(|stat| stat.start)
}

/// The text of the file `name` of the process `pid`, or of `self`, with a
/// mark for each byte that is no text.
#[must_use]
pub fn text_of(pid: &str, name: &str) -> Option<String> {
    text_in(Path::new("/proc"), pid, name)
}

/// [`text_of`] in `proc`, a `/proc`.
#[must_use]
pub fn text_in(proc: &Path, pid: &str, name: &str) -> Option<String> {
    let text = std::fs::read(proc.join(pid).join(name)).ok()?;
    Some(String::from_utf8_lossy(&text).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The stat of a process with `name`, `state` and `threads`.
    fn line(name: &[u8], state: &str, threads: u32) -> Vec<u8> {
        let mut line = b"7 (".to_vec();
        line.extend_from_slice(name);
        let zeros = "0 ".repeat(13);
        line.extend_from_slice(format!(") {state} 3 4 5 {zeros}{threads} 0 99 1 1\n").as_bytes());
        line
    }

    #[test]
    fn a_name_of_any_bytes_hides_no_process() {
        // 15 bytes of each name are kept: the last letter is cut in two.
        for name in [
            "last-generatorö",
            "fourteen-lettå",
            "mätarens-väckä",
            "a) Z 1 (b",
        ] {
            let kept = &name.as_bytes()[..name.len().min(15)];
            let stat = stat_from(&line(kept, "S", 1)).expect(name);
            assert_eq!(
                stat,
                Stat {
                    parent: 3,
                    session: 5,
                    start: 99,
                    ended: false
                },
                "{name}"
            );
        }
        assert!(std::str::from_utf8(&"last-generatorö".as_bytes()[..15]).is_err());
    }

    #[test]
    fn a_program_ended_only_when_its_last_thread_did() {
        for (state, threads, ended) in [
            ("S", 1, false),
            ("R", 4, false),
            ("Z", 0, true),
            ("Z", 1, true),
            ("Z", 2, false),
            ("X", 1, true),
        ] {
            let stat = stat_from(&line(b"x", state, threads)).unwrap();
            assert_eq!(stat.ended, ended, "{state} {threads}");
        }
    }

    #[test]
    fn a_stat_that_is_cut_is_no_process() {
        assert_eq!(stat_from(b""), None);
        assert_eq!(stat_from(b"7 (x) S 3 4 5"), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn this_process_is_found_in_the_proc_of_the_system() {
        let me = i32::try_from(std::process::id()).unwrap();
        // SAFETY: both take numbers only and can not fail for this process.
        let (parent, session) = unsafe { (libc::getppid(), libc::getsid(0)) };

        let stat = stat_of(me).expect("this process");

        assert_eq!(
            (stat.parent, stat.session, stat.ended),
            (parent, session, false)
        );
        assert!(stat.start > 1, "{stat:?}");
        assert_eq!(start_of(me), Some(stat.start));
        let name = std::fs::read_to_string("/proc/self/comm").unwrap();
        assert_eq!(text_of("self", "comm"), Some(name));
    }

    #[test]
    fn a_text_that_is_no_text_is_read_with_a_mark() {
        let proc = tempfile::tempdir().unwrap();
        std::fs::create_dir(proc.path().join("7")).unwrap();
        std::fs::write(proc.path().join("7/comm"), b"ab\xc3\n").unwrap();

        let name = text_in(proc.path(), "7", "comm");

        assert_eq!(name.as_deref(), Some("ab\u{fffd}\n"));
        assert_eq!(text_in(proc.path(), "8", "comm"), None);
    }
}

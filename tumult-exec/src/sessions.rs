//! The sessions a bundled script of a run left behind, ended with the run.
//!
//! A bundled script that starts a process to outlive its step, such as the
//! stand-in worker of `tumult-rehearsal` or the k6 of `tumult-loadtest`,
//! starts it in a session of its own and names that session with a file in
//! `sessions/` of the folder of the run: the file name is the pid of the
//! leader, and the file holds the start time of the leader
//! (`claim_session` of `plugins/lib/session.sh`). When the run ends,
//! Tumult ends every such session that is still there with SIGKILL to each
//! process group of the session, which ends a stopped process too.
//!
//! A file is only a claim. Tumult signals a session only while the pid of
//! the claim is the leader that started at the time the claim holds, or is
//! gone. It finds the processes of the session by the session id that
//! /proc shows for each of them at the time of the signal, and takes only
//! those that started no earlier than the leader, so a pid the system gave
//! again is not signalled. Linux gives no new process the id of a session
//! that still has a process, so the processes a gone leader left are its
//! own, whatever their command line: a k6 that runs a script of a load
//! folder ends with the run too.
//!
//! A claim without a start time, where the script found no /proc, takes
//! the second way: the leader leads its own session and its command line
//! names the private copy of the plugins of this very run. (The k6 or oha
//! of a `load:` block is claimed by the runner, with its start time.) When that
//! leader is gone, Tumult ends the groups of its session once one of its
//! processes names the private copy in its command line.

use std::path::Path;

/// How many times Tumult looks again for the processes of a session it
/// ended: a process may start a child while it is signalled.
#[cfg(target_os = "linux")]
const ROUNDS: usize = 3;

/// The folders of claimed sessions in the private folder `folder` of a
/// run: one for each plugin that claimed one, and one for its load.
pub(crate) fn claims_in(folder: &Path) -> Vec<std::path::PathBuf> {
    std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path().join("run").join("sessions"))
        .filter(|sessions| sessions.is_dir())
        .collect()
}

/// End each session named in the folder `sessions` that a script of the
/// private copy `copy` started.
#[cfg(target_os = "linux")]
pub(crate) fn end_sessions(sessions: &Path, copy: &Path) {
    let Ok(entries) = std::fs::read_dir(sessions) else {
        return;
    };
    for entry in entries.flatten() {
        let Some(leader) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<i32>().ok())
            .filter(|pid| *pid > 1)
        else {
            continue;
        };
        if let Some(start) = claimed_start(&entry.path()) {
            end_claimed(leader, start);
            continue;
        }
        if !started_from(leader, copy) {
            if !std::path::Path::new(&format!("/proc/{leader}")).exists() {
                end_left_members(leader, copy);
            }
            continue;
        }
        tracing::info!(
            name: "plugin.session.ended",
            target: tumult_core::tool_policy::SERVICE_ONLY,
            { process.pid = leader },
            "the run ended a session a bundled script left"
        );
        // Safety: `leader` leads its own session, so it is the id of its
        // process group; the signal reaches only that group. ESRCH, when the
        // group just ended, is no error.
        unsafe {
            libc::kill(-leader, libc::SIGKILL);
        }
    }
}

/// Other systems keep no such sessions: the watchdog of the worker ends it
/// when its folder goes.
#[cfg(not(target_os = "linux"))]
pub(crate) fn end_sessions(_sessions: &Path, _copy: &Path) {}

/// The start time of the leader that the claim `path` holds.
#[cfg(target_os = "linux")]
fn claimed_start(path: &Path) -> Option<u64> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

/// End the processes of the session `session` whose leader started at
/// `start`: nothing while the pid `session` is a process that started at
/// another time.
#[cfg(target_os = "linux")]
fn end_claimed(session: i32, start: u64) {
    if !is_of_the_claim(session, start) {
        return;
    }
    for _ in 0..ROUNDS {
        let groups = groups_of(session, start);
        if groups.is_empty() {
            return;
        }
        for group in groups {
            tracing::info!(
                name: "plugin.session.ended",
                target: tumult_core::tool_policy::SERVICE_ONLY,
                { process.pid = group },
                "the run ended a group of a session a bundled script claimed"
            );
            // Safety: `group` is the process group of a process that /proc
            // shows in the claimed session just now; a group lies in one
            // session only.
            unsafe {
                libc::kill(-group, libc::SIGKILL);
            }
        }
    }
}

/// The process groups of the live processes in the session `session` that
/// started no earlier than `start`.
#[cfg(target_os = "linux")]
fn groups_of(session: i32, start: u64) -> std::collections::BTreeSet<i32> {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return std::collections::BTreeSet::new();
    };
    entries
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse::<i32>().ok())
        .filter_map(stat_of)
        .filter(|stat| stat.session == session && stat.start >= start && !stat.ended)
        .map(|stat| stat.group)
        .filter(|group| *group > 1)
        .collect()
}

/// End the process groups of the session `session`, whose leader is gone,
/// when one of its processes names a file of `copy`.
#[cfg(target_os = "linux")]
fn end_left_members(session: i32, copy: &Path) {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return;
    };
    let members: Vec<(i32, i32)> = entries
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse::<i32>().ok())
        .filter_map(|pid| {
            let stat = stat_of(pid)?;
            (stat.session == session).then_some((pid, stat.group))
        })
        .collect();
    if !members.iter().any(|(pid, _)| names_the_copy(*pid, copy)) {
        return;
    }
    let groups: std::collections::BTreeSet<i32> = members
        .iter()
        .map(|(_, group)| *group)
        .filter(|group| *group > 1)
        .collect();
    for group in groups {
        tracing::info!(
            name: "plugin.session.ended",
            target: tumult_core::tool_policy::SERVICE_ONLY,
            { process.pid = group },
            "the run ended a group a bundled script left after its leader"
        );
        // Safety: `group` is a process group of the session of the gone
        // leader, which one of its processes shows this run started.
        unsafe {
            libc::kill(-group, libc::SIGKILL);
        }
    }
}

/// The process groups that the sessions claimed in the folder `sessions`
/// still have. A claim without a start time shows none.
#[cfg(target_os = "linux")]
pub(crate) fn groups_left(sessions: &Path) -> std::collections::BTreeSet<i32> {
    let Ok(entries) = std::fs::read_dir(sessions) else {
        return std::collections::BTreeSet::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let session = entry.file_name().to_str()?.parse::<i32>().ok()?;
            Some((session, claimed_start(&entry.path())?))
        })
        .filter(|(session, start)| is_of_the_claim(*session, *start))
        .flat_map(|(session, start)| groups_of(session, start))
        .collect()
}

/// The start time of the process `pid`, in clock ticks since boot.
#[cfg(target_os = "linux")]
pub(crate) fn start_of(pid: i32) -> Option<u64> {
    stat_of(pid).map(|stat| stat.start)
}

/// Whether the pid `session` is the leader of the session that started at
/// `start`, or no process: not one that got the pid later.
#[cfg(target_os = "linux")]
fn is_of_the_claim(session: i32, start: u64) -> bool {
    stat_of(session).is_none_or(|leader| leader.start == start && leader.session == session)
}

/// What /proc shows of a process.
#[cfg(target_os = "linux")]
struct Stat {
    group: i32,
    session: i32,
    /// Clock ticks since boot.
    start: u64,
    /// A zombie: it ended and waits for its parent.
    ended: bool,
}

/// What /proc shows of `pid`.
#[cfg(target_os = "linux")]
fn stat_of(pid: i32) -> Option<Stat> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // After the name in parentheses: state, ppid, pgrp, session, and the
    // start time as the 20th field.
    let fields: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
    Some(Stat {
        ended: *fields.first()? == "Z",
        group: fields.get(2)?.parse().ok()?,
        session: fields.get(3)?.parse().ok()?,
        start: fields.get(19)?.parse().ok()?,
    })
}

/// Whether `leader` leads its own session and its command line names a
/// file of `copy`.
#[cfg(target_os = "linux")]
fn started_from(leader: i32, copy: &Path) -> bool {
    stat_of(leader).is_some_and(|stat| stat.session == leader) && names_the_copy(leader, copy)
}

/// Whether the command line of `pid` names a file of `copy`.
#[cfg(target_os = "linux")]
fn names_the_copy(pid: i32, copy: &Path) -> bool {
    let Ok(line) = std::fs::read(format!("/proc/{pid}/cmdline")) else {
        return false;
    };
    let copy = copy.as_os_str().as_encoded_bytes();
    line.split(|byte| *byte == 0)
        .any(|argument| argument.starts_with(copy) && argument.get(copy.len()) == Some(&b'/'))
}

#[cfg(test)]
#[cfg(target_os = "linux")]
mod tests {
    use super::*;

    #[test]
    fn a_process_that_names_no_file_of_the_copy_is_not_signalled() {
        let mut child = std::process::Command::new("setsid")
            .args(["sleep", "30"])
            .spawn()
            .expect("a sleep in a session of its own");
        let pid = i32::try_from(child.id()).expect("a pid");
        let sessions = tempfile::tempdir().expect("sessions");
        let copy = tempfile::tempdir().expect("copy");
        std::fs::write(sessions.path().join(pid.to_string()), "").expect("a claim");
        // sleep: setsid execs sleep, which then leads its session.
        std::thread::sleep(std::time::Duration::from_millis(200));

        end_sessions(sessions.path(), copy.path());
        let still = !ends(&mut child);

        assert!(still, "a session the copy did not start was ended");
    }

    /// A script `name` in the folder `folder` that waits 30 s, and the
    /// claim of its pid in a folder of sessions.
    fn waiting_script(folder: &Path, name: &str) -> std::path::PathBuf {
        std::fs::create_dir_all(folder).expect("the folder");
        let script = folder.join(name);
        std::fs::write(&script, "sleep 30\n").expect("the script");
        script
    }

    fn claim(sessions: &Path, child: &std::process::Child) {
        let pid = child.id().to_string();
        std::fs::write(sessions.join(pid), "").expect("a claim");
        // sleep: setsid execs sh, which then leads its session.
        std::thread::sleep(std::time::Duration::from_millis(200));
    }

    /// Whether `child` ends within 1 s. It is ended after that.
    fn ends(child: &mut std::process::Child) -> bool {
        for _ in 0..10 {
            if child.try_wait().expect("ask").is_some() {
                return true;
            }
            // sleep: a signalled process ends a moment later; no event says when.
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let _ = child.kill();
        let _ = child.wait();
        false
    }

    /// Whether the process `pid` is gone within 1 s.
    fn gone(pid: i32) -> bool {
        for _ in 0..10 {
            // SAFETY: signal 0 only asks whether the process is there.
            if unsafe { libc::kill(pid, 0) } != 0 {
                return true;
            }
            // sleep: an orphan is reaped by init a moment later; no event says when.
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        false
    }

    #[test]
    fn a_stopped_session_a_script_of_the_copy_leads_is_ended_with_its_group() {
        let root = tempfile::tempdir().expect("root");
        let copy = root.path().join("copy");
        std::fs::create_dir_all(&copy).expect("the copy");
        let script = copy.join("stay.sh");
        // The script starts a process of its group and waits for it.
        std::fs::write(&script, "sleep 30 &\necho $! > \"$1\"\nwait\n").expect("the script");
        let started = root.path().join("started");
        let sessions = tempfile::tempdir().expect("sessions");
        let mut child = std::process::Command::new("setsid")
            .arg("sh")
            .arg(&script)
            .arg(&started)
            .spawn()
            .expect("a script in a session of its own");
        claim(sessions.path(), &child);
        let pid = i32::try_from(child.id()).expect("a pid");
        let member: i32 = std::fs::read_to_string(&started)
            .expect("the pid the script started")
            .trim()
            .parse()
            .expect("a pid");
        // SAFETY: the group is of the child this test started.
        unsafe { libc::kill(-pid, libc::SIGSTOP) };

        end_sessions(sessions.path(), &copy);

        let leader_ended = ends(&mut child);
        let member_gone = gone(member);
        // SAFETY: the pid is of a process this test started. A failed run
        // leaves nothing behind.
        unsafe { libc::kill(member, libc::SIGKILL) };
        assert!(leader_ended, "the leader of the session still runs");
        assert!(member_gone, "a process of the group still runs");
    }

    #[test]
    fn a_script_of_the_copy_that_leads_no_session_is_not_signalled() {
        use std::os::unix::process::CommandExt;

        let root = tempfile::tempdir().expect("root");
        let copy = root.path().join("copy");
        let script = waiting_script(&copy, "stay.sh");
        let sessions = tempfile::tempdir().expect("sessions");
        // It leads a process group of its own, in the session of this test.
        let mut child = std::process::Command::new("sh")
            .arg(&script)
            .process_group(0)
            .spawn()
            .expect("a script in the session of this test");
        claim(sessions.path(), &child);

        end_sessions(sessions.path(), &copy);

        let still = !ends(&mut child);
        assert!(still, "a process that leads no session was signalled");
    }

    #[test]
    fn a_session_of_a_folder_whose_name_starts_like_the_copy_is_not_ended() {
        let root = tempfile::tempdir().expect("root");
        let copy = root.path().join("copy");
        let script = waiting_script(&root.path().join("copy-next"), "stay.sh");
        let sessions = tempfile::tempdir().expect("sessions");
        let mut child = std::process::Command::new("setsid")
            .arg("sh")
            .arg(&script)
            .spawn()
            .expect("a script in a session of its own");
        claim(sessions.path(), &child);

        end_sessions(sessions.path(), &copy);

        let still = !ends(&mut child);
        assert!(still, "a session of another folder was ended");
    }

    /// A session whose leader left a script of `folder` behind: the
    /// leader starts it in the background and ends. Returns the pid of
    /// the script left and of the leader.
    fn orphaned_session(folder: &Path, root: &Path) -> (i32, i32) {
        std::fs::create_dir_all(folder).expect("the folder");
        let lead = folder.join("lead.sh");
        let stay = folder.join("stay.sh");
        std::fs::write(&stay, "sleep 30\n").expect("the script left");
        std::fs::write(
            &lead,
            "sh \"$(dirname \"$0\")/stay.sh\" &\necho $! > \"$1\"\necho $$ > \"$1.leader\"\n",
        )
        .expect("the leader");
        let started = root.join("started");
        let mut leader = std::process::Command::new("setsid")
            .arg("sh")
            .arg(&lead)
            .arg(&started)
            .spawn()
            .expect("a leader in a session of its own");
        leader.wait().expect("the leader ends");
        let read = |path: &Path| -> i32 {
            std::fs::read_to_string(path)
                .expect("a pid")
                .trim()
                .parse()
                .expect("a pid")
        };
        (read(&started), read(&root.join("started.leader")))
    }

    #[test]
    fn the_members_a_gone_leader_left_of_a_script_of_the_copy_are_ended() {
        let root = tempfile::tempdir().expect("root");
        let copy = root.path().join("copy");
        let (member, leader) = orphaned_session(&copy, root.path());
        let sessions = tempfile::tempdir().expect("sessions");
        std::fs::write(sessions.path().join(leader.to_string()), "").expect("a claim");

        end_sessions(sessions.path(), &copy);

        let member_gone = gone(member);
        // SAFETY: the pid is of a process this test started. A failed run
        // leaves nothing behind.
        unsafe { libc::kill(-leader, libc::SIGKILL) };
        assert!(member_gone, "a process the gone leader left still runs");
    }

    #[test]
    fn the_members_a_gone_leader_left_of_another_folder_are_not_signalled() {
        let root = tempfile::tempdir().expect("root");
        let copy = root.path().join("copy");
        let (member, leader) = orphaned_session(&root.path().join("copy-next"), root.path());
        let sessions = tempfile::tempdir().expect("sessions");
        std::fs::write(sessions.path().join(leader.to_string()), "").expect("a claim");

        end_sessions(sessions.path(), &copy);

        let member_gone = gone(member);
        // SAFETY: the group is of the processes this test started.
        unsafe { libc::kill(-leader, libc::SIGKILL) };
        assert!(!member_gone, "a session of another folder was ended");
    }

    /// The shared file of the bundled scripts that claims a session.
    fn session_lib() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugins/lib/session.sh")
    }

    /// A session that claims itself in `sessions` with `claim_session`,
    /// starts a script of `folder` in its session and one in a session of
    /// its own, and ends. Returns the pids of the two scripts left.
    fn claimed_session(folder: &Path, sessions: &Path, root: &Path) -> (i32, i32) {
        std::fs::create_dir_all(folder).expect("the folder");
        let lead = folder.join("lead.sh");
        std::fs::write(folder.join("stay.sh"), "sleep 30\n").expect("the script left");
        std::fs::write(
            &lead,
            format!(
                ". {lib}\nclaim_session \"$2\"\nsh \"$(dirname \"$0\")/stay.sh\" &\n\
                 echo $! > \"$1\"\nsetsid sh \"$(dirname \"$0\")/stay.sh\" &\n\
                 echo $! > \"$1.other\"\n",
                lib = session_lib().display()
            ),
        )
        .expect("the leader");
        let started = root.join("started");
        let mut leader = std::process::Command::new("setsid")
            .arg("sh")
            .arg(&lead)
            .arg(&started)
            .arg(sessions)
            .spawn()
            .expect("a leader in a session of its own");
        leader.wait().expect("the leader ends");
        let read = |path: &Path| -> i32 {
            std::fs::read_to_string(path)
                .expect("a pid")
                .trim()
                .parse()
                .expect("a pid")
        };
        (read(&started), read(&root.join("started.other")))
    }

    #[test]
    fn the_members_a_gone_leader_left_are_ended_by_the_session_its_claim_names() {
        let root = tempfile::tempdir().expect("root");
        let copy = root.path().join("copy");
        let sessions = tempfile::tempdir().expect("sessions");
        // The scripts name no file of the copy, as a k6 of a load folder.
        let (member, other) =
            claimed_session(&root.path().join("load"), sessions.path(), root.path());
        // sleep: the scripts the leader started in the background start.
        std::thread::sleep(std::time::Duration::from_millis(200));

        end_sessions(sessions.path(), &copy);

        let member_gone = gone(member);
        let other_stays = !gone(other);
        // SAFETY: the pids are of processes this test started. A failed run
        // leaves nothing behind.
        unsafe {
            libc::kill(member, libc::SIGKILL);
            libc::kill(other, libc::SIGKILL);
        }
        assert!(member_gone, "a process the gone leader left still runs");
        assert!(other_stays, "a process of another session was ended");
    }

    #[test]
    fn a_claim_whose_start_time_is_not_of_its_process_is_not_signalled() {
        let root = tempfile::tempdir().expect("root");
        let copy = root.path().join("copy");
        let script = waiting_script(&copy, "stay.sh");
        let sessions = tempfile::tempdir().expect("sessions");
        let mut child = std::process::Command::new("setsid")
            .arg("sh")
            .arg(&script)
            .spawn()
            .expect("a script of the copy in a session of its own");
        claim(sessions.path(), &child);
        // The pid as a later process that got it again: another start time.
        std::fs::write(sessions.path().join(child.id().to_string()), "1\n").expect("a claim");

        end_sessions(sessions.path(), &copy);

        let still = !ends(&mut child);
        assert!(
            still,
            "a process that started after the claim was signalled"
        );
    }
}

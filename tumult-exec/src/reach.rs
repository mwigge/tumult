//! Whom Tumult may signal of what a run left, and what is left of it. This
//! is the only place of the crate that signals a process it did not start
//! itself just now.
//!
//! A script that starts a process to outlive its step, and the runner for
//! the load of a run, name the session of that process with a file in the
//! private folder of the run: a claim. The file name is the pid of the
//! leader, and the file holds its start time. A step can write any claim it
//! likes, so a claim says where to look and never whom to kill. A process
//! gets a signal only when all of this holds at that moment:
//!
//! - it is in a claimed session, and started no earlier than the claim says;
//! - its own environment names a path in the private folder of the run: the
//!   name of the folder is random, each step gets it, and a process inherits
//!   its environment;
//! - it is not pid 1, this process, or a parent of this process.
//!
//! Tumult takes hold of the process first (a pidfd), then checks it, then
//! signals the one it holds. No signal goes to a number, a group or a
//! session.
//!
//! Every other process that names a folder of the run, or that is in a
//! claimed session, gets no signal. It counts as left ([`Look`]).

use std::collections::BTreeSet;
use std::fs::File;
use std::io::Read as _;
use std::os::fd::{AsRawFd as _, FromRawFd as _, OwnedFd};
use std::os::unix::ffi::OsStrExt as _;
use std::path::Path;

use tumult_core::spawn::proc::{stat_of, text_of, Stat};

/// The most claims of one run that are read.
const MOST_CLAIMS: usize = 1024;

/// The most names that are read in a folder of claims.
const MOST_NAMES: usize = MOST_CLAIMS * 2;

/// The most bytes of a claim: a start time and its line end fit well.
const CLAIM_BYTES: u64 = 32;

/// A claimed session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Claim {
    session: i32,
    /// When its leader started, in clock ticks since boot. `None` for a
    /// claim that does not say it.
    start: Option<u64>,
}

/// What one look at the processes of this host found of a run.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Look {
    /// The processes whose environment names a folder of the run.
    pub(crate) named: BTreeSet<i32>,
    /// The processes that may come from the run and do not show it: a
    /// member of a claimed session that fails a check, or a process in the
    /// control group of the run whose environment can not be read.
    pub(crate) unclear: BTreeSet<i32>,
    /// Why the claims do not tell everything.
    pub(crate) odd: Option<&'static str>,
}

impl Look {
    /// Whether nothing of the run is left.
    pub(crate) fn is_clean(&self) -> bool {
        self.named.is_empty() && self.unclear.is_empty() && self.odd.is_none()
    }
}

/// What to look for: the folders of a run, and where and since when its
/// processes ran.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Sought<'a> {
    /// The private folder of the run.
    pub(crate) folder: Option<&'a Path>,
    /// Whether its claims count: only where its pids mean the same.
    pub(crate) claims: bool,
    /// The folder of the `HOME` of its steps.
    pub(crate) home: Option<&'a Path>,
    /// When the run began, in clock ticks since boot.
    pub(crate) since: Option<u64>,
    /// The control group of the process that ran it.
    pub(crate) group: Option<&'a str>,
    /// Whether this process ran it.
    pub(crate) own: bool,
    /// The programs of its steps that did not end when they were told to.
    pub(crate) stuck: Option<&'a BTreeSet<i32>>,
}

/// Signal what the claims of the run reach, then look at what is there.
///
/// # Errors
///
/// `/proc` can not be listed.
pub(crate) fn end_and_look(sought: Sought<'_>) -> std::io::Result<Look> {
    let (claims, mut odd) = sought
        .folder
        .filter(|_| sought.claims)
        .map_or((Vec::new(), None), claims_of);
    let spared = spared();
    let mut look = Look::default();
    let mut read = BTreeSet::new();
    for _ in 0..MOST_LISTS {
        // A process that starts another one and ends while the first ones are
        // read is not there any more, and the other one is not in the list.
        let new: Vec<i32> = pids()?
            .into_iter()
            .filter(|pid| read.insert(*pid))
            .collect();
        if new.is_empty() {
            break;
        }
        for pid in new {
            look_at(pid, &sought, &claims, &spared, &mut look);
        }
    }
    look.odd = odd.take();
    Ok(look)
}

/// Look at the process `pid`: signal it when a claim reaches it, and note in
/// `look` when it is of the run or may be.
fn look_at(
    pid: i32,
    sought: &Sought<'_>,
    claims: &[Claim],
    spared: &BTreeSet<i32>,
    look: &mut Look,
) {
    let Some(stat) = stat_of(pid).filter(|stat| !stat.ended) else {
        return;
    };
    let environment = environment_of(pid);
    let named = environment.names(sought.folder) || environment.names(sought.home);
    let claim = claims
        .iter()
        .find(|claim| claim.session == stat.session && !given_again(**claim));
    if let (Some(claim), Some(folder)) = (claim, sought.folder) {
        if !spared.contains(&pid) && end(pid, *claim, folder) {
            // It is gone a moment later. The next look says whether.
            look.named.insert(pid);
            return;
        }
    }
    if named {
        look.named.insert(pid);
    } else if claim.is_some()
        || (may_be_hidden(pid, &stat, &environment, sought)
            && !started_by_another(pid, &stat, sought, spared))
    {
        look.unclear.insert(pid);
    }
}

/// End the process `pid` when it is a member of the session of `claim` that
/// comes from the run of the private folder `folder`. Whether it got the
/// signal.
fn end(pid: i32, claim: Claim, folder: &Path) -> bool {
    // Held from here on. The number may mean another process by now, and
    // does not change its meaning while this one is not reaped.
    let Some(held) = Held::of(pid) else {
        return false;
    };
    let fits = stat_of(pid).is_some_and(|stat| {
        stat.session == claim.session && claim.start.is_none_or(|start| stat.start >= start)
    }) && environment_of(pid).names(Some(folder));
    // What was read is of the held process only if that one is still there.
    // The signal itself tells: it fails for a held process that ended.
    let sent = fits && held.kill();
    if sent {
        tracing::info!(
            name: "run.process.ended",
            target: tumult_core::tool_policy::SERVICE_ONLY,
            { process.pid = pid, session = claim.session },
            "a process that a run left in a session it claimed was ended"
        );
    }
    sent
}

/// Whether the pid of `claim` is a leader that started at another time: the
/// claimed session ended, and this one is of somebody else.
fn given_again(claim: Claim) -> bool {
    let Some(start) = claim.start else {
        return false;
    };
    stat_of(claim.session)
        .is_some_and(|leader| leader.start != start || leader.session != claim.session)
}

/// Whether a process whose environment can not be read may come from the
/// run: it started after the run began, in the control group of the run,
/// which a process inherits. Kernel threads and processes of other services
/// are in another one.
fn may_be_hidden(pid: i32, stat: &Stat, environment: &Environment, sought: &Sought<'_>) -> bool {
    let (Environment::Hidden, Some(since), Some(group)) = (environment, sought.since, sought.group)
    else {
        return false;
    };
    stat.start >= since && control_group_of(&pid.to_string()).as_deref() == Some(group)
}

/// The most lists of the pids in one look: each after the first one has only
/// the pids that are new.
const MOST_LISTS: usize = 16;

/// The most parents that are asked who started a process.
const MOST_PARENTS: usize = 64;

/// Whether a process whose environment can not be read shows by its parent
/// that another run, or somebody else, started it: the `ping` of a run
/// beside this one hides its environment too. A process that the run left
/// alone gets a new parent, which is above this process. So the line of its
/// parents tells, up to one that names a run or that was there before this
/// run began. A parent that hides itself, as `sudo` does, or that names no
/// run, as a shell with a small environment, is asked for its own parent.
/// The parents of this process were there before it, and so before the run,
/// also when they started in the tick in which the run began.
/// Only a look of the process that ran the run can tell.
fn started_by_another(pid: i32, stat: &Stat, sought: &Sought<'_>, spared: &BTreeSet<i32>) -> bool {
    if !sought.own {
        return false;
    }
    if spared.contains(&pid) {
        return true;
    }
    let me = std::process::id();
    let (mut child, mut parent) = (pid, stat.parent);
    for _ in 0..MOST_PARENTS {
        if u32::try_from(parent) == Ok(me) {
            // The steps of this run ended, but for one that is stuck. As
            // process 1 this one also gets processes that were left alone.
            return me != 1 && !sought.stuck.is_some_and(|stuck| stuck.contains(&child));
        }
        if spared.contains(&parent) {
            return false;
        }
        let environment = environment_of(parent);
        if environment.names(sought.folder) || environment.names(sought.home) {
            return false;
        }
        if environment.names_a_run() {
            return true;
        }
        let Some(above) = stat_of(parent) else {
            return false;
        };
        if was_there_before(above.start, sought.since) {
            return true;
        }
        (child, parent) = (parent, above.parent);
    }
    false
}

/// Whether a process that started at `start` was there before a run that began
/// at `since`. In the same tick the run may have started it.
fn was_there_before(start: u64, since: Option<u64>) -> bool {
    since.is_some_and(|since| start < since)
}

/// The processes that never get a signal, whatever a claim says: pid 1, this
/// process and its parents.
fn spared() -> BTreeSet<i32> {
    let mut spared = BTreeSet::from([0, 1]);
    let mut next = i32::try_from(std::process::id()).ok();
    while let Some(pid) = next.filter(|pid| spared.insert(*pid)) {
        next = stat_of(pid).map(|stat| stat.parent);
    }
    spared
}

/// The pids of this pid space.
fn pids() -> std::io::Result<Vec<i32>> {
    Ok(std::fs::read_dir("/proc")?
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
        .collect())
}

/// A process that is held by a pidfd: a signal through it reaches this
/// process and no other, also when its number was given again.
struct Held(OwnedFd);

impl Held {
    fn of(pid: i32) -> Option<Self> {
        // SAFETY: pidfd_open takes a number and flags, and gives a new
        // descriptor or -1.
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
        let fd = i32::try_from(fd).ok().filter(|fd| *fd >= 0)?;
        // SAFETY: the kernel just gave this descriptor to nobody else.
        Some(Self(unsafe { OwnedFd::from_raw_fd(fd) }))
    }

    /// Send SIGKILL. `false` when the process ended already.
    fn kill(&self) -> bool {
        // SAFETY: the descriptor is open, and no siginfo is given.
        let sent = unsafe {
            libc::syscall(
                libc::SYS_pidfd_send_signal,
                self.0.as_raw_fd(),
                libc::SIGKILL,
                std::ptr::null::<libc::siginfo_t>(),
                0,
            )
        };
        sent == 0
    }
}

/// The control group of the process `pid`, or of `self`.
pub(crate) fn control_group_of(pid: &str) -> Option<String> {
    text_of(pid, "cgroup")
}

/// The name of the program of the process `pid`.
pub(crate) fn program_of(pid: i32) -> String {
    text_of(&pid.to_string(), "comm")
        .map_or_else(|| "unknown".into(), |name| name.trim().to_string())
}

/// The environment a process was started with.
enum Environment {
    Read(Vec<u8>),
    /// It is there and may not be read: the process is of another user, or
    /// hides itself.
    Hidden,
    Gone,
}

/// The environment of the process `pid`. The main thread of a program can end
/// while others work on: it then has none, and theirs is the one.
fn environment_of(pid: i32) -> Environment {
    let threads = std::fs::read_dir(format!("/proc/{pid}/task"));
    let of_a_thread = threads
        .into_iter()
        .flatten()
        .flatten()
        .map(|thread| environment_at(&thread.path().join("environ").display().to_string()));
    first_that_tells(environment_at(&format!("/proc/{pid}/environ")), of_a_thread)
}

/// `of_the_program` when it was read and holds something, else the first of a
/// thread that does. A kernel can refuse the environment of a main thread
/// that ended, as if the program hid itself: the threads are asked then too.
fn first_that_tells(
    of_the_program: Environment,
    of_the_threads: impl Iterator<Item = Environment>,
) -> Environment {
    let mut told = of_the_program;
    for of_a_thread in of_the_threads {
        if matches!(&told, Environment::Read(read) if !read.is_empty()) {
            break;
        }
        if of_a_thread.tells() {
            told = of_a_thread;
        }
    }
    told
}

fn environment_at(path: &str) -> Environment {
    match std::fs::read(path) {
        Ok(read) => Environment::Read(read),
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => Environment::Hidden,
        Err(_) => Environment::Gone,
    }
}

impl Environment {
    /// Whether it was read and holds something, or is known to be hidden.
    fn tells(&self) -> bool {
        match self {
            Self::Read(environment) => !environment.is_empty(),
            Self::Hidden => true,
            Self::Gone => false,
        }
    }

    /// Whether a value names the folder of any run.
    fn names_a_run(&self) -> bool {
        const OF_A_RUN: &[u8] = b"/tumult-run-";
        matches!(self, Self::Read(environment)
            if environment.windows(OF_A_RUN.len()).any(|part| part == OF_A_RUN))
    }

    /// Whether a value names `folder` or a path in it.
    fn names(&self, folder: Option<&Path>) -> bool {
        let (Self::Read(environment), Some(folder)) = (self, folder) else {
            return false;
        };
        names_a_path_in(environment, folder.as_os_str().as_bytes())
    }
}

/// Whether `environment` holds the whole path `folder`: it starts a value or
/// a part of a list or of a setting (after `=`, `:` or `,`), and ends there or
/// goes on with a `/`. A folder whose name only starts the same is another.
fn names_a_path_in(environment: &[u8], folder: &[u8]) -> bool {
    if folder.is_empty() {
        return false;
    }
    environment
        .windows(folder.len())
        .enumerate()
        .filter(|(_, window)| *window == folder)
        .any(|(at, _)| {
            let before = at.checked_sub(1).map(|before| environment[before]);
            let after = environment.get(at + folder.len());
            matches!(before, Some(b'=' | b':' | b','))
                && matches!(after, None | Some(b'/' | 0 | b':' | b','))
        })
}

// ── The claims, read as the text of somebody else ─────────────

/// The claims in the private folder `folder`, and why they do not tell
/// everything. A folder that is gone has none. Every part of the way is
/// opened from the one before it, with no link followed and no wait.
fn claims_of(folder: &Path) -> (Vec<Claim>, Option<&'static str>) {
    let private = match open(libc::AT_FDCWD, folder.as_os_str().as_bytes(), true) {
        Ok(private) => private,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return (Vec::new(), None),
        Err(_) => return (Vec::new(), Some(NOT_PRIVATE)),
    };
    if !is_private(&private) {
        return (Vec::new(), Some(NOT_PRIVATE));
    }
    let mut claims = BTreeSet::new();
    let mut odd = None;
    let (parts, all_parts) = names_in(&private);
    if !all_parts {
        odd = Some(TOO_MANY);
    }
    for part in parts {
        let sessions = open(private.as_raw_fd(), &part, true)
            .and_then(|part| open(part.as_raw_fd(), b"run", true))
            .and_then(|run| open(run.as_raw_fd(), b"sessions", true));
        let sessions = match sessions {
            Ok(sessions) => sessions,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => {
                odd = Some(NOT_READ);
                continue;
            }
        };
        let (names, all_names) = names_in(&sessions);
        if !all_names {
            odd = Some(TOO_MANY);
        }
        for session in names.iter().filter_map(|name| pid_in(name)) {
            if claims.len() >= MOST_CLAIMS {
                return (claims.into_iter().collect(), Some(TOO_MANY));
            }
            let Some((claim, unread)) = claim_in(&sessions, session) else {
                continue;
            };
            odd = unread.or(odd);
            claims.insert(claim);
        }
    }
    (claims.into_iter().collect(), odd)
}

const NOT_READ: &str = "the claims of the run can not be read";
const NOT_PRIVATE: &str = "the private folder of the run has another owner or mode";
const TOO_MANY: &str = "the run holds more claims than Tumult reads";

/// The pid that the name of a claim is: digits only, above 1.
fn pid_in(name: &[u8]) -> Option<i32> {
    let text = std::str::from_utf8(name).ok()?;
    if !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok().filter(|pid| *pid > 1)
}

/// The claim of `session` in the open folder `sessions`, and why it does not
/// tell everything. `None` when it is gone: its script removed it since the
/// names were read. The plan of a run that waits counts it still
/// ([`crate::left_behind`]).
fn claim_in(sessions: &File, session: i32) -> Option<(Claim, Option<&'static str>)> {
    match start_in(sessions, session.to_string().as_bytes()) {
        Ok(start) => Some((Claim { session, start }, None)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => Some((
            Claim {
                session,
                start: None,
            },
            Some(NOT_READ),
        )),
    }
}

/// The start time in the first bytes of the claim `name` of the folder
/// `sessions`, when it holds one.
///
/// # Errors
///
/// It is no regular file of this user with one name, or can not be read.
fn start_in(sessions: &File, name: &[u8]) -> std::io::Result<Option<u64>> {
    use std::os::unix::fs::MetadataExt as _;
    let claim = open(sessions.as_raw_fd(), name, false)?;
    let found = claim.metadata()?;
    if !found.is_file() || found.uid() != own_user() || found.nlink() != 1 {
        return Err(std::io::Error::other("no file of its own"));
    }
    let mut bytes = Vec::new();
    claim.take(CLAIM_BYTES).read_to_end(&mut bytes)?;
    let text = std::str::from_utf8(&bytes).unwrap_or_default();
    Ok(text.trim().parse().ok())
}

/// Whether the open folder is one that only this user may use.
fn is_private(folder: &File) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    folder
        .metadata()
        .is_ok_and(|found| found.uid() == own_user() && found.mode() & 0o777 == 0o700)
}

fn own_user() -> u32 {
    // SAFETY: geteuid takes nothing and can not fail.
    unsafe { libc::geteuid() }
}

/// How a file is opened: no link followed, no wait.
const FILE: libc::c_int = libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC;

/// How a folder is opened.
const FOLDER: libc::c_int = FILE | libc::O_DIRECTORY;

/// Open `name` in the open folder `at` to read, with no link followed and no
/// wait for a writer of a fifo.
fn open(at: libc::c_int, name: &[u8], folder: bool) -> std::io::Result<File> {
    let name = std::ffi::CString::new(name)
        .map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
    let flags = if folder { FOLDER } else { FILE };
    // SAFETY: `name` is a C string that lives through the call.
    let fd = unsafe { libc::openat(at, name.as_ptr(), flags) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: the kernel just gave this descriptor to nobody else.
    Ok(unsafe { File::from_raw_fd(fd) })
}

/// The names in the open folder, a bounded number of them, and whether these
/// are all.
fn names_in(folder: &File) -> (Vec<Vec<u8>>, bool) {
    let Ok(entries) = std::fs::read_dir(format!("/proc/self/fd/{}", folder.as_raw_fd())) else {
        return (Vec::new(), false);
    };
    let mut names = Vec::new();
    for entry in entries {
        let Ok(entry) = entry else {
            return (names, false);
        };
        if names.len() >= MOST_NAMES {
            return (names, false);
        }
        names.push(entry.file_name().as_bytes().to_vec());
    }
    (names, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_main_thread_that_may_not_be_read_leaves_the_word_to_the_other_threads() {
        let read = |text: &str| Environment::Read(text.into());
        let told = |program, threads: Vec<Environment>| match first_that_tells(
            program,
            threads.into_iter(),
        ) {
            Environment::Read(read) => String::from_utf8(read).unwrap(),
            Environment::Hidden => "hidden".into(),
            Environment::Gone => "gone".into(),
        };
        // The first thread is the main one: a kernel answers the same for it.
        assert_eq!(
            told(Environment::Hidden, vec![Environment::Hidden, read("A=1")]),
            "A=1"
        );
        assert_eq!(told(read(""), vec![read(""), read("A=1")]), "A=1");
        assert_eq!(told(read("A=1"), vec![Environment::Hidden]), "A=1");
        assert_eq!(
            told(Environment::Hidden, vec![Environment::Hidden]),
            "hidden"
        );
        assert_eq!(
            told(read(""), vec![Environment::Hidden, read("")]),
            "hidden"
        );
        assert_eq!(told(Environment::Gone, vec![]), "gone");
    }

    #[test]
    fn an_environment_names_a_folder_by_its_whole_name_only() {
        for (environment, want) in [
            ("A=1\0TUMULT_RUN_DIR=/tmp/run-ab/0/run\0", true),
            ("HOME=/tmp/run-ab\0", true),
            ("HOME=/tmp/run-ab", true),
            ("PATH=/usr/bin:/tmp/run-ab/bin\0", true),
            ("PATH=/tmp/run-ab:/usr/bin\0", true),
            ("OUT=json=/tmp/run-ab/x\0", true),
            ("HOME=/tmp/run-abc/0\0", false),
            ("HOME=/tmp/run-ab2\0", false),
            ("HOME=/other/tmp/run-ab/0\0", false),
            ("HOME=/tmp/run-a\0", false),
            ("", false),
        ] {
            assert_eq!(
                names_a_path_in(environment.as_bytes(), b"/tmp/run-ab"),
                want,
                "{environment:?}"
            );
        }
        assert!(!names_a_path_in(b"HOME=/tmp", b""));
    }

    /// A main thread that ended has no environment, or an empty one: another
    /// thread is asked then.
    #[test]
    fn an_empty_environment_tells_as_little_as_none() {
        for (environment, tells) in [
            (Environment::Read(Vec::new()), false),
            (Environment::Read(b"A=1\0".to_vec()), true),
            (Environment::Hidden, true),
            (Environment::Gone, false),
        ] {
            assert_eq!(environment.tells(), tells);
        }
    }

    /// A script removes its own claim when it ends, also between the list of
    /// the names and the look at one.
    #[test]
    fn a_claim_that_is_gone_by_now_is_none_and_one_that_is_no_file_can_not_be_read() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::create_dir(folder.path().join("4243")).unwrap();
        let sessions = File::open(folder.path()).unwrap();

        assert!(claim_in(&sessions, 4242).is_none());
        let (claim, unread) = claim_in(&sessions, 4243).expect("it is there");
        assert_eq!((claim.session, claim.start), (4243, None));
        assert_eq!(unread, Some(NOT_READ));
    }

    #[test]
    fn a_process_of_the_tick_a_run_began_in_was_not_there_before() {
        for (start, since, before) in [
            (8, Some(9), true),
            (9, Some(9), false),
            (10, Some(9), false),
            (8, None, false),
        ] {
            assert_eq!(was_there_before(start, since), before, "{start}");
        }
    }

    #[test]
    fn an_environment_names_a_run_by_the_folder_of_any_run() {
        for (environment, want) in [
            (
                Environment::Read(b"HOME=/tmp/tumult-run-ab/home\0".to_vec()),
                true,
            ),
            (
                Environment::Read(b"TUMULT_RUN_DIR=/x/tumult-run-plugins-c/0/run".to_vec()),
                true,
            ),
            (
                Environment::Read(b"HOME=/home/tumult-runner\0A=my-tumult-run-x".to_vec()),
                false,
            ),
            (Environment::Read(Vec::new()), false),
            (Environment::Hidden, false),
        ] {
            assert_eq!(environment.names_a_run(), want);
        }
    }

    #[test]
    fn pid_one_this_process_and_its_parents_are_spared() {
        let me = i32::try_from(std::process::id()).unwrap();
        let parent = stat_of(me).unwrap().parent;

        let spared = spared();

        for pid in [0, 1, me, parent] {
            assert!(spared.contains(&pid), "{pid}: {spared:?}");
        }
    }

    #[test]
    fn only_a_plain_number_above_one_names_a_session() {
        assert_eq!(pid_in(b"4242"), Some(4242));
        for odd in ["0", "1", "-1", "+7", " 7", "7x", "", "99999999999"] {
            assert_eq!(pid_in(odd.as_bytes()), None, "{odd:?}");
        }
    }

    /// A folder that only this user may use, with the folder of its claims.
    fn private_folder() -> (tempfile::TempDir, std::path::PathBuf) {
        let folder = tempfile::Builder::new()
            .permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700))
            .tempdir()
            .unwrap();
        let sessions = folder.path().join("0/run/sessions");
        std::fs::create_dir_all(&sessions).unwrap();
        (folder, sessions)
    }

    #[test]
    fn a_claim_is_read_only_from_a_regular_file_with_one_name() {
        let (folder, sessions) = private_folder();
        std::fs::write(sessions.join("5"), "77\n").unwrap();
        std::fs::write(sessions.join("6"), " ".repeat(40) + "77").unwrap();
        std::os::unix::fs::symlink(sessions.join("5"), sessions.join("7")).unwrap();
        std::fs::create_dir(sessions.join("8")).unwrap();
        let fifo = std::ffi::CString::new(sessions.join("9").as_os_str().as_bytes()).unwrap();
        // SAFETY: the path is a C string that lives through the call.
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
        std::fs::write(sessions.join("10"), "word\n").unwrap();
        let clean = claims_of(folder.path());
        for odd in ["7", "8", "9"] {
            let (_, said) = claims_of(folder.path());
            assert_eq!(said, Some(NOT_READ), "{odd}");
            let path = sessions.join(odd);
            std::fs::remove_file(&path)
                .or_else(|_| std::fs::remove_dir(&path))
                .unwrap();
        }
        assert_eq!(claims_of(folder.path()).1, None, "only files are left");
        std::fs::hard_link(sessions.join("5"), sessions.join("a-name")).unwrap();
        assert_eq!(claims_of(folder.path()).1, Some(NOT_READ), "a second name");

        let (claims, _) = clean;
        let read: Vec<(i32, Option<u64>)> = claims
            .iter()
            .map(|claim| (claim.session, claim.start))
            .collect();
        assert_eq!(
            read,
            [
                (5, Some(77)),
                (6, None),
                (7, None),
                (8, None),
                (9, None),
                (10, None)
            ]
        );
    }

    #[test]
    fn a_part_without_claims_has_none_and_is_not_odd() {
        let (folder, _) = private_folder();
        std::fs::create_dir_all(folder.path().join("1/plugin/tree")).unwrap();
        std::fs::create_dir_all(folder.path().join("2/run")).unwrap();

        assert_eq!(claims_of(folder.path()), (Vec::new(), None));
    }

    #[test]
    fn a_link_on_the_way_to_the_claims_is_not_followed() {
        let (folder, _) = private_folder();
        let (other, sessions) = private_folder();
        std::fs::write(sessions.join("5"), "77\n").unwrap();
        std::os::unix::fs::symlink(other.path().join("0"), folder.path().join("1")).unwrap();

        // It is not followed, and it may hide a claim.
        assert_eq!(claims_of(folder.path()), (Vec::new(), Some(NOT_READ)));
        let link = folder.path().join("link");
        std::os::unix::fs::symlink(other.path(), &link).unwrap();
        assert_eq!(claims_of(&link), (Vec::new(), Some(NOT_PRIVATE)));
    }

    #[test]
    fn the_number_of_claims_is_bounded_and_the_look_says_so() {
        let (folder, sessions) = private_folder();
        for pid in 0..=MOST_CLAIMS {
            std::fs::write(sessions.join((pid + 100_000).to_string()), "1\n").unwrap();
        }

        let (claims, odd) = claims_of(folder.path());

        assert_eq!(claims.len(), MOST_CLAIMS);
        assert_eq!(odd, Some(TOO_MANY));
    }

    #[test]
    fn a_folder_is_read_with_twice_as_many_names_as_claims_and_no_more() {
        let folder = tempfile::tempdir().unwrap();
        let read = || names_in(&File::open(folder.path()).unwrap());
        for name in 0..2 * MOST_CLAIMS {
            std::fs::write(folder.path().join(name.to_string()), "").unwrap();
        }
        let (names, all) = read();
        assert_eq!((names.len(), all), (2 * MOST_CLAIMS, true));

        std::fs::write(folder.path().join("one-more"), "").unwrap();
        let (names, all) = read();
        assert_eq!((names.len(), all), (2 * MOST_CLAIMS, false));
    }

    /// A process in a session of its own, with `folder` in its environment
    /// when `named`.
    struct Session(std::process::Child);

    impl Session {
        fn new(folder: &Path, named: bool) -> Self {
            let mut command = std::process::Command::new("setsid");
            command.args(["sleep", "60"]);
            if named {
                command.env("TUMULT_RUN_DIR", folder.join("0/run"));
            }
            let child = command.spawn().unwrap();
            let pid = i32::try_from(child.id()).unwrap();
            for _ in 0..1000 {
                let leads = stat_of(pid).is_some_and(|stat| stat.session == pid);
                if leads && program_of(pid) == "sleep" {
                    break;
                }
                // sleep: poll interval; setsid leads its session, then it is
                // sleep a moment later.
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            Self(child)
        }

        fn pid(&self) -> i32 {
            i32::try_from(self.0.id()).unwrap()
        }

        /// Whether it ended within a moment.
        fn ends(&mut self) -> bool {
            for _ in 0..20 {
                if self.0.try_wait().unwrap().is_some() {
                    return true;
                }
                // sleep: a signalled process ends a moment later.
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            false
        }
    }

    impl Drop for Session {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn sought(folder: &Path) -> Sought<'_> {
        Sought {
            folder: Some(folder),
            claims: true,
            home: None,
            since: None,
            group: None,
            own: false,
            stuck: None,
        }
    }

    /// A process that hides its environment may come from a run that began
    /// before it, in the control group of the run.
    #[test]
    fn a_process_that_hides_itself_is_unclear_only_since_the_run_and_in_its_group() {
        let me = i32::try_from(std::process::id()).unwrap();
        let stat = stat_of(me).unwrap();
        let group = control_group_of("self").unwrap();
        let hidden = Environment::Hidden;
        let read = Environment::Read(b"A=1\0".to_vec());
        let nowhere = Path::new("/nowhere");
        for (environment, since, group, want) in [
            (&hidden, Some(stat.start), Some(group.as_str()), true),
            (&hidden, Some(stat.start + 1), Some(group.as_str()), false),
            (&hidden, Some(0), Some("another group"), false),
            (&hidden, None, Some(group.as_str()), false),
            (&hidden, Some(0), None, false),
            (&read, Some(0), Some(group.as_str()), false),
        ] {
            let sought = Sought {
                since,
                group,
                ..sought(nowhere)
            };
            assert_eq!(
                may_be_hidden(me, &stat, environment, &sought),
                want,
                "{since:?} {group:?}"
            );
        }
    }

    #[test]
    fn a_member_that_ended_and_is_not_reaped_yet_is_not_left() {
        let (folder, sessions) = private_folder();
        let mut session = Session::new(folder.path(), false);
        let pid = session.pid();
        std::fs::write(sessions.join(pid.to_string()), "\n").unwrap();
        let alive = end_and_look(sought(folder.path())).unwrap();
        session.0.kill().unwrap();
        for _ in 0..200 {
            if stat_of(pid).unwrap().ended {
                break;
            }
            // sleep: poll interval; a killed process is a zombie soon.
            std::thread::sleep(std::time::Duration::from_millis(10));
        }

        let look = end_and_look(sought(folder.path())).unwrap();

        session.0.wait().unwrap();
        assert!(!alive.is_clean());
        assert!(look.is_clean(), "{look:?}");
    }

    /// A process that hides its environment, by who its parent is.
    #[test]
    fn a_hidden_process_is_of_somebody_else_only_when_its_parent_shows_it() {
        let (folder, _) = private_folder();
        // A shell with a child, or one that leaves its child alone.
        let start = |run: &str, script: &str| {
            let mut shell = std::process::Command::new("sh")
                .args(["-c", script])
                .env("TUMULT_RUN_DIR", run)
                .stdout(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            let mut line = String::new();
            let mut said = std::io::BufReader::new(shell.stdout.take().unwrap());
            std::io::BufRead::read_line(&mut said, &mut line).unwrap();
            (shell, line.trim().parse::<i32>().unwrap())
        };
        let waits = "sleep 60 >&- & echo $!; wait";
        let ours = folder.path().join("0/run").display().to_string();
        let of_another = start("/another/run", waits);
        let of_the_run = start(&ours, waits);
        let mut left_alone = start(&ours, "sleep 60 >&- & echo $!");
        left_alone.0.wait().unwrap();
        let own = Sought {
            own: true,
            ..sought(folder.path())
        };
        let says = |pid: i32, sought: Sought<'_>| {
            started_by_another(pid, &stat_of(pid).unwrap(), &sought, &spared())
        };

        let child_of_this = i32::try_from(of_another.0.id()).unwrap();
        let stuck = std::collections::BTreeSet::from([child_of_this]);
        let with_a_stuck_step = Sought {
            stuck: Some(&stuck),
            ..own
        };
        let said = [
            says(child_of_this, with_a_stuck_step),
            says(of_another.1, own),
            says(child_of_this, own),
            says(of_the_run.1, own),
            says(left_alone.1, own),
            says(of_another.1, sought(folder.path())),
        ];
        for pid in [of_another.1, of_the_run.1, left_alone.1] {
            // SAFETY: a process that this test started, by its pid.
            unsafe { libc::kill(pid, libc::SIGKILL) };
        }
        for (mut shell, _) in [of_another, of_the_run] {
            shell.wait().unwrap();
        }

        assert_eq!(said, [false, true, true, false, false, false]);
    }

    /// The program that started this one can hide its environment, as `sudo`
    /// does, and start in the tick in which the run began.
    #[test]
    fn no_parent_of_the_process_that_ran_the_run_comes_from_it() {
        let folder = Path::new("/nowhere");
        let own = Sought {
            own: true,
            ..sought(folder)
        };
        let parent = stat_of(i32::try_from(std::process::id()).unwrap())
            .unwrap()
            .parent;
        let stat = stat_of(parent).unwrap();
        // The parents of the parent do not show who started it.
        let since = Some(stat.start);

        let said = [
            Sought { since, ..own },
            Sought {
                since,
                ..sought(folder)
            },
        ]
        .map(|sought| started_by_another(parent, &stat, &sought, &spared()));

        assert_eq!(said, [true, false]);
    }

    #[test]
    fn a_member_gets_a_signal_only_when_its_start_and_its_environment_fit() {
        let (folder, sessions) = private_folder();
        for (named, later, want) in [
            (true, 0, true),
            (false, 0, false),
            // The claim says that the session began after this member.
            (true, 1, false),
        ] {
            let mut session = Session::new(folder.path(), named);
            let start = stat_of(session.pid()).unwrap().start + later;
            let claim = Claim {
                session: session.pid(),
                start: Some(start),
            };

            let sent = end(session.pid(), claim, folder.path());

            assert_eq!(sent, want, "named: {named}, later: {later}");
            assert_eq!(session.ends(), want, "named: {named}, later: {later}");
        }
        drop(sessions);
    }

    #[test]
    fn a_member_that_does_not_show_the_run_is_unclear_and_a_stale_claim_is_not() {
        let (folder, sessions) = private_folder();
        let mut session = Session::new(folder.path(), false);
        let pid = session.pid();
        let file = sessions.join(pid.to_string());
        std::fs::write(&file, stat_of(pid).unwrap().start.to_string()).unwrap();

        let claimed = end_and_look(sought(folder.path())).unwrap();
        // The pid as a leader that got it later.
        std::fs::write(&file, "1\n").unwrap();
        let stale = end_and_look(sought(folder.path())).unwrap();

        assert!(!session.ends(), "a session of somebody else was ended");
        assert_eq!(claimed.unclear, BTreeSet::from([pid]));
        assert!(claimed.named.is_empty() && !claimed.is_clean());
        assert!(stale.is_clean(), "{stale:?}");
    }

    #[test]
    fn a_process_that_names_the_run_without_a_claim_is_left_and_not_signalled() {
        let (folder, _) = private_folder();
        let mut session = Session::new(folder.path(), true);

        let look = end_and_look(sought(folder.path())).unwrap();

        assert!(!session.ends());
        assert_eq!(look.named, BTreeSet::from([session.pid()]));
    }
}

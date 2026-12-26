//! One writer per lake: the writer lock, a lock on a file next to the lake.
//!
//! `DuckDB` locks the lake file for a read-write open with `fcntl`, and an
//! `fcntl` lock belongs to the process, not to the connection. A reader the
//! process opens on the same file turns that lock into a read lock, and
//! closing the reader drops every lock the process has on the file. The
//! daemon opens a reader for each request, so a running tumultd held no
//! lock at all, and a command in another process could write its lake.
//! The readers of a process now share the database of its writer, but the
//! locked reader of `/api/ask` still opens a database of its own: the lock
//! of `DuckDB` is no guard.
//!
//! The writer lock is a lock on `<lake>.lock` (the lake path with `.lock`
//! added), taken with [`File::try_lock`]: `flock` on Unix, `LockFileEx` on
//! Windows. That lock belongs to the open file, so no other open or close
//! in the process drops it, and the system drops it when the process ends,
//! also on a crash or a kill. The file stays: a stale lock file blocks
//! nothing.
//!
//! The lock says that a lake has a writer, not for how long. So each holder
//! says it in the file: the word `short` for one write, and `long` for a
//! process that stays, such as tumultd. It is written once the lock is held
//! and taken out before it is let go. A writer that is refused reads it: it
//! waits for a short one, and gives up on a long one. The word only makes a
//! wait longer: who may write is up to the lock alone. No word, and a word
//! that is not known, is a holder that has not said it yet, which on a busy
//! machine takes a while, or an older version, which says nothing: it gets
//! some seconds. The next holder writes over the word of a process that was
//! killed. The lock file is a regular file of the lake: a link or a pipe in its
//! place is refused, so no holder writes its word into another file. On Windows the lock keeps others from reading the file, and a file
//! that cannot be read counts as a long hold: there no writer waits for
//! another.
//!
//! A process takes the lock once per lake. Every writer of the process
//! shares it: the daemon holds it as long as it runs, and each writer it
//! opens takes a share. A writer in another process gets [`LakeInUse`].
//! A reader takes no share, so readers still work beside the daemon.
//!
//! A writer that waits for a reader of another process has a shared lock on
//! `<lake>.turn` meanwhile. Who opens the lake to read it looks there first
//! and lets that writer go before it, for a short time at most: a program
//! that reads on and on leaves the lake for a moment only, and the writer
//! would miss each of them. The system drops this lock too when its process
//! ends.

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// How long a process holds the lake it opens for writing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    /// For one write, such as the import of a journal. Others wait for it.
    OneWrite,
    /// For longer, or not known: a daemon, a run, a `GameDay`. Others are
    /// refused at once.
    Long,
}

impl Hold {
    /// What the lock file says of such a holder.
    const fn word(self) -> &'static [u8] {
        match self {
            Self::OneWrite => SHORT,
            Self::Long => LONG,
        }
    }
}

/// The word in the lock file of a process that holds the lake for one write.
const SHORT: &[u8] = b"short";

/// The word in the lock file of a process that holds the lake for longer.
const LONG: &[u8] = b"long";

/// How long a writer waits for the readers of other processes.
const WAIT: Duration = Duration::from_secs(10);

/// How much longer it waits while writers with the word [`SHORT`] are in the
/// way: each lets go after its write, but several may be in the queue, and on
/// a busy machine one of them takes seconds.
const QUEUE: Duration = Duration::from_secs(50);

/// How much longer a write of one thing waits while a reader is in the way.
/// One question to the lake may take 30 seconds, and what is written here has
/// happened already: a run that is over is not run again to store it.
const READ: Duration = Duration::from_secs(30);

/// How long the tries go on while a writer with the word [`LONG`] holds the
/// lock: the time of one try of a daemon that waits for a reader, or of a
/// writer that has not yet written over the word of a killed daemon.
const GRACE: Duration = Duration::from_millis(500);

/// How long the tries go on while a writer that says nothing holds the lock:
/// time enough to write its word on a busy machine.
const SILENCE: Duration = Duration::from_secs(3);

/// The pause between two tries.
const PAUSE: Duration = Duration::from_millis(50);

/// How long an open for reading lets a writer that waits go first. The reads
/// that are open already may take longer, and this one waits for none.
const GIVE_WAY: Duration = Duration::from_secs(2);

/// When an open for writing that starts now stops waiting.
#[must_use]
pub fn write_deadline() -> Instant {
    Instant::now() + WAIT
}

/// The lock file of the lake at `lake`: its path with `.lock` added.
#[must_use]
pub fn lock_path(lake: &Path) -> PathBuf {
    beside(lake, ".lock")
}

/// The file that says that a writer of the lake at `lake` waits for a reader.
fn turn_path(lake: &Path) -> PathBuf {
    beside(lake, ".turn")
}

fn beside(lake: &Path, ending: &str) -> PathBuf {
    let mut path = lake.as_os_str().to_owned();
    path.push(ending);
    PathBuf::from(path)
}

/// Ask those who open the lake at `lake` to read it to let this writer go
/// first, until the file is dropped. `None` when that can not be said now:
/// the writer waits all the same.
pub(crate) fn ask_for_the_turn(lake: &Path) -> Option<File> {
    let asked = open_lock_file(&turn_path(lake)).and_then(|file| {
        file.try_lock_shared()?;
        Ok(file)
    });
    match asked {
        Ok(file) => Some(file),
        Err(error) => {
            tracing::debug!(
                name: "lake.turn.not_asked",
                { error.message = %error },
                "a writer waits for a reader and can not ask for its turn"
            );
            None
        }
    }
}

/// Let the writers go first that wait for the lake at `lake`, for
/// [`GIVE_WAY`] at most. No file means that no writer ever waited.
pub(crate) fn let_a_writer_go_first(lake: &Path) {
    let mut options = OpenOptions::new();
    options.read(true);
    let Ok(file) = open_regular(&turn_path(lake), options) else {
        return;
    };
    let end = Instant::now() + GIVE_WAY;
    // Only a writer that waits, or another reader that looks, refuses it.
    while matches!(file.try_lock(), Err(TryLockError::WouldBlock)) && Instant::now() < end {
        std::thread::sleep(PAUSE / 10);
    }
}

/// Another process holds the writer lock of the lake.
#[derive(Debug, thiserror::Error)]
#[error("the lake at {} is in use by another Tumult process, {}", lake.display(), what_to_do(*hold))]
pub struct LakeInUse {
    /// The lake that has a writer.
    pub lake: PathBuf,
    /// For how long that writer says it holds the lake; `None` when it has
    /// not said so.
    pub hold: Option<Hold>,
}

/// The rest of the refusal of a writer behind a holder that said `hold`.
const fn what_to_do(hold: Option<Hold>) -> &'static str {
    match hold {
        Some(Hold::OneWrite) => {
            "which writes one thing and then lets go: other commands kept the lake busy for as \
             long as this one waited. Try again"
        }
        Some(Hold::Long) | None => {
            "most often a running tumultd: a lake has one writer. Stop that process, or send the \
             change through the daemon"
        }
    }
}

/// Why the writer lock was not taken.
#[derive(Debug, thiserror::Error)]
pub enum LockError {
    /// Another process holds it.
    #[error(transparent)]
    InUse(#[from] LakeInUse),
    /// The lock file could not be opened or locked.
    #[error("cannot take the writer lock {}: {source}", path.display())]
    Io {
        /// The lock file.
        path: PathBuf,
        /// What failed.
        source: std::io::Error,
    },
}

/// The lock files this process holds, each with the shares taken of it.
static HELD: Mutex<BTreeMap<PathBuf, Held>> = Mutex::new(BTreeMap::new());

struct Held {
    /// Open for as long as the lock is held.
    file: File,
    shares: usize,
    /// What the file says.
    said: Hold,
}

/// The held lock files. A panic of another holder leaves the map whole:
/// each change to it is one insert, one count or one remove.
fn held() -> MutexGuard<'static, BTreeMap<PathBuf, Held>> {
    HELD.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A share of the writer lock of one lake. The process holds the lock
/// until its last share is dropped.
#[derive(Debug)]
#[must_use = "the writer lock is dropped with this share"]
pub struct LakeLock {
    key: PathBuf,
}

impl LakeLock {
    /// Take the writer lock of the lake at `lake`, or a share of it when
    /// this process holds it already. It does not wait for another
    /// process. The folder of the lake must exist.
    ///
    /// # Errors
    ///
    /// Returns [`LockError::InUse`] when another process holds the lock,
    /// and [`LockError::Io`] when the lock file cannot be opened or locked.
    pub fn acquire(lake: &Path) -> Result<Self, LockError> {
        Self::acquire_for(lake, Hold::Long)
    }

    /// [`Self::acquire`] for as long as `hold` says, which the lock file
    /// tells the others. A long share that joins a short one says so in the
    /// file, until the last share is dropped: no one can tell which of them
    /// ends first.
    pub(crate) fn acquire_for(lake: &Path, hold: Hold) -> Result<Self, LockError> {
        let path = lock_path(lake);
        let io = |source| LockError::Io {
            path: path.clone(),
            source,
        };
        // One key for a relative and an absolute path to the same file.
        let key = std::path::absolute(&path).map_err(io)?;
        let mut held = held();
        if let Some(entry) = held.get_mut(&key) {
            entry.shares += 1;
            if (entry.said, hold) == (Hold::OneWrite, Hold::Long) {
                say(&entry.file, hold.word());
                entry.said = hold;
            }
            return Ok(Self { key });
        }
        let file = open_lock_file(&path).map_err(io)?;
        match file.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                return Err(LakeInUse {
                    lake: lake.to_path_buf(),
                    hold: said_hold(lake),
                }
                .into())
            }
            Err(TryLockError::Error(source)) => return Err(io(source)),
        }
        say(&file, hold.word());
        let first = Held {
            file,
            shares: 1,
            said: hold,
        };
        held.insert(key.clone(), first);
        Ok(Self { key })
    }

    /// Check that no other process holds the writer lock of the lake at
    /// `lake`. A run that stores its journal there checks this before its
    /// first step, so it never runs a fault whose evidence it cannot store.
    /// The lock is let go at once: the store takes it again when the run
    /// has ended. It waits as an open for writing does, and says that it
    /// holds the lock for a short time only. A lock file that cannot be
    /// opened is no refusal: the open of the lake makes its folder, and
    /// reports any error that stays.
    ///
    /// # Errors
    ///
    /// Returns [`LakeInUse`] when another process holds the lock.
    pub fn check(lake: &Path) -> Result<(), LakeInUse> {
        let try_once = || match Self::acquire_for(lake, Hold::OneWrite) {
            Err(LockError::InUse(in_use)) => Err(in_use),
            Ok(_) | Err(LockError::Io { .. }) => Ok(()),
        };
        until_done(write_deadline(), try_once, |_, patience| {
            patience.lasts_for_a_writer(lake)
        })
    }
}

impl Drop for LakeLock {
    fn drop(&mut self) {
        let mut held = held();
        let Some(entry) = held.get_mut(&self.key) else {
            return;
        };
        entry.shares -= 1;
        if entry.shares > 0 {
            return;
        }
        let Some(last) = held.remove(&self.key) else {
            return;
        };
        say(&last.file, b"");
        // Unlock before the file closes: a child process that is being
        // spawned has a copy of the file until it runs its program, and the
        // lock would stay with that copy.
        if let Err(error) = last.file.unlock() {
            tracing::warn!(
                name: "lake.lock.unlock_failed",
                { error.message = %error },
                "the writer lock was not unlocked; closing its file drops it"
            );
        }
    }
}

/// Say in the held lock file `file` for how long its lock is held. The lock
/// is what counts, so a word that cannot be written is only logged.
fn say(file: &File, word: &[u8]) {
    if let Err(error) = write_word(file, word) {
        tracing::warn!(
            name: "lake.lock.word_not_written",
            { error.message = %error },
            "the lock file does not say how long the lake is held; other writers may wait \
             too short or too long"
        );
    }
}

/// Make `word` all that `file` holds.
fn write_word(mut file: &File, word: &[u8]) -> std::io::Result<()> {
    // Most often there is no word to take out, and a check is no write.
    if word.is_empty() && file.metadata()?.len() == 0 {
        return Ok(());
    }
    file.set_len(0)?;
    file.rewind()?;
    file.write_all(word)
}

/// For how long the holder of the writer lock of `lake` says that it holds
/// it. `None` when it has not said so.
fn said_hold(lake: &Path) -> Option<Hold> {
    let read = || -> std::io::Result<Vec<u8>> {
        let mut said = Vec::new();
        // One byte more, so a longer word is not taken for the known one.
        let most = u64::try_from(SHORT.len().max(LONG.len()) + 1).unwrap_or(u64::MAX);
        File::open(lock_path(lake))?
            .take(most)
            .read_to_end(&mut said)?;
        Ok(said)
    };
    match read() {
        Ok(said) => [Hold::OneWrite, Hold::Long]
            .into_iter()
            .find(|hold| hold.word() == said),
        Err(error) => {
            tracing::debug!(
                name: "lake.lock.word_not_read",
                { error.message = %error },
                "the lock file could not be read; its holder counts as one that stays"
            );
            Some(Hold::Long)
        }
    }
}

/// Do `try_once` until it is done, until `goes_on` says of its refusal that
/// waiting does not help, or until `end`, and [`QUEUE`] later behind a writer
/// for one write, or [`READ`] when a write of one thing is behind a reader. It
/// is done at least once.
pub(crate) fn until_done<T, E>(
    end: Instant,
    mut try_once: impl FnMut() -> Result<T, E>,
    mut goes_on: impl FnMut(&E, &mut Patience) -> bool,
) -> Result<T, E> {
    let mut patience = Patience::default();
    while Instant::now() < patience.lasts_until(end) {
        match try_once() {
            Err(refused) if goes_on(&refused, &mut patience) => {
                std::thread::sleep(patience.pause());
            }
            done => return done,
        }
    }
    try_once()
}

/// What stood in the way of one open for writing so far.
#[derive(Default)]
pub(crate) struct Patience {
    /// Since when a writer that may stay is in the way.
    may_stay_since: Option<Instant>,
    /// Whether the last try met a writer for one write.
    in_the_queue: bool,
    /// Whether the last try of a write of one thing met a reader.
    behind_a_reader: bool,
}

impl Patience {
    /// Whether to go on while a reader of another process is in the way of an
    /// open that is to `hold` the lake.
    pub(crate) fn lasts_for_a_reader(&mut self, hold: Hold) -> bool {
        *self = Self {
            behind_a_reader: hold == Hold::OneWrite,
            ..Self::default()
        };
        true
    }

    /// When the wait that was to end at `end` is over.
    fn lasts_until(&self, end: Instant) -> Instant {
        if self.in_the_queue {
            return end + QUEUE;
        }
        if self.behind_a_reader {
            return end + READ;
        }
        end
    }

    /// Whether to go on while another process holds the writer lock of
    /// `lake`. Its file is read again each time: a daemon may have taken the
    /// lock since the last try. A holder that stays gets [`GRACE`], and one
    /// that says nothing [`SILENCE`].
    pub(crate) fn lasts_for_a_writer(&mut self, lake: &Path) -> bool {
        let limit = match said_hold(lake) {
            Some(Hold::OneWrite) => {
                *self = Self {
                    in_the_queue: true,
                    ..Self::default()
                };
                return true;
            }
            Some(Hold::Long) => GRACE,
            None => SILENCE,
        };
        self.in_the_queue = false;
        self.behind_a_reader = false;
        let since = self.may_stay_since.get_or_insert_with(Instant::now);
        since.elapsed() < limit
    }

    /// The pause before the next try. A holder that may stay is looked at
    /// more often: it has little time to show that it lets go.
    fn pause(&self) -> Duration {
        if self.may_stay_since.is_some() {
            return PAUSE / 10;
        }
        PAUSE
    }
}

/// Open the lock file, created owner-only when it is not there. Its holder
/// writes a word into it, so a link is not followed, and anything but a
/// regular file is refused. A pipe that no one reads does not hold the open up.
fn open_lock_file(path: &Path) -> std::io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    open_regular(path, options)
}

/// Open `path` with `options` when it is a regular file.
fn open_regular(path: &Path, mut options: OpenOptions) -> std::io::Result<File> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(not(unix))]
    if std::fs::symlink_metadata(path).is_ok_and(|found| found.is_symlink()) {
        return Err(not_regular());
    }
    let file = options.open(path)?;
    if file.metadata()?.is_file() {
        return Ok(file);
    }
    Err(not_regular())
}

fn not_regular() -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::InvalidInput,
        "it is not a regular file: remove it, and Tumult makes a new one",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lock_file_is_the_lake_path_with_lock_added() {
        assert_eq!(
            lock_path(Path::new("/data/lake.duckdb")),
            PathBuf::from("/data/lake.duckdb.lock")
        );
    }

    #[test]
    fn a_process_takes_a_share_of_a_lock_it_holds() {
        let dir = tempfile::tempdir().unwrap();
        let lake = dir.path().join("lake.duckdb");
        let first = LakeLock::acquire(&lake).unwrap();
        let second = LakeLock::acquire(&lake).unwrap();
        assert_eq!(held()[&first.key].shares, 2);
        drop(second);
        assert_eq!(held()[&first.key].shares, 1);
        let key = first.key.clone();
        drop(first);
        assert!(!held().contains_key(&key), "the last share drops the lock");
    }

    /// A child process that is being spawned has a copy of every open file
    /// until it runs its program. The last share must not leave the lock
    /// with that copy.
    #[test]
    fn a_copy_of_the_lock_file_keeps_no_lock_after_the_last_share() {
        let dir = tempfile::tempdir().unwrap();
        let lake = dir.path().join("lake.duckdb");
        let lock = LakeLock::acquire(&lake).unwrap();
        let copy = held()[&lock.key].file.try_clone().unwrap();

        drop(lock);

        let again = LakeLock::acquire(&lake);
        assert!(again.is_ok(), "the lock is free: {:?}", again.err());
        drop(copy);
    }

    /// What the lock file of `lake` says.
    fn word(lake: &Path) -> Vec<u8> {
        std::fs::read(lock_path(lake)).unwrap()
    }

    #[test]
    fn a_writer_for_one_write_says_so_until_it_lets_go() {
        let dir = tempfile::tempdir().unwrap();
        let lake = dir.path().join("lake.duckdb");
        let lock = LakeLock::acquire_for(&lake, Hold::OneWrite).unwrap();
        assert_eq!(word(&lake), b"short");
        assert_eq!(said_hold(&lake), Some(Hold::OneWrite));
        drop(lock);
        assert_eq!(word(&lake), b"");
    }

    #[test]
    fn a_later_share_does_not_change_what_the_lock_file_says() {
        let dir = tempfile::tempdir().unwrap();
        let lake = dir.path().join("lake.duckdb");
        let long = LakeLock::acquire(&lake).unwrap();
        let short = LakeLock::acquire_for(&lake, Hold::OneWrite).unwrap();
        assert_eq!(word(&lake), b"long", "the daemon stays a daemon");
        drop(short);
        assert_eq!(word(&lake), b"long");
        drop(long);
        assert_eq!(word(&lake), b"");
    }

    /// Others wait up to a minute for a short writer. In a server that writes
    /// one row while a pass of autopilot starts, they would wait for the pass.
    #[test]
    fn a_long_share_that_joins_a_short_one_says_long() {
        let dir = tempfile::tempdir().unwrap();
        let lake = dir.path().join("lake.duckdb");
        let short = LakeLock::acquire_for(&lake, Hold::OneWrite).unwrap();
        let long = LakeLock::acquire(&lake).unwrap();
        assert_eq!(word(&lake), b"long");
        drop(short);
        assert_eq!(word(&lake), b"long");
        drop(long);
        assert_eq!(word(&lake), b"");
    }

    /// The word is written into the lock file. Someone who can write in the
    /// folder of the lake must not make a holder empty another file.
    #[cfg(unix)]
    #[test]
    fn a_lock_file_that_is_a_link_is_refused_and_its_file_stays_whole() {
        let dir = tempfile::tempdir().unwrap();
        let lake = dir.path().join("lake.duckdb");
        let other = dir.path().join("other");
        std::fs::write(&other, "keep me").unwrap();
        std::os::unix::fs::symlink(&other, lock_path(&lake)).unwrap();

        let refused = LakeLock::acquire(&lake);

        assert!(matches!(refused, Err(LockError::Io { .. })), "{refused:?}");
        assert_eq!(std::fs::read(&other).unwrap(), b"keep me");
    }

    /// An open of a pipe for writing waits for a reader, for good.
    #[cfg(unix)]
    #[test]
    fn a_lock_file_that_is_no_regular_file_is_refused_at_once() {
        let dir = tempfile::tempdir().unwrap();
        for (name, make) in [("pipe", "mkfifo"), ("folder", "mkdir")] {
            let lake = dir.path().join(name);
            let made = std::process::Command::new(make)
                .arg(lock_path(&lake))
                .status()
                .unwrap();
            assert!(made.success());
            // On a thread: an open that waits fails the test and does not
            // hang it, nor the tests that wait for the same lock.
            let path = lock_path(&lake);
            let (send, answer) = std::sync::mpsc::channel();
            std::thread::spawn(move || send.send(LakeLock::acquire(&lake)));
            let refused = answer
                .recv_timeout(Duration::from_secs(5))
                .unwrap_or_else(|_| {
                    let _reader = OpenOptions::new().read(true).write(true).open(path);
                    let late = answer.recv_timeout(Duration::from_secs(5));
                    panic!("the open waited for a reader: {late:?}")
                });
            assert!(matches!(refused, Err(LockError::Io { .. })), "{refused:?}");
        }
        // With a reader the open of the pipe goes through.
        let lake = dir.path().join("pipe");
        let _reader = OpenOptions::new()
            .read(true)
            .write(true)
            .open(lock_path(&lake))
            .unwrap();
        let refused = LakeLock::acquire(&lake).unwrap_err().to_string();
        assert!(refused.contains("not a regular file"), "{refused}");
    }

    #[test]
    fn a_refusal_says_whether_a_short_writer_was_in_the_way() {
        let dir = tempfile::tempdir().unwrap();
        let lake = dir.path().join("lake.duckdb");
        let holder = open_lock_file(&lock_path(&lake)).unwrap();
        holder.lock().unwrap();
        for (said, tumultd) in [("short", false), ("long", true), ("", true)] {
            std::fs::write(lock_path(&lake), said).unwrap();
            let told = LakeLock::acquire(&lake).unwrap_err().to_string();
            assert!(told.contains("in use by another Tumult process"), "{told}");
            assert_eq!(told.contains("tumultd"), tumultd, "{said}: {told}");
            assert_eq!(told.contains("Try again"), !tumultd, "{said}: {told}");
        }
    }

    #[test]
    fn a_word_that_stayed_is_written_over_by_the_next_holder() {
        let dir = tempfile::tempdir().unwrap();
        let lake = dir.path().join("lake.duckdb");
        std::fs::write(lock_path(&lake), "short").unwrap();
        let lock = LakeLock::acquire(&lake).unwrap();
        assert_eq!(word(&lake), b"long");
        drop(lock);
        std::fs::write(lock_path(&lake), "long").unwrap();
        let _lock = LakeLock::acquire_for(&lake, Hold::OneWrite).unwrap();
        assert_eq!(word(&lake), b"short");
    }

    /// Between the lock and the word of its holder there is a moment, long on
    /// a busy machine. A writer that comes then waits for the word.
    #[test]
    fn a_holder_that_has_not_said_its_word_yet_is_waited_for() {
        let dir = tempfile::tempdir().unwrap();
        let lake = dir.path().join("lake.duckdb");
        let holder = open_lock_file(&lock_path(&lake)).unwrap();
        holder.lock().unwrap();

        std::thread::scope(|scope| {
            let check = scope.spawn(|| LakeLock::check(&lake));
            // sleep: longer than a holder that stays gets
            std::thread::sleep(2 * GRACE);
            say(&holder, SHORT);
            // sleep: longer than a holder that says nothing gets
            std::thread::sleep(SILENCE);
            assert!(!check.is_finished(), "the word was read");
            holder.unlock().unwrap();
            assert!(check.join().unwrap().is_ok());
        });
    }

    #[test]
    fn only_a_whole_word_is_known() {
        let dir = tempfile::tempdir().unwrap();
        let lake = dir.path().join("lake.duckdb");
        assert_eq!(said_hold(&lake), Some(Hold::Long), "no file to read");
        for (word, known) in [
            ("short", Some(Hold::OneWrite)),
            ("long", Some(Hold::Long)),
            ("", None),
            ("shor", None),
            ("shorter", None),
            ("longer", None),
            ("SHORT", None),
            ("daemon", None),
        ] {
            std::fs::write(lock_path(&lake), word).unwrap();
            assert_eq!(said_hold(&lake), known, "{word:?}");
        }
    }

    #[test]
    fn a_holder_gets_the_time_that_its_word_asks_for() {
        let dir = tempfile::tempdir().unwrap();
        let lake = dir.path().join("lake.duckdb");
        let before = |ago| Patience {
            may_stay_since: Instant::now().checked_sub(ago),
            ..Patience::default()
        };
        for (word, soon, later, at_last) in [
            ("short", true, true, true),
            ("long", true, false, false),
            ("", true, true, false),
        ] {
            std::fs::write(lock_path(&lake), word).unwrap();
            let lasts = |ago| before(ago).lasts_for_a_writer(&lake);
            assert!(Patience::default().lasts_for_a_writer(&lake), "{word:?}");
            assert_eq!(lasts(GRACE / 10), soon, "{word:?}");
            assert_eq!(lasts(GRACE), later, "{word:?}");
            assert_eq!(lasts(SILENCE), at_last, "{word:?}");
        }
    }

    /// The word is read at each try: a daemon that takes the lock after a
    /// short writer is named soon.
    #[test]
    fn a_daemon_that_comes_after_a_short_writer_is_named_soon() {
        let dir = tempfile::tempdir().unwrap();
        let lake = dir.path().join("lake.duckdb");
        std::fs::write(lock_path(&lake), "short").unwrap();
        let mut patience = Patience::default();
        assert!(patience.lasts_for_a_writer(&lake));
        // sleep: longer than a holder that stays gets
        std::thread::sleep(GRACE);
        assert!(patience.lasts_for_a_writer(&lake), "for the short one");

        std::fs::write(lock_path(&lake), "long").unwrap();
        assert!(patience.lasts_for_a_writer(&lake), "it may only try");
        // sleep: what a holder that stays gets
        std::thread::sleep(GRACE);
        assert!(!patience.lasts_for_a_writer(&lake));
        // A short writer that comes then counts anew.
        std::fs::write(lock_path(&lake), "short").unwrap();
        assert!(patience.lasts_for_a_writer(&lake));
        std::fs::write(lock_path(&lake), "long").unwrap();
        assert!(patience.lasts_for_a_writer(&lake));
    }

    #[test]
    fn a_wait_is_over_at_its_end_and_one_try_is_always_made() {
        let tries = |end: Instant| {
            let (mut tries, mut waits) = (0, 0);
            let refused: Result<(), &str> = until_done(
                end,
                || {
                    tries += 1;
                    Err("no")
                },
                |_, patience| {
                    waits += 1;
                    patience.lasts_for_a_reader(Hold::Long) && waits < 20
                },
            );
            assert_eq!(refused, Err("no"));
            tries
        };
        assert_eq!(tries(Instant::now()), 1);
        let some = tries(Instant::now() + 3 * PAUSE);
        assert!((2..=4).contains(&some), "{some}");
    }

    /// Several commands that each write one thing form a queue, which on a
    /// busy machine takes longer than the wait for a reader.
    #[test]
    fn behind_a_writer_for_one_write_the_wait_goes_on_after_its_end() {
        let dir = tempfile::tempdir().unwrap();
        let lake = dir.path().join("lake.duckdb");
        let tries_of_ten = |word: &str| {
            std::fs::write(lock_path(&lake), word).unwrap();
            let mut tries = 0;
            let done = until_done(
                Instant::now() + 2 * PAUSE,
                || {
                    tries += 1;
                    if tries < 10 {
                        return Err(());
                    }
                    Ok(())
                },
                |(), patience| match word {
                    "reader" => patience.lasts_for_a_reader(Hold::Long),
                    _ => patience.lasts_for_a_writer(&lake),
                },
            );
            (done.is_ok(), tries)
        };
        assert_eq!(tries_of_ten("short"), (true, 10));
        let (done, tries) = tries_of_ten("reader");
        assert!(!done && tries < 10, "{tries}");

        let end = Instant::now();
        let mut patience = Patience::default();
        std::fs::write(lock_path(&lake), "short").unwrap();
        patience.lasts_for_a_writer(&lake);
        assert_eq!(patience.lasts_until(end), end + QUEUE, "it has an end");
        std::fs::write(lock_path(&lake), "long").unwrap();
        patience.lasts_for_a_writer(&lake);
        assert_eq!(patience.lasts_until(end), end, "a daemon came between");
    }

    /// A question to the lake may take 30 seconds on a slow machine. What is
    /// stored in one write, such as the journal of a run that is over, waits
    /// for longer than that. A daemon that starts does not.
    #[test]
    fn a_write_of_one_thing_waits_for_longer_than_one_question_takes() {
        let end = Instant::now();
        let mut patience = Patience::default();
        assert!(patience.lasts_for_a_reader(Hold::OneWrite));
        assert_eq!(patience.lasts_until(end), end + READ);
        assert!(WAIT + READ > Duration::from_secs(30));
        assert!(patience.lasts_for_a_reader(Hold::Long));
        assert_eq!(patience.lasts_until(end), end);

        let dir = tempfile::tempdir().unwrap();
        let lake = dir.path().join("lake.duckdb");
        std::fs::write(lock_path(&lake), "long").unwrap();
        patience.lasts_for_a_reader(Hold::OneWrite);
        patience.lasts_for_a_writer(&lake);
        assert_eq!(patience.lasts_until(end), end, "a daemon came between");
    }

    #[test]
    fn a_holder_that_may_stay_is_looked_at_more_often() {
        let dir = tempfile::tempdir().unwrap();
        let lake = dir.path().join("lake.duckdb");
        let mut patience = Patience::default();
        assert_eq!(patience.pause(), PAUSE);
        assert!(patience.lasts_for_a_writer(&lake));
        assert_eq!(patience.pause(), PAUSE / 10);
        assert!(patience.lasts_for_a_reader(Hold::Long));
        assert_eq!(patience.pause(), PAUSE);
    }

    /// The open of the lake makes its folder, so a lake that is not there
    /// yet is no reason to refuse a run that would make it.
    #[test]
    fn a_check_leaves_a_lock_file_it_cannot_open_to_the_open_of_the_lake() {
        let dir = tempfile::tempdir().unwrap();
        let lake = dir.path().join("missing").join("lake.duckdb");

        let checked = LakeLock::check(&lake);

        assert!(checked.is_ok(), "{checked:?}");
        assert!(!held().contains_key(&lock_path(&lake)), "no lock is kept");
    }

    #[test]
    fn a_lake_in_a_folder_that_is_not_there_is_an_io_error() {
        let dir = tempfile::tempdir().unwrap();
        let lake = dir.path().join("missing").join("lake.duckdb");
        let error = LakeLock::acquire(&lake).unwrap_err();
        assert!(
            matches!(&error, LockError::Io { path, .. } if *path == lock_path(&lake)),
            "{error}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_lock_file_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let lake = dir.path().join("lake.duckdb");
        let _lock = LakeLock::acquire(&lake).unwrap();
        let mode = std::fs::metadata(lock_path(&lake))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

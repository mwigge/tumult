//! One install: the lock, the package manager, its stop and its versions.

use std::ffi::OsString;
use std::fs::File;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use super::system::{cleaned, System};
use super::Manager;

/// The times one install is given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// The whole install, with the wait for another one.
    pub whole: Duration,
    /// How long the processes of the package manager have to end once they
    /// are told to, before they are killed.
    pub grace: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            whole: Duration::from_mins(15),
            grace: Duration::from_secs(10),
        }
    }
}

/// How often the wait looks at the stop and at the package manager.
const PAUSE: Duration = Duration::from_millis(50);

/// The most bytes of the output that are kept, from its end.
const TAIL: usize = 16 * 1024;

/// The size at which the file of the output is emptied, but for its end.
const FULL: u64 = 1024 * 1024;

/// Says whether the install has to stop.
pub type Stop<'a> = &'a dyn Fn() -> bool;

/// One package that was installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    pub package: &'static str,
    /// The version the package manager says, or `unknown`.
    pub version: String,
}

/// Why nothing, or not everything, was installed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InstallError {
    /// The caller said stop.
    #[error("the install of the packages was stopped")]
    Stopped,
    /// It took longer than the limit.
    #[error("the package manager {0} did not end in {1} seconds")]
    TimedOut(&'static str, u64),
    /// Another install held the lock for the whole time.
    #[error("another install of Tumult holds the lock, and did not end in {0} seconds")]
    Locked(u64),
    /// The lock file is not one that only root may open.
    #[error("the lock file of the installs can not be used: {0}")]
    BadLock(String),
    /// Another package is needed than the ones that were agreed on.
    #[error(
        "the package {0} is needed too by now, and it is not one that was shown before, so \
         nothing was installed: ask again"
    )]
    NotAgreed(&'static str),
    /// The program of the package manager is not at its fixed path.
    #[error("the package manager {0} is not there")]
    NoManager(&'static str),
    /// The package manager could not be started.
    #[error("the package manager {0} could not be started: {1}")]
    NotStarted(&'static str, String),
    /// The package manager ended with an error. The text is the end of its
    /// output, cut to a size and cleaned.
    #[error("the package manager {0} failed ({1}): {2}")]
    Failed(&'static str, String, String),
}

/// An install that did not end well, and what it put there all the same.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Broken {
    pub why: InstallError,
    pub installed: Vec<Installed>,
}

impl From<InstallError> for Broken {
    fn from(why: InstallError) -> Self {
        Self {
            why,
            installed: Vec::new(),
        }
    }
}

/// The clock and the stop of one install.
struct Watch<'a> {
    stop: Stop<'a>,
    until: Instant,
}

impl Watch<'_> {
    /// Go on after a short pause, or say why not: `late` when the time is
    /// up.
    fn go_on(&self, late: impl Fn() -> InstallError) -> Result<(), InstallError> {
        if (self.stop)() {
            return Err(InstallError::Stopped);
        }
        if Instant::now() >= self.until {
            return Err(late());
        }
        std::thread::sleep(PAUSE);
        Ok(())
    }
}

impl System {
    /// Install with `manager` the packages that `needed` gives, and none
    /// that `agreed` does not hold: the list an approval binds or a person
    /// saw. `needed` is asked once no other Tumult installs on this
    /// machine, so two installs at once start one package manager, and the
    /// second finds what the first put there.
    ///
    /// The caller has checked [`System::lacks_rights`].
    ///
    /// # Errors
    ///
    /// Returns [`Broken`] when another package is needed than the agreed
    /// ones, the package manager is not there, does not start, fails or
    /// takes too long, or `stop` says stop. It holds each package that is
    /// there by then and was not before.
    pub fn install(
        &self,
        manager: Manager,
        agreed: &[&'static str],
        needed: impl Fn() -> Vec<&'static str>,
        stop: Stop<'_>,
    ) -> Result<Vec<Installed>, Broken> {
        let watch = Watch {
            stop,
            until: Instant::now() + self.limits.whole,
        };
        let _lock = self.alone(manager, &watch)?;
        if stop() {
            return Err(InstallError::Stopped.into());
        }
        let packages = needed();
        if let Some(other) = packages.iter().find(|package| !agreed.contains(package)) {
            return Err(InstallError::NotAgreed(other).into());
        }
        if packages.is_empty() {
            return Ok(Vec::new());
        }
        let before = self.there(manager, &packages);
        for command in manager.commands(&packages) {
            if let Err(why) = self.output_of(manager, &command, &watch) {
                let mut installed = self.there(manager, &packages);
                installed.retain(|package| !before.contains(package));
                return Err(Broken { why, installed });
            }
        }
        let after = self.there(manager, &packages);
        Ok(packages
            .into_iter()
            .map(|package| {
                let there = after.iter().find(|there| there.package == package);
                there.cloned().unwrap_or_else(|| Installed {
                    package,
                    version: "unknown".to_string(),
                })
            })
            .collect())
    }

    /// Which of `packages` the package manager says are there, each with
    /// its version. No stop ends this short question: it is asked after one
    /// too.
    fn there(&self, manager: Manager, packages: &[&'static str]) -> Vec<Installed> {
        let watch = Watch {
            stop: &|| false,
            until: Instant::now() + self.limits.grace,
        };
        packages
            .iter()
            .filter_map(|package| {
                let command = manager.version_command(package);
                let output = self.output_of(manager, &command, &watch).ok()?;
                Some(Installed {
                    package,
                    version: manager.version_in(package, &output)?,
                })
            })
            .collect()
    }

    /// The lock that one install on this machine holds. Homebrew does not
    /// run as root, so its lock is on its own program.
    fn alone(&self, manager: Manager, watch: &Watch<'_>) -> Result<File, InstallError> {
        let command = manager.commands(&[]);
        let name = command.first().and_then(|command| command.first());
        let program = name
            .and_then(|name| self.program(manager, name))
            .ok_or(InstallError::NoManager(manager.name()))?;
        let file = if manager == Manager::Brew {
            File::open(program).map_err(|error| error.to_string())
        } else {
            lock_file(&self.lock_path())
        }
        .map_err(InstallError::BadLock)?;
        let late = || InstallError::Locked(self.limits.whole.as_secs());
        let mut told = false;
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(file),
                Err(std::fs::TryLockError::WouldBlock) => {
                    if !told {
                        told = true;
                        tracing::warn!(
                            name: "tool.package.waiting",
                            { package.manager = manager.name() },
                            "another install of Tumult holds the lock; this one waits"
                        );
                    }
                    watch.go_on(late)?;
                }
                Err(std::fs::TryLockError::Error(error)) => {
                    return Err(InstallError::BadLock(error.to_string()));
                }
            }
        }
    }

    /// Run `command` to its end and give the end of its output.
    fn output_of(
        &self,
        manager: Manager,
        command: &[&'static str],
        watch: &Watch<'_>,
    ) -> Result<String, InstallError> {
        let not_started =
            |error: std::io::Error| InstallError::NotStarted(manager.name(), error.to_string());
        if (watch.stop)() {
            return Err(InstallError::Stopped);
        }
        let Some((name, arguments)) = command.split_first() else {
            return Ok(String::new());
        };
        let program = self
            .program(manager, name)
            .ok_or(InstallError::NoManager(manager.name()))?;
        let mut output = Output::new().map_err(not_started)?;
        let mut child = Command::new(program);
        child
            .args(arguments)
            .env_clear()
            .envs(environment_of(manager))
            .current_dir("/")
            .stdin(Stdio::null())
            .stdout(output.file.try_clone().map_err(not_started)?)
            .stderr(output.file.try_clone().map_err(not_started)?);
        in_a_group_with_a_plain_umask(&mut child);
        let mut child = tumult_spawn::alone(|| child.spawn()).map_err(not_started)?;
        let status = loop {
            if let Some(status) = child.try_wait().map_err(not_started)? {
                break status;
            }
            output.empty_when_full().map_err(not_started)?;
            let late = || InstallError::TimedOut(manager.name(), self.limits.whole.as_secs());
            if let Err(why) = watch.go_on(late) {
                end(&mut child, self.limits.grace);
                return Err(why);
            }
        };
        let said = cleaned(&output.end().map_err(not_started)?);
        if status.success() {
            return Ok(said);
        }
        Err(InstallError::Failed(
            manager.name(),
            status.to_string(),
            said,
        ))
    }
}

/// The lock file at `path`, made when it is not there. Only root may open
/// it, so no other user of the machine can hold the lock.
#[cfg(unix)]
fn lock_file(path: &std::path::Path) -> Result<File, String> {
    use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _};
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|error| error.to_string())?;
    let meta = file.metadata().map_err(|error| error.to_string())?;
    if !meta.is_file() || meta.uid() != super::system::this_user() || meta.mode() & 0o077 != 0 {
        return Err("it is not a file that only its owner, root, may open".into());
    }
    Ok(file)
}

#[cfg(not(unix))]
fn lock_file(path: &std::path::Path) -> Result<File, String> {
    File::create(path).map_err(|error| error.to_string())
}

/// Give `child` a process group of its own, and the umask 022 whatever the
/// one of the caller is: a script of a package writes files as root.
fn in_a_group_with_a_plain_umask(child: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        child.process_group(0);
        // SAFETY: umask only sets a number of the new process, and is safe
        // to call between fork and exec.
        unsafe {
            child.pre_exec(|| {
                libc::umask(0o022);
                Ok(())
            });
        }
    }
    #[cfg(not(unix))]
    let _ = child;
}

/// The output of a package manager: a file and no pipe, as a service that a
/// package starts may keep it open for as long as it runs.
pub(super) struct Output {
    pub(super) file: File,
    /// The end of what was in the file before it was emptied.
    kept: Vec<u8>,
}

impl Output {
    /// A file with no name that is only added to, so it can be emptied while
    /// a program writes.
    pub(super) fn new() -> std::io::Result<Self> {
        let file = tempfile::Builder::new()
            .append(true)
            .tempfile()?
            .into_file();
        Ok(Self {
            file,
            kept: Vec::new(),
        })
    }

    /// Keep the end of a full file and empty it.
    pub(super) fn empty_when_full(&mut self) -> std::io::Result<()> {
        if self.file.metadata()?.len() < FULL {
            return Ok(());
        }
        self.keep_the_end()?;
        self.file.set_len(0)
    }

    /// Add the last [`TAIL`] bytes of the file to `kept`, and keep no more
    /// than that.
    fn keep_the_end(&mut self) -> std::io::Result<()> {
        let from = self.file.metadata()?.len().saturating_sub(TAIL as u64);
        self.file.seek(SeekFrom::Start(from))?;
        (&self.file).take(TAIL as u64).read_to_end(&mut self.kept)?;
        let spare = self.kept.len().saturating_sub(TAIL);
        self.kept.drain(..spare);
        Ok(())
    }

    /// The end of everything that was written, as text.
    pub(super) fn end(mut self) -> std::io::Result<String> {
        self.keep_the_end()?;
        Ok(String::from_utf8_lossy(&self.kept).into_owned())
    }
}

/// Tell every process of the group of `child` to end, and kill those that
/// did not after `grace`. It returns when the group is empty: another
/// install starts only then. A process that made a session of its own is
/// not in the group.
fn end(child: &mut Child, grace: Duration) {
    #[cfg(unix)]
    {
        for signal in [libc::SIGTERM, libc::SIGKILL] {
            signal_the_group(child, signal);
            let until = Instant::now() + grace;
            loop {
                // The leader is one of the group until it is waited for.
                let _ = child.try_wait();
                if !signal_the_group(child, 0) {
                    return;
                }
                if Instant::now() >= until {
                    break;
                }
                std::thread::sleep(PAUSE);
            }
        }
        tracing::error!(
            name: "tool.package.not_ended",
            "a process of the package manager could not be killed"
        );
    }
    #[cfg(not(unix))]
    {
        let _ = grace;
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// Send `signal` to the process group that `child` led; whether the group
/// has a process. Its number stays its own for as long as it has one, and
/// [`end`] sends nothing more once it has none.
#[cfg(unix)]
fn signal_the_group(child: &Child, signal: libc::c_int) -> bool {
    let Ok(group) = libc::pid_t::try_from(child.id()) else {
        return false;
    };
    // SAFETY: a call with two numbers; the group is the one of the child.
    unsafe { libc::kill(-group, signal) == 0 }
}

/// The whole environment of a package manager: nothing of the caller's.
/// Its proxies and its sources are those of its own configuration files.
fn environment_of(manager: Manager) -> Vec<(&'static str, OsString)> {
    let mut environment = vec![
        ("PATH", tumult_spawn::environment::step_path()),
        ("HOME", home_of_this_user().into_os_string()),
        ("LANG", tumult_spawn::environment::STEP_LOCALE.into()),
        ("LC_ALL", tumult_spawn::environment::STEP_LOCALE.into()),
    ];
    match manager {
        Manager::Apt => environment.push(("DEBIAN_FRONTEND", "noninteractive".into())),
        Manager::Brew => {
            for name in [
                "HOMEBREW_NO_ANALYTICS",
                "HOMEBREW_NO_ENV_HINTS",
                "HOMEBREW_NO_INSTALL_CLEANUP",
                "HOMEBREW_NO_INSTALLED_DEPENDENTS_CHECK",
            ] {
                environment.push((name, "1".into()));
            }
        }
        Manager::Apk | Manager::Dnf | Manager::Pacman => {}
    }
    environment
}

/// The home folder that the system lists for the user of this process, not
/// the one `HOME` names. The root folder when it lists none.
pub(super) fn home_of_this_user() -> PathBuf {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt as _;
        let mut entry = std::mem::MaybeUninit::<libc::passwd>::uninit();
        let mut found: *mut libc::passwd = std::ptr::null_mut();
        let mut text = vec![0 as libc::c_char; 16 * 1024];
        // SAFETY: each pointer is to memory of this function that lives through
        // the call, and `text` is as long as the call is told.
        let _error = unsafe {
            libc::getpwuid_r(
                libc::geteuid(),
                entry.as_mut_ptr(),
                text.as_mut_ptr(),
                text.len(),
                &raw mut found,
            )
        };
        // Null after an error too.
        if found.is_null() {
            return PathBuf::from("/");
        }
        // SAFETY: the call found the user: `found` is `entry`, filled, and its
        // home folder is a text in `text` that ends with a zero byte.
        let home = unsafe { std::ffi::CStr::from_ptr((*found).pw_dir) };
        PathBuf::from(OsString::from_vec(home.to_bytes().to_vec()))
    }
    #[cfg(not(unix))]
    PathBuf::from("/")
}

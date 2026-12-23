//! One install: the lock, the package manager, its stop and its versions.

use std::ffi::OsString;
use std::fs::File;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use super::system::{cleaned, System};
use super::Manager;

/// How long an install may take, with the wait for another one.
const LIMIT: Duration = Duration::from_mins(15);

/// How many times the end of a package manager is looked for, a [`PAUSE`]
/// apart, before it is killed: ten seconds, and less in a test.
const LOOKS_BEFORE_THE_KILL: u32 = if cfg!(test) { 20 } else { 200 };

/// How often the wait looks at the stop and at the package manager.
const PAUSE: Duration = Duration::from_millis(50);

/// The most bytes of the output that are read back, from its end.
const TAIL: u64 = 16 * 1024;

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
    #[error("the package manager {0} did not end in 15 minutes")]
    TimedOut(&'static str),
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

/// The clock and the stop of one install.
struct Watch<'a> {
    stop: Stop<'a>,
    until: Instant,
}

impl Watch<'_> {
    /// Go on after a short pause, or say why not.
    fn go_on(&self, manager: Manager) -> Result<(), InstallError> {
        if (self.stop)() {
            return Err(InstallError::Stopped);
        }
        if Instant::now() >= self.until {
            return Err(InstallError::TimedOut(manager.name()));
        }
        std::thread::sleep(PAUSE);
        Ok(())
    }
}

impl System {
    /// Install with `manager` the packages that `needed` gives. It is asked
    /// once no other Tumult installs on this machine, so two installs at
    /// once start one package manager, and the second finds what the first
    /// put there.
    ///
    /// The caller has checked [`System::lacks_rights`].
    ///
    /// # Errors
    ///
    /// Returns [`InstallError`] when the package manager is not there, does
    /// not start, fails, takes too long, or `stop` says stop.
    pub fn install(
        &self,
        manager: Manager,
        needed: impl Fn() -> Vec<&'static str>,
        stop: Stop<'_>,
    ) -> Result<Vec<Installed>, InstallError> {
        let watch = Watch {
            stop,
            until: Instant::now() + LIMIT,
        };
        let _lock = self.alone(manager, &watch)?;
        let packages = needed();
        if packages.is_empty() {
            return Ok(Vec::new());
        }
        for command in manager.commands(&packages) {
            self.output_of(manager, &command, &watch)?;
        }
        Ok(packages
            .into_iter()
            .map(|package| Installed {
                package,
                version: self.version_of(manager, package, &watch),
            })
            .collect())
    }

    /// The version of the installed `package`, or `unknown`: a package that
    /// is there and does not say its version stops no run.
    fn version_of(&self, manager: Manager, package: &'static str, watch: &Watch<'_>) -> String {
        let command = manager.version_command(package);
        match self.output_of(manager, &command, watch) {
            Ok(output) => Manager::version_in(package, &output),
            Err(error) => {
                tracing::warn!(
                    name: "tool.package.version_unknown",
                    { package.name = package, error.message = %error },
                    "the version of an installed package could not be read"
                );
                None
            }
        }
        .unwrap_or_else(|| "unknown".to_string())
    }

    /// The lock that one install on this machine holds: on the program of
    /// the package manager itself, which every Tumult finds at the same
    /// path. It needs no file of its own.
    fn alone(&self, manager: Manager, watch: &Watch<'_>) -> Result<File, InstallError> {
        let gone = || InstallError::NoManager(manager.name());
        let command = manager.commands(&[]);
        let name = command.first().and_then(|command| command.first());
        let path = name.and_then(|name| self.program(name)).ok_or_else(gone)?;
        let file = File::open(path).map_err(|_| gone())?;
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(file),
                Err(std::fs::TryLockError::WouldBlock) => watch.go_on(manager)?,
                Err(std::fs::TryLockError::Error(error)) => {
                    return Err(InstallError::NotStarted(manager.name(), error.to_string()));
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
            .program(name)
            .ok_or(InstallError::NoManager(manager.name()))?;
        // A file and no pipe: a service that a package starts may keep the
        // output open for as long as it runs.
        let mut output = tempfile::tempfile().map_err(not_started)?;
        let mut child = Command::new(program);
        child
            .args(arguments)
            .env_clear()
            .envs(environment_of(manager))
            .current_dir("/")
            .stdin(Stdio::null())
            .stdout(output.try_clone().map_err(not_started)?)
            .stderr(output.try_clone().map_err(not_started)?);
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut child, 0);
        let child = tumult_spawn::alone(|| child.spawn()).map_err(not_started)?;
        let status = ended(child, manager, watch)?;
        let said = cleaned(&tail_of(&mut output).map_err(not_started)?);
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

/// Wait for `child`. A stop, or the end of the time, ends it and every
/// process it started.
fn ended(
    mut child: Child,
    manager: Manager,
    watch: &Watch<'_>,
) -> Result<ExitStatus, InstallError> {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => {}
            Err(error) => {
                return Err(InstallError::NotStarted(manager.name(), error.to_string()));
            }
        }
        if let Err(why) = watch.go_on(manager) {
            end(&mut child);
            return Err(why);
        }
    }
}

/// Tell the group of `child` to end, and kill it when it does not.
fn end(child: &mut Child) {
    #[cfg(unix)]
    {
        signal_the_group(child, libc::SIGTERM);
        for _ in 0..LOOKS_BEFORE_THE_KILL {
            if !matches!(child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(PAUSE);
        }
        signal_the_group(child, libc::SIGKILL);
    }
    #[cfg(not(unix))]
    let _ = child.kill();
    let _ = child.wait();
}

/// Send `signal` to the process group that `child` leads. The child is not
/// reaped yet, so its id is still its own.
#[cfg(unix)]
fn signal_the_group(child: &Child, signal: libc::c_int) {
    let Ok(group) = libc::pid_t::try_from(child.id()) else {
        return;
    };
    // SAFETY: a call with two numbers; the group is the one of the child.
    unsafe {
        libc::kill(-group, signal);
    }
}

/// The last [`TAIL`] bytes of `output` as text.
fn tail_of(output: &mut File) -> std::io::Result<String> {
    let size = output.seek(SeekFrom::End(0))?;
    output.seek(SeekFrom::Start(size.saturating_sub(TAIL)))?;
    let mut bytes = Vec::new();
    output.read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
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

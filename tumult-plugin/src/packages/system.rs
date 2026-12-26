//! The system a package is installed on: its package manager, at a fixed
//! path, and whether this process may install there.

use std::path::{Path, PathBuf};

use super::{Limits, Manager};

/// With the `test-programs` feature, which only the tests of the workspace
/// turn on, this variable names the root folder of the system a test makes.
/// Without it a test finds no package manager, so no test starts a real
/// one. In that folder the file `uid` holds the user the process counts as,
/// and a file `read-only` makes the system read-only. Its `etc/os-release`
/// names its family on every system the tests run on, `ID=macos` too.
#[cfg(feature = "test-programs")]
pub const TEST_SYSTEM_ROOT: &str = "TUMULT_TEST_SYSTEM_ROOT";

/// The folders a package manager and its helpers may be in, from the root.
const FOLDERS: [&str; 4] = ["usr/bin", "bin", "usr/sbin", "sbin"];

/// The folders Homebrew may be in. The user who installed it owns them, so
/// no other manager is looked for there.
const FOLDERS_OF_BREW: [&str; 3] = [
    "opt/homebrew/bin",
    "usr/local/bin",
    "home/linuxbrew/.linuxbrew/bin",
];

/// The lock of the installs, from the root. Only root writes in its folder.
const LOCK: &str = "run/tumult-install.lock";

/// The system Tumult runs on, or the one a test made.
#[derive(Debug, Clone)]
pub struct System {
    root: PathBuf,
    /// The user the process counts as.
    user: u32,
    read_only: bool,
    /// Whether this is macOS, which has no `os-release`.
    is_macos: bool,
    pub(super) limits: Limits,
}

impl System {
    /// The system of this process.
    #[must_use]
    pub fn this() -> Self {
        #[cfg(feature = "test-programs")]
        {
            let root = std::env::var_os(TEST_SYSTEM_ROOT).map_or_else(
                || PathBuf::from("/nonexistent/no-test-system"),
                PathBuf::from,
            );
            Self::made_in(root)
        }
        #[cfg(not(feature = "test-programs"))]
        Self {
            root: PathBuf::from("/"),
            user: this_user(),
            read_only: is_read_only(Path::new("/usr")),
            is_macos: cfg!(target_os = "macos"),
            limits: Limits::default(),
        }
    }

    /// The system a test made in the folder `root`.
    #[cfg(any(test, feature = "test-programs"))]
    #[must_use]
    pub fn made_in(root: PathBuf) -> Self {
        let user = std::fs::read_to_string(root.join("uid"))
            .ok()
            .and_then(|text| text.trim().parse().ok())
            .unwrap_or_else(this_user);
        Self {
            read_only: root.join("read-only").exists(),
            is_macos: false,
            root,
            user,
            limits: Limits::default(),
        }
    }

    /// The package manager of the system: the one of its family, when its
    /// program is there. A second manager on the system is not used.
    #[must_use]
    pub fn manager(&self) -> Option<Manager> {
        let manager = if self.is_macos {
            Manager::Brew
        } else {
            let release = ["etc/os-release", "usr/lib/os-release"]
                .iter()
                .find_map(|file| std::fs::read_to_string(self.root.join(file)).ok())?;
            Manager::of_os_release(&release)?
        };
        let program = manager.commands(&[]).first()?.first().copied()?;
        self.program(manager, program).map(|_| manager)
    }

    /// Whether the file system of the programs is read-only, as in a
    /// container with a read-only root.
    #[must_use]
    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    /// Why this process may not install with `manager`: `None` when it may.
    /// Homebrew refuses root, and each other manager needs it.
    #[must_use]
    pub fn lacks_rights(&self, manager: Manager) -> Option<&'static str> {
        match (manager, self.user) {
            (Manager::Brew, 0) => {
                Some("Homebrew does not run as root: run this as the user who owns Homebrew")
            }
            (Manager::Brew, _) | (_, 0) => None,
            _ => Some(
                "installing a package needs root, which Tumult does not have here and never asks \
                 for",
            ),
        }
    }

    /// This system, with `limits` for an install.
    #[must_use]
    pub fn with_limits(self, limits: Limits) -> Self {
        Self { limits, ..self }
    }

    /// The lock file of the installs.
    pub(super) fn lock_path(&self) -> PathBuf {
        self.root.join(LOCK)
    }

    /// The path of the program `name` of `manager`, in the first of
    /// its fixed folders that holds it. Root or the user that runs Tumult
    /// owns the file, and no one else may write it.
    #[must_use]
    pub(super) fn program(&self, manager: Manager, name: &str) -> Option<PathBuf> {
        let folders = match manager {
            Manager::Brew => &FOLDERS_OF_BREW[..],
            _ => &FOLDERS[..],
        };
        folders
            .iter()
            .map(|folder| self.root.join(folder).join(name))
            .find(|path| is_a_safe_program(path, this_user()))
    }
}

/// The user that runs this process.
pub(super) fn this_user() -> u32 {
    #[cfg(unix)]
    // SAFETY: geteuid has no preconditions and can not fail.
    return unsafe { libc::geteuid() };
    #[cfg(not(unix))]
    return 1;
}

/// Whether `path` is a program that only root or `user` may write.
/// Tumult knows no package manager of a system that is not a Unix.
pub(super) fn is_a_safe_program(path: &Path, user: u32) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        std::fs::metadata(path).is_ok_and(|meta| {
            meta.is_file()
                && meta.mode() & 0o111 != 0
                && meta.mode() & 0o022 == 0
                && (meta.uid() == 0 || meta.uid() == user)
        })
    }
    #[cfg(not(unix))]
    {
        let _ = (path, user);
        false
    }
}

/// Whether the mount of `folder` is read-only. A folder nothing can be told
/// of counts as one that is not: the package manager then says why it
/// fails. Only Linux is asked: macOS keeps `/usr` read-only, and Homebrew
/// does not install there.
#[cfg_attr(feature = "test-programs", allow(dead_code))]
pub(super) fn is_read_only(folder: &Path) -> bool {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::ffi::OsStrExt as _;
        let Ok(folder) = std::ffi::CString::new(folder.as_os_str().as_bytes()) else {
            return false;
        };
        let mut mount = std::mem::MaybeUninit::<libc::statvfs>::uninit();
        // SAFETY: `folder` ends with a zero byte, and the call fills `mount`
        // before it gives 0.
        let mount = unsafe {
            if libc::statvfs(folder.as_ptr(), mount.as_mut_ptr()) != 0 {
                return false;
            }
            mount.assume_init()
        };
        mount.f_flag & libc::ST_RDONLY != 0
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = folder;
        false
    }
}

/// The most characters of the output of a package manager that a log line,
/// a journal or an error holds.
pub(super) const MOST_OUTPUT: usize = 2000;

/// The end of `output`, at most [`MOST_OUTPUT`] characters, with no control
/// character but the ends of its lines and none that turns the text around.
#[must_use]
pub(super) fn cleaned(output: &str) -> String {
    let kept: Vec<char> = output
        .trim()
        .chars()
        .filter(|c| *c == '\n' || !(c.is_control() || turns_the_text(*c)))
        .collect();
    let from = kept.len().saturating_sub(MOST_OUTPUT);
    kept[from..].iter().collect()
}

/// Whether `c` is a mark of Unicode that hides or reorders the text after
/// it.
fn turns_the_text(c: char) -> bool {
    matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
}

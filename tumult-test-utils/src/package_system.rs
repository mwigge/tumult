//! A system with a stand-in package manager, so no test starts a real one.

use std::path::{Path, PathBuf};

use crate::exec::write_executable;

/// What each stand-in program of a package manager does: it writes its call
/// and its environment down, and for an install it makes the programs of
/// each package after `--`. `dnf` refuses a `--`, as its version 5 does, and
/// its packages are the words after its last option.
const MANAGER: &str = r#"#!/bin/sh
root='@root@'
printf '%s\n' "${0##*/} $*" >> "$root/calls"
env > "$root/environment"
pwd > "$root/folder"
umask > "$root/umask"
[ -t 0 ] || cat >> "$root/input"
for last in "$@"; do :; done
known() { [ -e "$root/installed/$last" ]; }
case "${0##*/} $1" in
  "apt-get update") exit 0 ;;
  "dpkg-query "*) known || exit 1; echo "installed 1.2.3-test"; exit 0 ;;
  "rpm "*) known || exit 1; echo "1.2.3-test"; exit 0 ;;
  "apk info") known || exit 1; echo "$last-1.2.3-test"; exit 0 ;;
  "pacman -Q"|"brew list") known || exit 1; echo "$last 1.2.3-test"; exit 0 ;;
  "dnf "*)
    for word in "$@"; do
      [ "$word" != -- ] || { echo "Unknown argument \"--\" for command \"$1\"."; exit 2; }
    done ;;
esac
: > "$root/started"
if [ -e "$root/stubborn" ]; then trap '' TERM; fi
if [ -e "$root/half" ]; then : > "$root/installed/$(cat "$root/half")"; fi
if [ -e "$root/slow" ]; then
  sleep 60 &
  echo "$$ $!" > "$root/pids"
  looks=0
  while [ -e "$root/slow" ] && [ "$looks" -lt 500 ]; do
    sleep 0.02
    looks=$((looks + 1))
  done
  kill $!
fi
if [ -e "$root/fails" ]; then cat "$root/fails"; exit 100; fi
names=
for word in "$@"; do
  if [ -n "$names" ]; then
    : > "$root/installed/$word"
    for program in $(cat "$root/gives/$word"); do
      printf '#!/bin/sh\nexit 0\n' > "$root/programs/$program"
      chmod 755 "$root/programs/$program"
    done
  elif [ "$word" = -- ]; then
    names=1
  elif [ "${0##*/}" = dnf ] && [ "$word" = --setopt=install_weak_deps=False ]; then
    names=1
  fi
done
"#;

/// A stand-in system in a folder of a test: its `/etc/os-release`, the
/// programs of its package manager and the folder its packages put their
/// programs in.
pub struct PackageSystem {
    root: PathBuf,
}

impl PackageSystem {
    /// A system of the family `family` (`debian`, `alpine`, `fedora`,
    /// `arch` or `macos`) in `folder`, whose user is root. Its package
    /// `stress-ng` holds `stress-ng`, and the one of redis `redis-cli`.
    ///
    /// # Panics
    ///
    /// When a file can not be written.
    #[must_use]
    pub fn make(folder: &Path, family: &str) -> Self {
        let root = folder.to_path_buf();
        for made in [
            "etc",
            "run",
            "usr/bin",
            "usr/local/bin",
            "gives",
            "installed",
            "programs",
        ] {
            std::fs::create_dir_all(root.join(made)).expect("a folder of the system");
        }
        let system = Self { root };
        system.write("etc/os-release", &format!("NAME=\"Test\"\nID={family}\n"));
        system.write("uid", "0\n");
        system.write("gives/stress-ng", "stress-ng\n");
        for redis in ["redis-tools", "redis", "valkey"] {
            system.write(&format!("gives/{redis}"), "redis-cli\n");
        }
        let script = MANAGER.replace("@root@", &system.root.display().to_string());
        for name in ["apt-get", "dpkg-query", "apk", "dnf", "rpm", "pacman"] {
            write_executable(system.root.join("usr/bin").join(name), &script);
        }
        write_executable(system.root.join("usr/local/bin/brew"), &script);
        system
    }

    /// The root folder of the system.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The folder the packages put their programs in.
    #[must_use]
    pub fn programs(&self) -> PathBuf {
        self.root.join("programs")
    }

    /// Write `text` to `file` of the system. `uid` holds the user, a file
    /// `read-only` makes it read-only, `fails` is what an install prints
    /// before it fails, and `slow` holds an install until it is removed, or for
    /// ten seconds, so that a test of code that does not stop it ends; a
    /// file `stubborn` makes it ignore an order to end. `half` names a
    /// package that is installed before the rest is held or fails.
    ///
    /// # Panics
    ///
    /// When the file can not be written.
    pub fn write(&self, file: &str, text: &str) {
        std::fs::write(self.root.join(file), text).expect("a file of the system");
    }

    /// Remove `file` of the system.
    ///
    /// # Panics
    ///
    /// When it can not be removed.
    pub fn remove(&self, file: &str) {
        std::fs::remove_file(self.root.join(file)).expect("a file of the system");
    }

    /// Hold the lock of the installs, as another Tumult does, until the file
    /// is dropped.
    ///
    /// # Panics
    ///
    /// When the lock can not be taken.
    #[must_use]
    pub fn lock(&self) -> std::fs::File {
        use std::os::unix::fs::OpenOptionsExt as _;
        let file = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o600)
            .open(self.root.join("run/tumult-install.lock"))
            .expect("the lock file");
        file.lock().expect("the lock");
        file
    }

    /// Whether an install started.
    #[must_use]
    pub fn started(&self) -> bool {
        self.root.join("started").exists()
    }

    /// Whether `slow` holds an install now.
    #[must_use]
    pub fn is_held(&self) -> bool {
        !self.lines("pids").is_empty()
    }

    /// Whether a process of the install that `slow` held still runs: the
    /// package manager, or the one it started.
    ///
    /// # Panics
    ///
    /// When no install was held.
    #[must_use]
    pub fn still_runs(&self) -> bool {
        let pids = self.lines("pids");
        assert!(!pids.is_empty(), "no install was held");
        pids[0]
            .split_whitespace()
            .filter_map(|pid| pid.parse::<libc::pid_t>().ok())
            .any(runs)
    }

    /// Each call of a program of the package manager, in order.
    #[must_use]
    pub fn calls(&self) -> Vec<String> {
        self.lines("calls")
    }

    /// The environment of the last call, one variable a line, sorted.
    #[must_use]
    pub fn environment(&self) -> Vec<String> {
        let mut lines = self.lines("environment");
        lines.sort();
        lines
    }

    fn lines(&self, file: &str) -> Vec<String> {
        std::fs::read_to_string(self.root.join(file))
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }
}

/// Whether the process `pid` runs. One that ended and that its parent did not
/// wait for yet does not, though it still takes a signal: on macOS such a
/// process is no longer in its group, so a caller that waits for the group to
/// be empty may see it a moment later.
fn runs(pid: libc::pid_t) -> bool {
    // SAFETY: signal 0 only asks whether the process is there.
    if unsafe { libc::kill(pid, 0) } != 0 {
        return false;
    }
    let state = std::process::Command::new("ps")
        .args(["-o", "stat=", "-p", &pid.to_string()])
        .output()
        .expect("run ps");
    let state = String::from_utf8_lossy(&state.stdout);
    // `ps` says nothing of a process that is gone by now.
    !matches!(state.trim().chars().next(), None | Some('Z'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_that_ended_does_not_run_though_nobody_waited_for_it() {
        let dir = tempfile::tempdir().unwrap();
        let system = PackageSystem::make(dir.path(), "debian");
        let mut child = std::process::Command::new("sleep")
            .arg("60")
            .spawn()
            .unwrap();
        let pid = libc::pid_t::try_from(child.id()).unwrap();
        system.write("pids", &format!("{pid}\n"));
        assert!(system.still_runs());

        child.kill().unwrap();

        assert!(crate::until(|| !system.still_runs()));
        // SAFETY: signal 0 only asks whether the process is there.
        assert_eq!(unsafe { libc::kill(pid, 0) }, 0, "nobody waited for it");
        child.wait().unwrap();
        assert!(!system.still_runs());
    }
}

//! The proxies of one run.
//!
//! A proxy belongs to the run that started it. The folder of the run names
//! it: the pid and the start time of its daemon under the listen address, and
//! a claim of its session, so the end of the run ends it. No other run finds
//! it, so none stops it. The pidfile in the temp folder of the system is for
//! all runs: it only refuses a second start on one address.

use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use tumult_spawn::folder::replace_file;

use crate::{pidfile, startup_log};

/// The variable that names the folder of the run to each program of it.
pub(crate) const RUN_DIR: &str = "TUMULT_RUN_DIR";

/// The folder of the run that a proxy belongs to.
#[derive(Debug, Clone, Copy)]
pub struct RunFolder<'a> {
    folder: &'a Path,
}

/// The daemon of a proxy: its pid, and when it started, in clock ticks since
/// boot, where the system shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Daemon {
    pub(crate) pid: u32,
    pub(crate) start: Option<u64>,
}

impl Daemon {
    /// The daemon `pid` that runs now.
    pub(crate) fn that_runs(pid: u32) -> Self {
        let start = i32::try_from(pid)
            .ok()
            .and_then(tumult_spawn::proc::start_of);
        Self { pid, start }
    }
}

/// `listen` as a part of a file name.
pub(crate) fn key_of(listen: SocketAddr) -> String {
    listen
        .to_string()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

/// The pidfile of the proxy on `listen`, one for all runs of this host.
pub(crate) fn pidfile_path(listen: SocketAddr) -> PathBuf {
    tumult_spawn::folder::temp_folder().join(format!("tumult-net-{}.pid", key_of(listen)))
}

impl<'a> RunFolder<'a> {
    /// The proxies whose run has the private folder `folder`.
    #[must_use]
    pub fn new(folder: &'a Path) -> Self {
        Self { folder }
    }

    pub(crate) fn path(&self) -> &Path {
        self.folder
    }

    fn record(&self, listen: SocketAddr) -> PathBuf {
        self.folder.join(format!("proxy-{}", key_of(listen)))
    }

    /// Where the log of the proxy on `listen` is.
    pub(crate) fn log_dir(&self, listen: SocketAddr) -> PathBuf {
        self.folder.join(format!("proxy-{}.log.d", key_of(listen)))
    }

    fn claim(&self, daemon: Daemon) -> PathBuf {
        self.folder.join("sessions").join(daemon.pid.to_string())
    }

    /// Name `daemon`, which leads its own session, as the proxy of this run
    /// on `listen`.
    pub(crate) fn take(&self, listen: SocketAddr, daemon: Daemon) -> io::Result<()> {
        let claim = self.claim(daemon);
        if let Some(sessions) = claim.parent() {
            startup_log::create_private_dir(sessions)?;
        }
        let start = daemon
            .start
            .map_or_else(String::new, |start| start.to_string());
        replace_file(&claim, &format!("{start}\n"))?;
        replace_file(&self.record(listen), &format!("{}\n{start}\n", daemon.pid))
    }

    /// The proxy of this run on `listen`.
    pub(crate) fn proxy_on(&self, listen: SocketAddr) -> io::Result<Option<Daemon>> {
        let text = match std::fs::read_to_string(self.record(listen)) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let mut lines = text.lines();
        let pid = lines.next().and_then(|pid| pid.parse().ok());
        let start = lines.next().and_then(|start| start.parse().ok());
        pid.map(|pid| Some(Daemon { pid, start }))
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "no pid of a proxy"))
    }

    /// Remove what names the proxy `daemon` on `listen`, which ended.
    pub(crate) async fn forget(&self, listen: SocketAddr, daemon: Daemon) -> io::Result<()> {
        let shared = pidfile_path(listen);
        if pidfile::read(&shared).await? == Some(daemon.pid) {
            gone(std::fs::remove_file(&shared))?;
        }
        startup_log::remove(&self.log_dir(listen)).await;
        gone(std::fs::remove_file(self.claim(daemon)))?;
        gone(std::fs::remove_file(self.record(listen)))
    }
}

/// `removed`, with a file that was not there as removed.
fn gone(removed: io::Result<()>) -> io::Result<()> {
    match removed {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn addr(text: &str) -> SocketAddr {
        text.parse().unwrap()
    }

    #[test]
    fn the_shared_pidfile_is_named_after_the_address() {
        let path = pidfile_path(addr("127.0.0.1:8080"));
        assert_eq!(path.file_name().unwrap(), "tumult-net-127-0-0-1-8080.pid");
    }

    #[tokio::test]
    async fn a_run_names_its_proxy_and_claims_its_session_until_it_forgets_it() {
        let dir = tempfile::tempdir().unwrap();
        let run = RunFolder::new(dir.path());
        let (listen, other) = (addr("127.0.0.1:1"), addr("127.0.0.1:2"));
        let daemon = Daemon {
            pid: 4242,
            start: Some(99),
        };

        run.take(listen, daemon).unwrap();

        assert_eq!(run.proxy_on(listen).unwrap(), Some(daemon));
        assert_eq!(run.proxy_on(other).unwrap(), None);
        let claim = dir.path().join("sessions/4242");
        assert_eq!(std::fs::read_to_string(&claim).unwrap(), "99\n");
        run.forget(listen, daemon).await.unwrap();
        assert_eq!(run.proxy_on(listen).unwrap(), None);
        assert!(!claim.exists());
        run.forget(listen, daemon).await.expect("a second time");
    }

    /// The shared pidfile goes only while it names the proxy that ended, and
    /// what can not be removed is an error.
    #[tokio::test]
    async fn the_end_of_a_proxy_leaves_the_pidfile_of_the_next_one() {
        let dir = tempfile::tempdir().unwrap();
        let run = RunFolder::new(dir.path());
        // Held to the end, so no other test has the address.
        let held = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let listen = held.local_addr().unwrap();
        let shared = pidfile_path(listen);
        let ended = Daemon {
            pid: 4242,
            start: None,
        };
        for (named, stays) in [("4242", false), ("4243", true)] {
            run.take(listen, ended).unwrap();
            std::fs::write(&shared, named).unwrap();

            run.forget(listen, ended).await.unwrap();

            assert_eq!(shared.exists(), stays, "{named}");
        }
        std::fs::remove_file(&shared).unwrap();
        std::fs::create_dir(run.claim(ended)).unwrap();
        assert!(run.forget(listen, ended).await.is_err());
    }

    #[test]
    fn a_record_without_a_pid_is_an_error_and_no_missing_proxy() {
        let dir = tempfile::tempdir().unwrap();
        let run = RunFolder::new(dir.path());
        let listen = addr("127.0.0.1:1");
        std::fs::write(run.record(listen), "word\n").unwrap();
        assert!(run.proxy_on(listen).is_err());

        let other = addr("127.0.0.1:2");
        std::fs::create_dir(run.record(other)).unwrap();
        assert!(run.proxy_on(other).is_err(), "it can not be read");
    }

    /// A step of the run can write in its folder too: what it put under a name
    /// of a proxy is replaced, and what that led to stays as it is.
    #[cfg(unix)]
    #[test]
    fn a_link_under_the_name_of_a_proxy_is_never_written_through() {
        let listen = addr("127.0.0.1:1");
        let daemon = Daemon {
            pid: 4242,
            start: Some(99),
        };
        for hard in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let run = RunFolder::new(dir.path());
            startup_log::create_private_dir(&dir.path().join("sessions")).unwrap();
            let outside = tempfile::tempdir_in(dir.path().parent().unwrap()).unwrap();
            let file = outside.path().join("file");
            std::fs::write(&file, "data").unwrap();
            for at in [run.record(listen), run.claim(daemon)] {
                if hard {
                    std::fs::hard_link(&file, at).unwrap();
                } else {
                    std::os::unix::fs::symlink(&file, at).unwrap();
                }
            }

            run.take(listen, daemon).unwrap();

            assert_eq!(std::fs::read_to_string(&file).unwrap(), "data", "{hard}");
            assert_eq!(run.proxy_on(listen).unwrap(), Some(daemon));
        }
    }
}

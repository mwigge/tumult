//! The end of the reads of a named pipe.

use std::os::unix::fs::OpenOptionsExt as _;
use std::path::Path;
use std::time::{Duration, Instant};

/// How long the reads may take to end.
const WITHIN: Duration = Duration::from_secs(30);

/// How often in a row nobody may read the pipe before every read is over.
const QUIET: u32 = 10;

/// Ends every read of the named pipe at `path`, and every open that waits
/// for a writer. Take its name away from new readers first.
///
/// A writer that comes and goes ends the reads. On Linux one is enough. On
/// macOS the first reader that sees the end clears it, and each other one
/// that waits goes on waiting. So writers come and go until nobody reads.
pub fn end_reads_of(path: &Path) {
    let begun = Instant::now();
    let mut quiet = 0;
    while quiet < QUIET && begun.elapsed() < WITHIN {
        // This open does not wait, and fails while nobody reads.
        let writer = std::fs::OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(path);
        quiet = if writer.is_ok() { 0 } else { quiet + 1 };
        // sleep: each open that waits sees the writer before it goes
        std::thread::sleep(Duration::from_millis(20));
        drop(writer);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_read_of_a_pipe_ends_however_many_wait() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pipe");
        // A full path: other tests of this process change the environment.
        let made = std::process::Command::new("/usr/bin/mkfifo")
            .arg(&path)
            .status()
            .unwrap();
        assert!(made.success());
        let (done, ended) = std::sync::mpsc::channel();
        for _ in 0..8 {
            let (path, done) = (path.clone(), done.clone());
            std::thread::spawn(move || done.send(std::fs::read(path).unwrap()));
        }
        // sleep: the readers wait for a writer before one comes
        std::thread::sleep(Duration::from_millis(200));

        end_reads_of(&path);

        for reader in 0..8 {
            let read = ended.recv_timeout(Duration::from_secs(10));
            assert_eq!(read, Ok(Vec::new()), "reader {reader} still waits");
        }
    }
}

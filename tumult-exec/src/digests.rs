//! The digests of single files that an approval binds: the program and the
//! files of a `process` step, and the binary of this process.

use std::ffi::OsStr;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use sha2::{Digest, Sha256};

/// Up to this size a file is bound by its bytes. A larger one, such as a
/// database dump, is bound by its size and the time it changed, so that a
/// request does not wait for it.
const MAX_READ: u64 = 256 * 1024 * 1024;

/// What binds the regular file at `path`, or `None` when there is none.
pub(crate) fn of_file(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path)
        .ok()
        .filter(std::fs::Metadata::is_file)?;
    if meta.len() > MAX_READ {
        return Some(by_size_and_time(&meta));
    }
    let digest = std::fs::File::open(path).and_then(sha256_of);
    Some(digest.unwrap_or_else(|_| "can not be read".into()))
}

fn by_size_and_time(meta: &std::fs::Metadata) -> String {
    let changed = meta
        .modified()
        .ok()
        .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |at| at.as_nanos());
    format!("{} bytes, changed at {changed}", meta.len())
}

/// The program `program` of a `process` step, as its start finds it: a path
/// as it is, else the first one on `path`.
pub(crate) fn program(program: &str, path: &OsStr) -> Option<PathBuf> {
    if program.contains('/') {
        return Some(PathBuf::from(program));
    }
    tumult_plugin::programs::found_on(program, path)
}

/// The SHA-256 of `text`.
pub(crate) fn of_text(text: &str) -> String {
    hex_of(Sha256::digest(text))
}

fn hex_of(digest: impl AsRef<[u8]>) -> String {
    use std::fmt::Write as _;
    digest.as_ref().iter().fold(String::new(), |mut hex, byte| {
        // A write to a String does not fail.
        let _ = write!(hex, "{byte:02x}");
        hex
    })
}

fn sha256_of(mut file: std::fs::File) -> std::io::Result<String> {
    let mut digest = Sha256::new();
    let mut part = vec![0; 64 * 1024];
    loop {
        let read = file.read(&mut part)?;
        if read == 0 {
            break;
        }
        digest.update(&part[..read]);
    }
    Ok(hex_of(digest.finalize()))
}

/// The build a native plugin is a part of: the SHA-256 of the binary of
/// this process, read once. The daemon asks for it when it starts, so a
/// binary that is replaced while it runs changes nothing.
pub fn of_this_build() -> &'static str {
    static BUILD: OnceLock<String> = OnceLock::new();
    BUILD.get_or_init(|| {
        // The link of the kernel names the file that runs, also when its
        // path holds another one by now.
        let own = if cfg!(target_os = "linux") {
            Ok(PathBuf::from("/proc/self/exe"))
        } else {
            std::env::current_exe()
        };
        own.and_then(std::fs::File::open)
            .and_then(sha256_of)
            .map_or_else(
                |error| {
                    tracing::warn!(
                        name: "build.digest.unread",
                        { error.message = %error },
                        "the binary of this process can not be read; its version stands for it"
                    );
                    format!("version {}", env!("CARGO_PKG_VERSION"))
                },
                |digest| format!("sha256 {digest}"),
            )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_bound_by_its_bytes_and_a_very_large_one_by_its_size_and_time() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("abc");
        std::fs::write(&path, "abc").unwrap();
        assert_eq!(
            of_file(&path).as_deref(),
            Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
        );
        let file = std::fs::File::create(&path).unwrap();
        file.set_len(MAX_READ).unwrap();
        assert_eq!(of_file(&path).unwrap().len(), 64, "its bytes");
        file.set_len(MAX_READ + 1).unwrap();
        let time = std::time::UNIX_EPOCH + std::time::Duration::from_nanos(7);
        file.set_modified(time).unwrap();
        assert_eq!(
            of_file(&path).as_deref(),
            Some("268435457 bytes, changed at 7")
        );
        assert_eq!(of_file(dir.path()), None, "a folder");
        assert_eq!(of_file(&dir.path().join("none")), None);
    }

    #[test]
    fn a_program_is_the_path_it_names_or_the_first_on_the_path_of_the_steps() {
        let sh = program("sh", OsStr::new("/no/such:/bin:/usr/bin")).unwrap();
        assert_eq!(sh, Path::new("/bin/sh"));
        assert_eq!(program("sh", OsStr::new("/no/such")), None);
        assert_eq!(
            program("./x.sh", OsStr::new("/bin")).as_deref(),
            Some(Path::new("./x.sh"))
        );
    }

    #[test]
    fn this_build_is_the_digest_of_the_binary_that_runs() {
        // Not `of_file`: with debug data this binary can be over its limit.
        let own = std::fs::File::open(std::env::current_exe().unwrap()).unwrap();
        let own = sha256_of(own).unwrap();
        assert_eq!(of_this_build(), format!("sha256 {own}"));
    }
}

//! The programs that the script of an action or a probe may start.
//!
//! Each action and probe of a script plugin names, in its manifest, the
//! programs its script starts. When the step starts, its `PATH` is one
//! folder of the run that holds an entry for each of those programs and
//! for nothing else. Each entry is a small script that starts the program
//! found first on the path of the steps of the run, read once when the
//! folder is made, never on the `PATH` of Tumult: the folders the operator
//! lists under `step_path` in the tool policy, else the fixed system path
//! [`tumult_spawn::environment::STEP_PATH`], the one list of both. The
//! builtins of the shell, such as `echo`, `kill` and `test`, still work. On
//! macOS the system path starts with `/opt/homebrew/bin`, a folder that the
//! user who installed Homebrew owns.
//!
//! Where the folder of the run is on a mount with `noexec`, no script in it
//! may start: there each entry is a link to its program.
//!
//! An entry `a|b` names alternatives: the script starts the one that is
//! there, and at least one must be. A name that ends in `?` gets an entry
//! when it is there, and refuses nothing when it is not: its script starts
//! it on one kind of system only, or looks for it first.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// With the `test-programs` feature, which only the tests of the workspace
/// turn on, this variable replaces the fixed system path: a test then finds
/// its stand-ins and never a real program of the machine.
pub const TEST_SYSTEM_PATH: &str = "TUMULT_TEST_SYSTEM_PATH";

/// The fixed system path that programs are looked up on when the operator
/// lists no `step_path`: [`tumult_spawn::environment::step_path`], the
/// `PATH` a process step gets too.
#[must_use]
pub fn system_path() -> OsString {
    #[cfg(feature = "test-programs")]
    if let Some(path) = std::env::var_os(TEST_SYSTEM_PATH) {
        return path;
    }
    tumult_spawn::environment::step_path()
}

/// The path the programs of a step are looked up on: the `step_path` the
/// operator lists, as `listed` gives it, else [`system_path`].
#[must_use]
pub fn path_of_the_steps(listed: Option<&[PathBuf]>) -> OsString {
    match listed {
        Some(folders) if !folders.is_empty() => tumult_spawn::environment::listed_path(folders),
        _ => system_path(),
    }
}

/// The folders that [`path_of_the_steps`] leaves out though they are there:
/// someone else than root or the user that runs may write them, so a
/// program in one of them is never started.
#[must_use]
pub fn left_out_of_the_path(listed: Option<&[PathBuf]>) -> Vec<PathBuf> {
    if let Some(folders) = listed.filter(|folders| !folders.is_empty()) {
        return tumult_spawn::environment::left_out(folders);
    }
    #[cfg(feature = "test-programs")]
    if std::env::var_os(TEST_SYSTEM_PATH).is_some() {
        return Vec::new();
    }
    let system: Vec<PathBuf> = tumult_spawn::environment::STEP_PATH
        .iter()
        .map(PathBuf::from)
        .collect();
    tumult_spawn::environment::left_out(&system)
}

/// One entry of a list of programs: its alternatives, and whether it may
/// be missing.
struct Entry<'a> {
    names: Vec<&'a str>,
    optional: bool,
}

fn entry(text: &str) -> Entry<'_> {
    let (text, optional) = match text.strip_suffix('?') {
        Some(text) => (text, true),
        None => (text, false),
    };
    Entry {
        names: text.split('|').collect(),
        optional,
    }
}

/// Whether `name` names a program by its name alone: no folder, no option.
#[must_use]
pub fn is_plain_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.starts_with('-')
        && !name.contains(['/', '\0'])
}

/// The program `name` found first on `path`: a file that its owner, its
/// group or anyone may run.
#[must_use]
pub fn found_on(name: &str, path: &OsStr) -> Option<PathBuf> {
    if !is_plain_name(name) {
        return None;
    }
    std::env::split_paths(path)
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join(name))
        .find(|candidate| runnable(candidate))
}

#[cfg(unix)]
fn runnable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn runnable(path: &Path) -> bool {
    path.is_file()
}

/// The entries of `programs` that are not on the system path and may not
/// be missing, as the manifest writes them. An entry with a name that is
/// not plain is missing too.
#[must_use]
pub fn missing(programs: &[String]) -> Vec<String> {
    missing_on(programs, &system_path())
}

/// [`missing`], on the path `path` (see [`path_of_the_steps`]).
#[must_use]
pub fn missing_on(programs: &[String], path: &OsStr) -> Vec<String> {
    programs
        .iter()
        .filter(|text| {
            let entry = entry(text);
            let bad = entry.names.iter().any(|name| !is_plain_name(name));
            bad || (!entry.optional
                && !entry
                    .names
                    .iter()
                    .any(|name| found_on(name, path).is_some()))
        })
        .cloned()
        .collect()
}

/// Whether a script with this list of `programs` starts `name` when it looks
/// for its programs on `path`: an entry names it, and no other alternative
/// of that entry is there.
#[must_use]
pub fn starts_on(name: &str, programs: &[String], path: &OsStr) -> bool {
    programs.iter().map(|text| entry(text)).any(|entry| {
        entry.names.contains(&name)
            && !entry
                .names
                .iter()
                .any(|other| *other != name && found_on(other, path).is_some())
    })
}

/// Make `folder`, for its owner only, with an entry for each of `programs`
/// that is on the system path. It is the `PATH` of a step.
///
/// # Errors
///
/// Returns the error of the file system when the folder or an entry cannot
/// be made.
pub fn link_programs(programs: &[String], folder: &Path) -> std::io::Result<()> {
    link_programs_on(programs, folder, &system_path())
}

/// [`link_programs`], with the programs found on the path `path` (see
/// [`path_of_the_steps`]).
///
/// # Errors
///
/// Returns the error of the file system when the folder or an entry cannot
/// be made.
pub fn link_programs_on(programs: &[String], folder: &Path, path: &OsStr) -> std::io::Result<()> {
    make_folder(folder)?;
    make_entries(programs, folder, path, files_may_run_in(folder))
}

/// Make `folder`, and the folders above it, for its owner only.
fn make_folder(folder: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(folder)
}

/// Make the entries of `programs` in `folder`: a script for each, or a
/// link where `scripts_run` says that no file of the folder may run.
fn make_entries(
    programs: &[String],
    folder: &Path,
    path: &OsStr,
    scripts_run: bool,
) -> std::io::Result<()> {
    for text in programs {
        for name in entry(text).names {
            let Some(program) = found_on(name, path) else {
                continue;
            };
            let entry = folder.join(name);
            if entry.symlink_metadata().is_ok() {
                continue;
            }
            if scripts_run {
                write_wrapper(&program, &entry)?;
            } else {
                link(&program, &entry)?;
            }
        }
    }
    Ok(())
}

/// Whether the system starts a file that lies in `folder`. A mount with
/// `noexec` does not, as a hardened host and the containers of Tumult have
/// it for `/tmp`. A folder nothing can be told of counts as one that does:
/// a step then fails with the words of the system.
#[cfg(unix)]
fn files_may_run_in(folder: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt as _;
    let Ok(folder) = std::ffi::CString::new(folder.as_os_str().as_bytes()) else {
        return true;
    };
    no_exec_of(&folder) != Some(true)
}

#[cfg(not(unix))]
fn files_may_run_in(_folder: &Path) -> bool {
    true
}

/// Whether the mount of `folder` has `noexec`; `None` when the system does
/// not say.
#[cfg(target_os = "linux")]
fn no_exec_of(folder: &std::ffi::CStr) -> Option<bool> {
    let mut mount = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: `folder` ends with a zero byte, and the call fills `mount`
    // before it gives 0.
    let mount = unsafe {
        if libc::statvfs(folder.as_ptr(), mount.as_mut_ptr()) != 0 {
            return None;
        }
        mount.assume_init()
    };
    Some(mount.f_flag & libc::ST_NOEXEC != 0)
}

#[cfg(target_os = "macos")]
fn no_exec_of(folder: &std::ffi::CStr) -> Option<bool> {
    let mut mount = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: `folder` ends with a zero byte, and the call fills `mount`
    // before it gives 0.
    let mount = unsafe {
        if libc::statfs(folder.as_ptr(), mount.as_mut_ptr()) != 0 {
            return None;
        }
        mount.assume_init()
    };
    Some(mount.f_flags & libc::MNT_NOEXEC as u32 != 0)
}

#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
fn no_exec_of(_folder: &std::ffi::CStr) -> Option<bool> {
    None
}

/// Make `entry` a link to `program`. The system starts the program where
/// it lies, so this works on a mount with `noexec`. A program that is a
/// script and finds its files beside itself does not find them then, and
/// nothing stops one that starts its own name again: only a script as an
/// entry does both.
#[cfg(unix)]
fn link(program: &Path, entry: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(program, entry)
}

#[cfg(not(unix))]
fn link(program: &Path, entry: &Path) -> std::io::Result<()> {
    write_wrapper(program, entry)
}

/// Write at `entry` a script that starts `program` with the arguments it
/// gets. A program then runs from its own folder: one that finds its files
/// beside itself, as the Kafka tools do, finds them.
///
/// A program that is itself a wrapper, and starts its own name through
/// `PATH` in the same process, would find this entry again and never end.
/// The entry keeps its process id in a variable of its own name, which it
/// sets itself, so the step always has it. When the entry starts in the
/// process it ran before, it stops with a message. A program that starts
/// its own name in a new process runs as usual.
///
/// No other step starts a program while the entry is open for writing. That
/// program would keep a copy of the open file until it runs, and the system
/// refuses to start a file that is open for writing ("Text file busy").
#[cfg(unix)]
fn write_wrapper(program: &Path, entry: &Path) -> std::io::Result<()> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    let quoted = program.to_string_lossy().replace('\'', "'\\''");
    let name = entry
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let marker = loop_marker(&name);
    let quoted_name = name.replace('\'', "'\\''");
    let script = format!(
        "#!/bin/sh\n\
         if [ \"${{{marker}-}}\" = \"$$\" ]; then\n\
         \x20 printf 'tumult: the program %s at %s started itself again through PATH in the same process; Tumult stops it here\\n' '{quoted_name}' '{quoted}' >&2\n\
         \x20 exit 126\n\
         fi\n\
         {marker}=$$\n\
         export {marker}\n\
         exec '{quoted}' \"$@\"\n"
    );
    tumult_spawn::alone(|| {
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o500)
            .open(entry)?
            .write_all(script.as_bytes())
    })
}

/// The variable in which the entry of the program `name` keeps its process
/// id: one for each name, so that the entry of one program never reads the
/// mark of another.
fn loop_marker(name: &str) -> String {
    use std::fmt::Write as _;
    name.bytes()
        .fold(String::from("TUMULT_ENTRY_"), |mut marker, byte| {
            let _ = write!(marker, "{byte:02x}");
            marker
        })
}

#[cfg(not(unix))]
fn write_wrapper(program: &Path, entry: &Path) -> std::io::Result<()> {
    std::fs::copy(program, entry).map(drop)
}

#[cfg(test)]
mod tests;

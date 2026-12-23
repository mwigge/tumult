//! A folder that is held open while its content is removed.
//!
//! A step can write to the folders of its run, so any name in them can be a
//! link, or become one at any moment. Every name here is used relative to the
//! open folder it is in, and no link is followed. A link is removed, never
//! entered, and what it points to stays.
//!
//! What a step mounted there is not of the run either. It is never entered, a
//! bind mount of the same file system too, and the folder that holds it stays.
//! On another Unix than Linux only a mount of another file system is seen.

use std::ffi::{CStr, CString};
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Component, Path};

use rustix::fs::{
    fstat, mkdirat, open, openat, renameat, unlinkat, AtFlags, Dir, FileType, Mode, OFlags, Stat,
};
use rustix::io::Errno;

/// The most folders in each other that are entered. A step could make more to
/// use up the open files of the service.
const DEEPEST: usize = 128;

/// An open folder.
#[derive(Debug)]
pub struct OpenFolder(OwnedFd);

const AS_FOLDER: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);

/// No wait for a reader of a FIFO.
const TO_CUT: OFlags = OFlags::WRONLY
    .union(OFlags::NOFOLLOW)
    .union(OFlags::NONBLOCK)
    .union(OFlags::CLOEXEC);

/// A new file, that nobody made before.
const NEW: OFlags = OFlags::WRONLY
    .union(OFlags::CREATE)
    .union(OFlags::EXCL)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);

/// Open `name` in the open folder `at`, when it is no link and nothing is
/// mounted there.
#[cfg(target_os = "linux")]
fn open_in(at: &OwnedFd, name: &CStr, flags: OFlags) -> io::Result<OwnedFd> {
    use rustix::fs::{openat2, ResolveFlags};
    let inside = ResolveFlags::NO_XDEV.union(ResolveFlags::NO_SYMLINKS);
    match openat2(at, name, flags, Mode::empty(), inside) {
        Ok(opened) => Ok(opened),
        Err(Errno::XDEV) => Err(mounted(name)),
        // A kernel before 5.6, or a container whose filter does not know the
        // call.
        Err(Errno::NOSYS | Errno::PERM) => open_and_compare(at, name, flags),
        Err(error) => Err(error.into()),
    }
}

#[cfg(not(target_os = "linux"))]
use open_and_compare as open_in;

/// [`open_in`] by a look at what was opened: it is on another mount than the
/// folder it is in when something is mounted there.
fn open_and_compare(at: &OwnedFd, name: &CStr, flags: OFlags) -> io::Result<OwnedFd> {
    let opened = openat(at, name, flags, Mode::empty())?;
    if mount_of(at)? != mount_of(&opened)? {
        return Err(mounted(name));
    }
    Ok(opened)
}

/// The id of the mount that `opened` is on. The kernel shows it since 3.15,
/// longer than `statx` does. Without `/proc` this is an error, and what can
/// not be compared is not entered.
#[cfg(target_os = "linux")]
fn mount_of(opened: &OwnedFd) -> io::Result<u64> {
    use std::os::fd::AsRawFd as _;
    let told = std::fs::read_to_string(format!("/proc/self/fdinfo/{}", opened.as_raw_fd()))?;
    told.lines()
        .find_map(|line| line.strip_prefix("mnt_id:")?.trim().parse().ok())
        .ok_or_else(|| io::Error::other("nothing tells whether something is mounted in it"))
}

/// The device that `opened` is on: a second mount of the same file system is
/// not seen.
#[cfg(not(target_os = "linux"))]
fn mount_of(opened: &OwnedFd) -> io::Result<rustix::fs::Dev> {
    Ok(fstat(opened)?.st_dev)
}

fn mounted(name: &CStr) -> io::Error {
    io::Error::new(
        io::ErrorKind::CrossesDevices,
        format!("something is mounted at {name:?}. Unmount it, then remove the folder"),
    )
}

/// What removing gave, after `before`: of two errors a mount is told, as a
/// person has to unmount it.
///
/// # Errors
///
/// One of the two is an error.
#[must_use = "it holds an error"]
pub fn both(before: io::Result<()>, this: io::Result<()>) -> io::Result<()> {
    match this {
        Err(error) if error.kind() == io::ErrorKind::CrossesDevices => Err(error),
        this => before.and(this),
    }
}

/// The folder that `path` is in, open, and the name of `path` in it. A link
/// on the way to it is followed: the temp folder may be one.
fn parent_of(path: &Path) -> io::Result<(OpenFolder, CString)> {
    let odd = || io::Error::from(io::ErrorKind::InvalidInput);
    let (parent, name) = (path.parent().ok_or_else(odd)?, path.file_name());
    let flags = AS_FOLDER.difference(OFlags::NOFOLLOW);
    let parent = OpenFolder(open(parent, flags, Mode::empty())?);
    Ok((parent, CString::new(name.ok_or_else(odd)?.as_bytes())?))
}

pub(crate) fn remove(path: &Path) -> io::Result<()> {
    let (parent, name) = parent_of(path)?;
    parent.remove(&name)
}

pub(crate) fn make_below(base: &Path, below: &Path) -> io::Result<()> {
    let mut folder = OpenFolder::at(base)?;
    for part in below.components() {
        let Component::Normal(part) = part else {
            return Err(io::ErrorKind::InvalidInput.into());
        };
        let part = CString::new(part.as_bytes())?;
        match folder.make(&part) {
            Err(error) if error.kind() != io::ErrorKind::AlreadyExists => return Err(error),
            _ => folder = folder.folder(&part)?,
        }
    }
    Ok(())
}

pub(crate) fn replace_file(path: &Path, text: &str) -> io::Result<()> {
    let (_, name) = parent_of(path)?;
    let folder = OpenFolder::at(path.parent().unwrap_or(path))?;
    folder.replace(&name, text)
}

impl OpenFolder {
    /// Open the folder `path`, whose last part is no link and no mount.
    ///
    /// # Errors
    ///
    /// It is one of them, or can not be opened.
    pub fn at(path: &Path) -> io::Result<Self> {
        let (parent, name) = parent_of(path)?;
        parent.folder(&name)
    }

    /// Open the folder `name` of this one. A link or a mount is no folder.
    ///
    /// # Errors
    ///
    /// It is one of them, or can not be opened.
    pub fn folder(&self, name: &CStr) -> io::Result<Self> {
        Ok(Self(open_in(&self.0, name, AS_FOLDER)?))
    }

    /// Write `text` to a new file of this folder, then rename it to `name`.
    fn replace(&self, name: &CStr, text: &str) -> io::Result<()> {
        use std::io::Write as _;
        let new = CString::new([b".", name.to_bytes(), b".new"].concat())?;
        // One that is there is of a write that ended early, or a step put it
        // there.
        self.remove(&new)?;
        let file = openat(&self.0, &new, NEW, Mode::RUSR.union(Mode::WUSR))?;
        std::fs::File::from(file).write_all(text.as_bytes())?;
        Ok(renameat(&self.0, &new, &self.0, name)?)
    }

    /// The names in this folder.
    ///
    /// # Errors
    ///
    /// It can not be read.
    pub fn names(&self) -> io::Result<Vec<CString>> {
        let mut names = Vec::new();
        for entry in Dir::read_from(&self.0)? {
            let name = entry?.file_name().to_owned();
            if !matches!(name.as_bytes(), b"." | b"..") {
                names.push(name);
            }
        }
        Ok(names)
    }

    ///
    /// # Errors
    ///
    /// It can not be read.
    pub fn stat(&self) -> io::Result<Stat> {
        Ok(fstat(&self.0)?)
    }

    /// The regular file `name` of this folder, open to write, when it has no
    /// other name. Anything else is an error, and so is a link.
    ///
    /// # Errors
    ///
    /// It is something else, or can not be opened.
    pub fn only_file(&self, name: &CStr) -> io::Result<(OwnedFd, Stat)> {
        let file = open_in(&self.0, name, TO_CUT)?;
        let found = fstat(&file)?;
        if FileType::from_raw_mode(found.st_mode) == FileType::RegularFile && found.st_nlink == 1 {
            return Ok((file, found));
        }
        Err(io::Error::other("no regular file with one name"))
    }

    /// Make the empty folder `name` in this one.
    ///
    /// # Errors
    ///
    /// It can not be made, or the name is there.
    pub fn make(&self, name: &CStr) -> io::Result<()> {
        Ok(mkdirat(&self.0, name, Mode::RWXU)?)
    }

    /// Remove `name` from this folder, a folder with all that is in it. What
    /// is not there is removed already.
    ///
    /// # Errors
    ///
    /// A part of it stays; the others go.
    pub fn remove(&self, name: &CStr) -> io::Result<()> {
        self.remove_at(name, DEEPEST)
    }

    /// Remove all that is in this folder.
    ///
    /// # Errors
    ///
    /// A part of it stays; the others go.
    pub fn empty(&self) -> io::Result<()> {
        self.empty_at(DEEPEST)
    }

    fn empty_at(&self, deeper: usize) -> io::Result<()> {
        let mut all = Ok(());
        for name in self.names()? {
            // One that stays does not keep the others.
            all = both(all, self.remove_at(&name, deeper));
        }
        all
    }

    fn remove_at(&self, name: &CStr, deeper: usize) -> io::Result<()> {
        match unlinkat(&self.0, name, AtFlags::empty()) {
            Ok(()) | Err(Errno::NOENT) => return Ok(()),
            // What Linux and another Unix say of a folder.
            Err(Errno::ISDIR | Errno::PERM) => {}
            Err(Errno::BUSY) => return Err(mounted(name)),
            Err(error) => return Err(error.into()),
        }
        let Some(deeper) = deeper.checked_sub(1) else {
            return Err(io::Error::other("too many folders in each other"));
        };
        // From here on it is the folder that is open, whatever the name
        // becomes. The last step removes an empty folder or nothing.
        self.folder(name)?.empty_at(deeper)?;
        match unlinkat(&self.0, name, AtFlags::REMOVEDIR) {
            Ok(()) | Err(Errno::NOENT) => Ok(()),
            Err(Errno::BUSY) => Err(mounted(name)),
            Err(error) => Err(error.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::symlink;

    use super::*;

    fn name(text: &str) -> CString {
        CString::new(text).unwrap()
    }

    /// A folder with a file at two levels.
    fn data() -> tempfile::TempDir {
        let data = tempfile::tempdir().unwrap();
        fs::create_dir(data.path().join("deep")).unwrap();
        fs::write(data.path().join("a"), "x").unwrap();
        fs::write(data.path().join("deep/b"), "x").unwrap();
        data
    }

    fn is_whole(data: &tempfile::TempDir) -> bool {
        data.path().join("a").exists() && data.path().join("deep/b").exists()
    }

    #[test]
    fn a_link_is_removed_at_any_level_and_what_it_points_to_stays() {
        let outside = data();
        let dir = data();
        symlink(outside.path(), dir.path().join("link")).unwrap();
        symlink(outside.path(), dir.path().join("deep/link")).unwrap();
        symlink(outside.path().join("a"), dir.path().join("deep/file")).unwrap();
        let folder = OpenFolder::at(dir.path()).unwrap();

        folder.remove(&name("link")).unwrap();
        assert!(!dir.path().join("link").exists() && dir.path().join("a").exists());
        folder.empty().unwrap();

        assert!(folder.names().unwrap().is_empty());
        assert!(is_whole(&outside));
        folder.remove(&name("nothing")).expect("gone already");
        let link = dir.path().join("to-a-folder");
        symlink(outside.path(), &link).unwrap();
        assert!(OpenFolder::at(&link).is_err(), "a link is no folder");
        assert!(folder.folder(&name("to-a-folder")).is_err());
    }

    /// A link takes the place of a folder after it was opened.
    #[test]
    fn a_folder_that_is_swapped_for_a_link_leads_nowhere_else() {
        let outside = data();
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("part/deep")).unwrap();
        fs::write(dir.path().join("part/deep/c"), "x").unwrap();
        let folder = OpenFolder::at(dir.path()).unwrap();
        let part = folder.folder(&name("part")).unwrap();
        fs::rename(dir.path().join("part"), dir.path().join("moved")).unwrap();
        symlink(outside.path(), dir.path().join("part")).unwrap();

        part.empty().unwrap();
        folder.remove(&name("part")).unwrap();

        assert!(is_whole(&outside));
        assert!(part.names().unwrap().is_empty(), "the open one is empty");
        assert_eq!(folder.names().unwrap(), [name("moved")]);
    }

    /// The same with the swap at any moment.
    #[test]
    fn a_folder_that_is_swapped_all_the_time_leads_nowhere_else() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let outside = data();
        let dir = tempfile::tempdir().unwrap();
        let (real, part) = (dir.path().join("real"), dir.path().join("part"));
        let link = dir.path().join("link");
        let over = AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                while !over.load(Ordering::SeqCst) {
                    let _ = fs::create_dir_all(real.join("deep"));
                    let _ = fs::write(real.join("deep/b"), "x");
                    let _ = fs::rename(&real, &part);
                    let _ = symlink(outside.path(), &link);
                    let _ = fs::rename(&part, &real);
                    let _ = fs::rename(&link, &part);
                }
            });
            let folder = OpenFolder::at(dir.path()).unwrap();
            for _ in 0..2000 {
                let _ = folder.remove(&name("part"));
            }
            over.store(true, Ordering::SeqCst);
        });

        assert!(is_whole(&outside));
    }

    #[test]
    fn folders_in_each_other_are_entered_up_to_a_bound() {
        for (deep, removed) in [(DEEPEST, true), (DEEPEST + 1, false)] {
            let dir = tempfile::tempdir().unwrap();
            let path = "d/".repeat(deep);
            fs::create_dir_all(dir.path().join(path)).unwrap();
            let folder = OpenFolder::at(dir.path()).unwrap();

            assert_eq!(folder.remove(&name("d")).is_ok(), removed, "{deep}");
        }
    }

    #[test]
    fn a_fifo_with_no_reader_is_not_waited_for() {
        let dir = tempfile::tempdir().unwrap();
        let folder = OpenFolder::at(dir.path()).unwrap();
        let path = name(dir.path().join("4242").to_str().unwrap());
        // SAFETY: the path is a valid C string; mkfifo has no other needs.
        assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
        let (done, opened) = std::sync::mpsc::channel();
        std::thread::spawn(move || done.send(folder.only_file(&name("4242")).is_ok()));

        let opened = opened.recv_timeout(std::time::Duration::from_secs(10));

        assert_eq!(opened, Ok(false), "the open waits for a reader");
    }

    #[test]
    fn only_a_regular_file_with_one_name_is_opened_to_be_cut() {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name);
        fs::write(at("one"), "abc").unwrap();
        fs::write(at("two"), "abc").unwrap();
        fs::hard_link(at("two"), at("second-name")).unwrap();
        symlink(at("one"), at("link")).unwrap();
        fs::create_dir(at("folder")).unwrap();
        let folder = OpenFolder::at(dir.path()).unwrap();

        let (_, found) = folder.only_file(&name("one")).unwrap();
        assert_eq!(found.st_size, 3);
        for odd in ["two", "second-name", "link", "folder", "nothing"] {
            assert!(folder.only_file(&name(odd)).is_err(), "{odd}");
        }
    }

    #[test]
    fn a_file_is_replaced_by_a_new_one() {
        let dir = tempfile::tempdir().unwrap();
        let (path, staged) = (dir.path().join("a"), dir.path().join(".a.new"));
        let outside = tempfile::tempdir().unwrap();
        let file = outside.path().join("file");
        fs::write(&file, "data").unwrap();
        for planted in [&path, &staged] {
            symlink(&file, planted).unwrap();

            replace_file(&path, "text").unwrap();

            assert_eq!(fs::read_to_string(&path).unwrap(), "text");
            assert_eq!(fs::read_to_string(&file).unwrap(), "data");
            assert!(fs::symlink_metadata(&path).unwrap().is_file());
            assert!(!staged.exists());
        }
        let link = dir.path().join("link");
        symlink(outside.path(), &link).unwrap();
        assert!(replace_file(&link.join("file"), "text").is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "data");
    }

    #[test]
    fn folders_are_made_for_their_owner_and_not_through_a_link() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        for _ in 0..2 {
            make_below(dir.path(), Path::new("a/b")).unwrap();
        }
        let made = fs::metadata(dir.path().join("a/b")).unwrap();
        assert_eq!(made.permissions().mode() & 0o777, 0o700);
        assert!(make_below(dir.path(), Path::new("../c")).is_err());
        fs::write(dir.path().join("file"), "").unwrap();
        assert!(make_below(dir.path(), Path::new("file")).is_err());
    }

    /// Of two parts that stay, the mount is told, whichever came first.
    #[test]
    fn a_mount_is_told_before_another_error() {
        let other = || Err(io::Error::other("other"));
        let mount = || Err(mounted(&name("x")));
        for (before, this) in [(other(), mount()), (mount(), other()), (Ok(()), mount())] {
            let told = both(before, this).unwrap_err();
            assert_eq!(told.kind(), io::ErrorKind::CrossesDevices);
        }
        assert!(both(other(), Ok(())).is_err());
        assert!(both(Ok(()), Ok(())).is_ok());
    }

    /// The two ways to see a mount say the same, of a bind mount too. A kernel
    /// has one of them or both.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_mount_is_not_entered_whichever_call_the_kernel_has() {
        use tumult_test_utils::{bind, in_a_mount_space};
        if !in_a_mount_space(
            "open_folder::tests::a_mount_is_not_entered_whichever_call_the_kernel_has",
        ) {
            return;
        }
        let outside = data();
        let dir = data();
        fs::create_dir(dir.path().join("x")).unwrap();
        bind(outside.path(), &dir.path().join("x"));
        bind(&outside.path().join("a"), &dir.path().join("a"));
        let folder = OpenFolder::at(dir.path()).unwrap();
        for opens in [open_in, open_and_compare] {
            for (at, flags) in [("x", AS_FOLDER), ("a", TO_CUT)] {
                let said = opens(&folder.0, &name(at), flags).map_err(|error| error.kind());
                assert_eq!(said.unwrap_err(), io::ErrorKind::CrossesDevices, "{at}");
            }
            opens(&folder.0, &name("deep"), AS_FOLDER).expect("a folder of its own");
        }

        let told = folder.empty().unwrap_err();

        assert_eq!(told.kind(), io::ErrorKind::CrossesDevices, "{told}");
        assert!(is_whole(&outside));
        assert!(!dir.path().join("deep").exists(), "the others go");
    }
}

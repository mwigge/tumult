//! A folder that is held open while its content is removed.
//!
//! A step can write to the folders of its run, so any name in them can be a
//! link, or become one at any moment. Every name here is used relative to the
//! open folder it is in, and no link is followed. A link is removed, never
//! entered, and what it points to stays.

use std::ffi::{CStr, CString};
use std::io;
use std::os::fd::OwnedFd;
use std::path::Path;

use rustix::fs::{fstat, open, openat, unlinkat, AtFlags, Dir, FileType, Mode, OFlags, Stat};
use rustix::io::Errno;

/// The most folders in each other that are entered. A step could make more to
/// use up the open files of the service.
const DEEPEST: usize = 128;

/// An open folder.
#[derive(Debug)]
pub(crate) struct OpenFolder(OwnedFd);

const AS_FOLDER: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);

/// No wait for a reader of a FIFO.
const TO_CUT: OFlags = OFlags::WRONLY
    .union(OFlags::NOFOLLOW)
    .union(OFlags::NONBLOCK)
    .union(OFlags::CLOEXEC);

impl OpenFolder {
    /// Open the folder `path`, whose last part is no link.
    pub(crate) fn at(path: &Path) -> io::Result<Self> {
        Ok(Self(open(path, AS_FOLDER, Mode::empty())?))
    }

    /// Open the folder `name` of this one. A link is no folder.
    pub(crate) fn folder(&self, name: &CStr) -> io::Result<Self> {
        Ok(Self(openat(&self.0, name, AS_FOLDER, Mode::empty())?))
    }

    /// The names in this folder.
    pub(crate) fn names(&self) -> io::Result<Vec<CString>> {
        let mut names = Vec::new();
        for entry in Dir::read_from(&self.0)? {
            let name = entry?.file_name().to_owned();
            if !matches!(name.as_bytes(), b"." | b"..") {
                names.push(name);
            }
        }
        Ok(names)
    }

    pub(crate) fn stat(&self) -> io::Result<Stat> {
        Ok(fstat(&self.0)?)
    }

    /// The regular file `name` of this folder, open to write, when it has no
    /// other name. Anything else is an error, and so is a link.
    pub(crate) fn only_file(&self, name: &CStr) -> io::Result<(OwnedFd, Stat)> {
        let file = openat(&self.0, name, TO_CUT, Mode::empty())?;
        let found = fstat(&file)?;
        if FileType::from_raw_mode(found.st_mode) == FileType::RegularFile && found.st_nlink == 1 {
            return Ok((file, found));
        }
        Err(io::Error::other("no regular file with one name"))
    }

    /// Make the empty folder `name` in this one.
    pub(crate) fn make(&self, name: &CStr) -> io::Result<()> {
        Ok(rustix::fs::mkdirat(&self.0, name, Mode::RWXU)?)
    }

    /// Remove `name` from this folder, a folder with all that is in it. What
    /// is not there is removed already.
    pub(crate) fn remove(&self, name: &CStr) -> io::Result<()> {
        self.remove_at(name, DEEPEST)
    }

    /// Remove all that is in this folder.
    pub(crate) fn empty(&self) -> io::Result<()> {
        self.empty_at(DEEPEST)
    }

    fn empty_at(&self, deeper: usize) -> io::Result<()> {
        let mut all = Ok(());
        for name in self.names()? {
            // One that stays does not keep the others.
            all = all.and(self.remove_at(&name, deeper));
        }
        all
    }

    fn remove_at(&self, name: &CStr, deeper: usize) -> io::Result<()> {
        match unlinkat(&self.0, name, AtFlags::empty()) {
            Ok(()) | Err(Errno::NOENT) => return Ok(()),
            // What Linux and another Unix say of a folder.
            Err(Errno::ISDIR | Errno::PERM) => {}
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
}

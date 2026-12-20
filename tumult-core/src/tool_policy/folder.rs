//! The folders an entry of the tool policy may list. A folder entry gives
//! every file in it a use, so it is never the root, a system folder or a
//! folder of a pseudo file system.

use std::path::{Component, Path};

/// The system folders no folder entry may list, each by its full path. A
/// name that ends in `*` stands for every folder of the root whose name
/// starts so.
pub const SYSTEM_FOLDERS: &[&str] = &[
    "/etc", "/usr", "/bin", "/sbin", "/lib*", "/var", "/boot", "/root", "/home",
];

/// The folders of the kernel and of devices: no folder in them, at any
/// depth, is a folder of an entry.
const PSEUDO_TREES: &[&str] = &["/proc", "/sys", "/dev"];

/// Refuse the folder `folder`, a full path with every link followed, when
/// it is the root, one of `refused` (see [`SYSTEM_FOLDERS`]), in a folder
/// of the kernel or of devices, or on a pseudo file system.
///
/// # Errors
///
/// Returns why, naming the folder.
pub fn refuse_system_folder(folder: &Path, refused: &[&str]) -> Result<(), String> {
    let system = |why: &str| {
        Err(format!(
            "{} is {why}: a folder entry gives every file in it a use, so it names a folder of \
             its own",
            folder.display()
        ))
    };
    if folder.components().all(|part| part == Component::RootDir) {
        return system("the root folder");
    }
    if refused.iter().any(|root| names(root, folder)) {
        return system("a system folder");
    }
    if PSEUDO_TREES.iter().any(|tree| folder.starts_with(tree)) || on_a_pseudo_file_system(folder) {
        return system("a folder of the kernel or of devices");
    }
    Ok(())
}

/// Whether the system folder `root` names `folder`.
fn names(root: &str, folder: &Path) -> bool {
    let Some(start) = root.strip_suffix('*') else {
        return folder == Path::new(root);
    };
    folder.parent() == Some(Path::new("/"))
        && folder.to_str().is_some_and(|path| path.starts_with(start))
}

/// Whether `folder` is on a file system of the kernel: proc, sysfs, cgroup,
/// debugfs, tracefs, securityfs, bpf, configfs, pstore, efivarfs, devpts or
/// mqueue.
#[cfg(target_os = "linux")]
fn on_a_pseudo_file_system(folder: &Path) -> bool {
    const PSEUDO: &[u64] = &[
        0x9fa0,      // proc
        0x6265_6572, // sysfs
        0x0027_e0eb, // cgroup
        0x6367_7270, // cgroup2
        0x6462_6720, // debugfs
        0x7472_6163, // tracefs
        0x7363_6673, // securityfs
        0xcafe_4a11, // bpf
        0x6265_6570, // configfs
        0x6165_676c, // pstore
        0xde5e_81e4, // efivarfs
        0x1cd1,      // devpts
        0x1980_0202, // mqueue
    ];
    let Ok(path) = std::ffi::CString::new(folder.as_os_str().as_encoded_bytes()) else {
        return false;
    };
    let mut stat = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: `path` ends in a NUL byte and `stat` has room for the answer.
    if unsafe { libc::statfs(path.as_ptr(), stat.as_mut_ptr()) } != 0 {
        return false;
    }
    // SAFETY: statfs filled `stat` when it returned 0.
    let stat = unsafe { stat.assume_init() };
    u64::try_from(stat.f_type).is_ok_and(|kind| PSEUDO.contains(&kind))
}

/// Elsewhere only the folders of [`PSEUDO_TREES`] are known.
#[cfg(not(target_os = "linux"))]
fn on_a_pseudo_file_system(folder: &Path) -> bool {
    let _ = folder;
    false
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn the_file_system_of_the_kernel_is_known_by_its_kind() {
        assert!(on_a_pseudo_file_system(Path::new("/proc")));
        assert!(on_a_pseudo_file_system(Path::new("/sys")));
        let dir = tempfile::tempdir().unwrap();
        assert!(!on_a_pseudo_file_system(dir.path()));
        assert!(!on_a_pseudo_file_system(&dir.path().join("not-there")));
    }
}

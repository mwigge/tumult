//! The folders an entry of the tool policy may list. A folder entry gives
//! every file in it a use, so it is never the root, a system folder or a
//! folder of a pseudo file system.

use std::path::{Path, PathBuf};

use super::roots::{RefusedRoot, Roots};

/// The system folders no folder entry may list, each by its full path. A
/// name that ends in `*` stands for every folder of the root whose name
/// starts so.
pub const SYSTEM_FOLDERS: &[&str] = &[
    "/etc", "/usr", "/bin", "/sbin", "/lib*", "/var", "/boot", "/root", "/home",
];

/// Refuse the folder `folder`, a full path with every link followed, when
/// it is the root, one of `refused` (see [`SYSTEM_FOLDERS`]), in a folder
/// of the kernel or of devices, or on a pseudo file system. The one judge
/// of folder entries, [`super::roots::judge_root`], decides.
///
/// # Errors
///
/// Returns why, naming the folder.
pub fn refuse_system_folder(folder: &Path, refused: &[&str]) -> Result<(), String> {
    let roots = Roots {
        never: refused.iter().map(PathBuf::from).collect(),
        ..Roots::default()
    };
    refuse_with(folder, &roots)
}

/// Why `folder` may not be a folder of load scripts of the service with
/// its tool policy file at `policy`: [`super::roots::judge_root`] with the
/// roots of [`Roots::for_load_folders`], the system folders and the files
/// and folders of Tumult itself. `None` when it may.
#[must_use]
pub fn load_folder_refusal(folder: &Path, policy: Option<&Path>) -> Option<String> {
    refuse_with(folder, &Roots::for_load_folders(policy)).err()
}

/// [`super::roots::judge_root`] with `roots`, in words for a folder entry.
fn refuse_with(folder: &Path, roots: &Roots) -> Result<(), String> {
    let Some(why) = super::roots::judge_root(folder, roots) else {
        return Ok(());
    };
    let why = match why {
        RefusedRoot::Root => "the root folder",
        RefusedRoot::Kernel => "a folder of the kernel or of devices",
        RefusedRoot::System => "a system folder",
        RefusedRoot::Home => "the home folder of a user",
        RefusedRoot::Own => "a folder that holds, lies above or lies in a file or folder of Tumult",
    };
    Err(format!(
        "{} is {why}: a folder entry gives every file in it a use, so it names a folder of its \
         own",
        folder.display()
    ))
}

/// Whether `folder` is on a file system of the kernel; `false` when the
/// platform can not say.
pub(super) fn on_a_pseudo_file_system(folder: &Path) -> bool {
    file_system_of_the_kernel(folder).unwrap_or(false)
}

/// Whether `folder` is on a file system of the kernel: proc, sysfs, cgroup,
/// debugfs, tracefs, securityfs, bpf, configfs, pstore, efivarfs, devpts or
/// mqueue. `None` when the platform can not say, as for a folder that is
/// not there. The one list of these kinds.
#[cfg(target_os = "linux")]
pub(super) fn file_system_of_the_kernel(folder: &Path) -> Option<bool> {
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
    let path = std::ffi::CString::new(folder.as_os_str().as_encoded_bytes()).ok()?;
    let mut stat = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: `path` ends in a NUL byte and `stat` has room for the answer.
    if unsafe { libc::statfs(path.as_ptr(), stat.as_mut_ptr()) } != 0 {
        return None;
    }
    // SAFETY: statfs filled `stat` when it returned 0.
    let stat = unsafe { stat.assume_init() };
    Some(u64::try_from(stat.f_type).is_ok_and(|kind| PSEUDO.contains(&kind)))
}

/// Elsewhere the platform gives no kind: only the kernel places of the
/// path decide.
#[cfg(not(target_os = "linux"))]
pub(super) fn file_system_of_the_kernel(folder: &Path) -> Option<bool> {
    let _ = folder;
    None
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

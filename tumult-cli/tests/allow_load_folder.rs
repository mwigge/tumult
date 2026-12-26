//! `tumult tools allow-load-folder` lists a folder whose files a run on a
//! service may start as a load script.
#![cfg(unix)]

mod lab;

use std::os::unix::fs::PermissionsExt as _;
use std::process::Output;

use lab::{fatal_error, Lab};

/// `tumult tools allow-load-folder` with `args`, as the admin of the lab.
fn allow_load_folder(lab: &Lab, args: &[&str]) -> Output {
    let mut all = vec!["tools", "allow-load-folder"];
    all.extend_from_slice(args);
    lab.command(&all)
        .env("USER", "lab-admin")
        .output()
        .expect("run tumult")
}

/// The `load_scripts` folders of the policy file of the lab home.
fn listed(lab: &Lab) -> Vec<std::path::PathBuf> {
    let bytes = std::fs::read(lab.path(".tumult/tools.toon")).expect("the policy file");
    tumult_core::tool_policy::PolicyFile::from_bytes(&bytes)
        .expect("the policy file parses")
        .load_scripts
}

#[test]
fn allow_load_folder_lists_the_full_path_of_the_folder_once() {
    let lab = Lab::with_state("ok");
    std::fs::create_dir_all(lab.path("load")).expect("a folder of scripts");

    let first = allow_load_folder(&lab, &["load"]);
    let again = allow_load_folder(&lab, &["load"]);

    assert!(first.status.success(), "{}", fatal_error(&first.stderr));
    assert!(again.status.success(), "{}", fatal_error(&again.stderr));
    let folder = std::fs::canonicalize(lab.path("load")).expect("the folder");
    assert_eq!(listed(&lab), [folder]);
    let mode = std::fs::metadata(lab.path(".tumult/tools.toon"))
        .expect("the policy file")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn allow_load_folder_refuses_a_folder_others_may_write_or_that_is_not_there() {
    let lab = Lab::with_state("ok");
    std::fs::create_dir_all(lab.path("open")).expect("a folder");
    std::fs::set_permissions(lab.path("open"), std::fs::Permissions::from_mode(0o777))
        .expect("mode");

    for folder in ["open", "missing"] {
        let output = allow_load_folder(&lab, &[folder]);

        assert!(!output.status.success(), "{folder}");
        assert!(
            !lab.path(".tumult/tools.toon").exists() || listed(&lab).is_empty(),
            "{folder}"
        );
    }
}

#[test]
fn allow_load_folder_refuses_the_root_and_a_system_folder() {
    let lab = Lab::with_state("ok");

    let everywhere = ["/", "/etc", "/usr", "/home", "/dev"];
    // Only Linux has these file systems of the kernel.
    #[cfg(target_os = "linux")]
    let of_the_system = ["/proc/self", "/sys"];
    #[cfg(not(target_os = "linux"))]
    let of_the_system = ["/private", "/Users"];
    for folder in everywhere.into_iter().chain(of_the_system) {
        let output = allow_load_folder(&lab, &[folder]);

        assert!(!output.status.success(), "{folder}");
        let said = fatal_error(&output.stderr);
        assert!(
            said.contains("a folder entry gives every file in it a use"),
            "{folder}: {said}"
        );
        assert!(
            !lab.path(".tumult/tools.toon").exists() || listed(&lab).is_empty(),
            "{folder}"
        );
    }
}

#[test]
fn allow_load_folder_shows_what_the_folder_holds_and_asks_for_a_check() {
    let lab = Lab::with_state("ok");
    std::fs::create_dir_all(lab.path("load/deeper")).expect("a folder of scripts");
    std::fs::write(lab.path("load/pg-load.js"), "// a load\n").expect("a script");
    std::fs::write(lab.path("load/deeper/ramp.js"), "// a load\n").expect("a script");

    let output = allow_load_folder(&lab, &["load"]);

    assert!(output.status.success(), "{}", fatal_error(&output.stderr));
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(said.contains("holds 2 files"), "{said}");
    for script in ["pg-load.js", "ramp.js"] {
        assert!(said.contains(script), "{script}: {said}");
    }
    assert!(
        said.contains("check that the folder holds only your own scripts"),
        "{said}"
    );
    assert_eq!(listed(&lab).len(), 1);
}

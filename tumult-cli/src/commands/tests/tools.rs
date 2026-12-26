//! The file write of `tumult tools allow-step`.

use super::super::tools::{
    files_in, go_on_after_the_check, needs_an_entry, not_of_root, replace_file, temp_beside,
};
use tumult_core::types::Provider;

/// The temp file is named by the full file name.
#[test]
fn the_temp_file_keeps_the_full_name_of_the_file() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["tools.toon", "tools.json", "tools"] {
        assert_eq!(
            temp_beside(&dir.path().join(name)),
            dir.path().join(format!("{name}.next"))
        );
    }
}

/// When the rename fails the temp file goes, and the old file stays.
#[test]
fn a_failed_rename_leaves_no_temp_file() {
    let dir = tempfile::tempdir().unwrap();
    // A rename of a file over a folder that holds a file fails.
    let target = dir.path().join("tools.toon");
    std::fs::create_dir(&target).unwrap();
    std::fs::write(target.join("kept"), "").unwrap();

    let error = replace_file(&target, "text", 0o600, None).unwrap_err();

    assert!(format!("{error:#}").contains("can not write"), "{error:#}");
    assert!(!temp_beside(&target).exists());
    assert!(target.join("kept").exists());
}

/// A file at the temp name is neither followed nor removed.
#[cfg(unix)]
#[test]
fn a_file_at_the_temp_name_is_not_followed_or_removed() {
    let dir = tempfile::tempdir().unwrap();
    let victim = dir.path().join("victim");
    std::fs::write(&victim, "keep me").unwrap();
    let target = dir.path().join("tools.toon");
    std::fs::write(&target, "old").unwrap();
    std::os::unix::fs::symlink(&victim, temp_beside(&target)).unwrap();

    let error = replace_file(&target, "new", 0o600, None).unwrap_err();

    assert!(format!("{error:#}").contains("can not make"), "{error:#}");
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep me");
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "old");
    assert!(std::fs::symlink_metadata(temp_beside(&target))
        .unwrap()
        .file_type()
        .is_symlink());
}

/// A write that works leaves the new text and no temp file.
#[test]
fn a_write_leaves_the_text_and_no_temp_file() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("tools.toon");
    std::fs::write(&target, "old").unwrap();

    replace_file(&target, "new", 0o600, None).unwrap();

    assert_eq!(std::fs::read_to_string(&target).unwrap(), "new");
    assert!(!temp_beside(&target).exists());
}

/// The places of the steps line up only when both passes have as many
/// steps and every place picked is there.
#[test]
fn the_places_line_up_only_when_both_passes_hold_them() {
    use super::super::tools::places_line_up;
    assert!(places_line_up(3, 3, &[0, 2]));
    assert!(!places_line_up(3, 2, &[0]));
    assert!(!places_line_up(3, 3, &[3]));
    assert!(!places_line_up(2, 3, &[2]));
}

#[test]
fn an_ssh_command_or_a_bundled_tool_over_ssh_can_get_an_entry() {
    let native = |function: &str| Provider::Native {
        plugin: "tumult-ssh".into(),
        function: function.into(),
        arguments: std::collections::HashMap::new(),
    };

    assert!(needs_an_entry(&native("execute")));
    assert!(needs_an_entry(&native("run_tool")));
    assert!(!needs_an_entry(&native("other")));
}

/// At a terminal the admin answers; elsewhere the command goes on after it
/// printed the files.
#[test]
fn the_admin_at_a_terminal_lists_a_folder_only_with_a_yes() {
    let answer = |interactive: bool, text: &str| {
        go_on_after_the_check(interactive, &mut std::io::Cursor::new(text.as_bytes())).unwrap()
    };
    assert!(answer(true, "y\n"));
    assert!(answer(true, "yes\n"));
    assert!(!answer(true, "n\n"));
    assert!(!answer(true, "\n"));
    assert!(!answer(true, ""));
    assert!(answer(false, ""));
}

/// The files of a folder and below it, each by its path from the folder,
/// and no more than the most it reads.
#[test]
fn a_folder_to_list_is_read_up_to_the_most_files() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("deeper")).unwrap();
    for name in ["b.js", "a.js", "deeper/c.js"] {
        std::fs::write(dir.path().join(name), "// a load\n").unwrap();
    }

    let all = files_in(dir.path(), 3);
    assert_eq!(all.count, 3);
    assert!(!all.more);
    // The user that runs the test is not root, so it owns each of them.
    assert_eq!(
        all.owned,
        ["a.js", "b.js", "deeper/c.js"].map(std::path::PathBuf::from)
    );

    let some = files_in(dir.path(), 2);
    assert_eq!(some.count, 2);
    assert!(some.more);
}

/// A file root owns is not one the user of a service could have written.
#[test]
fn a_file_of_root_is_not_shown_as_one_a_service_could_have_written() {
    let dir = tempfile::tempdir().unwrap();
    let own = dir.path().join("own.js");
    std::fs::write(&own, "// a load\n").unwrap();

    assert!(!not_of_root(&std::fs::symlink_metadata("/").unwrap()));
    assert!(not_of_root(&std::fs::symlink_metadata(&own).unwrap()));
}

/// The rename of a policy file counts as stored only once its folder is on
/// the disk, so a folder that can not be read is an error.
#[cfg(unix)]
#[test]
fn a_folder_that_can_not_be_put_on_the_disk_is_an_error() {
    use super::super::tools::sync_folder_of;
    let dir = tempfile::tempdir().unwrap();
    sync_folder_of(&dir.path().join("tools.toon")).unwrap();

    let gone = dir.path().join("gone");
    let error = sync_folder_of(&gone.join("tools.toon")).unwrap_err();

    let wanted = format!("can not write the folder {}", gone.display());
    assert_eq!(error.to_string(), wanted);
}

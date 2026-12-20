use std::collections::HashMap;
use std::path::Path;

use super::*;

fn bundled(name: &str) -> DiscoveredPlugin {
    crate::discovery::bundled()
        .find(name)
        .cloned()
        .unwrap_or_else(|| panic!("the bundled plugin {name}"))
}

fn given(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(name, value)| ((*name).to_string(), (*value).to_string()))
        .collect()
}

/// Whether no line of `program` loads a file.
fn loads_nothing(program: &str) -> bool {
    program
        .lines()
        .all(|line| !line.trim_start().starts_with(". \""))
}

#[test]
fn a_quoted_value_is_one_word_of_plain_text() {
    assert_eq!(quoted("a b"), "'a b'");
    assert_eq!(quoted("it's"), r"'it'\''s'");
    assert_eq!(quoted(""), "''");
}

#[test]
fn the_program_is_the_assignments_then_the_script_with_its_library() {
    let plugin = bundled("tumult-process");

    let program = program_of(&plugin, "process-exists", &given(&[("name", "nginx")])).unwrap();

    assert!(
        program.starts_with("TUMULT_NAME='nginx'\n#!/bin/sh\n"),
        "{program}"
    );
    assert!(program.contains("validate_process_name() {"), "{program}");
    assert!(loads_nothing(&program), "{program}");
}

#[test]
fn a_script_that_keeps_its_folder_to_load_a_file_gets_the_file() {
    let plugin = bundled("tumult-db-postgres");

    let program = program_of(
        &plugin,
        "connection-count",
        &given(&[("pg_database", "orders")]),
    )
    .unwrap();

    assert!(program.contains("use_password_file() {"), "{program}");
    assert!(loads_nothing(&program), "{program}");
}

#[test]
fn a_script_that_reads_its_own_folder_runs_on_this_host_only() {
    let plugin = bundled("tumult-db-redis");

    let refused = program_of(&plugin, "simulate-failover", &given(&[])).unwrap_err();

    assert_eq!(
        refused,
        "actions/simulate-failover.sh reads its own folder, so it runs on this host only"
    );
}

#[test]
fn the_arguments_are_checked_as_for_a_step_on_this_host() {
    let process = bundled("tumult-process");
    let postgres = bundled("tumult-db-postgres");
    let refused = |plugin: &DiscoveredPlugin, function: &str, pairs: &[(&str, &str)]| {
        program_of(plugin, function, &given(pairs)).unwrap_err()
    };

    assert_eq!(
        refused(&process, "process-exists", &[("nmae", "x")]),
        "invalid argument `nmae`: tumult-process::process-exists takes no such argument. It \
         takes: name, pattern, pid"
    );
    assert!(refused(&process, "process-exists", &[("name", "-u0")]).contains("must match"));
    assert_eq!(
        refused(&process, "no-such", &[]),
        "tumult-process has no action or probe no-such"
    );
    assert_eq!(
        refused(
            &postgres,
            "backup",
            &[("pg_database", "orders"), ("backup_path", "a.dump")]
        ),
        "invalid argument `backup_path`: a file argument runs on this host only, as the folder \
         for files is here"
    );
    assert_eq!(
        refused(&process, "process-exists", &[("config_x", "a\0b")]),
        "invalid argument `config_x`: it holds a NUL byte"
    );
    assert_eq!(
        refused(&process, "process-exists", &[("config-x", "a")]),
        "invalid argument name 'config-x'"
    );
}

#[test]
fn a_value_still_to_fill_is_checked_when_it_is_filled() {
    let plugin = bundled("tumult-process");
    let declared = plugin
        .manifest
        .function("process-exists")
        .unwrap()
        .arguments;
    let value = given(&[("pid", "${PID}")]);

    assert_eq!(check_arguments("p", "f", declared, &value, false), Ok(()));
    assert!(check_arguments("p", "f", declared, &value, true).is_err());
}

#[test]
fn a_loaded_file_stays_in_the_plugin_or_its_shared_folder() {
    assert_eq!(
        in_tree(Path::new("actions/../../lib/v.sh")),
        Some("../lib/v.sh".into())
    );
    assert_eq!(
        in_tree(Path::new("actions/../lib/p.sh")),
        Some("lib/p.sh".into())
    );
    assert_eq!(in_tree(Path::new("actions/../../../etc/passwd")), None);
    assert_eq!(in_tree(Path::new("/etc/passwd")), None);
    assert_eq!(
        in_tree(Path::new("actions/./../lib/p.sh")),
        Some("lib/p.sh".into())
    );
}

/// The program, read by `sh -s` with only stand-ins on its path, runs the
/// script with each value as plain text.
#[test]
fn the_program_runs_in_a_shell_that_reads_it_and_a_value_stays_text() {
    use std::io::Write as _;
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    let calls = dir.path().join("calls");
    let pgrep = bin.join("pgrep");
    std::fs::write(
        &pgrep,
        format!("#!/bin/sh\necho \"pgrep $*\" >> '{}'\n", calls.display()),
    )
    .unwrap();
    std::fs::set_permissions(&pgrep, std::fs::Permissions::from_mode(0o755)).unwrap();
    let planted = dir.path().join("planted");
    let value = format!(
        "nginx $(: > {}) `: > {}`",
        planted.display(),
        planted.display()
    );
    let plugin = bundled("tumult-process");
    let program = program_of(
        &plugin,
        "process-exists",
        &given(&[("pattern", "nginx -g")]),
    )
    .unwrap();
    let text_program = program_of(&plugin, "process-exists", &given(&[("name", "nginx")])).unwrap();

    for (program, expected) in [
        (program, "pgrep -f -- nginx -g"),
        (text_program, "pgrep -x -- nginx"),
    ] {
        let mut child = std::process::Command::new("/bin/sh")
            .arg("-s")
            .env_clear()
            .env("PATH", &bin)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(program.as_bytes())
            .unwrap();
        child.wait().unwrap();
        let written = std::fs::read_to_string(&calls).unwrap();
        assert_eq!(written.trim(), expected);
        std::fs::remove_file(&calls).unwrap();
    }
    // A value the declaration refuses makes no program.
    assert!(program_of(&plugin, "process-exists", &given(&[("name", &value)])).is_err());
    assert!(!planted.exists());
}

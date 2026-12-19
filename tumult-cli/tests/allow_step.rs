//! `tumult tools allow-step`: what it keeps in the policy file, and the
//! file it writes.
#![cfg(unix)]

mod lab;

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::Output;
use std::time::Duration;

use lab::{fatal_error, Lab};

/// The user name of the admin who writes an entry.
const ADMIN: &str = "lab-admin";

/// A secret the lab environment holds.
const SECRET: &str = "secret-value-of-the-lab";

/// An experiment with one process step `name` that runs `sh -c <command>`
/// with the environment `env` (`NAME: value` lines), and the extra
/// top-level `blocks`.
fn one_step(name: &str, command: &str, env: &[(&str, &str)], blocks: &str) -> String {
    use std::fmt::Write as _;
    let env = if env.is_empty() {
        String::new()
    } else {
        env.iter()
            .fold("      env:\n".to_string(), |mut lines, (key, value)| {
                let _ = writeln!(lines, "        \"{key}\": \"{value}\"");
                lines
            })
    };
    format!(
        "title: one step
description: One process step

method[1]:
  - name: {name}
    activity_type: action
    provider:
      type: process
      path: sh
      arguments[2]: \"-c\", \"{command}\"
{env}rollbacks[0]:
{blocks}"
    )
}

/// The configuration and secrets blocks the tests use: `zone` from the
/// environment, `site` inline, and a secret from the environment.
const SOURCES: &str = "configuration:
  zone:
    type: env
    key: LAB_ZONE
  site:
    type: inline
    value: north
secrets:
  vault:
    token:
      type: env
      key: LAB_TOKEN
";

/// `allow-step` for `activity` of the experiment `toon`, written to
/// `file` in the lab, with `more` arguments.
fn allow(lab: &Lab, file: &str, toon: &str, activity: &str, more: &[&str]) -> Output {
    std::fs::write(lab.path(file), toon).expect("experiment");
    let mut args = vec!["tools", "allow-step", file, activity];
    args.extend_from_slice(more);
    lab.command(&args)
        .env("USER", ADMIN)
        .env("LAB_ZONE", "zone-value-from-env")
        .env("LAB_TOKEN", SECRET)
        .output()
        .expect("run tumult")
}

/// The policy file of the lab home, as text; empty when there is none.
fn policy_text(lab: &Lab) -> String {
    std::fs::read_to_string(lab.path(".tumult/tools.toon")).unwrap_or_default()
}

/// A value from outside the experiment reaches no part of an entry: not
/// the name of a variable, not an argument, not a field of an SSH
/// command. A secret never does; the environment and `--var` only when
/// the admin says so.
#[test]
fn allow_step_keeps_no_value_from_outside_in_any_text_of_the_step() {
    let lab = Lab::without_admin("ok");
    let ssh = |host: &str, command: &str| {
        format!(
            "title: a remote command
description: One SSH command

method[1]:
  - name: remote
    activity_type: probe
    provider:
      type: native
      plugin: tumult-ssh
      function: execute
      arguments:
        host: \"{host}\"
        user: ops
        command: \"{command}\"
rollbacks[0]:
{SOURCES}"
        )
    };
    let cases = [
        (
            "secret in a name",
            one_step("s", "true", &[("${secrets.vault.token}", "x")], SOURCES),
            "s",
            vec![],
            "holds a secret",
        ),
        (
            "env config in a name",
            one_step("e", "true", &[("${config.zone}", "x")], SOURCES),
            "e",
            vec![],
            "config key 'zone'",
        ),
        (
            "var in a name",
            one_step("v", "true", &[("${name}", "x")], SOURCES),
            "v",
            vec!["--var", "name=var-value"],
            "--var 'name'",
        ),
        (
            "env config in the host of an SSH command",
            ssh("${config.zone}", "uptime"),
            "remote",
            vec![],
            "config key 'zone'",
        ),
        (
            "secret in the command of an SSH command",
            ssh("db-1.test", "echo ${secrets.vault.token}"),
            "remote",
            vec!["--store-values-in-clear"],
            "holds a secret",
        ),
    ];

    for (case, toon, activity, more, named) in cases {
        let output = allow(&lab, "case.toon", &toon, activity, &more);

        let said = fatal_error(&output.stderr);
        assert!(!output.status.success(), "{case}: {said}");
        assert!(said.contains(named), "{case}: {said}");
        for value in [SECRET, "zone-value-from-env", "var-value"] {
            assert!(!said.contains(value), "{case}: {said}");
        }
        assert_eq!(policy_text(&lab), "", "{case}: a policy file was written");
    }

    // An inline value is part of the experiment; told, the admin keeps a
    // value from the environment too, also in a name.
    let output = allow(
        &lab,
        "told.toon",
        &one_step(
            "t",
            "true",
            &[("${config.zone}", "${config.site}")],
            SOURCES,
        ),
        "t",
        &["--store-values-in-clear"],
    );
    assert!(output.status.success(), "{}", fatal_error(&output.stderr));
    let kept = policy_text(&lab);
    assert!(
        kept.contains("zone-value-from-env") && kept.contains("north"),
        "{kept}"
    );
    assert!(!kept.contains(SECRET), "{kept}");
}

/// allow-step reads dollar signs as the run does: `$${...}` is text, and
/// a third dollar sign before it is a dollar sign and a placeholder.
#[test]
fn allow_step_reads_dollar_signs_before_a_placeholder_as_the_run_does() {
    let lab = Lab::without_admin("ok");
    let var = ["--var", "name=var-value"];
    for (dollars, from_outside) in [(2, false), (3, true), (4, false)] {
        let placeholder = format!("{}{{name}}", "$".repeat(dollars));
        let output = allow(
            &lab,
            "dollars.toon",
            &one_step(
                &format!("d{dollars}"),
                &format!("echo {placeholder}"),
                &[],
                "",
            ),
            &format!("d{dollars}"),
            &var,
        );

        let said = fatal_error(&output.stderr);
        assert_eq!(output.status.success(), !from_outside, "{dollars}: {said}");
        if from_outside {
            assert!(said.contains("--var 'name'"), "{dollars}: {said}");
        }
        assert!(!policy_text(&lab).contains("var-value"), "{dollars}");
    }

    // A placeholder with no closing brace: the run refuses the file, and
    // so does allow-step.
    let output = allow(
        &lab,
        "open.toon",
        &one_step("open", "echo ${name", &[], ""),
        "open",
        &var,
    );
    assert!(!output.status.success());
    assert!(!policy_text(&lab).contains("var-value"));
}

/// A step that sets a variable only Tumult sets is refused: the run would
/// refuse it with any entry.
#[test]
fn allow_step_refuses_a_step_that_sets_a_control_variable() {
    let lab = Lab::without_admin("ok");
    let output = allow(
        &lab,
        "control.toon",
        &one_step("c", "true", &[("TUMULT_CONTROL_EVENT", "x")], ""),
        "c",
        &[],
    );

    let said = fatal_error(&output.stderr);
    assert!(!output.status.success(), "{said}");
    assert!(said.contains("TUMULT_CONTROL_EVENT"), "{said}");
    assert_eq!(policy_text(&lab), "");
}

/// allow-step reads the file it rewrites with the checks of the loader:
/// a file others may write is refused with the reason the loader gives,
/// and keeps its text.
#[test]
fn allow_step_does_not_rewrite_a_file_the_loader_would_refuse() {
    let lab = Lab::without_admin("ok");
    let file = lab.path(".tumult/tools.toon");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "").unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o664)).unwrap();

    let output = allow(
        &lab,
        "one.toon",
        &one_step("one", "true", &[], ""),
        "one",
        &[],
    );

    let said = fatal_error(&output.stderr);
    assert!(!output.status.success(), "{said}");
    assert!(said.contains("may be written by others"), "{said}");
    assert_eq!(policy_text(&lab), "");
}

/// allow-step writes through a link only when the user that runs it owns
/// the link and the file it leads to.
#[test]
fn allow_step_writes_through_a_link_only_to_a_file_of_its_user() {
    let lab = Lab::without_admin("ok");
    let own = lab.path("own.toon");
    std::fs::write(&own, "").unwrap();
    std::fs::set_permissions(&own, std::fs::Permissions::from_mode(0o600)).unwrap();
    std::fs::create_dir_all(lab.path(".tumult")).unwrap();
    std::os::unix::fs::symlink(&own, lab.path(".tumult/tools.toon")).unwrap();

    let output = allow(
        &lab,
        "one.toon",
        &one_step("one", "true", &[], ""),
        "one",
        &[],
    );
    assert!(output.status.success(), "{}", fatal_error(&output.stderr));
    assert!(std::fs::read_to_string(&own)
        .unwrap()
        .contains("program: sh"));

    // A link of the user to a file of root is refused before it is read.
    let root_file = Path::new("/etc/passwd");
    let mine = lab.path("mine.toon");
    std::os::unix::fs::symlink(root_file, &mine).unwrap();
    if std::os::unix::fs::MetadataExt::uid(&std::fs::metadata(&own).unwrap()) == 0 {
        return; // run as root: the file of root is its own
    }
    let output = allow(
        &lab,
        "two.toon",
        &one_step("two", "true", &[], ""),
        "two",
        &["--policy", mine.to_str().unwrap()],
    );
    let said = fatal_error(&output.stderr);
    assert!(!output.status.success(), "{said}");
    assert!(said.contains("is a link"), "{said}");
}

/// A new file goes only where the closest folder that is there belongs
/// to the user that runs the command, whatever HOME says.
#[test]
fn allow_step_makes_no_file_in_a_folder_of_another_user() {
    let lab = Lab::without_admin("ok");
    let root_owned = Path::new("/");
    if std::os::unix::fs::MetadataExt::uid(&std::fs::metadata(lab.path("")).unwrap()) == 0 {
        return; // run as root: the folder of root is its own
    }
    let elsewhere = root_owned.join("no-such-folder-of-tumult/tools.toon");

    let output = allow(
        &lab,
        "one.toon",
        &one_step("one", "true", &[], ""),
        "one",
        &["--policy", elsewhere.to_str().unwrap()],
    );

    let said = fatal_error(&output.stderr);
    assert!(!output.status.success(), "{said}");
    assert!(said.contains("belongs to another user"), "{said}");
}

/// Two writers at once lose no entry: each takes the lock beside the
/// file for its read, change and rename.
#[test]
fn two_writers_at_once_lose_no_entry() {
    let lab = Lab::without_admin("ok");
    let writers: Vec<_> = (0..8)
        .map(|n| {
            let name = format!("step-{n}");
            let file = format!("w{n}.toon");
            std::fs::write(
                lab.path(&file),
                one_step(&name, &format!("echo {n}"), &[], ""),
            )
            .unwrap();
            lab.command(&["tools", "allow-step", &file, &name])
                .env("USER", ADMIN)
                .spawn()
                .expect("start tumult")
        })
        .collect();
    for mut writer in writers {
        assert!(writer.wait().unwrap().success());
    }

    let file = tumult_core::tool_policy::PolicyFile::from_bytes(
        &std::fs::read(lab.path(".tumult/tools.toon")).unwrap(),
    )
    .unwrap();
    assert_eq!(file.allow_steps.len(), 8, "{file:?}");
}

/// While another writer holds the lock, allow-step waits for it.
#[test]
fn allow_step_waits_for_the_lock_of_another_writer() {
    let lab = Lab::without_admin("ok");
    let file = lab.path(".tumult/tools.toon");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "").unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lab.path(".tumult/tools.toon.lock"))
        .unwrap();
    lock.lock().unwrap();
    std::fs::write(lab.path("one.toon"), one_step("one", "true", &[], "")).unwrap();

    let mut writer = lab
        .command(&["tools", "allow-step", "one.toon", "one"])
        .env("USER", ADMIN)
        .spawn()
        .expect("start tumult");
    // sleep: the writer has time to finish if it does not wait.
    std::thread::sleep(Duration::from_millis(1500));
    let early = writer.try_wait().unwrap();
    lock.unlock().unwrap();
    let ended = writer.wait().unwrap();

    assert!(early.is_none(), "the writer did not wait: {early:?}");
    assert!(ended.success());
    assert!(policy_text(&lab).contains("program: sh"));
}

/// A new file goes only where the loader would read it: not in a folder
/// of the user that others may write.
#[test]
fn allow_step_makes_no_file_in_a_folder_others_may_write() {
    let lab = Lab::without_admin("ok");
    let open = lab.path("open");
    std::fs::create_dir(&open).unwrap();
    std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o777)).unwrap();
    let file = open.join("tools.toon");

    let output = allow(
        &lab,
        "one.toon",
        &one_step("one", "true", &[], ""),
        "one",
        &["--policy", file.to_str().unwrap()],
    );

    let said = fatal_error(&output.stderr);
    assert!(!output.status.success(), "{said}");
    assert!(said.contains("may be written by others"), "{said}");
    assert!(!file.exists(), "a policy file was written");
}

/// A path allow-step can not look at is refused as such; a file of root
/// that is no link is not taken for one.
#[test]
fn allow_step_names_a_path_it_can_not_look_at() {
    let lab = Lab::without_admin("ok");
    std::fs::write(lab.path("a-file"), "").unwrap();
    let below_a_file = lab.path("a-file/tools.toon");
    let toon = one_step("one", "true", &[], "");

    let output = allow(
        &lab,
        "one.toon",
        &toon,
        "one",
        &["--policy", below_a_file.to_str().unwrap()],
    );
    let said = fatal_error(&output.stderr);
    assert!(!output.status.success(), "{said}");
    assert!(said.contains("can not look at"), "{said}");

    if std::os::unix::fs::MetadataExt::uid(&std::fs::metadata(lab.path("a-file")).unwrap()) == 0 {
        return; // run as root: the command could write beside the file of root
    }
    let of_root = allow(&lab, "one.toon", &toon, "one", &["--policy", "/etc/passwd"]);
    let said = fatal_error(&of_root.stderr);
    assert!(!of_root.status.success(), "{said}");
    assert!(!said.contains("is a link"), "{said}");
}

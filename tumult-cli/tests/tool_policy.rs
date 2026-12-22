//! An experiment runs only the tools Tumult provides.
//!
//! The binary is the real `tumult`, with a private home. A `process` step
//! runs only under an exact entry of the tool policy of the admin. Each
//! step here writes a file, so a test sees whether the binary ran it.
#![cfg(unix)]

mod lab;

use std::path::Path;

use lab::{fatal_error, Lab};

/// The file a step writes when it runs.
const MARK: &str = "the-step-ran";

/// An experiment whose one action writes [`MARK`] with `touch`.
fn writes_a_file(dir: &Path) -> String {
    format!(
        "title: a free step
description: One step that runs a program of its own

method[1]:
  - name: write-a-file
    activity_type: action
    provider:
      type: process
      path: touch
      arguments[1]: \"{}\"
rollbacks[0]:
",
        dir.join(MARK).display()
    )
}

#[test]
fn a_run_refuses_a_free_process_step_before_its_first_step() {
    let lab = Lab::without_admin("ok");

    let output = lab
        .run_command(&writes_a_file(lab.path("").as_path()))
        .output();
    let output = output.expect("run tumult");

    let error = fatal_error(&output.stderr);
    assert!(!output.status.success(), "the run went ahead: {error}");
    assert!(!lab.path(MARK).exists(), "the free step ran");
    assert!(
        error.contains("activity 'write-a-file'") && error.contains("tool policy"),
        "the refusal names the step and the rule: {error}"
    );
    assert!(
        !lab.path("journal.toon").exists(),
        "a refused run wrote a journal"
    );
}

#[test]
fn a_gameday_refuses_a_free_process_step_before_its_first_run() {
    let lab = Lab::without_admin("ok");
    std::fs::write(lab.path("free.toon"), writes_a_file(lab.path("").as_path()))
        .expect("experiment");
    std::fs::write(
        lab.path("lab.gameday.toon"),
        "title: Lab game day\ndescription: One free step\n\nexperiments[1]:\n  - path: free.toon\n",
    )
    .expect("game day");

    let output = lab.tumult(&["gameday", "run", "lab.gameday.toon", "--no-ingest"]);

    let error = fatal_error(&output.stderr);
    assert!(!output.status.success(), "the game day went ahead: {error}");
    assert!(!lab.path(MARK).exists(), "the free step ran");
    assert!(
        error.contains("activity 'write-a-file'") && error.contains("tool policy"),
        "the refusal names the step and the rule: {error}"
    );
}

/// The lesson of the chaos lab, as the lab kit runs it: the home of the
/// run is its own folder and `PATH` is the default one. The lesson runs
/// only the tools Tumult provides: it needs no step entry, only its target
/// as a host of the policy, since its control calls carry the lab's token.
/// The dry run sends nothing.
#[test]
fn a_lab_lesson_needs_its_target_listed_and_no_step_entry() {
    let lab = Lab::without_admin("ok");
    let lesson =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../chaos-lab/agent/experiments/bounded.toon");
    std::fs::copy(&lesson, lab.path("experiment.toon")).expect("the lesson");
    let dry_run = || {
        lab.command(&[
            "run",
            "experiment.toon",
            "--dry-run",
            "--var",
            "target=http://127.0.0.1:9",
            "--var",
            "fault=latency",
        ])
        .env("PATH", "/usr/bin:/bin")
        .env("LAB_CONTROL_TOKEN", "a-token-of-the-test")
        .output()
        .expect("run tumult")
    };

    let refused = dry_run();
    let error = fatal_error(&refused.stderr);
    assert!(!refused.status.success(), "the lesson went ahead");
    assert!(
        error.contains("activity 'inject'") && error.contains("http_hosts"),
        "{error}"
    );
    assert!(!error.contains("allow_steps"), "{error}");

    let listed = lab.tumult(&["tools", "allow-host", "127.0.0.1:9"]);
    assert!(listed.status.success(), "{listed:?}");
    let cleared = dry_run();
    assert!(
        cleared.status.success(),
        "{}",
        String::from_utf8_lossy(&cleared.stderr)
    );
}

/// `tumult` with `args` in the lab; the exit, stdout and stderr.
/// The user name of the admin who writes an entry.
const ADMIN: &str = "lab-admin";

fn tumult(lab: &Lab, args: &[&str]) -> (bool, String, String) {
    let output = lab
        .command(args)
        .env("USER", ADMIN)
        .output()
        .expect("run tumult");
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn a_step_the_admin_allows_runs_and_the_journal_records_the_policy() {
    let lab = Lab::without_admin("ok");
    std::fs::write(
        lab.path("experiment.toon"),
        writes_a_file(lab.path("").as_path()),
    )
    .expect("experiment");

    let (allowed, said, _) = tumult(
        &lab,
        &[
            "tools",
            "allow-step",
            "experiment.toon",
            "write-a-file",
            "--reason",
            "a marker",
        ],
    );
    let output = lab
        .command(&[
            "run",
            "experiment.toon",
            "--journal-path",
            "journal.toon",
            "--no-ingest",
        ])
        .output()
        .expect("run tumult");

    assert!(allowed, "{said}");
    let policy = std::fs::read(lab.path(".tumult/tools.toon")).expect("the policy file");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert!(lab.path(MARK).exists(), "the allowed step did not run");
    let warnings: Vec<&str> = stderr
        .lines()
        .filter(|line| line.contains(r#""event.name":"tool_policy.admin_entry""#))
        .collect();
    assert_eq!(
        warnings.len(),
        1,
        "the run warns once of the admin entry: {stderr}"
    );
    assert!(
        warnings[0].contains(r#""level":"WARN""#)
            && warnings[0].contains("activity 'write-a-file' runs under an allow_steps entry"),
        "{stderr}"
    );
    let journal = lab.journal(&output);
    let record = journal.tool_policy.expect("the journal records the policy");
    assert_eq!(record.digest, sha256_hex(&policy));
    assert_eq!(record.admin_steps.len(), 1, "{:?}", record.admin_steps);
    assert!(record.admin_steps[0].starts_with("activity 'write-a-file' runs under"));
}

#[test]
fn an_entry_for_one_step_does_not_allow_another_command() {
    let lab = Lab::without_admin("ok");
    std::fs::write(
        lab.path("experiment.toon"),
        writes_a_file(lab.path("").as_path()),
    )
    .expect("experiment");
    let (allowed, said, _) = tumult(
        &lab,
        &["tools", "allow-step", "experiment.toon", "write-a-file"],
    );
    assert!(allowed, "{said}");
    let other = writes_a_file(lab.path("").as_path()).replace(MARK, "another-file");

    let output = lab.run_command(&other).output().expect("run tumult");

    assert!(!output.status.success());
    assert!(!lab.path("another-file").exists(), "the other command ran");
}

#[test]
fn validate_and_the_dry_run_say_the_verdict_and_how_an_admin_allows_a_step() {
    let lab = Lab::without_admin("ok");
    std::fs::write(
        lab.path("experiment.toon"),
        writes_a_file(lab.path("").as_path()),
    )
    .expect("experiment");

    let (valid, _, refused) = tumult(&lab, &["validate", "experiment.toon"]);
    let (dry, _, dry_refused) = tumult(&lab, &["run", "experiment.toon", "--dry-run"]);

    for (ok, text) in [(valid, &refused), (dry, &dry_refused)] {
        assert!(!ok, "{text}");
        assert!(
            text.contains("activity 'write-a-file': a process step runs only under an exact allow_steps entry")
                && text.contains("tumult tools allow-step <experiment file> <activity name>"),
            "{text}"
        );
    }
    tumult(
        &lab,
        &["tools", "allow-step", "experiment.toon", "write-a-file"],
    );
    let (valid, said, _) = tumult(&lab, &["validate", "experiment.toon"]);
    let (dry, dry_said, _) = tumult(&lab, &["run", "experiment.toon", "--dry-run"]);
    for (ok, text) in [(valid, &said), (dry, &dry_said)] {
        assert!(ok, "{text}");
        assert!(
            text.contains("Tool policy: 1 step runs under an entry of the admin:"),
            "{text}"
        );
    }
    assert!(
        !lab.path(MARK).exists(),
        "validate or the dry run ran the step"
    );
}

#[test]
fn an_experiment_can_not_move_the_tool_policy() {
    let lab = Lab::without_admin("ok");
    let free = writes_a_file(lab.path("").as_path());
    let own = lab.path("own.toon").display().to_string();
    // The experiment names a policy file of its own, in its configuration
    // and in the environment of its step.
    let named = free
        .replace(
            "description: One step that runs a program of its own\n",
            &format!(
                "description: One step that runs a program of its own\n\nconfiguration:\n  tool_policy:\n    type: inline\n    value: \"{own}\"\n  TUMULT_TOOL_POLICY:\n    type: inline\n    value: \"{own}\"\n"
            ),
        )
        .replace(
            "      arguments[1]:",
            &format!("      env:\n        TUMULT_TOOL_POLICY: \"{own}\"\n      arguments[1]:"),
        );
    assert_ne!(named, free);
    std::fs::write(lab.path("experiment.toon"), &named).expect("experiment");
    // That file, and one in the working folder, would allow the step. A
    // step may not set the variable of the policy, so the entry is the one
    // of the step without it.
    std::fs::write(lab.path("free.toon"), &free).expect("experiment");
    let (written, said, _) = tumult(
        &lab,
        &[
            "tools",
            "allow-step",
            "free.toon",
            "write-a-file",
            "--policy",
            "own.toon",
        ],
    );
    assert!(written, "{said}");
    std::fs::copy(lab.path("own.toon"), lab.path("tools.toon")).expect("a file in the folder");

    let output = lab
        .command(&[
            "run",
            "experiment.toon",
            "--journal-path",
            "journal.toon",
            "--no-ingest",
        ])
        .env("TUMULT_TOOL_POLICY", &own)
        .output()
        .expect("run tumult");

    let error = fatal_error(&output.stderr);
    assert!(!output.status.success(), "the run went ahead: {error}");
    assert!(!lab.path(MARK).exists(), "the step ran");
    assert!(
        error.contains("activity 'write-a-file'") && error.contains("tool policy"),
        "{error}"
    );
}

#[test]
fn a_policy_file_that_others_may_write_refuses_the_run() {
    use std::os::unix::fs::PermissionsExt as _;
    let lab = Lab::without_admin("ok");
    std::fs::write(
        lab.path("experiment.toon"),
        writes_a_file(lab.path("").as_path()),
    )
    .expect("experiment");
    tumult(
        &lab,
        &["tools", "allow-step", "experiment.toon", "write-a-file"],
    );
    let policy = lab.path(".tumult/tools.toon");
    std::fs::set_permissions(&policy, std::fs::Permissions::from_mode(0o666)).expect("mode");

    let output = lab
        .command(&[
            "run",
            "experiment.toon",
            "--journal-path",
            "journal.toon",
            "--no-ingest",
        ])
        .output()
        .expect("run tumult");

    let error = fatal_error(&output.stderr);
    assert!(!output.status.success(), "the run went ahead: {error}");
    assert!(!lab.path(MARK).exists(), "the step ran");
    assert!(error.contains("may be written by others"), "{error}");
}

#[test]
fn allow_step_writes_the_values_a_run_fills_in_once_and_for_the_owner_only() {
    use std::os::unix::fs::PermissionsExt as _;
    let lab = Lab::without_admin("ok");
    let templated = writes_a_file(lab.path("").as_path()).replace(MARK, "${name}");
    std::fs::write(lab.path("experiment.toon"), templated).expect("experiment");
    let allow = [
        "tools",
        "allow-step",
        "experiment.toon",
        "write-a-file",
        "--var",
        &format!("name={MARK}"),
        "--reason",
        "the lab writes its mark",
        "--store-values-in-clear",
        "name",
    ];

    let (first, said, _) = tumult(&lab, &allow);
    let (again, said_again, _) = tumult(&lab, &allow);
    let output = lab
        .command(&[
            "run",
            "experiment.toon",
            "--journal-path",
            "journal.toon",
            "--no-ingest",
            "--var",
            &format!("name={MARK}"),
        ])
        .output()
        .expect("run tumult");

    assert!(first && again, "{said}{said_again}");
    assert!(
        said_again.contains("allows activity 'write-a-file' already"),
        "{said_again}"
    );
    let policy = lab.path(".tumult/tools.toon");
    let file = tumult_core::tool_policy::PolicyFile::from_bytes(&std::fs::read(&policy).unwrap())
        .expect("a valid policy file");
    assert_eq!(file.allow_steps.len(), 1, "{file:?}");
    assert_eq!(
        file.allow_steps[0].arguments,
        [lab.path(MARK).display().to_string()]
    );
    assert_eq!(
        file.allow_steps[0].reason.as_deref(),
        Some("the lab writes its mark")
    );
    assert_eq!(file.allow_steps[0].added_by.as_deref(), Some(ADMIN));
    let mode = std::fs::metadata(&policy).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    assert!(output.status.success(), "{}", fatal_error(&output.stderr));
    assert!(lab.path(MARK).exists(), "the allowed step did not run");
}

#[test]
fn allow_step_keeps_no_secret_and_no_placeholder_in_the_policy_file() {
    let lab = Lab::without_admin("ok");
    let secret = writes_a_file(lab.path("").as_path())
        .replace(MARK, "${secrets.vault.token}")
        .replace(
            "rollbacks[0]:\n",
            "rollbacks[0]:\nsecrets:\n  vault:\n    token:\n      type: env\n      key: A_TOKEN\n",
        );
    std::fs::write(lab.path("secret.toon"), secret).expect("experiment");
    let configured = writes_a_file(lab.path("").as_path())
        .replace(MARK, "${name}")
        .replace(
            "rollbacks[0]:\n",
            "rollbacks[0]:\nconfiguration:\n  zone:\n    type: inline\n    value: north\n",
        );
    std::fs::write(lab.path("configured.toon"), configured).expect("experiment");

    // The values are resolved first, as the run resolves them.
    let secret_run = lab
        .command(&["tools", "allow-step", "secret.toon", "write-a-file"])
        .env("USER", ADMIN)
        .env("A_TOKEN", "a-token-of-the-lab")
        .output()
        .expect("run tumult");
    let kept_secret = secret_run.status.success();
    let secret_error = String::from_utf8_lossy(&secret_run.stderr).into_owned();
    assert!(
        !secret_error.contains("a-token-of-the-lab"),
        "{secret_error}"
    );
    let (kept_placeholder, _, placeholder_error) = tumult(
        &lab,
        &["tools", "allow-step", "configured.toon", "write-a-file"],
    );

    assert!(!kept_secret && !kept_placeholder);
    assert!(
        fatal_error(secret_error.as_bytes()).contains("holds a secret in its command"),
        "{secret_error}"
    );
    assert!(
        fatal_error(placeholder_error.as_bytes())
            .contains("experiment template references undefined variables: ${name}"),
        "{placeholder_error}"
    );
    assert!(
        !lab.path(".tumult/tools.toon").exists(),
        "a policy file was written"
    );
}

#[test]
fn allow_step_names_a_step_that_is_not_there_or_needs_no_entry() {
    let lab = Lab::without_admin("ok");
    let native = "title: a native step
description: One step of a native plugin

method[1]:
  - name: write-a-file
    activity_type: action
    provider:
      type: native
      plugin: tumult-kubernetes
      function: delete_pod
rollbacks[0]:
";
    std::fs::write(lab.path("native.toon"), native).expect("experiment");

    let (_, _, missing) = tumult(
        &lab,
        &["tools", "allow-step", "native.toon", "no-such-step"],
    );
    let (_, _, provided) = tumult(
        &lab,
        &["tools", "allow-step", "native.toon", "write-a-file"],
    );

    assert!(
        fatal_error(missing.as_bytes()).contains("the experiment has no step named 'no-such-step'"),
        "{missing}"
    );
    assert!(
        fatal_error(provided.as_bytes()).contains("'write-a-file' is not a process step"),
        "{provided}"
    );
}

/// The SHA-256 of `bytes`, as hex.
fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest as _;
    use std::fmt::Write as _;
    sha2::Sha256::digest(bytes)
        .iter()
        .fold(String::new(), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

/// A guard and a control are steps of their own: allow-step finds a guard
/// by its name or by the name of its probe, and a control by its name. Each
/// writes the entry of that one step and of no other.
#[test]
fn allow_step_finds_a_guard_by_either_name_and_a_control_by_its_name() {
    let lab = Lab::without_admin("ok");
    let step = |path: &str, word: &str| {
        format!("type: process\n      path: {path}\n      arguments[1]: {word}")
    };
    std::fs::write(
        lab.path("watched.toon"),
        format!(
            "title: a watched step\ndescription: One step, a guard and a control\n\n\
             method[1]:\n  - name: act\n    activity_type: action\n    provider:\n      {}\n\
             rollbacks[0]:\n\
             guards[1]:\n  - name: watch\n    probe:\n      name: watch-read\n      \
             activity_type: probe\n      provider:\n        type: process\n        \
             path: cat\n        arguments[1]: state\n      tolerance:\n        \
             type: regex\n        pattern: \"^ok$\"\n    min_breaches: 2\n\
             controls[1]:\n  - name: note\n    provider:\n      {}\n",
            step("printf", "act"),
            step("cat", "note"),
        ),
    )
    .expect("experiment");
    let entries_in = |file: &str, activity: &str| {
        let policy = lab.path(&format!("{file}.toon"));
        let (ok, said, err) = tumult(
            &lab,
            &[
                "tools",
                "allow-step",
                "watched.toon",
                activity,
                "--policy",
                policy.to_str().unwrap(),
            ],
        );
        assert!(ok, "{said}{err}");
        tumult_core::tool_policy::PolicyFile::from_bytes(&std::fs::read(policy).unwrap())
            .expect("a valid policy file")
            .allow_steps
            .into_iter()
            .map(|entry| (entry.program, entry.arguments))
            .collect::<Vec<_>>()
    };
    let entries = |activity: &str| entries_in(activity, activity);
    let program = |name: &str, word: &str| (name.to_string(), vec![word.to_string()]);

    assert_eq!(entries("watch"), [program("cat", "state")]);
    assert_eq!(entries("watch-read"), [program("cat", "state")]);
    assert_eq!(entries("note"), [program("cat", "note")]);
    assert_eq!(entries("act"), [program("printf", "act")]);
    // Two steps of one program with other arguments are two entries.
    entries_in("both", "watch");
    assert_eq!(
        entries_in("both", "note"),
        [program("cat", "state"), program("cat", "note")]
    );
}

/// allow-step writes no file it can not read first, and without a home
/// folder it asks for the file instead of writing to the system.
#[test]
fn allow_step_writes_no_policy_it_can_not_read_or_place() {
    let lab = Lab::without_admin("ok");
    std::fs::write(lab.path("experiment.toon"), writes_a_file(&lab.path(""))).expect("experiment");
    std::fs::create_dir(lab.path("a-folder")).expect("folder");
    let allow = ["tools", "allow-step", "experiment.toon", "write-a-file"];

    let (into_a_folder, _, unread) =
        tumult(&lab, &[&allow[..], &["--policy", "a-folder"]].concat());
    let homeless = lab
        .command(&allow)
        .env("HOME", "")
        .output()
        .expect("run tumult");

    assert!(!into_a_folder);
    assert!(unread.contains("is not a file"), "{unread}");
    assert!(!homeless.status.success());
    let said = fatal_error(&homeless.stderr);
    assert!(
        said.contains("no home folder for the tool policy: give the file with --policy"),
        "{said}"
    );
}

/// The uid of the user that runs the test: the owner of a file it makes.
fn own_uid(lab: &Lab) -> u32 {
    use std::os::unix::fs::MetadataExt as _;
    let probe = lab.path("uid-probe");
    std::fs::write(&probe, "").expect("a file");
    std::fs::metadata(&probe).expect("metadata").uid()
}

/// A value from the environment or from `--var` goes into the policy file
/// only when the caller says it may be kept there in clear. The refusal
/// names the key, never the value.
#[test]
fn allow_step_keeps_no_value_of_the_environment_or_a_var_unless_told() {
    let lab = Lab::without_admin("ok");
    let from_env = writes_a_file(lab.path("").as_path())
        .replace(MARK, "${config.zone}")
        .replace(
            "rollbacks[0]:\n",
            "rollbacks[0]:\nconfiguration:\n  zone:\n    type: env\n    key: LAB_ZONE\n",
        );
    std::fs::write(lab.path("from-env.toon"), from_env).expect("experiment");
    let from_var = writes_a_file(lab.path("").as_path()).replace(MARK, "${name}");
    std::fs::write(lab.path("from-var.toon"), from_var).expect("experiment");
    let inline = writes_a_file(lab.path("").as_path())
        .replace(MARK, "${config.zone}")
        .replace(
            "rollbacks[0]:\n",
            "rollbacks[0]:\nconfiguration:\n  zone:\n    type: inline\n    value: north\n",
        );
    std::fs::write(lab.path("inline.toon"), inline).expect("experiment");
    let run = |args: &[&str]| {
        let output = lab
            .command(args)
            .env("USER", ADMIN)
            .env("LAB_ZONE", "zone-value-from-env")
            .output()
            .expect("run tumult");
        (output.status.success(), fatal_error(&output.stderr))
    };

    let (env_kept, env_said) = run(&["tools", "allow-step", "from-env.toon", "write-a-file"]);
    let (var_kept, var_said) = run(&[
        "tools",
        "allow-step",
        "from-var.toon",
        "write-a-file",
        "--var",
        "name=var-value",
    ]);

    assert!(!env_kept && !var_kept, "{env_said}{var_said}");
    assert!(
        !lab.path(".tumult/tools.toon").exists(),
        "a policy file was written"
    );
    for (said, key, value, keep) in [
        (
            &env_said,
            "config key 'zone' (the environment variable LAB_ZONE)",
            "zone-value-from-env",
            "--store-values-in-clear config.zone",
        ),
        (
            &var_said,
            "--var 'name'",
            "var-value",
            "--store-values-in-clear name",
        ),
    ] {
        assert!(said.contains(key), "{said}");
        assert!(said.contains(keep), "{said}");
        assert!(said.contains("in clear"), "{said}");
        assert!(!said.contains(value), "{said}");
    }
    let (inline_kept, inline_said) = run(&["tools", "allow-step", "inline.toon", "write-a-file"]);
    assert!(inline_kept, "{inline_said}");
    let (told, told_said) = run(&[
        "tools",
        "allow-step",
        "from-env.toon",
        "write-a-file",
        "--store-values-in-clear",
        "config.zone",
    ]);
    assert!(told, "{told_said}");
    let file = tumult_core::tool_policy::PolicyFile::from_bytes(
        &std::fs::read(lab.path(".tumult/tools.toon")).unwrap(),
    )
    .unwrap();
    assert!(file
        .allow_steps
        .iter()
        .any(|entry| entry.arguments == [lab.path("zone-value-from-env").display().to_string()]));
}

/// A policy file that allow-step writes again keeps its mode; a new file in
/// the home is the user's own; a new system file is readable by all.
#[test]
fn allow_step_keeps_the_mode_of_a_policy_file_and_says_who_owns_a_new_system_file() {
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
    let lab = Lab::without_admin("ok");
    std::fs::write(lab.path("experiment.toon"), writes_a_file(&lab.path(""))).expect("experiment");
    let own = lab.path("own.toon");
    std::fs::write(&own, "").expect("a policy file");
    std::fs::set_permissions(&own, std::fs::Permissions::from_mode(0o640)).expect("mode");
    // The file belongs to another group of the user than its first, when
    // the user has one: a new file would get the first.
    let group = other_group();
    if let Some(group) = group {
        std::os::unix::fs::chown(&own, None, Some(group)).expect("a group");
    }
    let system = lab.path("etc/tools.toon");
    let allow = ["tools", "allow-step", "experiment.toon", "write-a-file"];

    let (kept, said, _) = tumult(&lab, &[&allow[..], &["--policy", "own.toon"]].concat());
    let output = lab
        .command(&[&allow[..], &["--policy", system.to_str().unwrap()]].concat())
        .env("USER", ADMIN)
        .env("TUMULT_TEST_SYSTEM_POLICY", &system)
        .output()
        .expect("run tumult");

    assert!(kept, "{said}");
    let kept_as = std::fs::metadata(&own).unwrap();
    assert_eq!(kept_as.permissions().mode() & 0o7777, 0o640);
    if let Some(group) = group {
        assert_eq!(kept_as.gid(), group, "the group of the file");
    }
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{}", fatal_error(&output.stderr));
    let made = std::fs::metadata(&system).unwrap();
    assert_eq!(made.permissions().mode() & 0o7777, 0o644);
    assert_eq!(made.uid(), own_uid(&lab));
    assert!(
        said.contains("a new system file, readable by all"),
        "{said}"
    );
    assert!(said.contains(&format!("uid {}", own_uid(&lab))), "{said}");

    // Written again, the system file is no longer new.
    let other = writes_a_file(&lab.path(""))
        .replace("write-a-file", "write-it-again")
        .replace(MARK, "another-mark");
    std::fs::write(lab.path("again.toon"), other).expect("experiment");
    let again = lab
        .command(&[
            "tools",
            "allow-step",
            "again.toon",
            "write-it-again",
            "--policy",
            system.to_str().unwrap(),
        ])
        .env("USER", ADMIN)
        .env("TUMULT_TEST_SYSTEM_POLICY", &system)
        .output()
        .expect("run tumult");
    let said = String::from_utf8_lossy(&again.stdout);
    assert!(again.status.success(), "{}", fatal_error(&again.stderr));
    assert!(
        said.contains("now allows activity 'write-it-again'"),
        "{said}"
    );
    assert!(!said.contains("new system file"), "{said}");
}

/// A group of the user that is not its first, if it has one.
fn other_group() -> Option<u32> {
    // SAFETY: getegid has no preconditions and can not fail.
    let first = unsafe { libc::getegid() };
    let mut groups = vec![0; 64];
    // SAFETY: getgroups writes at most 64 ids, the length of `groups`.
    let count = unsafe { libc::getgroups(64, groups.as_mut_ptr()) };
    let count = usize::try_from(count).ok()?;
    groups.truncate(count);
    groups.into_iter().find(|group| *group != first)
}

/// allow-step never makes a file in a home of another user.
#[test]
fn allow_step_makes_no_policy_file_in_the_home_of_another_user() {
    use std::os::unix::fs::MetadataExt as _;
    let lab = Lab::without_admin("ok");
    std::fs::write(lab.path("experiment.toon"), writes_a_file(&lab.path(""))).expect("experiment");
    let root_home = Path::new("/");
    if std::fs::metadata(root_home).unwrap().uid() == own_uid(&lab) {
        return; // run as root: every home is its own
    }

    let output = lab
        .command(&["tools", "allow-step", "experiment.toon", "write-a-file"])
        .env("HOME", root_home)
        .output()
        .expect("run tumult");

    let said = fatal_error(&output.stderr);
    assert!(!output.status.success(), "{said}");
    assert!(said.contains("belongs to another user"), "{said}");

    // A file that is there already is written again as it is.
    let own = lab.path("own.toon");
    std::fs::write(&own, "").expect("a policy file");
    let output = lab
        .command(&[
            "tools",
            "allow-step",
            "experiment.toon",
            "write-a-file",
            "--policy",
            own.to_str().unwrap(),
        ])
        .env("HOME", root_home)
        .output()
        .expect("run tumult");
    assert!(output.status.success(), "{}", fatal_error(&output.stderr));
}

/// An SSH step gets an `allow_remote` entry with its user and its port.
#[test]
fn allow_step_writes_the_user_and_the_port_of_an_ssh_step() {
    let lab = Lab::without_admin("ok");
    let remote = "title: a remote command
description: One SSH command

method[1]:
  - name: uptime
    activity_type: probe
    provider:
      type: native
      plugin: tumult-ssh
      function: execute
      arguments:
        host: db-1.test
        user: ops
        command: uptime
rollbacks[0]:
";
    std::fs::write(lab.path("remote.toon"), remote).expect("experiment");

    let (kept, said, error) = tumult(
        &lab,
        &[
            "tools",
            "allow-step",
            "remote.toon",
            "uptime",
            "--reason",
            "the load of the database",
        ],
    );

    assert!(kept, "{said}{error}");
    let file = tumult_core::tool_policy::PolicyFile::from_bytes(
        &std::fs::read(lab.path(".tumult/tools.toon")).unwrap(),
    )
    .unwrap();
    let [entry] = file.allow_remote.as_slice() else {
        panic!("one allow_remote entry: {file:?}");
    };
    assert_eq!(
        (
            entry.host.as_str(),
            entry.user.as_deref(),
            entry.port,
            entry.command.as_str()
        ),
        ("db-1.test", Some("ops"), Some(22), "uptime")
    );
    assert_eq!(entry.added_by.as_deref(), Some(ADMIN));
    assert_eq!(entry.reason.as_deref(), Some("the load of the database"));

    // The same step again adds no second entry; on another port it does.
    let (kept, said, error) = tumult(&lab, &["tools", "allow-step", "remote.toon", "uptime"]);
    assert!(kept, "{said}{error}");
    assert!(said.contains("allows activity 'uptime' already"), "{said}");
    let other_port = remote.replace(
        "        command: uptime\n",
        "        command: uptime\n        port: 2222\n",
    );
    std::fs::write(lab.path("port.toon"), other_port).expect("experiment");
    let (kept, said, error) = tumult(&lab, &["tools", "allow-step", "port.toon", "uptime"]);
    assert!(kept, "{said}{error}");
    let file = tumult_core::tool_policy::PolicyFile::from_bytes(
        &std::fs::read(lab.path(".tumult/tools.toon")).unwrap(),
    )
    .unwrap();
    let ports: Vec<_> = file.allow_remote.iter().map(|entry| entry.port).collect();
    assert_eq!(ports, [Some(22), Some(2222)]);

    // Another function of the plugin, or another plugin, needs no entry.
    for (plugin, function) in [("tumult-ssh", "upload"), ("tumult-other", "execute")] {
        let toon = remote
            .replace("plugin: tumult-ssh", &format!("plugin: {plugin}"))
            .replace("function: execute", &format!("function: {function}"));
        std::fs::write(lab.path("native.toon"), toon).expect("experiment");
        let (kept, said, error) = tumult(&lab, &["tools", "allow-step", "native.toon", "uptime"]);
        assert!(!kept, "{plugin} {function}: {said}");
        assert!(error.contains("needs no entry"), "{error}");
    }
}

/// While a system policy is there the CLI reads only it, so the allow
/// commands refuse to write the file in the home folder: an entry there
/// would do nothing. The refusal names the file the CLI reads.
#[test]
fn an_allow_command_refuses_the_home_file_a_system_policy_hides() {
    let lab = Lab::without_admin("ok");
    let system = lab.path("etc/tools.toon");
    std::fs::create_dir_all(system.parent().unwrap()).expect("a folder");
    std::fs::write(&system, "http_hosts[1]: \"shop:5000\"\n").expect("a system policy");
    let home_file = lab.path(".tumult/tools.toon");
    std::fs::create_dir_all(home_file.parent().unwrap()).expect("a folder");
    std::fs::write(lab.path("experiment.toon"), writes_a_file(&lab.path(""))).expect("experiment");

    let plugin = lab.path("admin-plugins/lab-target");
    std::fs::create_dir_all(plugin.join("actions")).expect("a plugin folder");
    std::fs::write(
        plugin.join("plugin.toon"),
        "name: lab-target\nversion: 0.1.0\ndescription: a plugin of the lab\nauthor: lab\n\
         actions[1]:\n  - name: take-down\n    script: actions/take-down.sh\n    \
         description: change the target\nprobes[0]:\n",
    )
    .expect("a manifest");
    std::fs::write(plugin.join("actions/take-down.sh"), "true\n").expect("a script");

    std::fs::create_dir_all(lab.path("load")).expect("a load folder");

    let commands: [&[&str]; 4] = [
        &["tools", "allow-host", "orders:8080"],
        &["tools", "allow-step", "experiment.toon", "write-a-file"],
        &["tools", "allow-plugin", "admin-plugins/lab-target"],
        &["tools", "allow-load-folder", "load"],
    ];
    for args in commands {
        let output = lab
            .command(&[args, &["--policy", home_file.to_str().unwrap()]].concat())
            .env("USER", ADMIN)
            .env("TUMULT_TEST_SYSTEM_POLICY", &system)
            .output()
            .expect("run tumult");

        let said = fatal_error(&output.stderr);
        assert!(!output.status.success(), "{args:?}: {said}");
        assert!(
            said.contains(&format!(
                "the CLI reads the tool policy {}",
                system.display()
            )),
            "{args:?}: {said}"
        );
        assert!(!home_file.exists(), "{args:?}: the home file was written");
    }
}

/// A policy file in the home folder beside the system file would never
/// rule: each command that reads the policy refuses to start and names
/// both files.
#[test]
fn a_policy_file_in_the_home_beside_the_system_file_stops_each_command_that_reads_it() {
    let lab = Lab::without_admin("ok");
    std::fs::write(lab.path("experiment.toon"), writes_a_file(&lab.path(""))).expect("experiment");
    let system = lab.path("etc/tools.toon");
    let own = lab.path(".tumult/tools.toon");
    for file in [&system, &own] {
        std::fs::create_dir_all(file.parent().unwrap()).expect("a folder");
        std::fs::write(file, "").expect("a policy file");
    }

    let commands: [&[&str]; 5] = [
        &["run", "experiment.toon", "--no-ingest"],
        &["validate", "experiment.toon"],
        &["tools", "allow-host", "orders:8080"],
        &["tools", "check-host", "orders:8080"],
        &["tools", "allow-step", "experiment.toon", "write-a-file"],
    ];
    for args in commands {
        let output = lab
            .command(args)
            .env("TUMULT_TEST_SYSTEM_POLICY", &system)
            .output()
            .expect("run tumult");

        let said = fatal_error(&output.stderr);
        assert!(!output.status.success(), "{args:?}: {said}");
        assert!(
            said.contains(&format!("Only {} rules", system.display())),
            "{args:?}: {said}"
        );
        assert!(
            said.contains(&format!("then remove {} or move it away", own.display())),
            "{args:?}: {said}"
        );
        assert!(!lab.path(MARK).exists(), "{args:?}: the step ran");
    }
    assert_eq!(std::fs::read_to_string(&system).unwrap(), "");
    assert_eq!(std::fs::read_to_string(&own).unwrap(), "");
}

/// While a file in the home is beside the system file, the admin still
/// reads and changes the system file by its name: naming the system file
/// is the system file.
#[test]
fn the_system_file_named_with_policy_works_while_a_file_in_the_home_is_beside_it() {
    let lab = Lab::without_admin("ok");
    let system = lab.path("etc/tools.toon");
    let own = lab.path(".tumult/tools.toon");
    for file in [&system, &own] {
        std::fs::create_dir_all(file.parent().unwrap()).expect("a folder");
        std::fs::write(file, "").expect("a policy file");
    }
    let system_text = system.to_str().unwrap();
    let tumult = |args: &[&str]| {
        lab.command(args)
            .env("TUMULT_TEST_SYSTEM_POLICY", &system)
            .env("USER", "lab-admin")
            .output()
            .expect("run tumult")
    };

    let added = tumult(&[
        "tools",
        "allow-host",
        "orders:8080",
        "--policy",
        system_text,
    ]);
    let checked = tumult(&[
        "tools",
        "check-host",
        "orders:8080",
        "--policy",
        system_text,
    ]);

    assert!(added.status.success(), "{}", fatal_error(&added.stderr));
    assert!(checked.status.success(), "{}", fatal_error(&checked.stderr));
    assert!(std::fs::read_to_string(&system)
        .unwrap()
        .contains("orders:8080"));
    assert_eq!(std::fs::read_to_string(&own).unwrap(), "");
}

/// A plugin of the admin in `lab` whose action needs a program that no
/// machine has, listed in the policy of the home of the lab.
fn a_step_whose_program_is_missing(lab: &Lab) -> &'static str {
    let folder = lab.path("acme");
    std::fs::create_dir_all(folder.join("actions")).expect("the plugin folder");
    std::fs::write(
        folder.join("plugin.toon"),
        "name: acme\nversion: 0.1.0\ndescription: A plugin\nactions[1]:\n  - name: say\n    \
         script: actions/say.sh\n    description: Say it\n    \
         programs[1]: no-such-program\nprobes[0]:\n",
    )
    .expect("the manifest");
    std::fs::write(folder.join("actions/say.sh"), "echo here\n").expect("the script");
    let (ok, _, error) = tumult(lab, &["tools", "allow-plugin", "acme"]);
    assert!(ok, "{error}");
    "title: a step without its program\nmethod[1]:\n  - name: say-it\n    \
     activity_type: action\n    provider:\n      type: script\n      plugin: acme\n      \
     function: say\n"
}

#[test]
fn a_missing_program_is_a_warning_for_validate_and_refuses_a_dry_run_and_a_run() {
    let lab = Lab::without_admin("ok");
    let toon = a_step_whose_program_is_missing(&lab);
    std::fs::write(lab.path("experiment.toon"), toon).expect("experiment");

    let (valid, text, error) = tumult(&lab, &["validate", "experiment.toon"]);
    let (dry, _, dry_error) = tumult(&lab, &["run", "experiment.toon", "--dry-run"]);
    let (ran, _, run_error) = tumult(&lab, &["run", "experiment.toon", "--no-ingest"]);

    assert!(valid, "{error}");
    assert!(text.contains("Programs: WARNING"), "{text}");
    assert!(text.contains("no-such-program"), "{text}");
    for (went, error) in [(dry, dry_error), (ran, run_error)] {
        assert!(!went, "it went ahead");
        assert!(error.contains("acme/say needs the program no-such-program"));
    }
    assert!(!lab.path("journal.toon").exists());
}

#[test]
fn a_gameday_with_a_missing_program_runs_none_of_its_experiments() {
    let lab = Lab::without_admin("ok");
    let missing = a_step_whose_program_is_missing(&lab);
    let runs = "title: it can run\nmethod[1]:\n  - name: say\n    activity_type: action\n    \
                provider:\n      type: native\n      plugin: tumult-hold\n      \
                function: noop\n      arguments:\n        text: the-first-ran\n";
    std::fs::write(lab.path("one.toon"), runs).expect("experiment");
    std::fs::write(lab.path("two.toon"), missing).expect("experiment");
    let day = |load: &str| {
        let text = format!(
            "title: a day\n{load}experiments[2]:\n  - path: one.toon\n  - path: two.toon\n"
        );
        std::fs::write(lab.path("a.gameday.toon"), text).expect("game day");
        let output = lab
            .command(&["gameday", "run", "a.gameday.toon", "--no-ingest"])
            .env("TUMULT_OHA_BINARY", "no-such-oha")
            .output()
            .expect("run tumult");
        assert!(!output.status.success(), "the day went ahead");
        assert!(!lab.path("a.gameday.journal.toon").exists());
        fatal_error(&output.stderr)
    };

    let step = day("");
    let load =
        "load:\n  tool: oha\n  script: \"http://127.0.0.1:9/\"\n  vus: 1\n  duration_s: 1.0\n";
    let load = day(load);

    assert!(step.contains("two.toon"), "{step}");
    assert!(step.contains("no-such-program"), "{step}");
    assert!(load.contains("the load needs the program oha"), "{load}");
}

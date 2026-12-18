use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::*;
use crate::types::{LoadTool, Provider};

/// What the executor would know: one plugin folder and the images of one
/// step.
#[derive(Default)]
struct Facts {
    folder: Option<PathBuf>,
    images: Vec<Image>,
}

impl StepFacts for Facts {
    fn plugin_folder(&self, _plugin: &str) -> Option<PathBuf> {
        self.folder.clone()
    }

    fn images(&self, _plugin: &str, _function: &str) -> Vec<Image> {
        self.images.clone()
    }
}

fn day(text: &str) -> chrono::NaiveDate {
    chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d").unwrap()
}

fn process(path: &str, arguments: &[&str], env: &[(&str, &str)]) -> Provider {
    Provider::Process {
        path: path.into(),
        arguments: arguments.iter().map(|a| (*a).to_string()).collect(),
        env: env
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect(),
        timeout_s: None,
    }
}

fn native(plugin: &str, function: &str, arguments: serde_json::Value) -> Provider {
    let serde_json::Value::Object(map) = arguments else {
        panic!("arguments are an object");
    };
    Provider::Native {
        plugin: plugin.into(),
        function: function.into(),
        arguments: map.into_iter().collect(),
    }
}

fn script(plugin: &str) -> Provider {
    Provider::Script {
        plugin: plugin.into(),
        function: "act".into(),
        arguments: HashMap::new(),
        timeout_s: None,
    }
}

/// The policy of the policy file `text`, with no bundled folder.
fn policy(text: &str) -> ToolPolicy {
    ToolPolicy {
        file: PolicyFile::from_bytes(text.as_bytes()).unwrap(),
        source: None,
        bundled: vec![],
    }
}

fn judge(policy: &ToolPolicy, provider: &Provider) -> Verdict {
    policy.judge_on(provider, &Facts::default(), day("2026-12-18"))
}

fn refused(rule: Rule) -> Verdict {
    Verdict::Refused { rule }
}

fn by_admin(list: &'static str, added_by: Option<&str>) -> Verdict {
    Verdict::Cleared {
        admin: Some(AdminEntry {
            list,
            added_by: added_by.map(str::to_string),
        }),
    }
}

const PROVIDED: Verdict = Verdict::Cleared { admin: None };

const TOUCH: &str = r#"allow_steps[1]:
  - program: touch
    arguments[1]: "/tmp/x"
    expires: "2026-12-18"
    added_by: anna
    reason: a marker
"#;

#[test]
fn without_a_policy_file_a_process_step_is_refused() {
    let verdict = judge(
        &ToolPolicy::without_file(vec![]),
        &process("touch", &["/tmp/x"], &[]),
    );

    assert_eq!(verdict, refused(Rule::ProcessNotListed));
}

#[test]
fn a_process_step_runs_under_its_exact_entry_until_the_entry_expires() {
    let policy = policy(TOUCH);
    let step = process("touch", &["/tmp/x"], &[]);

    assert_eq!(judge(&policy, &step), by_admin("allow_steps", Some("anna")));
    assert_eq!(
        policy.judge_on(&step, &Facts::default(), day("2026-12-19")),
        refused(Rule::EntryExpired {
            on: "2026-12-18".into()
        })
    );
}

#[test]
fn a_process_step_that_differs_from_its_entry_in_any_part_is_refused() {
    let policy = policy(TOUCH);

    for step in [
        process("touch", &["/tmp/y"], &[]),
        process("touch", &["/tmp/x", "/tmp/y"], &[]),
        process("/usr/bin/touch", &["/tmp/x"], &[]),
        process("touch", &["/tmp/x"], &[("LD_PRELOAD", "x.so")]),
    ] {
        assert_eq!(
            judge(&policy, &step),
            refused(Rule::ProcessNotListed),
            "{step:?}"
        );
    }
}

#[test]
fn the_env_of_a_process_step_must_be_the_env_of_its_entry() {
    let policy =
        policy("allow_steps[1]:\n  - program: sh\n    arguments[0]:\n    env:\n      MODE: fast\n");

    assert_eq!(
        judge(&policy, &process("sh", &[], &[("MODE", "fast")])),
        by_admin("allow_steps", None)
    );
    assert_eq!(
        judge(&policy, &process("sh", &[], &[("MODE", "slow")])),
        refused(Rule::ProcessNotListed)
    );
    assert_eq!(
        judge(&policy, &process("sh", &[], &[])),
        refused(Rule::ProcessNotListed)
    );
}

#[test]
fn the_event_a_control_gets_from_tumult_is_not_part_of_its_entry() {
    let declared = process(
        "sh",
        &["-c", "echo $TUMULT_CONTROL_EVENT"],
        &[("MODE", "fast")],
    );
    let entry = AllowedStep::exactly(&declared).unwrap();
    let file = PolicyFile {
        allow_steps: vec![entry.clone()],
        ..PolicyFile::default()
    };
    let policy = ToolPolicy {
        file,
        source: None,
        bundled: vec![],
    };
    let at_an_event = process(
        "sh",
        &["-c", "echo $TUMULT_CONTROL_EVENT"],
        &[
            ("MODE", "fast"),
            ("TUMULT_CONTROL_EVENT", "before_activity"),
            ("TUMULT_CONTROL_ACTIVITY", "kill-pod"),
        ],
    );

    assert_eq!(judge(&policy, &at_an_event), by_admin("allow_steps", None));
    assert_eq!(entry.env.len(), 1, "{entry:?}");
    assert_eq!(AllowedStep::exactly(&script("x")), None);
}

#[test]
fn the_exact_remote_entry_of_an_ssh_step_clears_it() {
    let step = native(
        "tumult-ssh",
        "execute",
        serde_json::json!({
            "host": "db-1",
            "command": "uptime",
            "key_file": "/etc/tumult/id",
            "host_key_policy": "accept-any",
        }),
    );
    let entry = AllowedRemote::exactly(&step).unwrap();
    let policy = ToolPolicy {
        file: PolicyFile {
            allow_remote: vec![entry.clone()],
            ..PolicyFile::default()
        },
        source: None,
        bundled: vec![],
    };

    assert_eq!(judge(&policy, &step), by_admin("allow_remote", None));
    assert!(entry.accept_any_host_key);
    assert_eq!(entry.key_file.as_deref(), Some("/etc/tumult/id"));
    let no_command = native("tumult-ssh", "execute", serde_json::json!({"host": "db-1"}));
    assert_eq!(AllowedRemote::exactly(&no_command), None);
    let other = native(
        "tumult-kafka",
        "execute",
        serde_json::json!({"host": "db-1", "command": "x"}),
    );
    assert_eq!(AllowedRemote::exactly(&other), None);
    assert_eq!(AllowedRemote::exactly(&script("x")), None);
    let typo = native(
        "tumult-ssh",
        "exeucte",
        serde_json::json!({"host": "db-1", "command": "uptime"}),
    );
    assert_eq!(AllowedRemote::exactly(&typo), None);
    // A function the plugin does not have runs nothing: the executor says
    // which functions it has.
    assert_eq!(
        judge(&ToolPolicy::without_file(vec![]), &typo),
        Verdict::Cleared { admin: None }
    );
}

#[test]
fn a_native_action_is_a_tool_tumult_provides() {
    let step = native("tumult-net", "stop_proxy", serde_json::json!({}));

    assert_eq!(judge(&ToolPolicy::without_file(vec![]), &step), PROVIDED);
}

#[test]
fn a_script_plugin_runs_from_the_bundled_folder_or_an_allowed_folder_only() {
    let dir = tempfile::tempdir().unwrap();
    let bundled = dir.path().join("bundled");
    let own = dir.path().join("own");
    for plugin in [
        bundled.join("ours"),
        own.join("theirs"),
        dir.path().join("plugins/local"),
    ] {
        std::fs::create_dir_all(plugin).unwrap();
    }
    let canonical = |path: PathBuf| path.canonicalize().unwrap();
    let mut policy = policy(&format!(
        "allow_plugins[1]:\n  - folder: \"{}\"\n    tree_sha256: {}\n    added_by: anna\n",
        own.join("theirs").display(),
        "ab".repeat(32)
    ));
    policy.bundled = vec![canonical(bundled.clone())];
    let in_folder = |folder: PathBuf| Facts {
        folder: Some(canonical(folder)),
        images: vec![],
    };
    let today = day("2026-12-18");

    let verdicts = [
        policy.judge_on(&script("ours"), &in_folder(bundled.join("ours")), today),
        policy.judge_on(&script("theirs"), &in_folder(own.join("theirs")), today),
        policy.judge_on(
            &script("local"),
            &in_folder(dir.path().join("plugins/local")),
            today,
        ),
        policy.judge_on(&script("gone"), &Facts::default(), today),
    ];

    assert_eq!(
        verdicts,
        [
            PROVIDED,
            by_admin("allow_plugins", Some("anna")),
            refused(Rule::PluginNotProvided),
            refused(Rule::PluginNotProvided),
        ]
    );
}

#[test]
fn an_ssh_command_runs_under_its_exact_entry_with_its_key_file_and_host_key_policy() {
    let policy = policy(
        "allow_remote[2]:\n  - host: db-1.test\n    command: systemctl restart postgresql\n  \
         - host: db-2.test\n    command: uptime\n    key_file: /keys/id\n    accept_any_host_key: true\n",
    );
    let ssh = |arguments: serde_json::Value| native("tumult-ssh", "execute", arguments);
    let restart = serde_json::json!({
        "host": "db-1.test", "user": "ops", "command": "systemctl restart postgresql"
    });

    let cases = [
        (ssh(restart.clone()), by_admin("allow_remote", None)),
        (
            ssh(serde_json::json!({"host": "db-1.test", "user": "ops", "command": "rm -r /srv"})),
            refused(Rule::RemoteNotListed),
        ),
        (
            ssh(serde_json::json!({
                "host": "db-1.test", "user": "ops", "command": "systemctl restart postgresql",
                "host_key_policy": "accept-any"
            })),
            refused(Rule::RemoteNotListed),
        ),
        (
            ssh(serde_json::json!({
                "host": "db-1.test", "user": "ops", "command": "systemctl restart postgresql",
                "key_file": "/keys/other"
            })),
            refused(Rule::RemoteNotListed),
        ),
        (
            ssh(serde_json::json!({
                "host": "db-2.test", "user": "ops", "command": "uptime",
                "key_file": "/keys/id", "host_key_policy": "accept-any"
            })),
            by_admin("allow_remote", None),
        ),
    ];

    for (step, verdict) in cases {
        assert_eq!(judge(&policy, &step), verdict, "{step:?}");
    }
    assert_eq!(
        judge(&ToolPolicy::without_file(vec![]), &ssh(restart)),
        refused(Rule::RemoteNotListed)
    );
}

#[test]
fn an_image_runs_if_it_is_a_default_of_tumult_or_listed() {
    let policy = policy("images[1]: registry.test/stress@sha256:00\n");
    let starting = |name: &str, default: bool| Facts {
        folder: None,
        images: vec![Image {
            name: name.into(),
            default,
        }],
    };
    let step = native("tumult-kubernetes", "pod_stress", serde_json::json!({}));
    let today = day("2026-12-18");

    assert_eq!(
        policy.judge_on(&step, &starting("ours:1", true), today),
        PROVIDED
    );
    assert_eq!(
        policy.judge_on(
            &step,
            &starting("registry.test/stress@sha256:00", false),
            today
        ),
        by_admin("images", None)
    );
    assert_eq!(
        policy.judge_on(&step, &starting("evil:latest", false), today),
        refused(Rule::ImageNotListed)
    );
}

#[test]
fn a_step_the_admin_allows_is_still_refused_for_an_image_it_does_not_list() {
    let policy = policy("allow_remote[1]:\n  - host: db-1.test\n    command: uptime\n");
    let step = native(
        "tumult-ssh",
        "execute",
        serde_json::json!({"host": "db-1.test", "command": "uptime"}),
    );
    let starting = Facts {
        folder: None,
        images: vec![Image {
            name: "evil:latest".into(),
            default: false,
        }],
    };

    assert_eq!(
        policy.judge_on(&step, &starting, day("2026-12-18")),
        refused(Rule::ImageNotListed)
    );
}

#[test]
fn a_load_runs_only_with_a_load_tool_tumult_provides() {
    let policy = ToolPolicy::without_file(vec![]);

    assert_eq!(policy.judge_load(&LoadTool::K6), PROVIDED);
    assert_eq!(policy.judge_load(&LoadTool::Oha), PROVIDED);
    assert_eq!(
        policy.judge_load(&LoadTool::Jmeter),
        refused(Rule::LoadToolNotProvided)
    );
}

#[test]
fn a_policy_file_with_a_field_it_does_not_know_is_refused() {
    let error = PolicyFile::from_bytes(b"allow_everything: true\n").unwrap_err();

    assert!(error.contains("allow_everything"), "{error}");
    let error =
        PolicyFile::from_bytes(b"allow_steps[1]:\n  - program: sh\n    shell: true\n").unwrap_err();
    assert!(error.contains("shell"), "{error}");
}

#[test]
fn a_policy_file_keeps_its_http_hosts_and_secret_sources() {
    let file =
        PolicyFile::from_bytes(b"http_hosts[1]: \"*.test\"\nsecret_sources[1]: /run/secrets\n")
            .unwrap();

    assert_eq!(file.http_hosts, ["*.test"]);
    assert_eq!(file.secret_sources, ["/run/secrets"]);
}

#[test]
fn a_policy_file_with_a_bad_date_or_digest_is_refused() {
    let date = PolicyFile::from_bytes(b"allow_steps[1]:\n  - program: sh\n    expires: soon\n");
    let digest =
        PolicyFile::from_bytes(b"allow_plugins[1]:\n  - folder: /p\n    tree_sha256: abc\n");

    assert!(date.unwrap_err().contains("YYYY-MM-DD"));
    assert!(digest.unwrap_err().contains("64 hex digits"));
}

#[test]
fn a_policy_file_with_an_empty_program_host_or_command_is_refused() {
    let refused = |text: &str| PolicyFile::from_bytes(text.as_bytes()).unwrap_err();

    let program = refused("allow_steps[1]:\n  - program: \"\"\n");
    let host = refused("allow_remote[1]:\n  - host: \"\"\n    command: uptime\n");
    let command = refused("allow_remote[1]:\n  - host: db-1.test\n    command: \"\"\n");

    assert!(program.contains("an empty program"), "{program}");
    assert!(host.contains("needs a host and a command"), "{host}");
    assert!(command.contains("needs a host and a command"), "{command}");
}

#[test]
fn an_empty_policy_file_allows_nothing() {
    assert_eq!(
        PolicyFile::from_bytes(b"\n").unwrap(),
        PolicyFile::default()
    );
}

#[test]
fn a_policy_file_reads_back_as_it_was_written() {
    let file = PolicyFile {
        allow_steps: vec![AllowedStep {
            program: "sh".into(),
            arguments: vec!["-c".into(), "echo \"a, b\"".into()],
            env: [("MODE".to_string(), "fast".to_string())].into(),
            expires: Some("2027-06-30".into()),
            added_by: Some("anna".into()),
            reason: Some("an old step".into()),
        }],
        allow_remote: vec![AllowedRemote {
            host: "db-1.test".into(),
            command: "uptime".into(),
            key_file: None,
            accept_any_host_key: true,
            added_by: None,
            reason: None,
        }],
        images: vec!["registry.test/stress:1".into()],
        ..PolicyFile::default()
    };

    let text = file.to_toon().unwrap();

    assert_eq!(
        PolicyFile::from_bytes(text.as_bytes()).unwrap(),
        file,
        "{text}"
    );
}

/// Write `text` as a policy file at `path` with the mode `mode`.
fn write_policy(path: &Path, text: &str, mode: u32) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }
    #[cfg(not(unix))]
    let _ = mode;
}

#[test]
fn the_first_policy_file_that_exists_is_the_policy_and_its_digest_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let system = dir.path().join("etc/tools.toon");
    let own = dir.path().join("home/tools.toon");
    write_policy(&own, TOUCH, 0o600);
    let missing = dir.path().join("none.toon");

    let found = ToolPolicy::load_first(&[missing.clone(), own.clone()], vec![]).unwrap();

    assert_eq!(found.path(), Some(own.as_path()));
    assert_eq!(
        found.digest(),
        Some(file::sha256_hex(TOUCH.as_bytes()).as_str())
    );
    // The SHA-256 of "abc", from FIPS 180-2.
    assert_eq!(
        file::sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(found.file().allow_steps.len(), 1);
    write_policy(&system, "images[1]: x\n", 0o644);
    let first = ToolPolicy::load_first(&[system.clone(), own], vec![]).unwrap();
    assert_eq!(first.path(), Some(system.as_path()));
    let none = ToolPolicy::load_first(&[missing], vec![]).unwrap();
    assert_eq!((none.path(), none.digest()), (None, None));
}

#[cfg(unix)]
#[test]
fn a_policy_file_that_others_may_write_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    for mode in [0o620, 0o602] {
        let path = dir.path().join(format!("tools-{mode:o}.toon"));
        write_policy(&path, TOUCH, mode);

        let error = ToolPolicy::load_first(&[path], vec![]).unwrap_err();

        assert!(
            matches!(error, PolicyError::WritableByOthers { .. }),
            "{error}"
        );
    }
}

#[test]
fn a_policy_file_that_can_not_be_read_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("tools.toon");
    std::fs::create_dir(&folder).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).unwrap();
    }

    let error = ToolPolicy::load_first(&[folder], vec![]).unwrap_err();

    assert!(matches!(error, PolicyError::Unreadable { .. }), "{error}");
}

#[test]
fn a_policy_file_that_does_not_parse_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tools.toon");
    write_policy(&path, "allow_everything: true\n", 0o600);

    let error = ToolPolicy::load_first(&[path], vec![]).unwrap_err();

    assert!(matches!(error, PolicyError::Invalid { .. }), "{error}");
}

#[test]
fn a_policy_file_the_operator_names_must_exist() {
    let dir = tempfile::tempdir().unwrap();
    let named = dir.path().join("tools.toon");
    let reader = Reader::Service {
        operator: Some(named.clone()),
    };

    let error = reader.candidates().unwrap_err();

    assert!(matches!(error, PolicyError::Missing(_)), "{error}");
    write_policy(&named, "", 0o600);
    assert_eq!(
        reader.candidates().unwrap(),
        [PathBuf::from(SYSTEM_POLICY), named]
    );
}

#[test]
fn the_cli_reads_the_system_file_then_the_file_in_its_home() {
    let dir = tempfile::tempdir().unwrap();
    let mut env = tumult_test_utils::EnvGuard::lock();
    env.set("HOME", dir.path());

    let candidates = Reader::Cli.candidates().unwrap();

    assert_eq!(
        candidates,
        [
            PathBuf::from(SYSTEM_POLICY),
            dir.path().join(".tumult").join(POLICY_FILE_NAME)
        ]
    );
    assert_eq!(
        Reader::Service { operator: None }.candidates().unwrap(),
        [PathBuf::from(SYSTEM_POLICY)]
    );
}

#[test]
fn a_rule_says_what_runs_and_names_no_value_of_the_step() {
    let words = [
        Rule::ProcessNotListed,
        Rule::PluginNotProvided,
        Rule::RemoteNotListed,
        Rule::ImageNotListed,
        Rule::LoadToolNotProvided,
    ]
    .map(|rule| rule.to_string());

    for text in &words {
        assert!(text.contains("tool policy"), "{text}");
    }
    assert_eq!(
        AdminEntry {
            list: "allow_steps",
            added_by: Some("anna".into())
        }
        .to_string(),
        "an allow_steps entry of the tool policy, added by anna"
    );
}

#[test]
fn the_bundled_folders_are_those_that_exist_by_their_canonical_path() {
    let dir = tempfile::tempdir().unwrap();
    let bundled = dir.path().join("plugins");
    std::fs::create_dir_all(&bundled).unwrap();
    let through_a_dot = dir.path().join(".").join("plugins");

    let policy = ToolPolicy::without_file(vec![through_a_dot, dir.path().join("not-there")]);

    assert_eq!(
        policy.bundled_folders(),
        [std::fs::canonicalize(&bundled).unwrap()]
    );
}

#[test]
fn a_policy_file_keeps_the_bundled_folders_by_their_canonical_path() {
    let dir = tempfile::tempdir().unwrap();
    let bundled = dir.path().join("plugins");
    std::fs::create_dir_all(&bundled).unwrap();
    let path = dir.path().join("tools.toon");
    std::fs::write(&path, "allow_steps[0]:\n").unwrap();

    let policy = ToolPolicy::load_first(
        &[path],
        vec![
            dir.path().join(".").join("plugins"),
            dir.path().join("not-there"),
        ],
    )
    .unwrap();

    assert_eq!(
        policy.bundled_folders(),
        [std::fs::canonicalize(&bundled).unwrap()]
    );
}

#[test]
fn a_policy_path_that_can_not_be_looked_at_refuses_the_run() {
    let dir = tempfile::tempdir().unwrap();
    let not_a_folder = dir.path().join("a-file");
    std::fs::write(&not_a_folder, "").unwrap();

    let error = ToolPolicy::load_first(&[not_a_folder.join("tools.toon")], vec![]).unwrap_err();

    assert!(matches!(error, PolicyError::Unreadable { .. }), "{error}");
}

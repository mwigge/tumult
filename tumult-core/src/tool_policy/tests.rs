use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::*;
use crate::types::{LoadTool, Provider};

/// What the executor would know: where it finds one plugin and the
/// images of one step.
#[derive(Default)]
struct Facts {
    source: Option<PluginSource>,
    images: Vec<Image>,
}

impl StepFacts for Facts {
    fn plugin_source(&self, _plugin: &str) -> Option<PluginSource> {
        self.source.clone()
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

/// The policy of the policy file `text`.
fn policy(text: &str) -> ToolPolicy {
    ToolPolicy {
        file: PolicyFile::from_bytes(text.as_bytes()).unwrap(),
        source: None,
        seat: Seat::Service,
        own: Vec::new(),
        function_lines: Vec::new(),
        environment: None,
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
        &ToolPolicy::without_file(),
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
        process("touch", &["/tmp/x"], &[("TZ", "UTC")]),
    ] {
        assert_eq!(
            judge(&policy, &step),
            refused(Rule::ProcessNotListed),
            "{step:?}"
        );
    }
    let loader = process("touch", &["/tmp/x"], &[("LD_PRELOAD", "x.so")]);
    assert_eq!(judge(&policy, &loader), refused(Rule::StepVariableRefused));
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
fn a_step_that_sets_a_control_variable_is_refused_also_with_its_entry() {
    for name in ["TUMULT_CONTROL_EVENT", "TUMULT_CONTROL_ACTIVITY"] {
        let step = process(
            "sh",
            &["-c", "echo $TUMULT_CONTROL_EVENT"],
            &[("MODE", "fast"), (name, "before_activity")],
        );
        let entry = AllowedStep::exactly(&step).unwrap();
        let policy = ToolPolicy {
            file: PolicyFile {
                allow_steps: vec![entry.clone()],
                ..PolicyFile::default()
            },
            source: None,
            seat: Seat::Service,
            own: Vec::new(),
            function_lines: Vec::new(),
            environment: None,
        };

        assert_eq!(
            judge(&policy, &step),
            refused(Rule::ControlVariableSet),
            "{name}"
        );
        // The entry is the exact step: nothing of its environment is left out.
        assert_eq!(entry.env.len(), 2, "{entry:?}");
        assert_eq!(entry.program, "sh");
        assert_eq!(entry.arguments, ["-c", "echo $TUMULT_CONTROL_EVENT"]);
    }
    assert_eq!(AllowedStep::exactly(&script("x")), None);
}

#[test]
fn a_step_that_sets_a_variable_only_tumult_sets_is_named() {
    for name in ["TUMULT_CONTROL_EVENT", "TUMULT_CONTROL_ACTIVITY"] {
        assert!(
            sets_a_control_variable(&process("sh", &[], &[(name, "x")])),
            "{name}"
        );
    }
    assert!(!sets_a_control_variable(&process(
        "sh",
        &[],
        &[("MODE", "x")]
    )));
    assert!(!sets_a_control_variable(&script("x")));
    assert!(Rule::ControlVariableSet
        .to_string()
        .contains("TUMULT_CONTROL_EVENT"));
}

#[test]
fn the_exact_remote_entry_of_an_ssh_step_clears_it() {
    let step = native(
        "tumult-ssh",
        "execute",
        serde_json::json!({
            "host": "db-1",
            "user": "ops",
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
        seat: Seat::Service,
        own: Vec::new(),
        function_lines: Vec::new(),
        environment: None,
    };

    assert_eq!(judge(&policy, &step), by_admin("allow_remote", None));
    assert!(entry.accept_any_host_key);
    assert_eq!(entry.key_file.as_deref(), Some("/etc/tumult/id"));
    let no_command = native(
        "tumult-ssh",
        "execute",
        serde_json::json!({"host": "db-1", "user": "ops"}),
    );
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
        judge(&ToolPolicy::without_file(), &typo),
        Verdict::Cleared { admin: None }
    );
}

#[test]
fn a_native_action_is_a_tool_tumult_provides() {
    let step = native("tumult-net", "stop_proxy", serde_json::json!({}));

    assert_eq!(judge(&ToolPolicy::without_file(), &step), PROVIDED);
}

/// A native function that reads only `namespace` and its target `host`
/// with the port `port`, or reads any name when `!only_declared`.
struct Declared {
    only_declared: bool,
}

impl StepFacts for Declared {
    fn plugin_source(&self, _plugin: &str) -> Option<PluginSource> {
        Some(PluginSource::Bundled)
    }

    fn images(&self, _plugin: &str, _function: &str) -> Vec<Image> {
        Vec::new()
    }

    fn argument_names(&self, _plugin: &str, _function: &str) -> Vec<String> {
        vec!["namespace".into()]
    }

    fn targets(&self, _plugin: &str, _function: &str) -> Vec<TargetArgument> {
        vec![TargetArgument {
            name: "host".into(),
            kind: TargetKind::Host,
            default: None,
            inside_container: false,
            port: Some(PortArgument {
                name: "port".into(),
                default: None,
            }),
            absent_all: false,
        }]
    }

    fn reads_only_declared(&self, _plugin: &str, _function: &str) -> bool {
        self.only_declared
    }
}

#[test]
fn a_native_step_names_only_what_its_function_reads() {
    let policy = ToolPolicy::without_file();
    let only = Declared {
        only_declared: true,
    };
    let step = |arguments: serde_json::Value| native("tumult-lab", "act", arguments);
    let not_declared = |argument: &str| Verdict::Refused {
        rule: Rule::ArgumentNotDeclared {
            argument: argument.into(),
            function: "tumult-lab/act".into(),
        },
    };

    let every_declared_name = step(serde_json::json!({
        "namespace": "shop",
        "host": "db.lab.test",
        "port": 5432,
        CARRIES_SERVER_VALUE: true,
    }));
    assert!(!matches!(
        policy.judge(&every_declared_name, &only),
        Verdict::Refused {
            rule: Rule::ArgumentNotDeclared { .. }
        }
    ));
    assert_eq!(
        policy.judge(
            &step(serde_json::json!({"namespace": "shop", "imgae": "x"})),
            &only
        ),
        not_declared("imgae")
    );
    // The first of the names in order, whatever order the step gives.
    assert_eq!(
        policy.judge(&step(serde_json::json!({"b_name": 1, "a_name": 1})), &only),
        not_declared("a_name")
    );
    // A function that may read other names is not judged by its list.
    assert!(!matches!(
        policy.judge(
            &step(serde_json::json!({"imgae": "x"})),
            &Declared {
                only_declared: false
            }
        ),
        Verdict::Refused {
            rule: Rule::ArgumentNotDeclared { .. }
        }
    ));
}

#[test]
fn the_admin_plugin_folders_are_each_allow_plugins_entry_with_its_digest() {
    let policy = policy(&format!(
        "allow_plugins[2]:\n  - folder: /srv/a\n    tree_sha256: {}\n  - folder: /srv/b\n    \
         tree_sha256: {}\n",
        "ab".repeat(32),
        "cd".repeat(32)
    ));

    assert_eq!(
        policy.admin_plugin_folders(),
        [
            (PathBuf::from("/srv/a"), "ab".repeat(32)),
            (PathBuf::from("/srv/b"), "cd".repeat(32)),
        ]
    );
    assert_eq!(ToolPolicy::without_file().admin_plugin_folders(), []);
}

#[test]
fn a_script_plugin_runs_if_it_is_bundled_or_in_an_allowed_folder_only() {
    let own = PathBuf::from("/srv/tumult/plugins/theirs");
    let policy = policy(&format!(
        "allow_plugins[1]:\n  - folder: \"{}\"\n    tree_sha256: {}\n    added_by: anna\n",
        own.display(),
        "ab".repeat(32)
    ));
    let from = |source: PluginSource| Facts {
        source: Some(source),
        images: vec![],
    };
    let today = day("2026-12-18");

    let verdicts = [
        policy.judge_on(&script("ours"), &from(PluginSource::Bundled), today),
        policy.judge_on(
            &script("theirs"),
            &from(PluginSource::Admin(own.clone())),
            today,
        ),
        policy.judge_on(
            &script("local"),
            &from(PluginSource::Admin(PathBuf::from("./plugins/local"))),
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
        "allow_remote[2]:\n  - host: db-1.test\n    user: ops\n    command: systemctl restart postgresql\n  \
         - host: db-2.test\n    user: ops\n    command: uptime\n    key_file: /keys/id\n    accept_any_host_key: true\n",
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
        judge(&ToolPolicy::without_file(), &ssh(restart)),
        refused(Rule::RemoteNotListed)
    );
}

#[test]
fn an_ssh_entry_holds_the_user_and_the_port_and_a_step_must_match_both() {
    let ssh = |arguments: serde_json::Value| native("tumult-ssh", "execute", arguments);
    let step = ssh(serde_json::json!({"host": "db-1", "user": "ops", "command": "uptime"}));
    let entry = AllowedRemote::exactly(&step).unwrap();
    assert_eq!(
        (entry.user.as_deref(), entry.port),
        (Some("ops"), Some(22)),
        "the entry keeps the user and the port the plugin uses: {entry:?}"
    );
    let policy = ToolPolicy {
        file: PolicyFile {
            allow_remote: vec![entry],
            ..PolicyFile::default()
        },
        source: None,
        seat: Seat::Service,
        own: Vec::new(),
        function_lines: Vec::new(),
        environment: None,
    };
    let cases = [
        (
            serde_json::json!({"host": "db-1", "user": "ops", "command": "uptime"}),
            true,
        ),
        (
            serde_json::json!({"host": "db-1", "user": "ops", "port": 22, "command": "uptime"}),
            true,
        ),
        (
            serde_json::json!({"host": "db-1", "user": "root", "command": "uptime"}),
            false,
        ),
        (
            serde_json::json!({"host": "db-1", "user": "ops", "port": 2222, "command": "uptime"}),
            false,
        ),
        // The SSH tool reads the digits of a port a var fills in.
        (
            serde_json::json!({"host": "db-1", "user": "ops", "port": "22", "command": "uptime"}),
            true,
        ),
        (
            serde_json::json!({"host": "db-1", "user": "ops", "port": "22 ", "command": "uptime"}),
            false,
        ),
        (
            serde_json::json!({"host": "db-1", "command": "uptime"}),
            false,
        ),
    ];
    for (arguments, cleared) in cases {
        let verdict = judge(&policy, &ssh(arguments.clone()));
        let expected = if cleared {
            by_admin("allow_remote", None)
        } else {
            refused(Rule::RemoteNotListed)
        };
        assert_eq!(verdict, expected, "{arguments}");
    }
    let on_2222 = ssh(serde_json::json!({
        "host": "db-1", "user": "ops", "port": 2222, "command": "uptime"
    }));
    assert_eq!(AllowedRemote::exactly(&on_2222).unwrap().port, Some(2222));
}

#[test]
fn an_ssh_entry_without_a_user_clears_no_step_and_without_a_port_only_port_22() {
    let old = policy("allow_remote[1]:\n  - host: db-1\n    command: uptime\n");
    let ssh = |arguments: serde_json::Value| native("tumult-ssh", "execute", arguments);
    for user in ["ops", "root"] {
        assert_eq!(
            judge(
                &old,
                &ssh(serde_json::json!({"host": "db-1", "user": user, "command": "uptime"}))
            ),
            refused(Rule::RemoteNotListed),
            "{user}"
        );
    }
    let no_port = policy("allow_remote[1]:\n  - host: db-1\n    user: ops\n    command: uptime\n");
    assert_eq!(
        judge(
            &no_port,
            &ssh(serde_json::json!({"host": "db-1", "user": "ops", "command": "uptime"}))
        ),
        by_admin("allow_remote", None)
    );
    assert_eq!(
        judge(
            &no_port,
            &ssh(serde_json::json!({
                "host": "db-1", "user": "ops", "port": 2222, "command": "uptime"
            }))
        ),
        refused(Rule::RemoteNotListed)
    );
}

#[test]
fn only_a_known_hosts_check_needs_no_flag_in_an_ssh_entry() {
    let ssh = |policy_name: Option<&str>| {
        let mut arguments = serde_json::json!({"host": "db-1", "user": "ops", "command": "uptime"});
        if let Some(name) = policy_name {
            arguments["host_key_policy"] = serde_json::json!(name);
        }
        native("tumult-ssh", "execute", arguments)
    };
    let plain = policy("allow_remote[1]:\n  - host: db-1\n    user: ops\n    command: uptime\n");
    let first_use = policy(
        "allow_remote[1]:\n  - host: db-1\n    user: ops\n    command: uptime\n    trust_on_first_use: true\n",
    );
    let any_key = policy(
        "allow_remote[1]:\n  - host: db-1\n    user: ops\n    command: uptime\n    accept_any_host_key: true\n",
    );
    let cases = [
        (&plain, None, true),
        (&plain, Some("verify"), true),
        (&plain, Some("trust-on-first-use"), false),
        (&plain, Some("accept-any"), false),
        (&plain, Some("yolo"), false),
        (&first_use, Some("trust-on-first-use"), true),
        (&first_use, Some("accept-any"), false),
        (&any_key, Some("accept-any"), true),
        (&any_key, Some("trust-on-first-use"), false),
    ];
    for (policy, name, cleared) in cases {
        let expected = if cleared {
            by_admin("allow_remote", None)
        } else {
            refused(Rule::RemoteNotListed)
        };
        assert_eq!(
            judge(policy, &ssh(name)),
            expected,
            "{name:?} {:?}",
            policy.file()
        );
    }
    let entry = AllowedRemote::exactly(&ssh(Some("trust-on-first-use"))).unwrap();
    assert!(
        entry.trust_on_first_use && !entry.accept_any_host_key,
        "{entry:?}"
    );
}

#[test]
fn an_image_runs_if_it_is_a_default_of_tumult_or_listed() {
    // On the CLI: a service judges the namespace of the step first.
    let policy = ToolPolicy {
        seat: Seat::Cli,
        ..policy("images[1]: registry.test/stress@sha256:00\n")
    };
    let starting = |name: &str, default: bool| Facts {
        source: None,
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
    let policy =
        policy("allow_remote[1]:\n  - host: db-1.test\n    user: ops\n    command: uptime\n");
    let step = native(
        "tumult-ssh",
        "execute",
        serde_json::json!({"host": "db-1.test", "user": "ops", "command": "uptime"}),
    );
    let starting = Facts {
        source: None,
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
    let policy = ToolPolicy::without_file();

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
fn a_plugin_folder_that_is_not_absolute_is_refused_with_its_line() {
    let text = format!(
        "allow_plugins[2]:\n  - folder: /srv/a\n    tree_sha256: {0}\n  - folder: plugins/b\n    \
         tree_sha256: {0}\n",
        "ab".repeat(32)
    );

    let error = PolicyFile::from_bytes(text.as_bytes()).unwrap_err();

    assert_eq!(
        error,
        "line 4: the plugin folder plugins/b is not an absolute path; allow_plugins names each \
         folder from the root"
    );
}

#[test]
fn a_policy_file_keeps_its_http_hosts_and_secret_sources() {
    let file =
        PolicyFile::from_bytes(b"http_hosts[1]: \"*.lab.test\"\nsecret_sources[1]: /run/secrets\n")
            .unwrap();

    assert_eq!(file.http_hosts, ["*.lab.test"]);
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
            user: Some("ops".into()),
            port: Some(2222),
            command: "uptime".into(),
            key_file: None,
            accept_any_host_key: true,
            trust_on_first_use: true,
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

    let found = ToolPolicy::load_first(&[missing.clone(), own.clone()]).unwrap();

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
    let first = ToolPolicy::load_first(&[system.clone(), own]).unwrap();
    assert_eq!(first.path(), Some(system.as_path()));
    let none = ToolPolicy::load_first(&[missing]).unwrap();
    assert_eq!((none.path(), none.digest()), (None, None));
}

#[cfg(unix)]
#[test]
fn a_policy_file_that_others_may_write_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    for mode in [0o620, 0o602] {
        let path = dir.path().join(format!("tools-{mode:o}.toon"));
        write_policy(&path, TOUCH, mode);

        let error = ToolPolicy::load_first(&[path]).unwrap_err();

        assert!(
            matches!(error, PolicyError::WritableByOthers { .. }),
            "{error}"
        );
    }
}

#[cfg(unix)]
#[test]
fn a_policy_file_in_a_folder_others_may_write_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    // A sticky folder, such as the temp folder of the system, is no place
    // for a policy file either.
    for mode in [0o770, 0o707, 0o1777] {
        let folder = dir.path().join(format!("etc-{mode:o}"));
        let path = folder.join("tools.toon");
        write_policy(&path, TOUCH, 0o600);
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode)).unwrap();

        let error = ToolPolicy::load_first(&[path]).unwrap_err();

        assert!(
            matches!(error, PolicyError::FolderWritableByOthers { .. }),
            "{mode:o}: {error}"
        );
        assert!(!error.to_string().contains("allow_steps"), "{error}");
    }
}

#[cfg(unix)]
#[test]
fn a_policy_file_of_another_user_than_root_or_the_reader_is_refused() {
    assert!(file::owner_may_hold(0, 1000));
    assert!(file::owner_may_hold(1000, 1000));
    assert!(!file::owner_may_hold(1001, 1000));
    assert!(file::owner_may_hold(0, 0));
    assert!(!file::owner_may_hold(1000, 0));
    // The folder of the file: no one but its owner may write it.
    assert!(file::folder_mode_may_hold(0o755, true));
    assert!(file::folder_mode_may_hold(0o700, true));
    assert!(!file::folder_mode_may_hold(0o775, true));
    assert!(!file::folder_mode_may_hold(0o757, true));
    assert!(!file::folder_mode_may_hold(0o1777, true));
    // A folder higher up may be sticky: others can not move what is not
    // theirs out of it.
    assert!(file::folder_mode_may_hold(0o755, false));
    assert!(file::folder_mode_may_hold(0o1777, false));
    assert!(!file::folder_mode_may_hold(0o777, false));
    assert!(!file::folder_mode_may_hold(0o775, false));
}

/// Each folder from the file up to the root belongs to root or to the
/// user that reads the file.
#[cfg(unix)]
#[test]
fn a_policy_file_in_a_folder_of_another_user_is_refused_at_any_level() {
    use std::os::unix::fs::MetadataExt as _;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("etc/tumult/tools.toon");
    write_policy(&path, TOUCH, 0o600);
    let mine = std::fs::metadata(dir.path()).unwrap().uid();
    if mine == 0 {
        return; // run as root: every folder is root's
    }

    assert_eq!(
        file::guard_folders(&path, mine, file::Missing::Skip),
        Ok(())
    );
    let error = file::guard_folders(&path, mine + 1, file::Missing::Skip).unwrap_err();

    assert_eq!(
        error,
        PolicyError::FolderNotOwned {
            path: path.parent().unwrap().to_path_buf()
        }
    );
}

/// A folder higher up that others may write is refused, as the folder of
/// the file is; a sticky one higher up is not.
#[cfg(unix)]
#[test]
fn a_policy_file_below_a_folder_others_may_write_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    for (mode, refused) in [(0o777, true), (0o1777, false)] {
        let open = dir.path().join(format!("open-{mode:o}"));
        let path = open.join("own/tools.toon");
        write_policy(&path, TOUCH, 0o600);
        std::fs::set_permissions(&open, std::fs::Permissions::from_mode(mode)).unwrap();

        let loaded = ToolPolicy::load_first(&[path]);

        if refused {
            assert_eq!(
                loaded.unwrap_err(),
                PolicyError::FolderWritableByOthers { path: open.clone() }
            );
        } else {
            assert!(loaded.is_ok(), "{mode:o}: {loaded:?}");
        }
    }
}

/// A FIFO at the path of the policy file does not hold the start: it is
/// not a file, and opening it does not wait for a writer.
#[cfg(unix)]
#[test]
fn a_fifo_at_the_policy_path_is_refused_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tools.toon");
    let name = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
    // SAFETY: `name` is a valid C string that lives across the call.
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
    let link = dir.path().join("link.toon");
    std::os::unix::fs::symlink(&path, &link).unwrap();

    for at in [path, link] {
        let (sender, receiver) = std::sync::mpsc::channel();
        let looked_at = at.clone();
        std::thread::spawn(move || {
            let _ = sender.send(ToolPolicy::load_first(&[looked_at]));
        });
        let loaded = receiver
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("the load returns within five seconds");
        assert_eq!(
            loaded.unwrap_err(),
            PolicyError::NotAFile { path: at.clone() },
            "{}",
            at.display()
        );
    }
}

#[cfg(unix)]
#[test]
fn a_link_to_a_policy_file_is_judged_by_its_target() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let good = dir.path().join("good/tools.toon");
    write_policy(&good, TOUCH, 0o600);
    let open_folder = dir.path().join("open");
    let bad = open_folder.join("tools.toon");
    write_policy(&bad, TOUCH, 0o600);
    std::fs::set_permissions(&open_folder, std::fs::Permissions::from_mode(0o777)).unwrap();
    let links = dir.path().join("links");
    std::fs::create_dir(&links).unwrap();
    let to_good = links.join("good.toon");
    let to_bad = links.join("bad.toon");
    std::os::unix::fs::symlink(&good, &to_good).unwrap();
    std::os::unix::fs::symlink(&bad, &to_bad).unwrap();

    let taken = ToolPolicy::load_first(std::slice::from_ref(&to_good)).unwrap();
    let error = ToolPolicy::load_first(&[to_bad]).unwrap_err();

    assert_eq!(
        taken.digest(),
        Some(file::sha256_hex(TOUCH.as_bytes()).as_str())
    );
    assert!(
        matches!(error, PolicyError::FolderWritableByOthers { .. }),
        "{error}"
    );
    let writable = dir.path().join("good/writable.toon");
    write_policy(&writable, TOUCH, 0o666);
    let to_writable = links.join("writable.toon");
    std::os::unix::fs::symlink(&writable, &to_writable).unwrap();
    assert!(matches!(
        ToolPolicy::load_first(&[to_writable]).unwrap_err(),
        PolicyError::WritableByOthers { .. }
    ));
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

    let error = ToolPolicy::load_first(&[folder]).unwrap_err();

    // A folder opens, but it is not a file.
    assert!(matches!(error, PolicyError::NotAFile { .. }), "{error}");
}

#[test]
fn a_policy_file_that_does_not_parse_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tools.toon");
    write_policy(&path, "allow_everything: true\n", 0o600);

    let error = ToolPolicy::load_first(&[path]).unwrap_err();

    assert!(matches!(error, PolicyError::Invalid { .. }), "{error}");
}

#[test]
fn a_policy_file_the_operator_names_must_exist_also_beside_a_system_file() {
    let dir = tempfile::tempdir().unwrap();
    let system = dir.path().join("etc/tools.toon");
    write_policy(&system, "", 0o600);
    let mut env = tumult_test_utils::EnvGuard::lock();
    env.set(TEST_SYSTEM_POLICY_VARIABLE, &system);
    let named = dir.path().join("tools.toon");
    let reader = Reader::Service {
        operator: Some(named.clone()),
    };

    let error = reader.candidates().unwrap_err();
    let load = ToolPolicy::load(&reader).unwrap_err();

    assert!(matches!(error, PolicyError::Missing(_)), "{error}");
    assert!(matches!(load, PolicyError::Missing(_)), "{load}");
}

#[test]
fn a_named_policy_file_beside_the_system_file_refuses_the_start_and_names_both() {
    let dir = tempfile::tempdir().unwrap();
    let system = dir.path().join("etc/tools.toon");
    write_policy(&system, "", 0o600);
    let named = dir.path().join("srv/tools.toon");
    write_policy(&named, TOUCH, 0o600);
    let mut env = tumult_test_utils::EnvGuard::lock();
    env.set(TEST_SYSTEM_POLICY_VARIABLE, &system);
    let reader = Reader::Service {
        operator: Some(named.clone()),
    };

    let error = reader.candidates().unwrap_err();
    let load = ToolPolicy::load(&reader).unwrap_err();

    let both = PolicyError::Shadowed {
        system: system.clone(),
        other: named.clone(),
    };
    assert_eq!(error, both);
    assert_eq!(load, both);
    let said = error.to_string();
    assert!(said.contains(&system.display().to_string()), "{said}");
    assert!(said.contains(&named.display().to_string()), "{said}");
    assert!(
        said.contains(&format!("Only {} rules", system.display())),
        "{said}"
    );
    assert!(
        said.contains(&format!("and stop naming {}", named.display())),
        "{said}"
    );
}

#[test]
fn naming_the_system_file_itself_is_the_system_file() {
    let dir = tempfile::tempdir().unwrap();
    let system = dir.path().join("etc/tools.toon");
    write_policy(&system, TOUCH, 0o600);
    let mut env = tumult_test_utils::EnvGuard::lock();
    env.set(TEST_SYSTEM_POLICY_VARIABLE, &system);
    let through = dir.path().join("etc/../etc/tools.toon");

    for operator in [system.clone(), through] {
        let reader = Reader::Service {
            operator: Some(operator),
        };
        let policy = ToolPolicy::load(&reader).unwrap();
        assert_eq!(policy.path(), Some(system.as_path()));
        assert_eq!(reader.candidates().unwrap(), std::slice::from_ref(&system));
    }
}

#[test]
fn a_path_is_the_system_file_only_when_it_leads_to_it() {
    let dir = tempfile::tempdir().unwrap();
    let system = dir.path().join("etc/tools.toon");
    write_policy(&system, TOUCH, 0o600);
    let through = dir.path().join("etc/../etc/tools.toon");
    let other = dir.path().join("srv/tools.toon");
    write_policy(&other, TOUCH, 0o600);
    let mut env = tumult_test_utils::EnvGuard::lock();
    env.remove(TEST_SYSTEM_POLICY_VARIABLE);
    assert!(!is_the_system_file(&system), "no system file");

    env.set(TEST_SYSTEM_POLICY_VARIABLE, &system);

    assert!(is_the_system_file(&system));
    assert!(is_the_system_file(&through));
    assert!(!is_the_system_file(&other));
}

#[test]
fn the_cli_refuses_a_policy_file_in_its_home_beside_the_system_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut env = tumult_test_utils::EnvGuard::lock();
    env.set("HOME", dir.path());
    let system = dir.path().join("etc/tools.toon");
    env.set(TEST_SYSTEM_POLICY_VARIABLE, &system);
    let own = dir.path().join(".tumult").join(POLICY_FILE_NAME);
    write_policy(&own, TOUCH, 0o600);
    assert_eq!(
        ToolPolicy::load(&Reader::Cli).unwrap().path(),
        Some(own.as_path())
    );

    write_policy(&system, "", 0o600);
    let error = ToolPolicy::load(&Reader::Cli).unwrap_err();

    assert_eq!(
        error,
        PolicyError::ShadowedHome {
            system: system.clone(),
            other: own.clone()
        }
    );
    let said = error.to_string();
    assert!(
        said.contains(&format!("Only {} rules", system.display())),
        "{said}"
    );
    assert!(
        said.contains(&format!("then remove {} or move it away", own.display())),
        "{said}"
    );
    assert!(!said.contains("stop naming"), "{said}");
}

#[test]
fn a_system_path_that_is_a_folder_is_an_error_of_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let mut env = tumult_test_utils::EnvGuard::lock();
    env.set("HOME", dir.path());
    let system = dir.path().join("etc/tools.toon");
    std::fs::create_dir_all(&system).unwrap();
    env.set(TEST_SYSTEM_POLICY_VARIABLE, &system);
    let own = dir.path().join(".tumult").join(POLICY_FILE_NAME);
    write_policy(&own, TOUCH, 0o600);
    let named = dir.path().join("srv/tools.toon");
    write_policy(&named, TOUCH, 0o600);
    let not_a_file = PolicyError::NotAFile {
        path: system.clone(),
    };

    for reader in [
        Reader::Cli,
        Reader::Service {
            operator: Some(named.clone()),
        },
        Reader::Service { operator: None },
    ] {
        assert_eq!(reader.candidates(), Err(not_a_file.clone()), "{reader:?}");
        assert_eq!(ToolPolicy::load(&reader).unwrap_err(), not_a_file);
    }
    assert_eq!(
        not_a_file.for_a_caller(),
        "the system tool policy file is not a regular file"
    );
}

#[test]
fn the_log_learns_the_rule_and_the_line_and_no_word_of_the_file() {
    let path = PathBuf::from("/srv/place/tools.toon");
    let invalid = PolicyError::Invalid {
        path: path.clone(),
        reason: "line 7: the service_functions entry \"secret-value/x\" names no function".into(),
    };
    let field = PolicyError::Invalid {
        path: path.clone(),
        reason: "unknown field `secret-value`".into(),
    };
    let unreadable = PolicyError::Unreadable {
        path,
        reason: "Permission denied (os error 13)".into(),
    };

    assert_eq!(
        invalid.for_the_log(),
        "the tool policy file the operator names is not valid at line 7"
    );
    assert_eq!(
        field.for_the_log(),
        "the tool policy file the operator names is not valid"
    );
    assert_eq!(
        unreadable.for_the_log(),
        "the tool policy file the operator names can not be read: Permission denied (os error \
         13)"
    );
}

#[test]
fn the_cli_reads_the_system_file_then_the_file_in_its_home() {
    let dir = tempfile::tempdir().unwrap();
    let mut env = tumult_test_utils::EnvGuard::lock();
    env.set("HOME", dir.path());
    let system = dir.path().join("etc/tools.toon");
    env.set(TEST_SYSTEM_POLICY_VARIABLE, &system);

    let candidates = Reader::Cli.candidates().unwrap();

    assert_eq!(
        candidates,
        [
            system.clone(),
            dir.path().join(".tumult").join(POLICY_FILE_NAME)
        ]
    );
    assert_eq!(
        Reader::Service { operator: None }.candidates().unwrap(),
        [system]
    );
}

#[test]
fn a_test_reads_no_system_file_unless_it_names_one() {
    let mut env = tumult_test_utils::EnvGuard::lock();
    env.remove(TEST_SYSTEM_POLICY_VARIABLE);

    assert_eq!(
        Reader::Service { operator: None }.candidates().unwrap(),
        Vec::<PathBuf>::new()
    );
    assert_eq!(SYSTEM_POLICY, "/etc/tumult/tools.toon");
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
        assert!(text.contains(" Tumult "), "{text}");
        assert!(text.starts_with("the step "), "{text}");
    }
    assert_eq!(
        AdminEntry {
            list: "allow_steps",
            added_by: Some("anna".into())
        }
        .to_string(),
        "an allow_steps entry of the tool policy, added by anna"
    );
    let service = AdminEntry {
        list: "service_functions",
        added_by: None,
    };
    assert_eq!(
        service.to_string(),
        "a service_functions entry of the tool policy"
    );
}

/// A plugin of Tumult that a step names with the wrong type is refused by
/// this rule too, so the words may not say that Tumult does not have it.
#[test]
fn a_plugin_that_is_no_script_plugin_is_told_as_one() {
    let text = Rule::PluginNotProvided.to_string();
    assert!(
        text.starts_with("the step uses a script plugin that is not a part of Tumult"),
        "{text}"
    );
}

#[test]
fn a_policy_path_that_can_not_be_looked_at_refuses_the_run() {
    let dir = tempfile::tempdir().unwrap();
    let not_a_folder = dir.path().join("a-file");
    std::fs::write(&not_a_folder, "").unwrap();

    let error = ToolPolicy::load_first(&[not_a_folder.join("tools.toon")]).unwrap_err();

    assert!(matches!(error, PolicyError::Unreadable { .. }), "{error}");
}

/// The bytes of a policy file, read with every check of the loader; none
/// when there is no file.
#[cfg(unix)]
#[test]
fn the_bytes_of_a_policy_file_are_read_with_the_checks_of_the_loader() {
    let dir = tempfile::tempdir().unwrap();
    let good = dir.path().join("good/tools.toon");
    write_policy(&good, TOUCH, 0o600);
    let open = dir.path().join("open/tools.toon");
    write_policy(&open, TOUCH, 0o666);

    assert_eq!(
        read_policy_bytes(&good),
        Ok(Some(TOUCH.as_bytes().to_vec()))
    );
    assert_eq!(read_policy_bytes(&dir.path().join("none.toon")), Ok(None));
    assert_eq!(
        read_policy_bytes(&open),
        Err(PolicyError::WritableByOthers { path: open.clone() })
    );
}

/// A place whose folders are not there yet is judged by the folders that
/// are; a folder that can not be looked at is refused.
#[cfg(unix)]
#[test]
fn a_place_is_judged_by_the_folders_that_are_there() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a-file"), "").unwrap();

    assert_eq!(
        guard_place(&dir.path().join("new/folders/tools.toon")),
        Ok(())
    );
    assert!(matches!(
        guard_place(&dir.path().join("a-file/below/tools.toon")),
        Err(PolicyError::Unreadable { .. })
    ));
}

/// A script or native step may not pass the arguments Tumult gives a
/// control: they become the same variables in the script.
#[test]
fn a_step_that_passes_the_arguments_of_a_control_is_refused() {
    let policy = ToolPolicy {
        file: PolicyFile::default(),
        source: None,
        seat: Seat::Service,
        own: Vec::new(),
        function_lines: Vec::new(),
        environment: None,
    };
    // A script gets each argument in upper case: any case is the name.
    for name in [
        "control_event",
        "control_activity",
        "Control_Event",
        "CONTROL_ACTIVITY",
        "control_act\u{131}vity",
    ] {
        let arguments: HashMap<String, serde_json::Value> =
            HashMap::from([(name.to_string(), serde_json::json!("before_experiment"))]);
        let steps = [
            Provider::Script {
                plugin: "hooks".into(),
                function: "notify".into(),
                arguments: arguments.clone(),
                timeout_s: None,
            },
            Provider::Native {
                plugin: "tumult-http".into(),
                function: "get".into(),
                arguments: arguments.clone(),
            },
            Provider::Native {
                plugin: "tumult-ssh".into(),
                function: "execute".into(),
                arguments,
            },
        ];
        for step in steps {
            assert_eq!(
                judge(&policy, &step),
                refused(Rule::ControlVariableSet),
                "{name}: {step:?}"
            );
            assert!(sets_a_control_variable(&step), "{name}: {step:?}");
        }
    }
}

/// What is at the path is judged before it is opened: a socket, which no
/// open can read, is not a file.
#[cfg(unix)]
#[test]
fn a_socket_at_the_policy_path_is_not_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tools.toon");
    let _socket = std::os::unix::net::UnixListener::bind(&path).unwrap();

    assert_eq!(
        ToolPolicy::load_first(std::slice::from_ref(&path)).unwrap_err(),
        PolicyError::NotAFile { path }
    );
}

/// Reading, a folder on the way that is not there is an error; placing a
/// new file, it is left out.
#[cfg(unix)]
#[test]
fn a_missing_folder_is_an_error_to_read_and_no_error_to_place() {
    use std::os::unix::fs::MetadataExt as _;
    let dir = tempfile::tempdir().unwrap();
    let reader = std::fs::metadata(dir.path()).unwrap().uid();
    let path = dir.path().join("gone/tools.toon");

    assert_eq!(
        file::guard_folders(&path, reader, file::Missing::Skip),
        Ok(())
    );
    assert!(matches!(
        file::guard_folders(&path, reader, file::Missing::Refuse),
        Err(PolicyError::Unreadable { .. })
    ));
}

/// The open file is the file at the path: same device, same inode.
#[cfg(unix)]
#[test]
fn the_open_file_is_compared_with_the_file_at_the_path() {
    let dir = tempfile::tempdir().unwrap();
    let one = dir.path().join("one.toon");
    let two = dir.path().join("two.toon");
    std::fs::write(&one, "").unwrap();
    std::fs::write(&two, "").unwrap();
    let open = std::fs::File::open(&one).unwrap().metadata().unwrap();

    assert!(file::same_file(&open, &std::fs::metadata(&one).unwrap()));
    assert!(!file::same_file(&open, &std::fs::metadata(&two).unwrap()));
}

/// A file that never stands still is refused after ten reads, and one that
/// stands still at the tenth is taken.
#[test]
fn a_policy_that_never_stands_still_is_refused() {
    let read = |stands_at: usize| {
        let mut reads = 0;
        let found = file::read_until_it_stands(std::path::Path::new("tools.toon"), || {
            reads += 1;
            Ok(if reads == stands_at {
                file::Found::Bytes(vec![1])
            } else {
                file::Found::Replaced
            })
        });
        (reads, found)
    };
    let (reads, refused) = read(11);
    assert_eq!(reads, 10);
    assert!(
        matches!(&refused, Err(PolicyError::Unreadable { reason, .. })
            if reason == "the file changed while it was read"),
        "{refused:?}"
    );
    assert_eq!(read(10).1.unwrap(), Some(vec![1]));
}

/// An admin who runs `tumult tools allow-step` puts a new file in the place
/// of the old one. A run that starts at that moment reads one of the two.
#[cfg(unix)]
#[test]
fn a_policy_that_is_replaced_while_it_is_read_is_read_again() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tools.toon");
    let next = dir.path().join("next");
    let put = || {
        write_policy(&next, TOUCH, 0o600);
        std::fs::rename(&next, &path).unwrap();
    };
    put();
    let refused = std::thread::scope(|scope| {
        let admin = scope.spawn(|| {
            for _ in 0..1_000 {
                put();
                // sleep: the time between two commands of an admin, cut short
                std::thread::sleep(std::time::Duration::from_micros(300));
            }
        });
        let mut refused = Vec::new();
        while !admin.is_finished() {
            refused.extend(file::read_policy_bytes(&path).err());
        }
        refused
    });
    assert!(refused.is_empty(), "{}: {:?}", refused.len(), refused[0]);
}

/// The policy file is opened without waiting: the open file keeps the
/// flag, so a FIFO put at the path after the check does not hold the start.
#[cfg(unix)]
#[test]
fn the_policy_file_is_opened_without_waiting() {
    use std::os::fd::AsRawFd as _;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tools.toon");
    std::fs::write(&path, "").unwrap();

    let file = file::open_without_waiting(&path).unwrap();

    // SAFETY: F_GETFL on an open descriptor reads its flags only.
    let flags = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETFL) };
    assert_ne!(flags & libc::O_NONBLOCK, 0, "{flags:o}");
}

/// A link that takes the place of the policy file after its path was looked
/// up is not followed. The path is looked up again, and the link is judged
/// with the file and the folder it leads to.
#[cfg(unix)]
#[test]
fn a_link_put_at_the_looked_up_path_is_not_followed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tools.toon");
    let elsewhere = dir.path().join("elsewhere.toon");
    write_policy(&path, TOUCH, 0o600);
    write_policy(&elsewhere, TOUCH, 0o600);
    let target = std::fs::canonicalize(&path).unwrap();
    let stands = file::read_looked_up(&path, &target).unwrap();
    std::fs::remove_file(&path).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &path).unwrap();

    let moved = file::read_looked_up(&path, &target).unwrap();
    let again = file::read_policy_bytes(&path).unwrap();

    assert!(matches!(stands, file::Found::Bytes(_)));
    assert!(matches!(moved, file::Found::Replaced));
    assert_eq!(again, Some(std::fs::read(&elsewhere).unwrap()));
}

/// Only a link is looked up again: a file the reader may not open is refused
/// at once, with that reason.
#[cfg(unix)]
#[test]
fn a_policy_the_reader_may_not_open_is_refused_with_the_reason() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tools.toon");
    write_policy(&path, TOUCH, 0o000);
    if std::fs::File::open(&path).is_ok() {
        return; // root opens every file
    }

    let refused = file::read_policy_bytes(&path);

    assert!(
        matches!(&refused, Err(PolicyError::Unreadable { reason, .. })
            if reason.contains("denied")),
        "{refused:?}"
    );
}

/// A journal of 3.1.2 records each plugin its run used. A record of an
/// older journal, with no plugin, reads as before, and a run with no
/// policy file records its plugins with no digest of a file.
#[test]
fn a_record_keeps_the_plugins_of_its_run_and_an_older_record_still_reads() {
    let older: ToolPolicyRecord =
        toon_format::decode_default(&format!("digest: {}\n", "ab".repeat(32))).unwrap();
    let plugins_only = ToolPolicyRecord {
        plugins: vec![PluginRecord {
            name: "tumult-stress".into(),
            origin: "bundled".into(),
            tree_sha256: "cd".repeat(32),
        }],
        ..ToolPolicyRecord::default()
    };

    let text = crate::toon::write(&plugins_only).unwrap();
    let again: ToolPolicyRecord = toon_format::decode_default(&text).unwrap();

    assert_eq!(older.digest, "ab".repeat(32));
    assert!(older.plugins.is_empty());
    assert!(!text.contains("digest"), "{text}");
    assert_eq!(again, plugins_only);
}

#[test]
fn the_policy_gives_the_step_env_and_the_step_path_it_lists() {
    let listed = policy("step_env[2]: KUBECONFIG,AWS_PROFILE\nstep_path[1]: /opt/tools/bin\n");
    let empty = ToolPolicy::without_file();

    assert_eq!(listed.step_env(), ["KUBECONFIG", "AWS_PROFILE"]);
    assert_eq!(listed.step_path(), [PathBuf::from("/opt/tools/bin")]);
    assert!(empty.step_env().is_empty());
    assert!(empty.step_path().is_empty());
}

#[test]
fn a_step_path_folder_must_be_named_from_the_root() {
    let error = PolicyFile::from_bytes(b"step_path[1]: tools/bin\n").unwrap_err();

    assert!(error.contains("step_path"), "{error}");
}

#[test]
fn the_record_names_the_variables_or_the_files_a_run_read() {
    let variables = HostRead {
        variables: vec!["ZONE".into()],
        files: vec![],
    };
    let files = HostRead {
        variables: vec![],
        files: vec!["/run/secrets/token".into()],
    };

    let with_variables = ToolPolicyRecord::with_host_read(None, &variables).unwrap();
    let with_files = ToolPolicyRecord::with_host_read(None, &files).unwrap();

    assert_eq!(with_variables.host_variables, ["ZONE"]);
    assert!(with_variables.secret_files.is_empty());
    assert_eq!(with_files.secret_files, ["/run/secrets/token"]);
    assert!(with_files.host_variables.is_empty());
    assert_eq!(
        ToolPolicyRecord::with_host_read(None, &HostRead::default()),
        None
    );
}

#[test]
fn a_listed_name_is_the_exact_name_of_a_variable() {
    for name in ["ZONE", "_ZONE", "Z_1", "z"] {
        assert!(is_a_variable_name(name), "{name}");
    }
    for name in ["", "1ZONE", "ZO-NE", "ZONE*", "ZO NE"] {
        assert!(!is_a_variable_name(name), "{name}");
    }
}

#[test]
fn a_step_of_a_service_sets_no_setting_of_the_operator_even_under_its_entry() {
    for name in [
        "TUMULT_FILES_DIR",
        "TUMULT_RUN_DIR",
        "TUMULT_K6_BINARY",
        "tumult_config_zone",
        "TUMULT_SECRET_TOKEN",
    ] {
        let text = format!(
            "allow_steps[1]:\n  - program: sh\n    arguments[0]:\n    env:\n      {name}: x\n"
        );
        let step = process("sh", &[], &[(name, "x")]);
        let on_a_service = policy(&text);
        let on_the_cli = policy(&text).on_seat(Seat::Cli);

        assert_eq!(
            judge(&on_a_service, &step),
            refused(Rule::ServiceStepVariableRefused),
            "{name}"
        );
        assert_eq!(
            judge(&on_the_cli, &step),
            by_admin("allow_steps", None),
            "{name}"
        );
    }
    let kafka = policy(
        "allow_steps[1]:\n  - program: sh\n    arguments[0]:\n    env:\n      \
         TUMULT_KAFKA_BOOTSTRAP: broker-1:9092\n",
    );
    assert_eq!(
        judge(
            &kafka,
            &process("sh", &[], &[("TUMULT_KAFKA_BOOTSTRAP", "broker-1:9092")])
        ),
        by_admin("allow_steps", None)
    );
}

#[test]
fn a_script_step_of_a_service_names_no_setting_of_the_operator_by_an_argument() {
    let mut step = script("tumult-loadtest");
    if let Provider::Script { arguments, .. } = &mut step {
        arguments.insert("files_dir".into(), "/tmp".into());
    }

    let bundled = Facts {
        source: Some(PluginSource::Bundled),
        ..Facts::default()
    };
    let judge = |policy: ToolPolicy| policy.judge_on(&step, &bundled, day("2026-12-18"));

    assert_eq!(
        judge(ToolPolicy::without_file()),
        refused(Rule::ServiceStepVariableRefused)
    );
    assert_eq!(
        judge(ToolPolicy::without_file().on_seat(Seat::Cli)),
        PROVIDED
    );
    let mut kept = script("tumult-loadtest");
    if let Provider::Script { arguments, .. } = &mut kept {
        arguments.insert("k6_out".into(), "summary.json".into());
    }
    assert_eq!(
        ToolPolicy::without_file().judge_on(&kept, &bundled, day("2026-12-18")),
        PROVIDED,
        "a file of a step stays in the folder of the files"
    );
}
fn run_tool(extra: serde_json::Value) -> Provider {
    let mut arguments = serde_json::json!({
        "host": "db-1", "user": "ops", "plugin": "tumult-process",
        "function": "process-exists", "arguments": {"name": "nginx"}
    });
    if let serde_json::Value::Object(extra) = extra {
        arguments.as_object_mut().unwrap().extend(extra);
    }
    native("tumult-ssh", "run_tool", arguments)
}

fn judge_bundled(policy: &ToolPolicy, provider: &Provider) -> Verdict {
    let facts = Facts {
        source: Some(PluginSource::Bundled),
        ..Facts::default()
    };
    policy.judge_on(provider, &facts, day("2026-12-18"))
}

#[test]
fn a_bundled_tool_over_ssh_needs_no_entry_for_its_command() {
    let empty = policy("").on_seat(Seat::Cli);

    assert_eq!(
        judge_bundled(&empty, &run_tool(serde_json::json!({}))),
        Verdict::Cleared { admin: None }
    );
    assert_eq!(
        judge_bundled(
            &empty,
            &run_tool(serde_json::json!({"host_key_policy": "verify"}))
        ),
        Verdict::Cleared { admin: None }
    );
    assert_eq!(
        judge(&empty, &run_tool(serde_json::json!({}))),
        refused(Rule::PluginNotProvided)
    );
    assert_eq!(
        judge_bundled(&empty, &run_tool(serde_json::json!({"user": 7}))),
        refused(Rule::RemoteNotListed)
    );
}

#[test]
fn a_bundled_tool_over_ssh_with_a_key_file_or_another_key_check_needs_an_entry_for_the_host() {
    let entry = policy(
        "allow_remote[1]:\n  - host: db-1\n    user: ops\n    command: uptime\n    key_file: /k\n    trust_on_first_use: true\n",
    )
    .on_seat(Seat::Cli);
    let empty = policy("").on_seat(Seat::Cli);
    let cases = [
        (serde_json::json!({"key_file": "/k"}), true),
        (
            serde_json::json!({"host_key_policy": "trust-on-first-use"}),
            false,
        ),
        (
            serde_json::json!({"key_file": "/k", "host_key_policy": "trust-on-first-use"}),
            true,
        ),
        (
            serde_json::json!({"key_file": "/k", "host_key_policy": "accept-any"}),
            false,
        ),
        (
            serde_json::json!({"key_file": "/other", "host_key_policy": "trust-on-first-use"}),
            false,
        ),
        (
            serde_json::json!({"key_file": "/k", "host_key_policy": "trust-on-first-use", "host": "db-2"}),
            false,
        ),
        (
            serde_json::json!({"key_file": "/k", "host_key_policy": "trust-on-first-use", "port": 2222}),
            false,
        ),
        (
            serde_json::json!({"key_file": "/k", "host_key_policy": "trust-on-first-use", "port": "22"}),
            true,
        ),
        (
            serde_json::json!({"key_file": "/k", "host_key_policy": "trust-on-first-use", "port": "2222"}),
            false,
        ),
        (
            serde_json::json!({"key_file": "/k", "host_key_policy": "trust-on-first-use", "port": "22x"}),
            false,
        ),
        (
            serde_json::json!({"key_file": "/k", "host_key_policy": "trust-on-first-use", "port": "+22"}),
            false,
        ),
    ];
    for (extra, cleared) in cases {
        let step = run_tool(extra.clone());
        let expected = if cleared {
            by_admin("allow_remote", None)
        } else {
            refused(Rule::RemoteNotListed)
        };
        assert_eq!(judge_bundled(&entry, &step), expected, "{extra}");
        assert_eq!(
            judge_bundled(&empty, &step),
            refused(Rule::RemoteNotListed),
            "{extra}"
        );
    }
}

#[test]
fn the_exact_entry_of_a_bundled_tool_over_ssh_names_its_host_and_the_tool() {
    let entry = AllowedRemote::exactly(&run_tool(serde_json::json!({"port": 2222}))).unwrap();

    assert_eq!(entry.host, "db-1");
    assert_eq!(entry.port, Some(2222));
    assert_eq!(entry.command, "run_tool");
    assert!(
        AllowedRemote::exactly(&native("tumult-ssh", "other", serde_json::json!({}))).is_none()
    );
}

#[test]
fn on_a_service_each_ssh_step_needs_an_entry_for_its_host_user_and_port() {
    let empty = policy("");
    let host = policy(
        "allow_remote[1]:\n  - host: db-1\n    user: ops\n    port: 22\n    command: run_tool\n",
    );
    let step = run_tool(serde_json::json!({}));

    assert_eq!(
        judge_bundled(&empty, &step),
        refused(Rule::RemoteHostNotListed)
    );
    assert_eq!(judge_bundled(&host, &step), by_admin("allow_remote", None));
    for other in [
        serde_json::json!({"host": "db-2"}),
        serde_json::json!({"user": "root"}),
        serde_json::json!({"port": 2222}),
    ] {
        assert_eq!(
            judge_bundled(&host, &run_tool(other.clone())),
            refused(Rule::RemoteHostNotListed),
            "{other}"
        );
    }
    assert_eq!(
        judge_bundled(&empty.clone().on_seat(Seat::Cli), &step),
        Verdict::Cleared { admin: None }
    );
    let written = AllowedRemote::exactly(&step).unwrap();
    let from_the_cli = ToolPolicy {
        file: PolicyFile {
            allow_remote: vec![written],
            ..PolicyFile::default()
        },
        source: None,
        seat: Seat::Service,
        own: Vec::new(),
        function_lines: Vec::new(),
        environment: None,
    };
    assert_eq!(
        judge_bundled(&from_the_cli, &step),
        by_admin("allow_remote", None)
    );
}

#[test]
fn the_seat_of_a_policy_is_the_cli_only_for_the_reader_of_the_cli() {
    assert_eq!(ToolPolicy::without_file().seat(), Seat::Service);
    assert_eq!(ToolPolicy::load_first(&[]).unwrap().seat(), Seat::Service);
    assert_eq!(
        ToolPolicy::without_file().on_seat(Seat::Cli).seat(),
        Seat::Cli
    );
    let dir = tempfile::tempdir().unwrap();
    let mut env = tumult_test_utils::EnvGuard::lock();
    env.set("HOME", dir.path());
    env.remove(TEST_SYSTEM_POLICY_VARIABLE);
    assert_eq!(ToolPolicy::load(&Reader::Cli).unwrap().seat(), Seat::Cli);
    let service = Reader::Service { operator: None };
    assert_eq!(ToolPolicy::load(&service).unwrap().seat(), Seat::Service);
}

#[test]
fn a_policy_put_on_a_seat_runs_the_steps_of_that_seat() {
    let policy = ToolPolicy::without_file();
    assert_eq!(policy.seat(), Seat::Service);
    assert_eq!(policy.on_seat(Seat::Cli).seat(), Seat::Cli);
}

// ── load scripts ───────────────────────────────────────────────

#[test]
fn the_folder_for_files_is_the_one_set_else_the_one_in_the_home_folder() {
    let mut env = tumult_test_utils::EnvGuard::lock();
    env.set("TUMULT_FILES_DIR", "/srv/files")
        .set("HOME", "/home/someone");
    assert_eq!(files_folder(), Some(PathBuf::from("/srv/files")));

    env.set("TUMULT_FILES_DIR", "");
    assert_eq!(
        files_folder(),
        Some(PathBuf::from("/home/someone/.tumult/files"))
    );

    env.remove("TUMULT_FILES_DIR").set("HOME", "");
    assert_eq!(files_folder(), None);
}

/// A policy of `seat` whose `load_scripts` lists `folders`.
fn listing_load_folders(seat: Seat, folders: &[&Path]) -> ToolPolicy {
    ToolPolicy {
        file: PolicyFile {
            load_scripts: folders.iter().map(|f| f.to_path_buf()).collect(),
            ..PolicyFile::default()
        },
        source: None,
        seat,
        own: Vec::new(),
        function_lines: Vec::new(),
        environment: None,
    }
}

/// A folder of the test with the mode `mode`, and a script in it.
fn script_folder(root: &Path, name: &str, mode: u32) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let folder = root.join(name);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("load.js"), "export default function () {}\n").unwrap();
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode)).unwrap();
    folder
}

/// Makes `folder` and its files read-only for their owner while it lives,
/// and writable again when it is dropped, so the temp folder is removed.
#[cfg(unix)]
struct ReadOnly(Vec<PathBuf>);

#[cfg(unix)]
impl ReadOnly {
    fn of(folder: &Path) -> Self {
        use std::os::unix::fs::PermissionsExt;
        let mut made = Vec::new();
        for entry in std::fs::read_dir(folder).unwrap().filter_map(Result::ok) {
            let path = entry.path();
            if std::fs::symlink_metadata(&path).unwrap().is_file() {
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o444)).unwrap();
                made.push(path);
            }
        }
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o555)).unwrap();
        made.push(folder.to_path_buf());
        Self(made)
    }
}

#[cfg(unix)]
impl Drop for ReadOnly {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        for path in &self.0 {
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755));
        }
    }
}

#[cfg(unix)]
#[test]
fn on_a_service_a_load_script_is_a_file_in_a_listed_folder_or_a_bundled_one() {
    let temp = tempfile::tempdir().unwrap();
    let listed = script_folder(temp.path(), "listed", 0o755);
    let other = script_folder(temp.path(), "other", 0o755);
    let bundled = script_folder(temp.path(), "bundled", 0o755);
    let open = script_folder(temp.path(), "open", 0o777);
    std::os::unix::fs::symlink(other.join("load.js"), listed.join("link.js")).unwrap();
    std::fs::create_dir(listed.join("folder.js")).unwrap();
    let _kept = ReadOnly::of(&listed);
    let policy = listing_load_folders(Seat::Service, &[&listed, &open]);
    let places = LoadPlaces {
        work: Some(other.clone()),
        files: Some(other.clone()),
        bundled: vec![bundled.clone()],
        copied: Vec::new(),
    };
    let real = |path: &Path| std::fs::canonicalize(path).unwrap();

    assert_eq!(
        policy.find_load_script(Path::new("load.js"), &places),
        Ok(real(&listed.join("load.js")))
    );
    assert_eq!(
        policy.find_load_script(&listed.join("load.js"), &places),
        Ok(real(&listed.join("load.js")))
    );
    assert_eq!(
        policy.load_script(&bundled.join("load.js"), &places),
        Ok(real(&bundled.join("load.js")))
    );
    for refused in [
        other.join("load.js"),
        listed.join("link.js"),
        listed.join("folder.js"),
        listed.join("../other/load.js"),
        open.join("load.js"),
        PathBuf::from("missing.js"),
    ] {
        let reason = policy.load_script(&refused, &places).unwrap_err();
        assert!(
            reason.contains("tumult tools allow-load-folder <folder>"),
            "{}: {reason}",
            refused.display()
        );
    }
}

#[cfg(unix)]
#[test]
fn a_script_of_a_folder_the_run_copied_is_the_file_of_the_copy() {
    let temp = tempfile::tempdir().unwrap();
    let real = std::fs::canonicalize(temp.path()).unwrap();
    let (first, second) = (
        script_folder(&real, "first", 0o755),
        script_folder(&real, "second", 0o755),
    );
    let _kept = ReadOnly::of(&first);
    let _kept_too = ReadOnly::of(&second);
    let policy = listing_load_folders(Seat::Service, &[&first, &second]);
    let copy = real.join("copy");
    let places = LoadPlaces {
        work: None,
        files: None,
        bundled: Vec::new(),
        copied: vec![LoadCopy {
            listed: second.clone(),
            copy: copy.clone(),
        }],
    };
    let script = |folder: &Path| policy.load_script(&folder.join("load.js"), &places);

    assert_eq!(script(&second), Ok(copy.join("load.js")));
    let refused = script(&first).unwrap_err();
    assert!(refused.contains("no private copy"), "{refused}");
    assert_eq!(
        policy.find_load_script(&first.join("load.js"), &places),
        Ok(first.join("load.js"))
    );
    let folder_of = |given: PathBuf| policy.load_folder_of(&given).map(|(folder, _)| folder);
    assert_eq!(folder_of(second.join("load.js")), Some(second.clone()));
    assert_eq!(folder_of("load.js".into()), Some(first.clone()));
    assert_eq!(folder_of(real.join("other/load.js")), None);
    let cli = listing_load_folders(Seat::Cli, &[&second]);
    assert_eq!(cli.load_folder_of(&second.join("load.js")), None);
}

#[cfg(unix)]
#[test]
fn on_the_cli_a_load_script_is_a_file_in_the_working_folder_or_the_files_folder() {
    let temp = tempfile::tempdir().unwrap();
    let work = script_folder(temp.path(), "work", 0o755);
    let files = script_folder(temp.path(), "files", 0o755);
    let other = script_folder(temp.path(), "other", 0o755);
    std::fs::create_dir(work.join("k6")).unwrap();
    std::fs::write(work.join("k6/smoke.js"), "export default function () {}\n").unwrap();
    std::os::unix::fs::symlink(other.join("load.js"), work.join("link.js")).unwrap();
    let policy = listing_load_folders(Seat::Cli, &[&other]);
    let places = LoadPlaces {
        work: Some(work.clone()),
        files: Some(files.clone()),
        bundled: Vec::new(),
        copied: Vec::new(),
    };
    let real = |path: &Path| std::fs::canonicalize(path).unwrap();

    assert_eq!(
        policy.load_script(Path::new("k6/smoke.js"), &places),
        Ok(real(&work.join("k6/smoke.js")))
    );
    assert_eq!(
        policy.load_script(&files.join("load.js"), &places),
        Ok(real(&files.join("load.js")))
    );
    for refused in [
        PathBuf::from("../other/load.js"),
        other.join("load.js"),
        work.join("link.js"),
        work.join("k6"),
    ] {
        let reason = policy.load_script(&refused, &places).unwrap_err();
        assert!(
            reason.contains("the working folder of the run or the folder for files"),
            "{}: {reason}",
            refused.display()
        );
    }
}

#[test]
fn a_load_script_folder_of_the_policy_is_absolute() {
    let refused = PolicyFile::from_bytes(b"load_scripts[1]: load\n").unwrap_err();
    assert!(
        refused.contains("load_scripts names each folder from the root"),
        "{refused}"
    );
    let file = PolicyFile::from_bytes(b"load_scripts[1]: /srv/load\n").unwrap();
    assert_eq!(file.load_scripts, [PathBuf::from("/srv/load")]);
}

// ── the OTLP endpoint of a k6 load ─────────────────────────────

/// A `k6-start` step of the bundled load plugin with `otel_endpoint`.
fn k6_start_to(endpoint: &str) -> Provider {
    Provider::Script {
        plugin: "tumult-loadtest".into(),
        function: "k6-start".into(),
        arguments: [
            ("k6_script".to_string(), serde_json::json!("load.js")),
            ("otel_endpoint".to_string(), serde_json::json!(endpoint)),
        ]
        .into_iter()
        .collect(),
        timeout_s: None,
    }
}

#[test]
fn on_a_service_the_otel_endpoint_of_a_k6_load_is_a_listed_host() {
    let service = policy("http_hosts[1]: otel.lab.test\n");

    assert_eq!(
        judge_bundled(&service, &k6_start_to("http://otel.lab.test:4318")),
        PROVIDED
    );
    assert_eq!(
        judge_bundled(&service, &k6_start_to("http://collector.other.test:4318")),
        refused(Rule::Http(HttpRule::ServiceHostNotListed))
    );
}

#[test]
fn on_the_cli_the_otel_endpoint_of_a_k6_load_is_no_metadata_or_link_local_address() {
    let cli = policy("").on_seat(Seat::Cli);

    assert_eq!(
        judge_bundled(&cli, &k6_start_to("http://127.0.0.1:4318")),
        PROVIDED
    );
    for endpoint in ["http://169.254.169.254/", "http://169.254.10.1:4318"] {
        assert_eq!(
            judge_bundled(&cli, &k6_start_to(endpoint)),
            refused(Rule::Http(HttpRule::MetadataAddress)),
            "{endpoint}"
        );
    }
}

#[test]
fn an_otel_endpoint_left_empty_or_of_another_plugin_is_not_judged() {
    let service = policy("");
    assert_eq!(judge_bundled(&service, &k6_start_to("")), PROVIDED);

    let Provider::Script { arguments, .. } = k6_start_to("http://169.254.169.254/") else {
        panic!("a script step");
    };
    let other = Provider::Script {
        plugin: "tumult-network".into(),
        function: "act".into(),
        arguments,
        timeout_s: None,
    };
    assert_eq!(judge_bundled(&service, &other), PROVIDED);
}

// ── the outputs of a k6 load that name an address ─────────────

/// A `k6-start` step of the bundled load plugin with `k6_out`.
fn k6_out_to(output: &str) -> Provider {
    Provider::Script {
        plugin: "tumult-loadtest".into(),
        function: "k6-start".into(),
        arguments: [
            ("k6_script".to_string(), serde_json::json!("load.js")),
            ("k6_out".to_string(), serde_json::json!(output)),
        ]
        .into_iter()
        .collect(),
        timeout_s: None,
    }
}

#[test]
fn on_a_service_an_influxdb_output_of_a_k6_load_is_a_listed_host() {
    let service = policy("http_hosts[1]: influx.lab.test\n");

    for output in ["influxdb=http://influx.lab.test:8086/k6", "json", "cloud"] {
        assert_eq!(
            judge_bundled(&service, &k6_out_to(output)),
            PROVIDED,
            "{output}"
        );
    }
    assert_eq!(
        judge_bundled(
            &service,
            &k6_out_to("influxdb=http://other.example.test/k6")
        ),
        refused(Rule::Http(HttpRule::ServiceHostNotListed))
    );
    // Another output with the same start is left to the plugin check,
    // which refuses it.
    assert_eq!(judge_bundled(&service, &k6_out_to("influxdb-v2")), PROVIDED);
    // Without an address the output writes to the local default.
    assert_eq!(
        judge_bundled(&service, &k6_out_to("influxdb")),
        refused(Rule::Http(HttpRule::ServiceHostNotListed))
    );
    assert_eq!(
        judge_bundled(&service, &k6_out_to("influxdb=not an address")),
        refused(Rule::Http(HttpRule::UrlNotValid))
    );
}

#[test]
fn on_the_cli_an_influxdb_output_of_a_k6_load_is_no_metadata_address() {
    let cli = policy("").on_seat(Seat::Cli);

    for output in ["influxdb", "influxdb=http://127.0.0.1:8086/k6"] {
        assert_eq!(
            judge_bundled(&cli, &k6_out_to(output)),
            PROVIDED,
            "{output}"
        );
    }
    assert_eq!(
        judge_bundled(&cli, &k6_out_to("influxdb=http://169.254.169.254/k6")),
        refused(Rule::Http(HttpRule::MetadataAddress))
    );
}

// ── a folder an entry lists is no system folder ──────────────

#[test]
fn the_root_a_system_folder_or_a_pseudo_file_system_is_no_folder_of_an_entry() {
    let refused = [
        "/",
        "/etc",
        "/usr",
        "/bin",
        "/sbin",
        "/lib",
        "/lib64",
        "/var",
        "/boot",
        "/root",
        "/home",
        "/proc",
        "/proc/self",
        "/sys",
        "/sys/kernel",
        "/dev",
        "/dev/shm",
    ];
    for folder in refused {
        let reason = refuse_system_folder(Path::new(folder), SYSTEM_FOLDERS).unwrap_err();
        assert!(reason.contains(folder), "{folder}: {reason}");
    }
    let dir = tempfile::tempdir().unwrap();
    // A folder below a system folder, or beside one at the root, is the
    // folder of an entry.
    let others = [
        "/home/someone/load",
        "/srv/load",
        "/srv",
        "/lib/tumult",
        "/usr/share/load",
    ];
    for folder in std::iter::once(dir.path()).chain(others.iter().map(Path::new)) {
        assert_eq!(
            refuse_system_folder(folder, SYSTEM_FOLDERS),
            Ok(()),
            "{folder:?}"
        );
    }
    // The caller names the roots: another unit refuses its own.
    assert!(refuse_system_folder(Path::new("/srv"), &["/srv"]).is_err());
    assert_eq!(refuse_system_folder(Path::new("/etc"), &[]), Ok(()));
}

/// A folder of load scripts is judged by the same function as a secret
/// folder, with the roots of load folders: the system folders, and the
/// files and folders of Tumult itself. The workspace of the MCP server is
/// left out: its k6 scripts are what an operator lists.
#[test]
fn a_load_folder_holds_no_file_or_folder_of_tumult() {
    let dir = tempfile::tempdir().unwrap();
    let policy = dir.path().join("policy").join("tools.toon");
    std::fs::create_dir_all(policy.parent().unwrap()).unwrap();
    std::fs::write(&policy, "").unwrap();
    let mut env = tumult_test_utils::EnvGuard::lock();
    env.set(
        "TUMULT_LAKE_PATH",
        dir.path().join("lake").join("lake.duckdb"),
    )
    .set("TUMULT_MCP_WORKSPACE", dir.path().join("workspace"));

    for folder in [
        dir.path().join("policy"),
        dir.path().join("lake"),
        dir.path().to_path_buf(),
    ] {
        let reason = load_folder_refusal(&folder, Some(&policy));
        assert!(
            reason
                .as_deref()
                .is_some_and(|reason| reason.contains("Tumult")),
            "{}: {reason:?}",
            folder.display()
        );
    }
    for folder in [
        dir.path().join("workspace").join("examples").join("k6"),
        dir.path().join("load"),
    ] {
        assert_eq!(
            load_folder_refusal(&folder, Some(&policy)),
            None,
            "{}",
            folder.display()
        );
    }
    let usr = load_folder_refusal(Path::new("/usr"), None).unwrap();
    assert!(
        usr.contains("/usr") && usr.contains("system folder"),
        "{usr}"
    );
}

#[test]
fn a_script_in_a_listed_folder_that_holds_the_policy_file_is_refused_on_a_service() {
    // No other test names a system policy file while this one reads.
    let _env = tumult_test_utils::EnvGuard::lock();
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("tumult");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("load.js"), "export default function () {}\n").unwrap();
    let path = folder.join("tools.toon");
    let file = PolicyFile {
        load_scripts: vec![folder.clone()],
        ..PolicyFile::default()
    };
    std::fs::write(&path, file.to_toon().unwrap()).unwrap();
    std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
    let policy = ToolPolicy::load(&Reader::Service {
        operator: Some(path),
    })
    .unwrap();

    let refused = policy
        .load_script(&folder.join("load.js"), &LoadPlaces::default())
        .unwrap_err();

    assert!(refused.contains("Tumult"), "{refused}");
}

#[test]
fn a_script_in_a_listed_system_folder_is_refused_on_a_service() {
    let policy = listing_load_folders(Seat::Service, &[Path::new("/etc")]);

    let refused = policy
        .load_script(Path::new("/etc/hosts"), &LoadPlaces::default())
        .unwrap_err();

    assert!(refused.contains("system folder"), "{refused}");
    // The caller gets fixed words; the judge the run asks names the rule.
    let reason = super::load_folder_refusal(Path::new("/etc"), None).unwrap_or_default();
    assert!(reason.contains("a system folder"), "{reason}");
}

// ── writes a caller asks for ───────────────────────────────────

/// A service with a workspace in `root`, whose policy file at
/// `root/policy/tools.toon` lists a folder of load scripts, a secret
/// folder, a plugin folder and a folder of the `PATH` of the steps, all in
/// the workspace.
struct Listing {
    policy: ToolPolicy,
    workspace: PathBuf,
    _env: tumult_test_utils::EnvGuard,
}

fn listing_in_the_workspace(root: &Path) -> Listing {
    let workspace = root.join("workspace");
    for folder in ["examples/k6", "secrets", "plugins/mine", "bin"] {
        std::fs::create_dir_all(workspace.join(folder)).unwrap();
    }
    std::fs::create_dir_all(root.join("policy")).unwrap();
    let mut env = tumult_test_utils::EnvGuard::lock();
    env.set("TUMULT_LAKE_PATH", root.join("lake").join("lake.duckdb"))
        .set("TUMULT_MCP_WORKSPACE", &workspace);
    let policy = ToolPolicy {
        file: PolicyFile {
            load_scripts: vec![workspace.join("examples/k6")],
            secret_sources: vec![workspace.join("secrets").display().to_string()],
            allow_plugins: vec![AllowedPlugin {
                folder: workspace.join("plugins/mine"),
                tree_sha256: "0".repeat(64),
                added_by: None,
                reason: None,
            }],
            step_path: vec![workspace.join("bin").display().to_string()],
            ..PolicyFile::default()
        },
        source: Some((root.join("policy/tools.toon"), "0".repeat(64))),
        seat: Seat::Service,
        own: Vec::new(),
        function_lines: Vec::new(),
        environment: None,
    };
    Listing {
        policy,
        workspace,
        _env: env,
    }
}

#[test]
fn a_service_writes_no_file_a_caller_names_in_a_listed_folder_or_a_folder_of_tumult() {
    let dir = tempfile::tempdir().unwrap();
    let Listing {
        policy,
        workspace,
        _env,
    } = listing_in_the_workspace(dir.path());
    let run = std::env::temp_dir().join("tumult-run-3c-written");

    for refused in [
        workspace.join("examples/k6"),
        workspace.join("examples/k6/new.js"),
        workspace.join("examples/k6/deeper/new.js"),
        workspace.join("examples"),
        workspace.join("secrets/token"),
        workspace.join("plugins/mine/actions/run.sh"),
        workspace.join("bin/curl"),
        dir.path().join("policy/tools.toon"),
        dir.path().join("policy/beside.toon"),
        dir.path().join("lake/lake.duckdb"),
        run.join("home/new.toon"),
    ] {
        assert!(
            !policy.may_write(&refused, Written::File),
            "{} was written",
            refused.display()
        );
    }
    for written in [
        workspace.join("journal.toon"),
        workspace.join("examples/other.toon"),
        workspace.join("reports/new.json"),
    ] {
        assert!(
            policy.may_write(&written, Written::File),
            "{} was refused",
            written.display()
        );
    }
}

#[test]
fn a_service_writes_files_in_a_folder_a_caller_names_only_outside_the_listed_folders() {
    let dir = tempfile::tempdir().unwrap();
    let Listing {
        policy,
        workspace,
        _env,
    } = listing_in_the_workspace(dir.path());

    for refused in [
        workspace.join("examples/k6"),
        workspace.join("examples/k6/deeper"),
        workspace.join("secrets"),
        workspace.join("plugins/mine"),
        workspace.join("bin"),
        dir.path().join("policy"),
    ] {
        assert!(
            !policy.may_write(&refused, Written::FilesIn),
            "{} was written",
            refused.display()
        );
    }
    // A folder above a listed one gets new files of its own only.
    for written in [workspace.clone(), workspace.join("examples")] {
        assert!(
            policy.may_write(&written, Written::FilesIn),
            "{} was refused",
            written.display()
        );
    }
}

#[cfg(unix)]
#[test]
fn a_link_in_the_workspace_does_not_lead_a_write_into_a_listed_folder() {
    let dir = tempfile::tempdir().unwrap();
    let Listing {
        policy,
        workspace,
        _env,
    } = listing_in_the_workspace(dir.path());
    std::os::unix::fs::symlink(workspace.join("examples/k6"), workspace.join("loads")).unwrap();
    std::os::unix::fs::symlink(
        workspace.join("examples/k6/new.js"),
        workspace.join("new.js"),
    )
    .unwrap();

    assert!(!policy.may_write(&workspace.join("loads/new.js"), Written::File));
    assert!(!policy.may_write(&workspace.join("loads/a/b.js"), Written::File));
    assert!(!policy.may_write(&workspace.join("loads"), Written::FilesIn));
    assert!(!policy.may_write(&workspace.join("new.js"), Written::File));
}

#[test]
fn a_write_whose_path_steps_up_a_folder_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let Listing {
        policy,
        workspace,
        _env,
    } = listing_in_the_workspace(dir.path());

    assert!(policy.may_write(&workspace.join("other/new.js"), Written::File));
    for written in [
        workspace.join("missing/../examples/k6/new.js"),
        workspace.join("examples/../examples/k6/new.js"),
        workspace.join("missing/../other.js"),
        // Any `..` is refused, also one that leads to a place outside the
        // kept folders.
        workspace.join("examples/../new.js"),
    ] {
        assert!(
            !policy.may_write(&written, Written::File),
            "{}",
            written.display()
        );
    }
    assert!(!policy.may_write(&workspace.join("missing/../examples/k6"), Written::FilesIn));
    // A link whose target steps up a folder that is not there.
    std::os::unix::fs::symlink("missing/../examples/k6/new.js", workspace.join("up.js")).unwrap();
    assert!(!policy.may_write(&workspace.join("up.js"), Written::File));
}

#[test]
fn a_folder_that_is_there_in_another_case_than_a_kept_one_takes_files() {
    let dir = tempfile::tempdir().unwrap();
    let Listing {
        policy,
        workspace,
        _env,
    } = listing_in_the_workspace(dir.path());
    // On a file system that keeps case, `K6` is a folder of its own. On one
    // that ignores case, as that of macOS, it is the kept folder.
    let made = std::fs::create_dir(workspace.join("examples/K6"));
    let ignores_case = made
        .as_ref()
        .is_err_and(|error| error.kind() == std::io::ErrorKind::AlreadyExists);
    assert!(made.is_ok() || ignores_case, "{made:?}");

    assert_eq!(
        policy.may_write(&workspace.join("examples/K6/new.js"), Written::File),
        !ignores_case
    );
    assert!(!policy.may_write(&workspace.join("examples/k6/new.js"), Written::File));
}

#[test]
fn a_part_of_a_path_that_is_not_there_yet_meets_a_kept_folder_in_any_case() {
    let meets = |form: &str, there: &str, kept: &str, written| {
        written::meets(Path::new(form), Path::new(there), Path::new(kept), written)
    };

    // Not there yet: on a file system that ignores case it becomes the
    // kept folder.
    assert!(meets(
        "/ws/examples/K6/new.js",
        "/ws/examples",
        "/ws/examples/k6",
        Written::File
    ));
    assert!(meets(
        "/ws/EXAMPLES/k6",
        "/ws",
        "/ws/examples/k6",
        Written::FilesIn
    ));
    // There, with the case the file system keeps: another folder.
    assert!(!meets(
        "/ws/examples/K6/new.js",
        "/ws/examples/K6",
        "/ws/examples/k6",
        Written::File
    ));
    // A file may not lie above a kept folder; files in a folder above may.
    assert!(meets(
        "/ws/Examples",
        "/ws",
        "/ws/examples/k6",
        Written::File
    ));
    assert!(!meets(
        "/ws/Examples",
        "/ws",
        "/ws/examples/k6",
        Written::FilesIn
    ));
    assert!(!meets(
        "/ws/other/k6/new.js",
        "/ws",
        "/ws/examples/k6",
        Written::File
    ));
    assert!(meets(
        "/ws/examples/k6/new.js",
        "/ws/examples/k6",
        "/ws/examples/k6",
        Written::File
    ));
}

#[test]
fn a_service_that_runs_as_root_may_change_any_script_off_a_read_only_mount() {
    let writable = load_script::writable_by_the_service;
    // (owner, service, mode, on a read-only mount)
    assert!(writable(1000, 1000, 0o644, false));
    assert!(!writable(1000, 1000, 0o444, false));
    assert!(!writable(0, 1000, 0o644, false));
    assert!(!writable(1000, 1000, 0o644, true));
    // Root writes a file whatever its mode and owner.
    assert!(writable(0, 0, 0o444, false));
    assert!(writable(1000, 0, 0o444, false));
    assert!(!writable(0, 0, 0o644, true));
}

#[test]
fn the_refusal_of_a_script_the_service_could_change_tells_a_root_service_to_mount_it() {
    let words = load_script::WRITABLE;
    assert!(words.contains("runs as root"), "{words}");
    assert!(words.contains("read-only mount"), "{words}");
    assert!(!words.contains("such as root"), "{words}");
}

#[test]
fn the_rule_of_a_refused_write_names_no_folder() {
    assert!(!WRITE_RULE.contains('/'), "{WRITE_RULE}");
    assert!(WRITE_RULE.contains("choose another path"), "{WRITE_RULE}");
}

/// The second line after the writers: on a service a load script and each
/// folder from it up to its listed folder are read-only to the service, so
/// no file the service writes can be started as a load script.
#[cfg(unix)]
#[test]
fn on_a_service_a_load_script_the_service_could_change_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let listed = script_folder(temp.path(), "listed", 0o755);
    std::fs::create_dir(listed.join("deeper")).unwrap();
    std::fs::write(listed.join("deeper/load.js"), "// a load\n").unwrap();
    for script in ["load.js", "deeper/load.js"] {
        std::fs::set_permissions(listed.join(script), std::fs::Permissions::from_mode(0o444))
            .unwrap();
    }
    let policy = listing_load_folders(Seat::Service, &[&listed]);
    let places = LoadPlaces::default();
    let refused = |given: &str| {
        let reason = policy.load_script(Path::new(given), &places).unwrap_err();
        assert!(reason.contains("read-only"), "{given}: {reason}");
        assert!(
            reason.contains("tumult tools allow-load-folder <folder>"),
            "{given}: {reason}"
        );
        assert!(
            !reason.contains(temp.path().to_str().unwrap()),
            "{given}: {reason}"
        );
    };

    // The service may write the folder.
    refused("load.js");
    // The service may write the script.
    let folder = ReadOnly::of(&listed);
    std::fs::set_permissions(
        listed.join("load.js"),
        std::fs::Permissions::from_mode(0o644),
    )
    .unwrap();
    refused("load.js");
    std::fs::set_permissions(
        listed.join("load.js"),
        std::fs::Permissions::from_mode(0o444),
    )
    .unwrap();
    assert!(policy
        .find_load_script(Path::new("load.js"), &places)
        .is_ok());
    // The service may write a folder between the script and the listed
    // one; the script itself is read-only.
    refused("deeper/load.js");
    let deeper = ReadOnly::of(&listed.join("deeper"));
    assert!(policy
        .find_load_script(Path::new("deeper/load.js"), &places)
        .is_ok());
    drop((deeper, folder));
}

/// On a service a refusal of a load script names the script as written and
/// no folder of the host: the log of the service holds the full reason.
#[cfg(unix)]
#[test]
fn on_a_service_a_load_refusal_names_no_folder_of_the_host() {
    let temp = tempfile::tempdir().unwrap();
    let open = script_folder(temp.path(), "open", 0o777);
    let tumult = temp.path().join("tumult");
    std::fs::create_dir_all(&tumult).unwrap();
    std::fs::write(tumult.join("load.js"), "// a load\n").unwrap();
    let mut env = tumult_test_utils::EnvGuard::lock();
    env.set("TUMULT_LAKE_PATH", tumult.join("lake.duckdb"));
    let places = LoadPlaces::default();

    for folder in [&open, &tumult] {
        let policy = listing_load_folders(Seat::Service, &[folder]);
        let reason = policy
            .load_script(Path::new("load.js"), &places)
            .unwrap_err();
        assert!(
            !reason.contains(temp.path().to_str().unwrap()),
            "{}: {reason}",
            folder.display()
        );
        assert!(reason.contains("the load script load.js"), "{reason}");
    }
}

#[test]
fn a_caller_learns_the_rule_a_policy_file_breaks_and_its_line_but_no_path() {
    let mut env = tumult_test_utils::EnvGuard::lock();
    env.set(TEST_SYSTEM_POLICY_VARIABLE, "/etc/tumult/tools.toon");
    let path = PathBuf::from("/srv/secret-place/tools.toon");
    let system = PathBuf::from("/etc/tumult/tools.toon");
    let named = "the tool policy file the operator names";
    let cases = [
        (
            PolicyError::Missing(path.clone()),
            format!("{named} is not there"),
        ),
        (
            PolicyError::Unreadable {
                path: path.clone(),
                reason: "denied".into(),
            },
            format!("{named} can not be read"),
        ),
        (
            PolicyError::WritableByOthers { path: path.clone() },
            format!("others than its owner may write {named}"),
        ),
        (
            PolicyError::NotOwned { path: path.clone() },
            format!("{named} is owned by another user than root or the user of the server"),
        ),
        (
            PolicyError::FolderWritableByOthers { path: path.clone() },
            format!("others than its owner may write a folder on the way to {named}"),
        ),
        (
            PolicyError::FolderNotOwned { path: path.clone() },
            format!(
                "a folder on the way to {named} is owned by another user than root or the user \
                 of the server"
            ),
        ),
        (
            PolicyError::NotAFile { path: path.clone() },
            format!("{named} is not a regular file"),
        ),
        (
            PolicyError::Invalid {
                path: path.clone(),
                reason: "line 7: the folder secret-value of step_path is not absolute".into(),
            },
            format!("{named} is not valid at line 7"),
        ),
        (
            PolicyError::Invalid {
                path: path.clone(),
                reason: "Parse error at line 12, column 3: secret-value".into(),
            },
            format!("{named} is not valid at line 12"),
        ),
        (
            PolicyError::Invalid {
                path: path.clone(),
                reason: "unknown field `secret-value`".into(),
            },
            format!("{named} is not valid"),
        ),
        (
            PolicyError::Invalid {
                path: system.clone(),
                reason: "line x: secret-value".into(),
            },
            "the system tool policy file is not valid".to_string(),
        ),
        (
            PolicyError::Shadowed {
                system: system.clone(),
                other: path.clone(),
            },
            "two tool policy files are there, and only the system file rules".to_string(),
        ),
        (
            PolicyError::ShadowedHome {
                system: system.clone(),
                other: path.clone(),
            },
            "two tool policy files are there, and only the system file rules".to_string(),
        ),
    ];

    for (error, said) in cases {
        assert_eq!(error.for_a_caller(), said, "{error:?}");
        assert!(!error.for_a_caller().contains("secret"), "{error:?}");
    }
    assert_eq!(
        PolicyError::NotAFile { path: path.clone() }.path(),
        path.as_path()
    );
    assert_eq!(
        PolicyError::Shadowed {
            system,
            other: path.clone()
        }
        .path(),
        path.as_path()
    );
}

#[test]
fn an_entry_that_names_a_known_plugin_and_no_function_of_it_is_refused_with_its_line() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tools.toon");
    let known = |plugin: &str| (plugin == "tumult-network").then(|| vec!["drop".to_string()]);
    write_policy(
        &path,
        "images[1]: x\nservice_functions[3]:\n  - tumult-network/drop\n  - other/any\n  - \"tumult-network/add-latency:every-address\"\n",
        0o600,
    );

    let error = ToolPolicy::load_first(std::slice::from_ref(&path))
        .unwrap()
        .refuse_unknown_functions(known)
        .unwrap_err();

    assert_eq!(
        error,
        PolicyError::Invalid {
            path: path.clone(),
            reason: "line 5: the service_functions entry \
                     \"tumult-network/add-latency:every-address\" names no function of the \
                     bundled plugin tumult-network. `tumult discover` lists its functions"
                .into(),
        }
    );
    write_policy(
        &path,
        "service_functions[2]: tumult-network/drop,other/any\n",
        0o600,
    );
    let taken = ToolPolicy::load_first(std::slice::from_ref(&path))
        .unwrap()
        .refuse_unknown_functions(known);
    assert!(taken.is_ok(), "{taken:?}");
}

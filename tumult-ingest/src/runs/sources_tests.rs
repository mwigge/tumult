//! What a run of the daemon reads of its own host: only the variables and
//! the secret folders the operator lists in the tool policy.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use tumult_test_utils::EnvGuard;

use super::{no_server_sources, prepare_run, ServerSources};

/// A definition whose one native step gets `placeholder` as the value of
/// an argument, with `sources` as its configuration and secrets.
fn definition(sources: &str, placeholder: &str) -> String {
    format!(
        "title: sources\n{sources}method[1]:\n  - name: a\n    activity_type: action\n    \
         provider:\n      type: native\n      plugin: test\n      function: noop\n      \
         arguments:\n        value: \"{placeholder}\"\n"
    )
}

/// The sources of a daemon whose operator file in `dir` lists the
/// variables `env_names` and the secret folders `folders`.
fn listing(dir: &Path, env_names: &[&str], folders: &[&Path]) -> ServerSources {
    let policy = tumult_test_utils::tool_policy_listing(dir, env_names, folders, &[]);
    Arc::new(move || Ok(Arc::clone(&policy)))
}

/// The value the step of `prepared` gets.
fn value_of(prepared: &(tumult_core::types::Experiment, HashMap<String, String>)) -> String {
    match &prepared.0.method[0].provider {
        tumult_core::types::Provider::Native { arguments, .. } => {
            arguments["value"].as_str().unwrap_or_default().to_string()
        }
        other => panic!("not a native step: {other:?}"),
    }
}

#[test]
fn a_daemon_run_reads_no_variable_of_the_server_that_the_operator_did_not_name() {
    let mut env = EnvGuard::lock();
    env.set("INGEST_3C_UNNAMED", "value-of-the-server");
    let dir = tempfile::tempdir().unwrap();
    let toon = definition(
        "configuration:\n  zone:\n    type: env\n    key: INGEST_3C_UNNAMED\n",
        "${config.zone}",
    );

    let refused = prepare_run(&toon, &HashMap::new(), &no_server_sources()).unwrap_err();
    let other = listing(dir.path(), &["INGEST_3C_OTHER"], &[]);
    let refused_by_a_list = prepare_run(&toon, &HashMap::new(), &other).unwrap_err();
    let listed = listing(dir.path(), &["INGEST_3C_UNNAMED"], &[]);
    let read = prepare_run(&toon, &HashMap::new(), &listed).unwrap();

    for refused in [&refused, &refused_by_a_list] {
        assert!(refused.starts_with("sources:"), "{refused}");
        assert!(refused.contains("INGEST_3C_UNNAMED"), "{refused}");
        assert!(
            refused.contains("tumult tools allow-env <NAME>"),
            "{refused}"
        );
        assert!(!refused.contains("value-of-the-server"), "{refused}");
    }
    assert_eq!(value_of(&read), "value-of-the-server");
}

#[test]
fn a_daemon_run_reads_no_secret_file_outside_a_folder_the_operator_listed() {
    let _env = EnvGuard::lock();
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("secrets");
    std::fs::create_dir(&folder).unwrap();
    let file = folder.join("token");
    std::fs::write(&file, "value-of-the-server\n").unwrap();
    let toon = definition(
        &format!(
            "secrets:\n  vault:\n    token:\n      type: file\n      path: {}\n",
            file.display()
        ),
        "${secrets.vault.token}",
    );
    let other = dir.path().join("other");
    std::fs::create_dir(&other).unwrap();

    let refused = prepare_run(&toon, &HashMap::new(), &no_server_sources()).unwrap_err();
    let elsewhere = listing(dir.path(), &[], &[&other]);
    let refused_elsewhere = prepare_run(&toon, &HashMap::new(), &elsewhere).unwrap_err();
    let listed = listing(dir.path(), &[], &[&folder]);
    let read = prepare_run(&toon, &HashMap::new(), &listed).unwrap();

    for refused in [&refused, &refused_elsewhere] {
        assert!(refused.starts_with("sources:"), "{refused}");
        assert!(refused.contains("secret 'vault.token'"), "{refused}");
        assert!(
            refused.contains("tumult tools allow-secret-folder <folder>"),
            "{refused}"
        );
        assert!(!refused.contains("value-of-the-server"), "{refused}");
    }
    assert_eq!(value_of(&read), "value-of-the-server");
}

#[test]
fn a_daemon_run_puts_no_value_of_the_server_in_its_title() {
    let mut env = EnvGuard::lock();
    env.set("INGEST_3C_TITLE", "value-of-the-server");
    let dir = tempfile::tempdir().unwrap();
    let toon = "title: \"run ${config.zone}\"\nconfiguration:\n  zone:\n    type: env\n    key: \
                INGEST_3C_TITLE\nmethod[1]:\n  - name: a\n    activity_type: action\n    provider:\n      \
                type: native\n      plugin: test\n      function: noop\n";
    let listed = listing(dir.path(), &["INGEST_3C_TITLE"], &[]);

    let refused = prepare_run(toon, &HashMap::new(), &listed).unwrap_err();

    assert!(refused.starts_with("sources:"), "{refused}");
    assert!(refused.contains("the title"), "{refused}");
    assert!(!refused.contains("value-of-the-server"), "{refused}");
}

#[test]
fn a_daemon_run_whose_policy_was_not_taken_reads_nothing() {
    let mut env = EnvGuard::lock();
    env.set("INGEST_3C_UNTAKEN", "value-of-the-server");
    let toon = definition(
        "configuration:\n  zone:\n    type: env\n    key: INGEST_3C_UNTAKEN\n",
        "${config.zone}",
    );
    let untaken: ServerSources = Arc::new(|| Err("the policy was not taken".to_string()));

    let refused = prepare_run(&toon, &HashMap::new(), &untaken).unwrap_err();

    assert_eq!(refused, "sources: the policy was not taken");
}

/// Two experiments whose configuration value or secret has a name with a
/// character the written form escapes, read by a placeholder in a title
/// or a step name.
fn names_with_escapes(variable: &str) -> [String; 2] {
    let step = "method[1]:\n  - name: s\n    activity_type: action\n    provider:\n      \
                type: native\n      plugin: test\n      function: noop\n";
    [
        format!(
            "title: \"run ${{config.a\\\"b}}\"\nconfiguration:\n  \"a\\\\\\\"b\":\n    type: \
             env\n    key: {variable}\n{step}"
        ),
        format!(
            "title: run\nsecrets:\n  g:\n    \"t\\\\\\\\\":\n      type: env\n      key: \
             {variable}\nmethod[1]:\n  - name: \"step ${{secrets.g.t\\\\}}\"\n    \
             activity_type: action\n    provider:\n      type: native\n      plugin: test\n      \
             function: noop\n"
        ),
    ]
}

#[test]
fn a_daemon_run_refuses_a_name_that_is_not_plain_before_it_reads_the_server() {
    let mut env = EnvGuard::lock();
    env.set("INGEST_3C_LISTED", "value-of-the-server");
    let dir = tempfile::tempdir().unwrap();
    let listed = listing(dir.path(), &["INGEST_3C_LISTED"], &[]);

    for toon in names_with_escapes("INGEST_3C_LISTED") {
        let refused = prepare_run(&toon, &HashMap::new(), &listed).unwrap_err();
        assert!(
            refused.contains("is not a name that Tumult takes"),
            "{refused}"
        );
        assert!(refused.contains("line"), "{refused}");
        assert!(!refused.contains("value-of-the-server"), "{refused}");
    }
}

/// An experiment whose guard has a tolerance of type exact that names a
/// listed value at the place where a step keeps its arguments.
pub(super) fn listed_value_in_a_tolerance(variable: &str) -> String {
    format!(
        "title: t\nconfiguration:\n  zone:\n    type: env\n    key: {variable}\nguards[1]:\n  \
         - name: g\n    probe:\n      name: p\n      activity_type: probe\n      provider:\n        \
         type: process\n        path: /bin/true\n      tolerance:\n        type: exact\n        \
         value:\n          provider:\n            arguments: \"${{config.zone}}\"\nmethod[1]:\n  \
         - name: s\n    activity_type: action\n    provider:\n      type: process\n      path: \
         /bin/true\n"
    )
}

#[test]
fn a_daemon_run_puts_no_listed_value_in_a_tolerance() {
    let mut env = EnvGuard::lock();
    env.set("INGEST_3C_LISTED", "value-of-the-server");
    let dir = tempfile::tempdir().unwrap();
    let listed = listing(dir.path(), &["INGEST_3C_LISTED"], &[]);

    let refused = prepare_run(
        &listed_value_in_a_tolerance("INGEST_3C_LISTED"),
        &HashMap::new(),
        &listed,
    )
    .unwrap_err();

    assert!(
        refused.contains("guards[0].probe.tolerance.value.provider.arguments"),
        "{refused}"
    );
    assert!(!refused.contains("value-of-the-server"), "{refused}");
}

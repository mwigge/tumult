//! A value of the server reaches a script step of a service only as the
//! argument that names it. The run of a service reads a listed variable for
//! the secret of a declared argument, fills it in, and the script gets it
//! as the `TUMULT_*` variable of that argument and no other value of the
//! service. A secret the policy does not list is refused, and the refusal
//! holds no value. The program the script starts is a stand-in.
#![cfg(unix)]

mod policy;

use std::collections::HashMap;
use std::path::Path;

use tumult_core::engine::{apply_template_vars, flatten_secrets, read_sources};
use tumult_core::runner::ActivityExecutor;
use tumult_core::tool_policy::PolicyFile;
use tumult_core::types::Experiment;

/// The value of the listed variable.
const LISTED: &str = "pw-of-the-server-Q7J9";
/// The value of a variable of the service that the policy does not list.
const UNLISTED: &str = "other-of-the-server-Z8K2";
/// The value of a token of a service of Tumult.
const TOKEN: &str = "token-of-the-service-X4M6";

/// The plugin `pg-like` in `folder`: its action `show` declares the
/// argument `pg_password` and the program `env`, and prints what it gets.
fn write_plugin(folder: &Path) {
    let manifest = "name: pg-like\nversion: 0.1.0\ndescription: A plugin of the admin\n\
                    actions[1]:\n  - name: show\n    script: actions/show.sh\n    \
                    description: Print the environment\n    programs[1]: env\n    \
                    arguments[1]:\n      - name: pg_password\n        type: text\nprobes[0]:\n";
    for (name, content) in [("plugin.toon", manifest), ("actions/show.sh", "env\n")] {
        let file = folder.join(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, content).unwrap();
    }
}

/// A plan of one step of `pg-like` whose `pg_password` is the secret
/// `pg.pw`, read from the variable `key`.
fn plan(key: &str) -> Experiment {
    serde_json::from_value(serde_json::json!({
        "title": "server values",
        "secrets": {"pg": {"pw": {"type": "env", "key": key}}},
        "method": [{
            "name": "show",
            "activity_type": "action",
            "provider": {
                "type": "script",
                "plugin": "pg-like",
                "function": "show",
                "arguments": {"pg_password": "${secrets.pg.pw}"},
                "timeout_s": 10.0
            }
        }]
    }))
    .expect("a plan")
}

#[test]
fn a_secret_of_a_declared_argument_reaches_the_script_as_that_argument_alone() {
    let mut env = tumult_test_utils::EnvGuard::lock();
    let temp = tempfile::tempdir().unwrap();
    let system = temp.path().join("system");
    std::fs::create_dir_all(&system).unwrap();
    std::os::unix::fs::symlink(Path::new("/usr/bin/env"), system.join("env"))
        .or_else(|_| std::os::unix::fs::symlink(Path::new("/bin/env"), system.join("env")))
        .unwrap();
    env.set("TMPDIR", temp.path())
        .set("TUMULT_TEST_SYSTEM_PATH", &system)
        .set("PG_LISTED_PW", LISTED)
        .set("PG_UNLISTED_PW", UNLISTED)
        .set("KRONIKA_INGEST_TOKEN", TOKEN);
    let folder = temp.path().join("pg-like");
    write_plugin(&folder);
    let policy = policy::of_file(&PolicyFile {
        allow_plugins: vec![policy::plugin_entry(&folder)],
        env_names: vec!["PG_LISTED_PW".into()],
        ..PolicyFile::default()
    });
    let executor = tumult_exec::ProviderExecutor::new(policy.clone(), HashMap::new());
    let none = HashMap::<String, String>::new();

    let experiment = plan("PG_LISTED_PW");
    let read = read_sources(&experiment, &none, &policy).expect("the listed secret is read");
    let filled = apply_template_vars(
        &experiment,
        &none,
        &read.config,
        &flatten_secrets(&read.secrets),
    )
    .expect("the plan is filled");
    executor.clear_plan(&filled).expect("the plan is clear");
    let outcome = executor.execute(&filled.method[0]);

    let output = outcome.output.unwrap_or_default();
    assert!(outcome.success, "{:?}", outcome.error);
    let holding: Vec<&str> = output
        .lines()
        .filter(|line| line.contains(LISTED))
        .collect();
    assert_eq!(
        holding,
        [format!("TUMULT_PG_PASSWORD={LISTED}")],
        "{output}"
    );
    assert!(!output.contains(UNLISTED), "{output}");
    assert!(!output.contains(TOKEN), "{output}");

    let refused = read_sources(&plan("PG_UNLISTED_PW"), &none, &policy)
        .expect_err("a secret the policy does not list is refused");
    let words = refused.to_string();
    assert!(words.contains("PG_UNLISTED_PW"), "{words}");
    assert!(!words.contains(UNLISTED), "{words}");
}

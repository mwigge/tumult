//! No MCP call installs a package: there is no such tool on either
//! transport, and a direct run does not use the setting of the operator.
#![cfg(unix)]

mod support;

use serde_json::{json, Value};
use support::{is_error, text, Setup};
use tumult_test_utils::PackageSystem;

const STRESS: &str = r#"title: stress
target:
  system: shop
  environment: lab
method[1]:
  - name: load-the-cpu
    activity_type: action
    provider:
      type: script
      plugin: tumult-stress
      function: cpu-stress
      arguments:
        workers: "1"
        timeout: "1"
"#;

fn names(tools: &[Value]) -> Vec<String> {
    tools
        .iter()
        .filter_map(|tool| tool["name"].as_str().map(str::to_string))
        .collect()
}

#[test]
fn neither_transport_has_a_tool_that_installs() {
    let setup = Setup::new();
    let on_stdio = setup.server().tools();
    let over_http = setup
        .http_server(&[])
        .ask(None, &[], "tools/list", &json!({}));
    let over_http = over_http.message(&json!(1)).expect("the list")["result"]["tools"].clone();

    for tools in [&on_stdio, over_http.as_array().expect("a list of tools")] {
        let names = names(tools);
        assert!(names.len() > 20, "{names:?}");
        assert!(
            !names.iter().any(|name| name.contains("install")),
            "{names:?}"
        );
        assert!(!json!(tools).to_string().contains("install_in"));
    }
}

#[test]
fn a_direct_run_says_how_to_install_and_installs_nothing() {
    let setup = Setup::new();
    let host = setup.outside.join("host");
    std::fs::create_dir_all(&host).unwrap();
    let system = PackageSystem::make(&host, "debian");
    std::os::unix::fs::symlink("/usr/bin/dirname", system.programs().join("dirname")).unwrap();
    let policy = setup.outside.join("tools.toon");
    std::fs::write(
        &policy,
        "install_in[1]: lab\nservice_functions[1]: tumult-stress/cpu-stress\n",
    )
    .unwrap();
    std::fs::write(setup.workspace.join("stress.toon"), STRESS).unwrap();
    let mut server = setup.server_with(&[
        ("TUMULT_TOOL_POLICY", policy.to_str().unwrap()),
        ("TUMULT_ENVIRONMENT", "lab"),
        ("TUMULT_TEST_SYSTEM_ROOT", host.to_str().unwrap()),
        (
            "TUMULT_TEST_SYSTEM_PATH",
            system.programs().to_str().unwrap(),
        ),
    ]);

    let run = server.call(
        "tumult_run_experiment",
        json!({"experiment_path": "stress.toon", "journal_path": "j.toon", "no_ingest": true}),
    );

    assert!(is_error(&run), "{run}");
    let said = text(&run);
    assert!(
        said.contains("Install it with: tumult tools install tumult-stress/cpu-stress"),
        "{said}"
    );
    assert!(system.calls().is_empty(), "{:?}", system.calls());
}

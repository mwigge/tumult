//! `tumult-http` and `tumult-hold` through a real `tumult run`, against a
//! real HTTP server on 127.0.0.1. The CLI may reach loopback; a step that
//! carries a secret goes only to a host of `http_hosts`.
#![cfg(unix)]

mod lab;

use lab::{fatal_error, indented, Lab};
use tumult_test_utils::{HttpStub, Reply};

/// One step of `tumult-http` or `tumult-hold`, as an experiment writes it.
fn native_step(name: &str, kind: &str, plugin: &str, function: &str, arguments: &str) -> String {
    format!(
        "  - name: {name}
    activity_type: {kind}
    provider:
      type: native
      plugin: {plugin}
      function: {function}
      arguments:
{arguments}"
    )
}

/// An experiment that checks `server`, sends a control call, holds, and
/// waits until the server is ready.
fn every_action(server: &HttpStub) -> String {
    let check = native_step(
        "shop-is-up",
        "probe",
        "tumult-http",
        "check",
        &format!(
            "        url: \"{}\"\n        body_contains: ready\n",
            server.url("/health")
        ),
    );
    let send = native_step(
        "slow-the-shop",
        "action",
        "tumult-http",
        "send",
        &format!(
            "        url: \"{}\"\n        json:\n          delay_ms: 300\n",
            server.url("/lab/fault")
        ),
    );
    let hold = native_step(
        "let-it-settle",
        "action",
        "tumult-hold",
        "hold",
        "        seconds: 0.2\n",
    );
    let wait = native_step(
        "shop-is-back",
        "action",
        "tumult-http",
        "wait_until",
        &format!(
            "        url: \"{}\"\n        interval_s: 0.5\n        deadline_s: 5\n",
            server.url("/health")
        ),
    );
    format!(
        "title: The shop comes back after a slow spell
description: Every action of tumult-http and tumult-hold

steady_state_hypothesis:
  title: The shop answers
  probes[1]:
{}
method[3]:
{send}{hold}{wait}rollbacks[0]:
",
        indented(&check)
    )
}

#[test]
fn every_action_of_tumult_http_and_tumult_hold_runs_through_the_cli() {
    let lab = Lab::without_admin("ok");
    let server = HttpStub::start(|_| Reply::text(200, "ready"));

    let output = lab
        .run_command(&every_action(&server))
        .output()
        .expect("run tumult");

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    let journal = lab.journal(&output);
    let names: Vec<&str> = journal
        .method_results
        .iter()
        .map(|step| step.name.as_str())
        .collect();
    assert_eq!(names, ["slow-the-shop", "let-it-settle", "shop-is-back"]);
    for step in &journal.method_results {
        assert!(step.error.is_none(), "{}: {:?}", step.name, step.error);
    }
    let send: serde_json::Value =
        serde_json::from_str(journal.method_results[0].output.as_deref().unwrap()).unwrap();
    assert_eq!(send["status"], 200);
    assert_eq!(send["port"], server.port());
    assert_eq!(
        journal.method_results[1].output.as_deref(),
        Some(r#"{"held_s":0.2}"#)
    );
    let requests = server.requests();
    assert!(
        requests
            .iter()
            .any(|request| request.starts_with("POST /lab/fault HTTP/1.1")
                && request.ends_with(r#"{"delay_ms":300}"#)),
        "{requests:?}"
    );
}

/// An experiment whose one step sends the secret `api.key` in a header to
/// `server`.
fn sends_a_secret(server: &HttpStub) -> String {
    let step = native_step(
        "call-with-the-key",
        "action",
        "tumult-http",
        "send",
        &format!(
            "        url: \"{}\"\n        headers:\n          authorization: \"Bearer ${{secrets.api.key}}\"\n",
            server.url("/collect")
        ),
    );
    format!(
        "title: A step sends a secret
description: The key goes in a header

secrets:
  api:
    key:
      type: env
      key: SHOP_API_KEY

method[1]:
{step}rollbacks[0]:
"
    )
}

#[test]
fn a_secret_header_to_an_unlisted_host_is_refused_before_the_run() {
    let lab = Lab::without_admin("ok");
    let server = HttpStub::start(|_| Reply::text(200, "taken"));

    let output = lab
        .run_command(&sends_a_secret(&server))
        .env("SHOP_API_KEY", "server-key-7731")
        .output()
        .expect("run tumult");

    let error = fatal_error(&output.stderr);
    assert!(!output.status.success(), "the run went ahead: {error}");
    assert!(
        error.contains(
            "step 'call-with-the-key' sends a secret, or a value of the environment, to a host \
             that is not listed"
        ),
        "{error}"
    );
    assert!(!error.contains("server-key-7731"), "{error}");
    assert!(server.requests().is_empty(), "the request was sent");
    assert!(
        !lab.path("journal.toon").exists(),
        "a refused run wrote a journal"
    );
}

#[test]
fn allow_host_lets_a_secret_header_go_to_that_host() {
    let lab = Lab::without_admin("ok");
    let server = HttpStub::start(|_| Reply::text(200, "taken"));
    let host = format!("127.0.0.1:{}", server.port());

    let allowed = lab.tumult(&["tools", "allow-host", &host]);
    let again = lab.tumult(&["tools", "allow-host", &host]);
    let output = lab
        .run_command(&sends_a_secret(&server))
        .env("SHOP_API_KEY", "server-key-7731")
        .output()
        .expect("run tumult");

    let said = String::from_utf8_lossy(&allowed.stdout);
    assert!(allowed.status.success(), "{said}");
    assert!(
        said.contains(&format!("now allows HTTP steps to {host}")),
        "{said}"
    );
    assert!(
        String::from_utf8_lossy(&again.stdout).contains("already"),
        "the second call changed the file"
    );
    let policy = lab.path(".tumult/tools.toon");
    let file =
        tumult_core::tool_policy::PolicyFile::from_bytes(&std::fs::read(&policy).unwrap()).unwrap();
    assert_eq!(file.http_hosts, [host]);
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&policy).unwrap().permissions().mode();
        assert_eq!(
            mode & 0o777,
            0o600,
            "a new policy file is for its owner only"
        );
    }
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let requests = server.requests();
    assert_eq!(requests.len(), 1, "{requests:?}");
    assert!(requests[0].contains("authorization: Bearer server-key-7731"));
    let journal = std::fs::read_to_string(lab.path("journal.toon")).unwrap();
    assert!(
        !journal.contains("server-key-7731"),
        "the journal holds the key"
    );
}

#[test]
fn allow_host_refuses_what_is_not_a_host_and_writes_nothing() {
    let lab = Lab::without_admin("ok");

    for bad in ["http://shop.test", "shop.test:web", "*.10.0.0.1", ""] {
        let output = lab.tumult(&["tools", "allow-host", bad]);
        assert!(!output.status.success(), "{bad} was taken");
    }
    assert!(!lab.path(".tumult/tools.toon").exists());
}

/// An experiment whose steady state is a `noop` placeholder and whose
/// method runs the agentic smoke and a trajectory pack.
fn placeholder_and_agentic() -> String {
    let ready = native_step(
        "agent-ready",
        "probe",
        "tumult-hold",
        "noop",
        "        text: agentic-ready\n",
    );
    let smoke = native_step("agentic-smoke", "action", "tumult-agentic", "smoke", "");
    let loop_found = native_step(
        "observe-reflection-loop-detected",
        "probe",
        "tumult-agentic",
        "trajectory",
        "        pack: reflection-loop\n",
    );
    format!(
        "title: The agent recovers from malformed output
description: A placeholder and the native agentic plugin

steady_state_hypothesis:
  title: The agent is ready
  probes[1]:
{}      tolerance:
        type: regex
        pattern: \"agentic-ready\"
method[2]:
{smoke}{loop_found}    tolerance:
      type: regex
      pattern: \"actual: trajectory_contract_failed:loop_detected\"
rollbacks[0]:
",
        indented(&ready)
    )
}

#[test]
fn a_noop_placeholder_and_the_agentic_plugin_run_through_the_cli() {
    let lab = Lab::without_admin("ok");

    let output = lab
        .run_command(&placeholder_and_agentic())
        .output()
        .expect("run tumult");

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    let journal = lab.journal(&output);
    let ready = &journal.steady_state_before.as_ref().unwrap().probe_results[0];
    assert_eq!(ready.output.as_deref(), Some("agentic-ready"));
    for step in &journal.method_results {
        assert!(step.error.is_none(), "{}: {:?}", step.name, step.error);
    }
    let smoke = journal.method_results[0].output.as_deref().unwrap();
    assert!(smoke.contains("result: pass"), "{smoke}");
}

#[test]
fn allow_target_writes_one_entry_once_for_its_owner_only() {
    use std::os::unix::fs::PermissionsExt as _;
    let lab = Lab::without_admin("ok");

    let added = lab.tumult(&["tools", "allow-target", "demo-postgres"]);
    let range = lab.tumult(&["tools", "allow-target", "10.20.0.0/16"]);
    let again = lab.tumult(&["tools", "allow-target", "demo-postgres"]);

    let said = String::from_utf8_lossy(&added.stdout);
    assert!(added.status.success(), "{said}");
    assert!(
        said.contains("now lets a step of a service name the target demo-postgres"),
        "{said}"
    );
    assert!(range.status.success());
    assert!(
        String::from_utf8_lossy(&again.stdout).contains("already"),
        "the second call changed the file"
    );
    let policy = lab.path(".tumult/tools.toon");
    let file =
        tumult_core::tool_policy::PolicyFile::from_bytes(&std::fs::read(&policy).unwrap()).unwrap();
    assert_eq!(file.targets, ["demo-postgres", "10.20.0.0/16"]);
    let mode = std::fs::metadata(&policy).unwrap().permissions().mode();
    assert_eq!(
        mode & 0o777,
        0o600,
        "a new policy file is for its owner only"
    );
}

#[test]
fn allow_target_refuses_what_is_not_a_target_and_writes_nothing() {
    let lab = Lab::without_admin("ok");

    for (bad, says) in [
        (
            "http://shop.test",
            "is not a host, an address, a range, a container",
        ),
        ("a b", "is not a host, an address, a range, a container"),
        (
            "10.0.0.0/33",
            "is not a host, an address, a range, a container",
        ),
        ("*", "is not a host, an address, a range, a container"),
        ("", "is not a host, an address, a range, a container"),
        ("0.0.0.0/0", "names too many addresses"),
        ("fd00::/16", "names too many addresses"),
        ("localhost", "names every port of this machine"),
        ("[::1]", "names every port of this machine"),
        (
            "demo:080",
            "is not a host, an address, a range, a container",
        ),
        (
            "any-address:tumult-network/add-latency",
            "tumult tools allow-function tumult-network/add-latency",
        ),
    ] {
        let output = lab.tumult(&["tools", "allow-target", bad]);
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{bad} was taken");
        assert!(error.contains(says), "{error}");
    }
    assert!(!lab.path(".tumult/tools.toon").exists());
}

#[test]
fn allow_host_takes_this_machine_without_a_port_for_the_cli_and_warns_of_a_service() {
    let lab = Lab::without_admin("ok");

    let bare = lab.tumult(&["tools", "allow-host", "localhost"]);
    let with_port = lab.tumult(&["tools", "allow-host", "localhost:8080"]);

    let warned = String::from_utf8_lossy(&bare.stderr);
    assert!(bare.status.success(), "{warned}");
    assert!(
        warned.contains(
            "warning: the entry localhost is only for the runs you start with tumult. It opens \
             every port of this machine, so a server (tumultd, tumult-mcp) whose file holds it \
             refuses every run. For a server, name the one port a step calls, such as \
             localhost:8080"
        ),
        "{warned}"
    );
    assert!(with_port.status.success());
    assert!(!String::from_utf8_lossy(&with_port.stderr).contains("warning"));
}

#[test]
fn allow_host_refuses_this_machine_without_a_port_in_a_file_a_service_reads() {
    let lab = Lab::without_admin("ok");
    let system = lab.path("etc/tools.toon");
    let named = lab.path("service/tools.toon");
    std::fs::create_dir_all(lab.path("service")).unwrap();
    let says = "a daemon or an MCP server reads this file and refuses the entry localhost: \
                name the one port a step calls, such as localhost:8080";

    // The system file, and the file TUMULT_TOOL_POLICY names.
    let to_system = lab
        .command(&["tools", "allow-host", "localhost", "--policy"])
        .arg(&system)
        .env("TUMULT_TEST_SYSTEM_POLICY", &system)
        .output()
        .expect("run tumult");
    let to_named = lab
        .command(&["tools", "allow-host", "localhost", "--policy"])
        .arg(&named)
        .env("TUMULT_TOOL_POLICY", &named)
        .output()
        .expect("run tumult");
    let with_port = lab
        .command(&["tools", "allow-host", "localhost:8080", "--policy"])
        .arg(&named)
        .env("TUMULT_TOOL_POLICY", &named)
        .output()
        .expect("run tumult");

    for refused in [&to_system, &to_named] {
        let error = String::from_utf8_lossy(&refused.stderr);
        assert!(!refused.status.success(), "{error}");
        assert!(error.contains(says), "{error}");
    }
    assert!(!system.exists(), "the system file was written");
    assert!(with_port.status.success());
    let said = String::from_utf8_lossy(&with_port.stdout);
    assert!(
        said.contains(&format!(
            "It is a new file. A server reads it once it is started with TUMULT_TOOL_POLICY={}.",
            named.display()
        )),
        "{said}"
    );
    // The same file by another path is the same file.
    let by_another_path = lab
        .command(&["tools", "allow-host", "localhost", "--policy"])
        .arg(lab.path("service/../service/tools.toon"))
        .env("TUMULT_TOOL_POLICY", &named)
        .output()
        .expect("run tumult");
    let error = String::from_utf8_lossy(&by_another_path.stderr);
    assert!(!by_another_path.status.success(), "{error}");
    assert!(error.contains(says), "{error}");
    let file =
        tumult_core::tool_policy::PolicyFile::from_bytes(&std::fs::read(&named).unwrap()).unwrap();
    assert_eq!(file.http_hosts, ["localhost:8080"]);
}

#[test]
fn allow_target_warns_of_an_entry_that_clears_nothing_on_a_service() {
    let lab = Lab::without_admin("ok");

    let loopback = lab.tumult(&["tools", "allow-target", "127.0.0.0/8"]);
    let plain = lab.tumult(&["tools", "allow-target", "localhost:5432"]);

    assert!(loopback.status.success());
    assert!(
        String::from_utf8_lossy(&loopback.stderr)
            .contains("warning: the entry 127.0.0.0/8 clears no target on a service"),
        "{}",
        String::from_utf8_lossy(&loopback.stderr)
    );
    assert!(plain.status.success());
    assert!(!String::from_utf8_lossy(&plain.stderr).contains("warning"));
}

#[test]
fn allow_cloud_writes_the_template_a_function_may_start() {
    let lab = Lab::without_admin("ok");

    let template = lab.tumult(&["tools", "allow-cloud", "aws/fis_start_experiment:EXTabc123"]);
    let bare = lab.tumult(&["tools", "allow-cloud", "aws/fis_start_experiment"]);

    assert!(template.status.success());
    assert!(String::from_utf8_lossy(&template.stdout)
        .contains("now lets a service call aws/fis_start_experiment:EXTabc123"));
    assert!(!bare.status.success());
    assert!(String::from_utf8_lossy(&bare.stderr).contains("starts a stored template"));
}

#[test]
fn allow_cloud_writes_one_function_and_refuses_what_names_none() {
    let lab = Lab::without_admin("ok");

    let added = lab.tumult(&["tools", "allow-cloud", "aws/ec2_stop_instance"]);
    let marked = lab.tumult(&["tools", "allow-cloud", "aws/ec2_terminate_instance!"]);
    let again = lab.tumult(&["tools", "allow-cloud", "aws/ec2_stop_instance"]);
    let bad = lab.tumult(&["tools", "allow-cloud", "aws/*"]);

    assert!(added.status.success());
    assert!(String::from_utf8_lossy(&added.stdout)
        .contains("now lets a service call aws/ec2_stop_instance"));
    assert!(marked.status.success());
    assert!(String::from_utf8_lossy(&again.stdout).contains("already"));
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("names no function of tumult-cloud"));
    let file = tumult_core::tool_policy::PolicyFile::from_bytes(
        &std::fs::read(lab.path(".tumult/tools.toon")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        file.cloud,
        ["aws/ec2_stop_instance", "aws/ec2_terminate_instance!"]
    );
}

#[test]
fn the_cli_refuses_a_step_that_names_a_metadata_address_before_the_run() {
    let lab = Lab::without_admin("ok");
    let step = "  - name: look-up-metadata
    activity_type: action
    provider:
      type: script
      plugin: tumult-network
      function: host-lookup
      arguments:
        target_host: \"169.254.169.254\"
";
    let experiment = format!(
        "title: A step names a metadata address
description: The CLI refuses it

method[1]:
{step}rollbacks[0]:
"
    );

    let output = lab.run_command(&experiment).output().expect("run tumult");

    let error = fatal_error(&output.stderr);
    assert!(!output.status.success(), "the run went ahead: {error}");
    assert!(
        error.contains(
            "step 'look-up-metadata' names an address of the network or the cloud itself in \
             target_host"
        ),
        "{error}"
    );
    assert!(
        !lab.path("journal.toon").exists(),
        "a refused run wrote a journal"
    );
}

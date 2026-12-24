//! A function that gives the Docker socket to a container, on a machine
//! whose steps reach Docker over TCP, as those of the demo stack do. Its
//! plan is refused before anyone approves it, and nothing asks Docker.
#![cfg(unix)]

mod bench;

use std::collections::HashMap;
use std::sync::Arc;

use bench::{local_targets, with_calls, Bench};
use tumult_core::runner::ActivityExecutor;
use tumult_core::tool_policy::{PolicyFile, Reader, ToolPolicy};
use tumult_core::types::{Activity, Experiment, Provider};
use tumult_exec::{check, ProviderExecutor};
use tumult_test_utils::write_executable;

const WHY: &str = "needs the Docker socket; this server reaches Docker over tcp";

/// The policy of the bench, with the variables of `step_env` for the steps.
fn policy(bench: &Bench, step_env: &[&str]) -> Arc<ToolPolicy> {
    let file = PolicyFile {
        step_env: step_env.iter().map(|name| (*name).to_string()).collect(),
        ..local_targets()
    };
    let path = bench.write("tools.toon", &with_calls(file));
    let reader = Reader::Service {
        operator: Some(path),
    };
    Arc::new(ToolPolicy::load(&reader).expect("the policy"))
}

fn step(name: &str, plugin: &str, function: &str, argument: &str) -> Activity {
    Activity {
        name: name.into(),
        provider: Provider::Script {
            plugin: plugin.into(),
            function: function.into(),
            arguments: HashMap::from([(argument.to_string(), serde_json::json!("app"))]),
            timeout_s: Some(20.0),
        },
        ..Activity::default()
    }
}

fn pause() -> Activity {
    step("freeze-it", "tumult-pumba", "pause-container", "container")
}

fn plan(method: Vec<Activity>, rollbacks: Vec<Activity>) -> Experiment {
    Experiment {
        title: "a plan".into(),
        method,
        rollbacks,
        ..Experiment::default()
    }
}

/// Every refusal of `plan`, with the rule and the line that names the step.
fn refusals(policy: &Arc<ToolPolicy>, plan: &Experiment) -> Vec<(&'static str, String)> {
    ProviderExecutor::new(policy.clone(), HashMap::new())
        .refusals_of(plan)
        .iter()
        .flat_map(|refusal| refusal.lines_in(plan))
        .collect()
}

#[test]
fn over_tcp_a_step_that_needs_the_socket_is_refused_before_the_run_and_named() {
    let mut bench = Bench::new();
    bench.env.set("DOCKER_HOST", "tcp://docker-proxy:2375");
    let policy = policy(&bench, &["DOCKER_HOST"]);
    let plan = plan(
        vec![
            step(
                "look",
                "tumult-containers",
                "container-state",
                "container_id",
            ),
            pause(),
        ],
        vec![step(
            "kill-it",
            "tumult-pumba",
            "kill-container",
            "container",
        )],
    );

    let found = refusals(&policy, &plan);
    let to_start = check::clear_to_start(&plan, &policy).unwrap_err();
    let executor = ProviderExecutor::new(policy.clone(), HashMap::new());
    let at_the_start = executor.clear_plan(&plan).unwrap_err();
    let warned = check::missing_programs(&plan, &policy).expect("a warning");

    assert_eq!(found.len(), 2, "{found:?}");
    for ((rule, line), owner) in found.iter().zip([
        "activity 'freeze-it': the function tumult-pumba/pause-container",
        "activity 'kill-it': the function tumult-pumba/kill-container",
    ]) {
        assert_eq!(*rule, "tool.docker_socket_needed");
        assert!(line.starts_with(&format!("{owner} {WHY}")), "{line}");
        assert!(
            !line.contains("docker-proxy"),
            "it names an address: {line}"
        );
    }
    for said in [to_start.to_string(), at_the_start.named_in(&plan)] {
        assert!(said.contains("activity 'freeze-it'"), "{said}");
        assert!(said.contains(WHY), "{said}");
    }
    assert!(warned.contains(WHY), "{warned}");
    // The text may go to a caller who may not read a filled name.
    assert!(!warned.contains("freeze-it"), "{warned}");
    assert_eq!(bench.calls(), Vec::<String>::new());
}

#[test]
fn over_tcp_a_step_that_starts_anyway_ends_before_it_asks_docker() {
    let mut bench = Bench::new();
    bench.env.set("DOCKER_HOST", "tcp://docker-proxy:2375");
    let executor = ProviderExecutor::new(policy(&bench, &["DOCKER_HOST"]), HashMap::new());

    let refused = executor.execute(&pause());
    let other = executor.execute(&step(
        "look",
        "tumult-containers",
        "container-state",
        "container_id",
    ));

    assert!(!refused.success);
    let error = refused.error.unwrap_or_default();
    assert!(error.contains(WHY), "{error}");
    assert!(other.success, "{:?}", other.error);
    let calls = bench.calls();
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert!(calls[0].starts_with("docker inspect"), "{calls:?}");
}

#[test]
fn with_a_socket_or_a_variable_no_step_gets_nothing_changes() {
    let mut bench = Bench::new();
    let plan = plan(vec![pause()], Vec::new());
    for (host, step_env) in [
        (None, vec!["DOCKER_HOST"]),
        (
            Some("unix:///run/user/1000/docker.sock"),
            vec!["DOCKER_HOST"],
        ),
        // The steps do not get it, so they use the default socket.
        (Some("tcp://docker-proxy:2375"), vec![]),
    ] {
        match host {
            Some(host) => bench.env.set("DOCKER_HOST", host),
            None => bench.env.remove("DOCKER_HOST"),
        };
        let policy = policy(&bench, &step_env);

        let found = refusals(&policy, &plan);
        let cleared = check::clear_to_start(&plan, &policy);
        let ran = ProviderExecutor::new(policy.clone(), HashMap::new()).execute(&pause());

        assert_eq!(found, [], "{host:?}");
        assert!(cleared.is_ok(), "{host:?}: {cleared:?}");
        assert_eq!(check::missing_programs(&plan, &policy), None, "{host:?}");
        assert!(ran.success, "{host:?}: {:?}", ran.error);
        assert!(bench.calls()[0].starts_with("docker run"), "{host:?}");
    }
}

/// A `pumba` of the machine talks to Docker itself and mounts nothing.
#[test]
fn over_tcp_a_pumba_program_of_the_machine_needs_no_socket() {
    let mut bench = Bench::new();
    bench.env.set("DOCKER_HOST", "tcp://docker-proxy:2375");
    write_executable(
        bench.path("bin/pumba"),
        "#!/bin/sh\necho \"pumba $*\" >> \"$CALLS\"\n",
    );
    let policy = policy(&bench, &["DOCKER_HOST"]);

    let found = refusals(&policy, &plan(vec![pause()], Vec::new()));
    let ran = ProviderExecutor::new(policy, HashMap::new()).execute(&pause());

    assert_eq!(found, []);
    assert!(ran.success, "{:?}", ran.error);
    assert!(bench.calls()[0].starts_with("pumba pause"));
}

//! A program that a remote host lacks for its `run_tool` step is found
//! before the first step of the run, and Tumult installs nothing there.
#![cfg(unix)]

mod ssh_host;

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use serde_json::json;
use ssh_host::{Answer, Host};
use tokio_util::sync::CancellationToken;
use tumult_core::runner::ActivityExecutor as _;
use tumult_core::types::{Activity, Experiment, Provider};
use tumult_exec::ProviderExecutor;
use tumult_test_utils::EnvGuard;

/// A host with the programs in `folder` only, and `release` as its
/// `/etc/os-release`. It answers the question as the shell of a host does.
fn holding(folder: &Path, release: &str) -> Answer {
    let (folder, release) = (folder.to_path_buf(), release.to_string());
    Arc::new(move |program| {
        let output = std::process::Command::new("/bin/sh")
            .args(["-c", &program.replace("cat /etc/os-release", "true")])
            .env("PATH", &folder)
            .output()
            .expect("a shell");
        String::from_utf8_lossy(&output.stdout).into_owned() + &release
    })
}

fn on_the_host(host: &Host, function: &str) -> Activity {
    Activity {
        name: "secret-name".into(),
        provider: Provider::Native {
            plugin: "tumult-ssh".into(),
            function: "run_tool".into(),
            arguments: host.arguments(
                "tumult-stress",
                function,
                &json!({"workers": "1", "timeout": "1"}),
            ),
        },
        ..Activity::default()
    }
}

fn plan(method: Vec<Activity>) -> Experiment {
    Experiment {
        title: "remote".into(),
        method,
        ..Experiment::default()
    }
}

struct Bench {
    dir: tempfile::TempDir,
    env: EnvGuard,
}

fn bench() -> Bench {
    let dir = tempfile::tempdir().unwrap();
    let mut env = EnvGuard::lock();
    env.set("HOME", dir.path());
    std::fs::create_dir(dir.path().join("programs")).unwrap();
    tumult_test_utils::write_executable(dir.path().join("programs/dirname"), "exit 0\n");
    Bench { dir, env }
}

impl Bench {
    fn host(&self, release: &str) -> Host {
        let answer = holding(&self.dir.path().join("programs"), release);
        Host::start(self.dir.path(), answer)
    }
}

fn prepared(host: &Host, experiment: &Experiment) -> Result<(), String> {
    let executor = ProviderExecutor::new(host.policy(), HashMap::new());
    let made = executor.prepare(experiment, None);
    assert!(executor.installed().is_empty());
    made.map_err(|refused| refused.to_string())
}

#[test]
fn a_program_the_remote_host_lacks_refuses_the_run_with_the_command_to_run_there() {
    let bench = bench();
    let host = bench.host("NAME=x\nID=fedora\n");
    let twice = plan(vec![
        on_the_host(&host, "cpu-stress"),
        on_the_host(&host, "cpu-stress"),
    ]);

    let refused = prepared(&host, &twice).unwrap_err();

    assert_eq!(
        refused,
        "method step 1 runs tumult-stress/cpu-stress on a remote host that does not hold \
         stress-ng. Tumult installs nothing on a remote host. Run there as root: dnf install \
         --assumeyes --setopt=install_weak_deps=False -- stress-ng"
    );
    let sent = host.sent();
    assert!(sent.contains("command -v 'stress-ng'"), "{sent}");
    assert!(!sent.contains("dnf"), "it only looks: {sent}");
}

#[test]
fn a_remote_host_of_no_known_family_gets_no_command() {
    let bench = bench();
    let host = bench.host("ID=\"$(reboot)\"\n");
    let refused = prepared(&host, &plan(vec![on_the_host(&host, "cpu-stress")])).unwrap_err();
    assert!(
        refused.ends_with("Tumult installs nothing on a remote host: install it there by hand"),
        "{refused}"
    );
}

#[test]
fn a_remote_host_that_holds_the_programs_or_is_not_there_refuses_nothing() {
    let bench = bench();
    let host = bench.host("ID=debian\n");
    tumult_test_utils::write_executable(bench.dir.path().join("programs/stress-ng"), "exit 0\n");
    let mut experiment = plan(vec![on_the_host(&host, "cpu-stress")]);
    assert_eq!(prepared(&host, &experiment), Ok(()));
    assert!(host.sent().contains("command -v 'stress-ng'"));

    // A host nobody answers at: the step fails when it starts, as before.
    let Provider::Native { arguments, .. } = &mut experiment.method[0].provider else {
        panic!("a native step");
    };
    let closed = tumult_test_utils::unused_addr().port();
    arguments.insert("port".into(), json!(closed));
    assert_eq!(prepared(&host, &experiment), Ok(()));
}

#[test]
fn a_stop_ends_the_look_at_a_remote_host() {
    let bench = bench();
    let host = bench.host("");
    let stop = CancellationToken::new();
    stop.cancel();
    let executor = ProviderExecutor::new(host.policy(), HashMap::new());
    let door = tumult_test_utils::Door::open();
    let mut experiment = plan(vec![on_the_host(&host, "cpu-stress")]);
    let Provider::Native { arguments, .. } = &mut experiment.method[0].provider else {
        panic!("a native step");
    };
    arguments.insert("port".into(), json!(door.port()));

    let refused = executor.prepare(&experiment, Some(&stop)).unwrap_err();

    assert_eq!(refused.to_string(), "stopped before the first step");
}

/// Only a tool of Tumult names its programs: a command of an admin entry
/// opens no connection before its step.
#[test]
fn a_plain_command_on_a_remote_host_is_not_asked_for_programs() {
    let bench = bench();
    let host = bench.host("ID=debian\n");
    let mut experiment = plan(vec![on_the_host(&host, "cpu-stress")]);
    let Provider::Native { function, .. } = &mut experiment.method[0].provider else {
        panic!("a native step");
    };
    *function = "execute".into();
    assert_eq!(prepared(&host, &experiment), Ok(()));
    assert_eq!(host.sent(), "");
}

/// Nothing is installed here for a run that a remote host refuses.
#[test]
fn a_remote_host_that_lacks_a_program_keeps_this_one_as_it_is() {
    let mut bench = bench();
    let system = tumult_test_utils::PackageSystem::make(&bench.dir.path().join("here"), "debian");
    bench
        .env
        .set("TUMULT_TEST_SYSTEM_ROOT", system.root())
        .set("TUMULT_TEST_SYSTEM_PATH", system.programs());
    let host = bench.host("ID=debian\n");
    let policy = host.policy_with("install_in[1]: lab\n");
    let executor = ProviderExecutor::new(Arc::new(policy), HashMap::new());
    let executor = executor.in_environment("lab").unwrap();
    let mut here = on_the_host(&host, "cpu-stress");
    let Provider::Native { arguments, .. } = &here.provider else {
        panic!("a native step");
    };
    here.provider = Provider::Script {
        plugin: "tumult-stress".into(),
        function: "cpu-stress".into(),
        arguments: serde_json::from_value(arguments["arguments"].clone()).unwrap(),
        timeout_s: None,
    };
    let experiment = plan(vec![here.clone(), on_the_host(&host, "cpu-stress")]);

    let refused = executor.prepare(&experiment, None).unwrap_err().to_string();
    assert!(refused.contains("on a remote host"), "{refused}");
    assert!(system.calls().is_empty(), "{:?}", system.calls());

    // Alone, the step here gets its package.
    let mut programs = plan(vec![here]);
    tumult_test_utils::write_executable(system.programs().join("dirname"), "exit 0\n");
    programs.title = "here".into();
    executor.prepare(&programs, None).unwrap();
    assert_eq!(executor.installed().len(), 1);
}

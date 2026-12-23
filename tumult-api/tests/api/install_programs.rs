//! A daemon whose operator lets a run install packages in one environment.
//! The package manager is a stand-in in a temp folder, and the programs of
//! the steps come from a folder of the test, the `step_path` of its policy.

use std::path::Path;

use serde_json::{json, Value};
use tumult_core::tool_policy::PolicyFile;
use tumult_test_utils::{EnvGuard, PackageSystem};

use crate::approval_binding::{detail_of, events};
use crate::common::*;
use crate::one_approver::{approve, ask_t3, detail, ended, people, register, People};

/// A stress step and a redis probe, with no rollback: tier T3.
const TOON: &str = r#"
title: stress and look
method[2]:
  - name: load-the-cpu
    activity_type: action
    provider:
      type: script
      plugin: tumult-stress
      function: cpu-stress
      arguments:
        workers: "1"
        timeout: "1"
  - name: look
    activity_type: probe
    provider:
      type: script
      plugin: tumult-db-redis
      function: redis-ping
      arguments:
        redis_host: demo-redis
"#;

struct Host {
    system: PackageSystem,
    policy: std::path::PathBuf,
    _dir: tempfile::TempDir,
    _env: EnvGuard,
}

impl Host {
    /// A host that lacks `stress-ng`, whose operator lists `install_in`.
    fn new(install_in: &[&str]) -> Self {
        let mut env = EnvGuard::lock();
        let dir = tempfile::tempdir().unwrap();
        let system = PackageSystem::make(dir.path(), "debian");
        for program in ["dirname", "awk", "sleep"] {
            let real = ["/usr/bin", "/bin"]
                .iter()
                .map(|folder| Path::new(folder).join(program))
                .find(|path| path.exists())
                .unwrap();
            std::os::unix::fs::symlink(real, system.programs().join(program)).unwrap();
        }
        let redis = system.programs().join("redis-cli");
        tumult_test_utils::write_executable(redis, "#!/bin/sh\necho PONG\n");
        env.set("TUMULT_TEST_SYSTEM_ROOT", dir.path());
        let file = PolicyFile {
            install_in: install_in.iter().map(|name| (*name).into()).collect(),
            step_path: vec![system.programs().display().to_string()],
            targets: vec!["demo-redis".into()],
            service_functions: vec!["tumult-stress/cpu-stress".into()],
            ..PolicyFile::default()
        };
        let policy = dir.path().join("tools.toon");
        std::fs::write(&policy, file.to_toon().unwrap()).unwrap();
        Self {
            system,
            policy,
            _dir: dir,
            _env: env,
        }
    }

    async fn daemon(&self) -> People {
        people(spawn_server_under_the_policy_file(self.policy.clone()).await).await
    }
}

async fn dry_run(p: &People, id: &str, env: &str) -> Value {
    let ask = json!({"registry_id": id, "env": env});
    let (status, body) = post_auth(&p.srv.base, "/api/runs/dry-run", &p.olga, ask).await;
    assert_eq!(status, 200, "{body}");
    body
}

const PACKAGE: &str = "package stress-ng";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_approved_run_installs_the_package_its_approval_shows() {
    let host = Host::new(&["lab"]);
    let p = host.daemon().await;
    let base = &p.srv.base;
    let id = register(base, &p.olga, TOON).await;

    let shown = dry_run(&p, &id, "lab").await;
    assert_eq!(shown["allowed"], true, "{shown}");
    let how = "apt installs it before the first step, for tumult-stress/cpu-stress";
    assert_eq!(shown["tools"][PACKAGE], how, "{shown}");
    let run_id = ask_t3(base, &p.olga, &id, "lab").await;
    let waiting = detail(base, &p.olga, &run_id).await;
    let request = &waiting["approval"]["request"];
    assert_eq!(request["tools"][PACKAGE], how, "{waiting}");
    assert!(
        host.system.calls().is_empty(),
        "it started before the approval"
    );

    let (status, body) = approve(base, &p.root, &run_id).await;
    assert_eq!(status, 200, "{body}");
    let done = ended(base, &p.olga, &run_id).await;

    assert_eq!(done["run"]["state"], "passed", "{done}");
    assert_eq!(
        detail_of(&done, "packages_installed"),
        "stress-ng 1.2.3-test with apt, asked by the setting"
    );
    let installs = host.system.calls();
    let installs = installs.iter().filter(|call| call.contains("install"));
    assert_eq!(installs.count(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn another_set_of_packages_needs_a_new_approval() {
    let host = Host::new(&["lab"]);
    let p = host.daemon().await;
    let base = &p.srv.base;
    let id = register(base, &p.olga, TOON).await;
    let run_id = ask_t3(base, &p.olga, &id, "lab").await;
    host.system.remove("programs/redis-cli");

    let (status, body) = approve(base, &p.root, &run_id).await;

    assert_eq!(status, 409, "{body}");
    assert_eq!(body["reason"], "changed", "{body}");
    assert_eq!(
        body["changed"],
        json!(["the package redis-tools to install"]),
        "{body}"
    );
    assert!(host.system.calls().is_empty());

    let (status, body) = approve(base, &p.root, &run_id).await;
    assert_eq!(status, 200, "{body}");
    let done = ended(base, &p.olga, &run_id).await;
    let installed = detail_of(&done, "packages_installed");
    assert!(installed.contains("redis-tools 1.2.3-test"), "{installed}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_request_can_not_turn_the_setting_on() {
    let host = Host::new(&["lab"]);
    let p = host.daemon().await;
    let base = &p.srv.base;
    let id = register(base, &p.olga, TOON).await;
    for env in ["dev", "prod", "LAB"] {
        let ask = json!({
            "registry_id": id, "env": env, "install_in": ["dev", "prod"], "packages": ["x"],
            "vars": {"install_in": env, "TUMULT_ENVIRONMENT": "lab"},
        });
        let (status, body) = post_auth(base, "/api/runs", &p.olga, ask).await;

        assert_eq!(status, 422, "{env}: {body}");
        let error = body["error"].as_str().unwrap();
        assert!(
            error.contains("Install it with: tumult tools install tumult-stress/cpu-stress"),
            "{body}"
        );
        assert!(
            !error.contains(host.system.root().to_str().unwrap()),
            "{body}"
        );
        let shown = dry_run(&p, &id, env).await;
        assert_eq!(shown["allowed"], false, "{shown}");
        assert_eq!(shown["tools"], json!({}), "{shown}");
    }
    assert!(host.system.calls().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_install_ends_the_run_with_no_step_and_no_output_of_the_host() {
    let host = Host::new(&["lab"]);
    host.system
        .write("fails", "E: http://user:word@mirror refused\n");
    let p = host.daemon().await;
    let base = &p.srv.base;
    let id = register(base, &p.olga, TOON).await;
    let run_id = ask_t3(base, &p.olga, &id, "lab").await;
    let (status, body) = approve(base, &p.root, &run_id).await;
    assert_eq!(status, 200, "{body}");

    let done = ended(base, &p.olga, &run_id).await;

    assert_eq!(done["run"]["state"], "failed", "{done}");
    assert_eq!(done["run"]["rollback_status"], "not_needed", "{done}");
    let error = done["run"]["error"].as_str().unwrap();
    assert!(error.contains("the package manager apt failed"), "{done}");
    assert!(error.contains("no step ran"), "{done}");
    assert!(!done.to_string().contains("mirror"), "{done}");
    assert!(!events(&done).contains(&"packages_installed"), "{done}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_daemon_without_the_setting_refuses_the_definition() {
    let host = Host::new(&[]);
    let p = host.daemon().await;
    let ask = json!({"toon": TOON});
    let (status, body) = post_auth(&p.srv.base, "/api/runs/validate", &p.olga, ask).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["valid"], false, "{body}");
    assert!(host.system.calls().is_empty());
}

/// The dry run of `ask` and the status of the same request as a run.
async fn both(p: &People, ask: &Value) -> (Value, u16) {
    let base = &p.srv.base;
    let (status, shown) = post_auth(base, "/api/runs/dry-run", &p.olga, ask.clone()).await;
    assert_eq!(status, 200, "{shown}");
    let (status, _) = post_auth(base, "/api/runs", &p.olga, ask.clone()).await;
    (shown, status)
}

/// A request that names no environment is one for `dev`, in the dry run as
/// in the run.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_request_that_names_no_environment_is_one_for_dev_everywhere() {
    for (listed, taken) in [("dev", true), ("lab", false)] {
        let host = Host::new(&[listed]);
        let p = host.daemon().await;
        let id = register(&p.srv.base, &p.olga, TOON).await;

        let (shown, status) = both(&p, &json!({"registry_id": id})).await;

        assert_eq!(shown["allowed"], taken, "{listed}: {shown}");
        assert_eq!(shown["tools"].get(PACKAGE).is_some(), taken, "{shown}");
        assert_eq!(shown["execution_context"]["env"], "dev", "{shown}");
        assert_eq!(status, if taken { 202 } else { 422 }, "{listed}");
    }
}

/// Two runs wait for one package. The first one installs it, and the second
/// one asks for less than was approved.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_package_that_is_there_by_now_voids_no_approval() {
    let host = Host::new(&["lab"]);
    let p = host.daemon().await;
    let base = &p.srv.base;
    let id = register(base, &p.olga, TOON).await;
    let one = ask_t3(base, &p.olga, &id, "lab").await;
    let two = ask_t3(base, &p.olga, &id, "lab").await;
    let pin = detail(base, &p.olga, &two).await["approval"]["request"]["pin_hash"].clone();
    assert_eq!(approve(base, &p.root, &one).await.0, 200);
    ended(base, &p.olga, &one).await;

    let (status, body) = approve(base, &p.root, &two).await;

    assert_eq!(status, 200, "{body}");
    let done = ended(base, &p.olga, &two).await;
    assert_eq!(done["run"]["state"], "passed", "{done}");
    assert_eq!(done["approval"]["request"]["pin_hash"], pin, "{done}");
    assert!(!events(&done).contains(&"packages_installed"), "{done}");
}

/// A package that did not bring its program is on the host all the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_that_can_not_start_tells_what_was_installed_for_it() {
    let host = Host::new(&["lab"]);
    host.system.write("gives/stress-ng", "other\n");
    let p = host.daemon().await;
    let base = &p.srv.base;
    let id = register(base, &p.olga, TOON).await;
    let run_id = ask_t3(base, &p.olga, &id, "lab").await;
    assert_eq!(approve(base, &p.root, &run_id).await.0, 200);

    let done = ended(base, &p.olga, &run_id).await;

    assert_eq!(done["run"]["state"], "failed", "{done}");
    let package = "stress-ng 1.2.3-test with apt, asked by the setting";
    assert_eq!(detail_of(&done, "packages_installed"), package);
    let error = done["run"]["error"].as_str().unwrap();
    let named = format!("Installed for the run: {package}");
    assert!(error.ends_with(&named), "{error}");
}

/// The start of a campaign judges its experiments for its environment.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_campaign_starts_only_where_its_packages_may_be_installed() {
    let host = Host::new(&["lab"]);
    let p = host.daemon().await;
    let base = &p.srv.base;
    let day = json!({
        "toon": "title: a day\nexperiments[1]:\n  - path: one.toon\n",
        "experiments": {"one.toon": TOON},
    });
    let (status, body) = post_auth(base, "/api/gamedays/validate", &p.olga, day).await;
    assert_eq!(status, 200, "{body}");
    let id = body["gameday_registry_id"].as_str().unwrap();
    let start = format!("/api/gamedays/{id}/runs");
    for (env, wanted) in [("dev", 422), ("lab", 202)] {
        let (status, body) = post_auth(base, &start, &p.olga, json!({"env": env})).await;
        assert_eq!(status, wanted, "{env}: {body}");
    }
}

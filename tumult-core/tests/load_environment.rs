//! A load driver starts with the small environment of a step: the fixed
//! `PATH`, a `HOME` and a `TMPDIR` of its own, the names the operator
//! lists under `step_env`, and the values the driver sets itself. Nothing
//! else of the process that starts it reaches it.
#![cfg(target_os = "linux")]

use std::collections::{BTreeSet, HashMap};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use tumult_core::runner::load_executor_for;
use tumult_core::types::{LoadConfig, LoadTool};
use tumult_test_utils::EnvGuard;

/// A stand-in driver in `dir` that writes the names of the environment it
/// was started with, one line per name, to `names.<n>` in `dir`, and exits.
fn stand_in(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    let script = format!(
        "#!/bin/sh\nn=$(ls {dir}/names.* 2>/dev/null | wc -l)\n\
         tr '\\0' '\\n' < /proc/$$/environ | sed 's/=.*//' > {dir}/names.$n\n",
        dir = dir.display()
    );
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    path
}

/// The names each start of the stand-in in `dir` saw.
fn names_seen(dir: &Path) -> Vec<BTreeSet<String>> {
    let mut seen = Vec::new();
    for n in 0.. {
        let Ok(text) = std::fs::read_to_string(dir.join(format!("names.{n}"))) else {
            break;
        };
        seen.push(text.lines().map(str::to_string).collect());
    }
    seen
}

fn config(tool: LoadTool, script: &str) -> LoadConfig {
    LoadConfig {
        tool,
        script: PathBuf::from(script),
        vus: Some(1),
        duration_s: Some(0.2),
        thresholds: HashMap::new(),
        profile: None,
    }
}

fn names(list: &[&str]) -> BTreeSet<String> {
    list.iter().map(ToString::to_string).collect()
}

/// The service environment of the test: values a load driver must not
/// get, and one the operator lists.
fn service_environment(env: &mut EnvGuard) {
    env.set("LOAD_3C_OF_THE_SERVICE", "value-of-the-server");
    env.set("AWS_SECRET_ACCESS_KEY", "value-of-the-server");
    env.set("LD_PRELOAD", "");
    env.set("HTTPS_PROXY", "http://proxy.invalid");
    env.set(
        "OTEL_EXPORTER_OTLP_ENDPOINT",
        "http://collector.invalid:4317",
    );
    env.set(
        "OTEL_EXPORTER_OTLP_HEADERS",
        "authorization=value-of-the-server",
    );
}

#[test]
fn k6_starts_with_the_small_environment_and_the_names_the_operator_lists() {
    let mut env = EnvGuard::lock();
    let dir = tempfile::tempdir().unwrap();
    let k6 = stand_in(dir.path(), "k6");
    env.set("TUMULT_K6_BINARY", k6.to_str().unwrap());
    service_environment(&mut env);
    let policy_dir = tempfile::tempdir().unwrap();
    let policy =
        tumult_test_utils::tool_policy_listing(policy_dir.path(), &[], &[], &["HTTPS_PROXY"]);

    let executor = load_executor_for(&LoadTool::K6, &policy).unwrap();
    let handle = executor.start(&config(LoadTool::K6, "script.js")).unwrap();
    let _ = executor.stop(handle);

    assert_eq!(
        names_seen(dir.path()),
        [names(&[
            "PATH",
            "HOME",
            "TMPDIR",
            "LANG",
            "LC_ALL",
            "HTTPS_PROXY",
            "K6_AUTO_EXTENSION_RESOLUTION",
            "K6_BINARY_PROVISIONING",
            "K6_OTEL_EXPORTER_OTLP_ENDPOINT",
        ])]
    );
}

#[test]
fn oha_starts_with_the_small_environment_and_the_names_the_operator_lists() {
    let mut env = EnvGuard::lock();
    let dir = tempfile::tempdir().unwrap();
    let oha = stand_in(dir.path(), "oha");
    env.set("TUMULT_OHA_BINARY", oha.to_str().unwrap());
    service_environment(&mut env);
    let policy_dir = tempfile::tempdir().unwrap();
    let policy =
        tumult_test_utils::tool_policy_listing(policy_dir.path(), &[], &[], &["HTTPS_PROXY"]);

    let executor = load_executor_for(&LoadTool::Oha, &policy).unwrap();
    let handle = executor
        .start(&config(LoadTool::Oha, "http://127.0.0.1:9/"))
        .unwrap();
    let _ = executor.stop(handle);

    let small = names(&["PATH", "HOME", "TMPDIR", "LANG", "LC_ALL", "HTTPS_PROXY"]);
    let seen = names_seen(dir.path());
    assert!(seen.len() >= 2, "the version check and a window: {seen:?}");
    for each in seen {
        assert_eq!(each, small);
    }
}

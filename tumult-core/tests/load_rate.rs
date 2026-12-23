//! `max_rps` of a load: the most requests a second, which each load tool
//! keeps to, whatever its users could do.
#![cfg(unix)]

use serde_json::{json, Value};
use tumult_core::engine::validate_experiment;
use tumult_core::runner::k6::k6_shape_args;
use tumult_core::runner::oha::OhaLoadExecutor;
use tumult_core::runner::LoadExecutor;
use tumult_core::types::{Experiment, LoadConfig};
use tumult_test_utils::EnvGuard;

/// A short load by `tool` with the fields `more`.
fn load(tool: &str, more: &Value) -> LoadConfig {
    let mut load = json!({
        "tool": tool, "script": "http://127.0.0.1:1/health", "vus": 4, "duration_s": 0.2,
    });
    let fields = load.as_object_mut().expect("an object");
    fields.extend(more.as_object().expect("the fields").clone());
    serde_json::from_value(load).expect("a load")
}

#[test]
fn oha_keeps_to_the_rate_and_gets_no_limit_when_there_is_none() {
    let mut env = EnvGuard::lock();
    for (more, limited) in [(json!({ "max_rps": 20 }), true), (json!({}), false)] {
        let dir = tempfile::tempdir().expect("a folder");
        let oha = dir.path().join("oha");
        let script = "#!/bin/sh\necho \"$@\" >> \"$(dirname \"$0\")/calls\"\n";
        tumult_test_utils::write_executable(&oha, script);
        env.set("TUMULT_OHA_BINARY", &oha);
        let executor = OhaLoadExecutor::default();
        let started = executor.start(&load("oha", &more)).expect("a start");
        let calls = dir.path().join("calls");
        let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !calls.exists() && std::time::Instant::now() < end {
            // sleep: interval of the bounded poll
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let _ = executor.stop(started);
        let calls = std::fs::read_to_string(&calls).expect("a call");
        assert_eq!(calls.contains(" -q 20 "), limited, "{calls}");
        assert_eq!(calls.contains("-q"), limited, "{calls}");
    }
}

#[test]
fn k6_keeps_to_the_rate_in_each_shape() {
    let ramp = json!({ "type": "ramp", "start_vus": 1, "ramp_up_s": 0.1 });
    for profile in [Value::Null, ramp] {
        let args = |more: Value| k6_shape_args(&load("k6", &more));
        let limited = args(json!({ "max_rps": 20, "profile": profile }));
        let at = limited.iter().position(|arg| arg == "--rps");
        let at = at.unwrap_or_else(|| panic!("no --rps: {limited:?}"));
        assert_eq!(limited[at + 1], "20");
        let free = args(json!({ "profile": profile }));
        assert_eq!(free, limited[..at], "the shape stays as it was");
    }
}

#[test]
fn a_rate_is_a_whole_number_in_its_range() {
    let refused = |rate: u32| {
        let experiment = Experiment {
            load: Some(load("oha", &json!({ "max_rps": rate }))),
            ..valid()
        };
        validate_experiment(&experiment)
            .err()
            .map(|e| e.to_string())
    };
    for rate in [1, 10_000] {
        assert_eq!(refused(rate), None, "{rate}");
    }
    for rate in [0, 10_001] {
        let said = refused(rate).unwrap_or_default();
        assert!(said.contains("max_rps") && said.contains("10000"), "{said}");
    }
}

/// An experiment with one step.
fn valid() -> Experiment {
    let step = json!({
        "name": "look", "activity_type": "probe",
        "provider": { "type": "native", "plugin": "tumult-hold", "function": "hold",
            "arguments": { "seconds": 1 } },
    });
    let experiment = json!({ "title": "a load", "method": [step] });
    serde_json::from_value(experiment).expect("an experiment")
}

/// A stored definition with no rate reads and writes as before.
#[test]
fn a_load_with_no_rate_writes_no_field_for_it() {
    let text = serde_json::to_string(&load("oha", &json!({}))).expect("text");
    assert!(!text.contains("max_rps"), "{text}");
}

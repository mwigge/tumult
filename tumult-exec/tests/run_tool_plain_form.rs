//! A `run_tool` step sends each host of the tool it runs in the plain form
//! the judge read. The remote host is an in-process SSH server on a loopback
//! port that records the command and the program it is sent, and answers
//! with status 0; it runs nothing.
#![cfg(unix)]

mod ssh_host;

use std::sync::Arc;

use ssh_host::Host;
use tumult_core::runner::ActivityExecutor as _;
use tumult_core::types::{Activity, Provider};
use tumult_exec::ProviderExecutor;

#[test]
fn a_tool_on_a_remote_host_is_sent_each_host_in_the_plain_form_the_judge_read() {
    let dir = tempfile::TempDir::new().expect("a temp dir");
    let mut env = tumult_test_utils::EnvGuard::lock();
    env.set("HOME", dir.path());
    let host = Host::start(dir.path(), Arc::new(|_| "PONG\n".into()));
    let executor = ProviderExecutor::new(host.policy(), std::collections::HashMap::new());

    let outcome = executor.execute(&Activity {
        name: "remote-ping".into(),
        provider: Provider::Native {
            plugin: "tumult-ssh".into(),
            function: "run_tool".into(),
            arguments: host.arguments(
                "tumult-db-redis",
                "redis-ping",
                &serde_json::json!({"redis_host": "Demo-Redis"}),
            ),
        },
        ..Default::default()
    });

    let sent = host.sent();
    assert!(outcome.success, "{outcome:?}\n{sent}");
    assert!(sent.starts_with("sh -s\n"), "{sent}");
    assert!(sent.contains("TUMULT_REDIS_HOST='demo-redis'\n"), "{sent}");
    assert!(!sent.contains("Demo-Redis"), "{sent}");
}

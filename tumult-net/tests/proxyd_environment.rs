//! The chaos proxy daemon starts with only the variables that shape its
//! log; nothing else of the process that starts it reaches it.
#![cfg(target_os = "linux")]

use std::collections::BTreeSet;
use std::os::unix::fs::PermissionsExt;

fn free_addr() -> std::net::SocketAddr {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind an ephemeral port");
    listener.local_addr().expect("local addr")
}

#[tokio::test]
async fn the_proxy_daemon_gets_only_the_variables_of_its_log() {
    let mut env = tumult_test_utils::EnvGuard::lock();
    let dir = tempfile::tempdir().unwrap();
    let daemon = dir.path().join("proxyd");
    std::fs::write(
        &daemon,
        format!(
            "#!/bin/sh\ntr '\\0' '\\n' < /proc/$$/environ | sed 's/=.*//' > {}/names\n",
            dir.path().display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&daemon, std::fs::Permissions::from_mode(0o700)).unwrap();
    env.set("TUMULT_NET_PROXYD", daemon.to_str().unwrap());
    env.set("NET_3C_OF_THE_SERVICE", "value-of-the-server");
    env.set("AWS_SECRET_ACCESS_KEY", "value-of-the-server");
    env.set("RUST_LOG", "info");
    env.set("TUMULT_ENVIRONMENT", "test");

    let started = tumult_net::actions::start_proxy(
        free_addr(),
        free_addr(),
        tumult_net::FaultProfile::default(),
    )
    .await;

    assert!(started.is_err(), "the stand-in serves nothing");
    let seen: BTreeSet<String> = std::fs::read_to_string(dir.path().join("names"))
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    let mut expected: BTreeSet<String> = ["RUST_LOG", "TUMULT_ENVIRONMENT"]
        .iter()
        .map(ToString::to_string)
        .collect();
    for name in tumult_otel::logging::LOG_VARIABLES {
        if std::env::var_os(name).is_some() {
            expected.insert(name.to_string());
        }
    }
    assert_eq!(seen, expected);
}

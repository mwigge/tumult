//! A chaos proxy belongs to the run that started it: no other run stops it,
//! and the end of its run ends it. The proxy here is a stand-in under the
//! name of the daemon.
#![cfg(target_os = "linux")]

use std::collections::HashMap;
use std::net::{SocketAddr, TcpListener, TcpStream};

use tumult_core::runner::{ActivityExecutor as _, ActivityOutcome};
use tumult_core::tool_policy::{Seat, ToolPolicy};
use tumult_core::types::{Activity, Provider};
use tumult_test_utils::EnvGuard;

/// A stand-in for the daemon. With `STUBBORN` it takes no SIGTERM.
fn stand_in(dir: &std::path::Path, stubborn: bool) -> std::path::PathBuf {
    let daemon = dir.join("tumult-net-proxyd");
    let ignore = if stubborn {
        "signal.signal(signal.SIGTERM, signal.SIG_IGN)"
    } else {
        "pass"
    };
    let script = format!(
        "#!/usr/bin/env python3\n\
         import os, signal, socket, sys, time\n\
         {ignore}\n\
         os.setsid()\n\
         given = dict(zip(sys.argv[1::2], sys.argv[2::2]))\n\
         host, port = given['--listen'].rsplit(':', 1)\n\
         server = socket.create_server((host, int(port)))\n\
         new = given['--pidfile'] + '.new'\n\
         open(new, 'w').write(str(os.getpid()))\n\
         os.rename(new, given['--pidfile'])\n\
         while True:\n\
         \x20   server.accept()\n"
    );
    tumult_test_utils::write_executable(&daemon, &script);
    daemon
}

fn an_executor() -> tumult_exec::ProviderExecutor {
    let policy = ToolPolicy::without_file().on_seat(Seat::Cli);
    tumult_exec::ProviderExecutor::new(std::sync::Arc::new(policy), HashMap::new())
}

/// The step `function` of tumult-net on `listen`.
fn step(
    executor: &tumult_exec::ProviderExecutor,
    function: &str,
    listen: SocketAddr,
) -> ActivityOutcome {
    let mut arguments = HashMap::from([("listen".to_string(), serde_json::json!(listen))]);
    if function != "stop_proxy" {
        arguments.insert("upstream".into(), serde_json::json!("127.0.0.1:9"));
    }
    executor.execute(&Activity {
        name: function.into(),
        provider: Provider::Native {
            plugin: "tumult-net".into(),
            function: function.into(),
            arguments,
        },
        ..Activity::default()
    })
}

fn free_address() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    listener.local_addr().expect("its address")
}

fn serves(listen: SocketAddr) -> bool {
    TcpStream::connect(listen).is_ok()
}

/// The pid that the pidfile of the proxy on `listen` names.
fn proxy_on(temp: &std::path::Path, listen: SocketAddr) -> Option<i32> {
    let key = listen.to_string().replace(['.', ':'], "-");
    let pid = std::fs::read_to_string(temp.join(format!("tumult-net-{key}.pid"))).ok()?;
    pid.trim().parse().ok()
}

/// SAFETY: the stand-in this test started, by its pid.
fn end(pid: Option<i32>) {
    if let Some(pid) = pid.filter(|pid| *pid > 1) {
        unsafe { libc::kill(pid, libc::SIGKILL) };
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_rollback_of_another_run_leaves_a_proxy_alone_and_its_own_run_ends_it() {
    let mut env = EnvGuard::lock();
    let temp = tempfile::tempdir().expect("a temp dir");
    env.set("TUMULT_NET_PROXYD", stand_in(temp.path(), false))
        .set("TMPDIR", temp.path())
        .remove("XDG_RUNTIME_DIR");
    let listen = free_address();
    let (first, second) = (an_executor(), an_executor());
    let traces = first.traces().expect("folders").expect("traces");

    let started = step(&first, "start_proxy", listen);
    let refused = step(&second, "start_proxy", listen);
    let undone = step(&second, "stop_proxy", listen);
    let after_the_other = serves(listen);
    let of_the_other = second.end_own();
    let after_its_end = serves(listen);
    let at_the_end = second.end_left_behind(&traces);
    let after_its_run = serves(listen);
    end(proxy_on(temp.path(), listen));

    assert!(started.success, "{started:?}");
    assert!(!refused.success, "{refused:?}");
    assert!(undone.success, "it has nothing to undo: {undone:?}");
    let words = undone.output.clone().unwrap_or_default();
    assert!(words.contains("belongs to another run"), "{words}");
    assert!(after_the_other, "another run stopped the proxy: {undone:?}");
    assert_eq!(of_the_other, Ok(()));
    assert!(after_its_end, "the end of another run ended the proxy");
    assert_eq!(at_the_end, Ok(()), "the recovery of the run finds it");
    assert!(!after_its_run, "the proxy outlived its run");
}

/// "Stopped" is said of a proxy that ended, also of one that takes no
/// SIGTERM, and with no program `kill` on the path of the steps.
#[tokio::test(flavor = "multi_thread")]
async fn a_proxy_that_is_said_to_be_stopped_has_ended() {
    let mut env = EnvGuard::lock();
    let temp = tempfile::tempdir().expect("a temp dir");
    env.set("TUMULT_NET_PROXYD", stand_in(temp.path(), true))
        .set("TMPDIR", temp.path())
        .remove("XDG_RUNTIME_DIR");
    let listen = free_address();
    let executor = an_executor();

    let started = step(&executor, "start_proxy", listen);
    let pid = proxy_on(temp.path(), listen);
    let stopped = step(&executor, "stop_proxy", listen);
    let still_serves = serves(listen);
    end(pid);

    assert!(started.success, "{started:?}");
    assert!(stopped.success, "{stopped:?}");
    assert!(!still_serves, "it still serves: {stopped:?}");
}

//! The real daemon belongs to the run that started it: it leads a session
//! that the run claims, names the run in its environment, and only that run
//! stops it.
#![cfg(target_os = "linux")]

use std::net::{SocketAddr, TcpListener, TcpStream};

use tumult_net::actions::{start_proxy, stop_proxy};
use tumult_net::{FaultProfile, RunFolder};
use tumult_spawn::proc::stat_of;

fn free_address() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    listener.local_addr().expect("its address")
}

#[tokio::test]
async fn a_proxy_leads_a_session_its_run_claims_and_another_run_leaves_it_alone() {
    let mut env = tumult_test_utils::EnvGuard::lock();
    let dir = tempfile::tempdir().expect("a temp dir");
    env.set("TUMULT_NET_PROXYD", env!("CARGO_BIN_EXE_tumult-net-proxyd"))
        .set("TMPDIR", dir.path());
    let (own, other) = (dir.path().join("own"), dir.path().join("other"));
    for folder in [&own, &other] {
        std::fs::create_dir(folder).expect("the folder of a run");
    }
    let listen = free_address();

    let started = start_proxy(
        RunFolder::new(&own),
        listen,
        free_address(),
        FaultProfile::default(),
    )
    .await
    .expect("a proxy");
    let sessions: Vec<i32> = std::fs::read_dir(own.join("sessions"))
        .expect("the claims")
        .map(|claim| claim.expect("a claim").file_name())
        .filter_map(|name| name.to_str()?.parse().ok())
        .collect();
    let pid = sessions.first().copied().unwrap_or(0);
    let stat = stat_of(pid);
    let claimed = std::fs::read_to_string(own.join(format!("sessions/{pid}")));
    let environment = std::fs::read(format!("/proc/{pid}/environ")).unwrap_or_default();
    let of_the_other = stop_proxy(RunFolder::new(&other), listen).await;
    let serves = TcpStream::connect(listen).is_ok();
    let stopped = stop_proxy(RunFolder::new(&own), listen).await;
    let after = stat_of(pid).filter(|stat| !stat.ended);
    for _ in 0..100 {
        if stat_of(pid).is_none() {
            break;
        }
        // sleep: poll interval; the thread that waits for it reaps it soon.
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let zombie = stat_of(pid);
    let again = stop_proxy(RunFolder::new(&own), listen).await;

    assert!(started.contains(&format!("(pid {pid})")), "{started}");
    let stat = stat.expect("the daemon");
    assert_eq!(stat.session, pid, "it leads its session");
    assert_eq!(claimed.expect("a claim").trim(), stat.start.to_string());
    let named = format!("TUMULT_RUN_DIR={}", own.display());
    assert!(environment
        .split(|byte| *byte == 0)
        .any(|entry| entry == named.as_bytes()));
    let of_the_other = of_the_other.expect("nothing to stop");
    assert!(
        of_the_other.contains("belongs to another run"),
        "{of_the_other}"
    );
    assert!(serves, "another run stopped it: {of_the_other}");
    let stopped = stopped.expect("the stop");
    assert!(
        stopped.contains(&format!("stopped (pid {pid})")),
        "{stopped}"
    );
    assert_eq!(after, None, "it still runs");
    assert_eq!(zombie, None, "it is reaped");
    assert!(again
        .expect("a second stop")
        .contains("no chaos proxy of this run"));
    assert!(!own.join(format!("sessions/{pid}")).exists());
}

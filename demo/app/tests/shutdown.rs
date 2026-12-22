//! A stop of the container sends SIGTERM. The app must end at once and with
//! success, so Docker records a clean stop and starts it again on the next
//! boot. An app that ignores SIGTERM is killed after the grace period.

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[test]
fn sigterm_stops_the_app_with_success() {
    let mut app = Command::new(env!("CARGO_BIN_EXE_demo-app"))
        .env_clear()
        .env("RUST_LOG", "info")
        .env("LISTEN_ADDR", "127.0.0.1:0")
        // Nothing listens on port 1 and 9: the app runs without a database
        // and without a collector, as it does while they start.
        .env("DATABASE_URL", "postgres://demo:demo@127.0.0.1:1/orders")
        .env("OTEL_EXPORTER_OTLP_ENDPOINT", "http://127.0.0.1:9")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let (said, heard) = mpsc::channel();
    let stdout = app.stdout.take().unwrap();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let _ = said.send(line);
        }
    });
    let deadline = Instant::now() + Duration::from_secs(20);
    while !heard
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .unwrap()
        .contains("demo-app listening")
    {}

    let sent = Command::new("kill")
        .args(["-TERM", &app.id().to_string()])
        .status()
        .unwrap();
    assert!(sent.success());

    let deadline = Instant::now() + Duration::from_secs(5);
    let status = loop {
        if let Some(status) = app.try_wait().unwrap() {
            break status;
        }
        if Instant::now() > deadline {
            let _ = app.kill();
            panic!("the app did not stop within 5 seconds of SIGTERM");
        }
        // sleep: a child process gives no event to wait on with a deadline.
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(status.success(), "{status}");
}

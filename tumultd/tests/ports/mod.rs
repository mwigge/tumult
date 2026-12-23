//! The port of a daemon that a test started on port 0.

use std::path::Path;
use std::process::Child;
use std::time::{Duration, Instant};

/// The address of a listener whose port the system picks as the daemon
/// binds it. No other process can take the port in between.
pub const ANY: &str = "127.0.0.1:0";

/// How long the daemon has to bind its ports.
const WITHIN: Duration = Duration::from_secs(120);

/// The HTTP port of the daemon `process`, once its log at `log` says it.
pub fn http_port(log: &Path, process: &mut Child) -> u16 {
    let deadline = Instant::now() + WITHIN;
    loop {
        let ended = process.try_wait().expect("the daemon process");
        let said = std::fs::read_to_string(log).unwrap_or_default();
        if let Some(port) = said.lines().find_map(port_in) {
            return port;
        }
        assert!(ended.is_none(), "the daemon ended with {ended:?}: {said}");
        assert!(Instant::now() < deadline, "the daemon said no port: {said}");
        // sleep: poll interval of a bounded wait for a line of the log.
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The HTTP port in `line`, when it is the whole line about the listeners.
fn port_in(line: &str) -> Option<u16> {
    let event: serde_json::Value = serde_json::from_str(line).ok()?;
    if event["event.name"] != "daemon.listening" {
        return None;
    }
    u16::try_from(event["server.http.port"].as_u64()?).ok()
}

//! The daemon sends its own log to its lake, and a viewer reads it at
//! `/api/logs`. No event of the tool policy is in it: the path of the file
//! and its entries are in the log of the service only.
#![cfg(unix)]

mod daemon;

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use daemon::{add_user, write_policy, Daemon};
use tumult_core::tool_policy::PolicyFile;

/// A target that clears nothing on a service, and a function no plugin
/// holds: the daemon warns of both, by the entry.
const TARGET: &str = "::1/128";
const FUNCTION: &str = "no-such-plugin/no-such-function";

const ONE_STEP: &str = "title: one step
method[1]:
  - name: read-the-metrics
    activity_type: action
    provider:
      type: script
      plugin: tumult-loadtest
      function: k6-metrics
";

/// The events of the tool policy that a start and a run of the daemon log
/// in [`a_viewer_reads_no_event_of_the_tool_policy_in_the_logs_of_the_daemon`].
const LOGGED: [&str; 4] = [
    "tool_policy.loaded",
    "tool_policy.target_clears_nothing",
    "tool_policy.function_unknown",
    "tool_policy.not_taken",
];

#[tokio::test(flavor = "multi_thread")]
async fn a_viewer_reads_no_event_of_the_tool_policy_in_the_logs_of_the_daemon() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let operator = add_user(dir.path(), "olga", "operator");
    let admin = add_user(dir.path(), "root", "admin");
    let viewer = add_user(dir.path(), "vera", "viewer");
    let policy = write_policy(
        dir.path(),
        &PolicyFile {
            targets: vec![TARGET.into()],
            service_functions: vec![FUNCTION.into()],
            ..PolicyFile::default()
        },
    );
    // A run under the policy, then a plan that is refused, as the file is not
    // taken. A clean stop of the daemon sends its last events to the lake.
    let daemon = Daemon::start(dir.path()).await;
    let run = daemon.launch(&operator, &admin, ONE_STEP).await;
    daemon.settled(&viewer, &run).await;
    daemon.terminate();
    std::fs::set_permissions(&policy, std::fs::Permissions::from_mode(0o666)).expect("a mode");
    let daemon = Daemon::start(dir.path()).await;
    let plan = serde_json::json!({"toon": ONE_STEP});
    let (_, refused) = daemon.post("/api/runs/validate", &operator, &plan).await;
    assert!(refused["registry_id"].is_null(), "{refused}");
    daemon.terminate();
    let log = std::fs::read_to_string(dir.path().join("tumultd.log")).expect("the log");
    for event in LOGGED {
        assert!(log.contains(event), "the daemon did not log {event}: {log}");
    }

    let daemon = Daemon::start(dir.path()).await;
    let answer = daemon.get("/api/logs?limit=1000", &viewer).await;

    let rows = answer["logs"].as_array().expect("the logs");
    assert!(
        rows.iter()
            .any(|row| row["body"] == "shutdown signal received"),
        "the log of the daemon is in its lake: {answer}"
    );
    let path = policy.display().to_string();
    let told: Vec<_> = rows
        .iter()
        .filter(|row| {
            let row = row.to_string();
            [path.as_str(), TARGET, FUNCTION, "tool_policy."]
                .iter()
                .any(|hidden| row.contains(hidden))
        })
        .collect();
    assert!(told.is_empty(), "a viewer reads the tool policy: {told:#?}");
}

/// The Rust files of `folder`, those of its tests left out.
fn sources(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).expect("a folder").flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() && name != "tests" {
            sources(&path, found);
        } else if path.extension().is_some_and(|kind| kind == "rs") && name != "tests.rs" {
            found.push(path);
        }
    }
}

/// An event no test here logs is caught too: each one of the tool policy,
/// in the source of every crate, names the target that is never exported.
#[test]
fn each_event_of_the_tool_policy_is_for_the_log_of_the_service_only() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    for entry in std::fs::read_dir(&root).expect("the workspace").flatten() {
        let source = entry.path().join("src");
        if entry.path().join("Cargo.toml").exists() && source.is_dir() {
            sources(&source, &mut files);
        }
    }
    let mut events = 0;
    let mut exported = Vec::new();
    for file in files {
        let text = std::fs::read_to_string(&file).expect("a source file");
        for (at, _) in text.match_indices("name: \"tool_policy.") {
            events += 1;
            let start = text[..at]
                .rfind("tracing::")
                .expect("the macro of the event");
            // Up to its fields, or to its end when it has none.
            let end = ["{", ");"]
                .iter()
                .filter_map(|mark| text[at..].find(mark))
                .min()
                .map(|length| at + length)
                .expect("the end of the event");
            if !text[start..end].contains("SERVICE_ONLY") {
                exported.push(format!(
                    "{}: {}",
                    file.display(),
                    text[at..].lines().next().unwrap_or_default()
                ));
            }
        }
    }
    assert!(events >= LOGGED.len(), "found {events} events");
    assert!(exported.is_empty(), "exported to the lake: {exported:#?}");
}

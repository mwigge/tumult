//! Every variable the code of Tumult names that looks like a token, a
//! password, a key, a database or a policy of its own has a decision: it is
//! in `SERVICE_VARIABLES`, so no run reads it and no step gets it, or it is
//! below with the reason it is not one.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use tumult_spawn::environment::{is_an_export_credential, SERVICE_VARIABLES};

/// Names that look like one but are not a secret of a service, and why.
const NOT_OF_A_SERVICE: [(&str, &str); 11] = [
    ("KRONIKA_GRPC_AUTH_TIMEOUT_SECS", "a number of seconds"),
    ("KRONIKA_LAKE_INTERVAL", "a number of seconds"),
    (
        "TUMULT_CLICKHOUSE_QUERY_TIMEOUT_SECS",
        "a number of seconds",
    ),
    (
        "TUMULT_CONFIG_DB_HOST",
        "the value a step gets, made by a run",
    ),
    (
        "TUMULT_CONFIG_GOOD_KEY",
        "the value a step gets, made by a run",
    ),
    ("TUMULT_MCP_BAD_TOKENS_PER_SOURCE", "a number of tokens"),
    ("TUMULT_SECRET_", "the start of the names a step gets"),
    (
        "TUMULT_SECRET_API_TOKEN",
        "the value a step gets, made by a run",
    ),
    (
        "TUMULT_SECRET_DB_PASSWORD",
        "the value a step gets, made by a run",
    ),
    (
        "TUMULT_SECRET_SERVICE_TOKEN",
        "the value a step gets, made by a run",
    ),
    (
        "TUMULT_SECRET_TOKEN",
        "the value a step gets, made by a run",
    ),
];

/// Test names that a test sets and reads in its own process only.
const OF_A_TEST: [&str; 1] = ["TUMULT_LOCKED_READER_LAKE"];

/// The starts of the names of Tumult, its services and the libraries they
/// configure.
const OWNERS: [&str; 6] = [
    "TUMULT_",
    "TUMULTD_",
    "KRONIKA_",
    "OTEL_",
    "ANTHROPIC_",
    "OPENAI_",
];

/// The words of a name that may hold a secret of a service.
const SECRET_WORDS: [&str; 13] = [
    "TOKEN", "SECRET", "PASSWORD", "PASS", "KEY", "AUTH", "HEADERS", "LAKE", "_DB", "DATABASE",
    "POLICY", "TLS", "CERT",
];

/// Each `.rs` file under the `src` folder of each crate of the workspace.
fn sources(workspace: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut pending: Vec<PathBuf> = std::fs::read_dir(workspace)
        .unwrap()
        .flatten()
        .map(|entry| entry.path().join("src"))
        .filter(|src| src.is_dir())
        .collect();
    while let Some(folder) = pending.pop() {
        for path in std::fs::read_dir(&folder)
            .unwrap()
            .flatten()
            .map(|e| e.path())
        {
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                files.push(path);
            }
        }
    }
    files
}

/// Each text between quotes in `code` made of capitals, digits and `_`.
fn quoted_names(code: &str) -> Vec<&str> {
    code.split('"')
        .skip(1)
        .step_by(2)
        .filter(|text| {
            !text.is_empty()
                && text
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        })
        .collect()
}

#[test]
fn every_variable_of_a_service_secret_has_a_decision() {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut found = BTreeSet::new();
    for file in sources(workspace) {
        let code = std::fs::read_to_string(&file).unwrap();
        for name in quoted_names(&code) {
            let owned = OWNERS.iter().any(|owner| name.starts_with(owner));
            let secret = SECRET_WORDS.iter().any(|word| name.contains(word));
            if owned && secret {
                found.insert(name.to_string());
            }
        }
    }
    let undecided: Vec<&String> = found
        .iter()
        .filter(|name| {
            !SERVICE_VARIABLES.contains(&name.as_str())
                // A header, a key or a certificate of the export, for any
                // signal: one rule decides them all.
                && !is_an_export_credential(name)
                && !NOT_OF_A_SERVICE.iter().any(|(not, _)| not == name)
                && !OF_A_TEST.contains(&name.as_str())
        })
        .collect();
    assert!(
        undecided.is_empty(),
        "add each to SERVICE_VARIABLES in tumult-spawn, or to NOT_OF_A_SERVICE with a reason: \
         {undecided:?}"
    );
    assert!(
        found.contains("TUMULT_DAEMON_TOKEN"),
        "the scan reads the code"
    );
}

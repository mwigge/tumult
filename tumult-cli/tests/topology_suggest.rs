//! `tumult topology suggest` as the real binary. With a daemon it prints
//! what the daemon's router on loopback answers at
//! `GET /api/topology/suggest`. With no daemon it reads a stopped lake,
//! and `tumult topology import` takes its file as it is. An import
//! replaces the declared services and edges, so a service that the next
//! file leaves out is not suggested again.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Arc;

use tumult_lake::{SpanRow, Store};

const NS: i64 = 1_000_000_000;

fn now_ns() -> i64 {
    chrono::Utc::now()
        .timestamp_nanos_opt()
        .expect("a time in range")
}

/// A server span of `service` in the trace `trace`, `age_s` seconds ago,
/// under the span of `parent`.
fn span(trace: &str, service: &str, parent: Option<&str>, age_s: i64) -> SpanRow {
    SpanRow {
        ts_ns: now_ns() - age_s * NS,
        trace_id: format!("trace-{trace}"),
        span_id: format!("span-{trace}-{service}"),
        parent_span_id: parent.map(|p| format!("span-{trace}-{p}")),
        span_name: "GET /".into(),
        span_kind: "Server".into(),
        status_code: "Ok".into(),
        service_name: service.into(),
        events: "[]".into(),
        ..SpanRow::default()
    }
}

/// `client` calls `server` once, `age_s` seconds ago.
fn call(trace: &str, client: &str, server: &str, age_s: i64) -> [SpanRow; 2] {
    [
        span(trace, client, None, age_s),
        span(trace, server, Some(client), age_s - 1),
    ]
}

/// A lake in `dir` whose spans show `gateway` calling `api` three days
/// ago and `api` calling `ledger` five minutes ago. No process holds it.
fn stopped_lake(dir: &Path) -> PathBuf {
    let lake = dir.join("lake.duckdb");
    let store = Store::open(&lake).expect("a new lake");
    let rows: Vec<SpanRow> = [
        call("old", "gateway", "api", 3 * 86_400),
        call("new", "api", "ledger", 300),
    ]
    .concat();
    store
        .writer()
        .expect("a writer")
        .insert_spans(&rows)
        .expect("spans");
    lake
}

/// `tumult` with `args` in `dir`, over the lake `lake`, with a home of its
/// own and no daemon.
fn tumult(dir: &Path, lake: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_tumult"));
    command
        .args(args)
        .current_dir(dir)
        .env("HOME", dir)
        .env("TUMULT_LAKE_PATH", lake)
        .env_remove("TUMULT_DAEMON_URL")
        .env_remove("TUMULT_DAEMON_TOKEN")
        .env_remove("RUST_LOG")
        .env_remove("TUMULT_LOG_FORMAT")
        .env_remove("OTEL_EXPORTER_OTLP_ENDPOINT");
    command
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Assert that `output` is a success and give its stdout.
fn ok(output: &Output) -> String {
    assert!(
        output.status.success(),
        "exit {:?}\nstdout: {}\nstderr: {}",
        output.status.code(),
        stdout(output),
        stderr(output)
    );
    stdout(output)
}

/// The router of the daemon over `lake`, on a loopback port, with no
/// writer of its own: its base URL, and the runtime that serves it.
fn serve(dir: &Path, lake: &Path) -> (String, tokio::runtime::Runtime) {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("a runtime");
    let reports = dir.join("reports");
    std::fs::create_dir_all(&reports).expect("reports dir");
    let metrics = Path::new(env!("CARGO_MANIFEST_DIR")).join("../metrics");
    // No model is asked anything here: a closed port stands in for one.
    let llm = Arc::new(tumult_intelligence::llm::OpenAiCompatClient::new(
        "http://127.0.0.1:1".into(),
        None,
        "test-model".into(),
    ));
    let state = tumult_api::ApiState::new(
        lake.to_path_buf(),
        metrics,
        reports,
        llm,
        tumult_compliance::OrgTree::empty(),
        None,
        None,
        None,
        false,
    );
    let base = runtime.block_on(async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a loopback port");
        let addr = listener.local_addr().expect("an address");
        tokio::spawn(async move {
            axum::serve(listener, tumult_api::router(state))
                .await
                .expect("the API serves");
        });
        format!("http://{addr}")
    });
    (base, runtime)
}

#[test]
fn the_cli_prints_what_the_daemon_suggests() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let lake = stopped_lake(dir.path());
    let (base, runtime) = serve(dir.path(), &lake);
    let answered = runtime.block_on(async {
        reqwest::get(format!("{base}/api/topology/suggest"))
            .await
            .expect("an answer")
            .text()
            .await
            .expect("a body")
    });
    assert!(answered.contains("# observed: 1 call in 7d"), "{answered}");
    // The CLI must not read a lake of its own when it has a daemon.
    let no_lake = dir.path().join("no-lake.duckdb");

    let printed = ok(&tumult(dir.path(), &no_lake, &["topology", "suggest"])
        .env("TUMULT_DAEMON_URL", &base)
        .output()
        .expect("run tumult"));
    let written = ok(&tumult(
        dir.path(),
        &no_lake,
        &[
            "topology",
            "suggest",
            "--daemon-url",
            &base,
            "--output",
            "suggested.toml",
        ],
    )
    .output()
    .expect("run tumult"));

    assert_eq!(printed, answered);
    let file = std::fs::read_to_string(dir.path().join("suggested.toml")).expect("the file");
    assert_eq!(file, answered);
    assert!(written.contains("suggested.toml"), "{written}");
    assert!(written.contains("tumult topology import"), "{written}");
}

#[test]
fn a_range_of_minutes_suggests_only_the_calls_of_those_minutes() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let lake = stopped_lake(dir.path());
    let (base, _runtime) = serve(dir.path(), &lake);
    let no_lake = dir.path().join("no-lake.duckdb");

    let from_lake = ok(&tumult(
        dir.path(),
        &lake,
        &["topology", "suggest", "--range", "15m"],
    )
    .output()
    .expect("run tumult"));
    let from_daemon = ok(&tumult(
        dir.path(),
        &no_lake,
        &["topology", "suggest", "--range", "1h"],
    )
    .env("TUMULT_DAEMON_URL", &base)
    .output()
    .expect("run tumult"));

    assert!(
        from_lake.contains("\"ledger\", # observed: 1 call in 15m"),
        "{from_lake}"
    );
    assert!(
        !from_lake.contains("\"api\", # observed"),
        "a call three days old is outside: {from_lake}"
    );
    assert!(
        from_daemon.contains("\"ledger\", # observed: 1 call in 1h"),
        "{from_daemon}"
    );
}

#[test]
fn a_viewer_is_refused_by_the_daemon() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let lake = stopped_lake(dir.path());
    let token = tumult_auth::new_token();
    {
        let writer = Store::at(&lake).writer().expect("a writer");
        writer
            .create_user(&tumult_lake::UserRow {
                id: "u-vicky".into(),
                username: "vicky".into(),
                password_hash: tumult_auth::hash_password("a long test password").expect("hash"),
                role: "viewer".into(),
                must_change: false,
                disabled: false,
                created_at_ns: now_ns(),
            })
            .expect("a user");
        writer
            .create_token(&tumult_lake::TokenRow {
                id: "t-vicky".into(),
                user_id: "u-vicky".into(),
                name: "vicky".into(),
                token_hash: tumult_auth::sha256_hex(&token),
                created_at_ns: now_ns(),
                last_used_at_ns: None,
                revoked: false,
                expires_at_ns: None,
                kind: tumult_lake::TOKEN_FOR_API.into(),
                environment: None,
            })
            .expect("a token");
    }
    let (base, _runtime) = serve(dir.path(), &lake);

    let output = tumult(dir.path(), &lake, &["topology", "suggest"])
        .env("TUMULT_DAEMON_URL", &base)
        .env("TUMULT_DAEMON_TOKEN", &token)
        .output()
        .expect("run tumult");

    assert!(!output.status.success(), "{}", stdout(&output));
    assert!(
        stderr(&output).contains("(HTTP 403 Forbidden)"),
        "{}",
        stderr(&output)
    );
    assert!(stdout(&output).is_empty(), "{}", stdout(&output));
}

#[test]
fn a_stopped_lake_suggests_a_file_that_imports_as_it_is() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let lake = stopped_lake(dir.path());
    let run = |args: &[&str]| {
        tumult(dir.path(), &lake, args)
            .output()
            .expect("run tumult")
    };
    std::fs::write(
        dir.path().join("declared.toml"),
        "[[service]]\nname = \"gateway\"\ndepends_on = [\"auth\"]\ntier = \"edge\"\n\n\
         [[service]]\nname = \"auth\"\n",
    )
    .expect("a topology");
    ok(&run(&["topology", "import", "declared.toml"]));

    let day = ok(&run(&["topology", "suggest", "--range", "24h"]));
    let written = ok(&run(&["topology", "suggest", "--output", "suggested.toml"]));
    let imported = ok(&run(&["topology", "import", "suggested.toml"]));
    let map = ok(&run(&[
        "topology",
        "map",
        "--format",
        "json",
        "--no-recommend",
    ]));
    let again = ok(&run(&["topology", "suggest"]));

    assert!(
        day.contains("\"ledger\", # observed: 1 call in 24h"),
        "{day}"
    );
    assert!(!day.contains("gateway\"\ndepends_on = [\n"), "{day}");
    assert!(written.contains("suggested.toml"), "{written}");
    let file = std::fs::read_to_string(dir.path().join("suggested.toml")).expect("the file");
    assert!(file.contains("\"api\", # observed: 1 call in 7d"), "{file}");
    assert_eq!(
        imported, "imported 4 services, 3 dependencies from source file\n",
        "{file}"
    );
    let map: serde_json::Value = serde_json::from_str(&map).expect("JSON");
    let mut edges: Vec<String> = map["map"]["depends_on"]
        .as_array()
        .expect("edges")
        .iter()
        .map(|edge| {
            format!(
                "{} -> {}",
                edge[0].as_str().unwrap(),
                edge[1].as_str().unwrap()
            )
        })
        .collect();
    edges.sort();
    assert_eq!(
        edges,
        [
            "svc:api -> svc:ledger",
            "svc:gateway -> svc:api",
            "svc:gateway -> svc:auth"
        ],
        "the declared edge and the two suggested ones"
    );
    assert!(
        again.contains("No call between services in the last 7d is missing"),
        "nothing is left to suggest: {again}"
    );
}

/// The first import: `a` depends on `b`, `c` and `d`, and `c` is the data
/// service of a team.
const FIRST: &str = "[[service]]\nname = \"a\"\ndepends_on = [\"b\", \"c\", \"d\"]\n\n\
     [[service]]\nname = \"b\"\n\n\
     [[service]]\nname = \"c\"\ntier = \"data\"\nowner = \"team-data\"\n\n\
     [[service]]\nname = \"d\"\n";

/// The next import leaves `c` and `d` out.
const NEXT: &str = "[[service]]\nname = \"a\"\ndepends_on = [\"b\"]\n\n[[service]]\nname = \"b\"\n";

/// A stopped lake in `dir` whose spans show `a` calling `d` five minutes
/// ago, after `tumult topology import` of [`FIRST`] and then of [`NEXT`].
fn reimported_lake(dir: &Path) -> PathBuf {
    let lake = dir.join("lake.duckdb");
    Store::open(&lake)
        .expect("a new lake")
        .writer()
        .expect("a writer")
        .insert_spans(&call("ad", "a", "d", 300))
        .expect("spans");
    for (file, topology) in [("first.toml", FIRST), ("next.toml", NEXT)] {
        std::fs::write(dir.join(file), topology).expect("a topology");
        ok(&tumult(dir, &lake, &["topology", "import", file])
            .output()
            .expect("run tumult"));
    }
    lake
}

#[test]
fn a_service_the_next_import_leaves_out_leaves_the_map_and_the_suggestion() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let lake = reimported_lake(dir.path());
    let run = |args: &[&str]| {
        tumult(dir.path(), &lake, args)
            .output()
            .expect("run tumult")
    };

    let map = ok(&run(&[
        "topology",
        "map",
        "--format",
        "json",
        "--no-recommend",
    ]));
    let suggested = ok(&run(&["topology", "suggest"]));

    let map: serde_json::Value = serde_json::from_str(&map).expect("JSON");
    let services: Vec<&str> = map["map"]["services"]
        .as_array()
        .expect("services")
        .iter()
        .map(|service| service["id"].as_str().expect("an id"))
        .collect();
    assert_eq!(services, ["svc:a", "svc:b"], "{map}");
    assert_eq!(
        map["map"]["depends_on"],
        serde_json::json!([["svc:a", "svc:b"]]),
        "{map}"
    );
    assert!(!suggested.contains("name = \"c\""), "{suggested}");
    assert!(
        suggested.contains("name = \"a\"\ndepends_on = [\n    \"b\",\n    \"d\", # observed:"),
        "{suggested}"
    );
    assert!(
        suggested.contains("not declared\n[[service]]\nname = \"d\"\n"),
        "d is suggested from the calls, not declared: {suggested}"
    );
}

#[test]
fn the_star_map_shows_what_the_next_import_declares_and_what_the_spans_show() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let lake = reimported_lake(dir.path());
    let (base, runtime) = serve(dir.path(), &lake);

    let map: serde_json::Value = runtime.block_on(async {
        reqwest::get(format!("{base}/api/starmap"))
            .await
            .expect("an answer")
            .json()
            .await
            .expect("JSON")
    });

    let node = |id: &str| {
        map["nodes"]
            .as_array()
            .expect("nodes")
            .iter()
            .find(|node| node["id"] == id)
    };
    assert!(node("svc:c").is_none(), "c is declared no more: {map}");
    assert_eq!(node("svc:b").expect("b")["declared"], true, "{map}");
    assert_eq!(
        node("svc:d").expect("d is in the spans")["declared"],
        false,
        "{map}"
    );
    let depends_on: Vec<String> = map["edges"]
        .as_array()
        .expect("edges")
        .iter()
        .filter(|edge| edge["rel"] == "depends_on")
        .map(|edge| format!("{} -> {}", edge["from"], edge["to"]))
        .collect();
    assert_eq!(depends_on, ["\"svc:a\" -> \"svc:b\""], "{map}");
}

/// The Star Map of the lake `lake`, without the time it was made at and the
/// times of the imports.
fn star_map(dir: &Path, lake: &Path) -> serde_json::Value {
    let (base, runtime) = serve(dir, lake);
    let mut map: serde_json::Value = runtime.block_on(async {
        reqwest::get(format!("{base}/api/starmap"))
            .await
            .expect("an answer")
            .json()
            .await
            .expect("JSON")
    });
    map["as_of_ns"] = serde_json::Value::Null;
    for part in ["nodes", "edges"] {
        for one in map[part].as_array_mut().expect("a list") {
            for by in one["declared_by"].as_array_mut().into_iter().flatten() {
                by["imported_at_ns"] = serde_json::Value::Null;
            }
        }
    }
    map
}

/// What the import of [`FIRST`] by a release up to 3.1.2 left in its lake.
const FIRST_IN_AN_OLD_LAKE: &str = "\
    INSERT INTO graph_nodes (id, kind, label, attrs) VALUES
        ('svc:a', 'service', 'a', '{\"declared\": true}'),
        ('svc:b', 'service', 'b', '{\"declared\": true}'),
        ('svc:c', 'service', 'c',
            '{\"declared\": true, \"owner\": \"team-data\", \"tier\": \"data\"}'),
        ('svc:d', 'service', 'd', '{\"declared\": true}');
    INSERT INTO graph_edges (src, rel, dst, run_id, ts, attrs) VALUES
        ('svc:a', 'depends_on', 'svc:b', '__topology__', 0, '{}'),
        ('svc:a', 'depends_on', 'svc:c', '__topology__', 0, '{}'),
        ('svc:a', 'depends_on', 'svc:d', '__topology__', 0, '{}');";

#[test]
fn an_older_lake_upgrades_to_the_star_map_it_had() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let shape =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../tumult-lake/tests/shapes/v26-3.0.4.sql");
    let old = dir.path().join("old.duckdb");
    let conn = duckdb::Connection::open(&old).expect("a file");
    conn.execute_batch(&std::fs::read_to_string(shape).expect("a shape"))
        .expect("the lake of 3.0.4");
    conn.execute_batch(FIRST_IN_AN_OLD_LAKE)
        .expect("its topology");
    drop(conn);
    drop(Store::open(&old).expect("the upgrade"));
    let new = dir.path().join("new.duckdb");
    std::fs::write(dir.path().join("first.toml"), FIRST).expect("a topology");
    ok(
        &tumult(dir.path(), &new, &["topology", "import", "first.toml"])
            .output()
            .expect("run tumult"),
    );

    let map = star_map(dir.path(), &old);

    let ids = |part: &str| -> Vec<&str> {
        let all = map[part].as_array().expect("a list").iter();
        all.filter_map(|one| one["id"].as_str())
            .filter(|id| id.starts_with("svc:"))
            .collect()
    };
    assert_eq!(ids("nodes"), ["svc:a", "svc:b", "svc:c", "svc:d"], "{map}");
    assert_eq!(
        ids("edges"),
        [
            "svc:a|depends_on|svc:b",
            "svc:a|depends_on|svc:c",
            "svc:a|depends_on|svc:d"
        ]
    );
    assert_eq!(map, star_map(dir.path(), &new), "as a new import draws it");

    ok(
        &tumult(dir.path(), &old, &["topology", "import", "first.toml"])
            .output()
            .expect("run tumult"),
    );
    assert_eq!(
        map,
        star_map(dir.path(), &old),
        "the same file adds nothing"
    );
}

#[test]
fn a_missing_lake_is_named() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let lake = dir.path().join("none.duckdb");

    let output = tumult(dir.path(), &lake, &["topology", "suggest"])
        .output()
        .expect("run tumult");

    assert!(!output.status.success(), "{}", stdout(&output));
    assert!(
        stderr(&output).contains("store not found"),
        "{}",
        stderr(&output)
    );
    assert!(!lake.exists(), "a suggestion creates no lake");
}

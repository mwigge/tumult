//! The Star Map shows the deployments that entity events reported only
//! while `KRONIKA_ENTITY_EVENTS` is on. Stored entities outlive the flag,
//! so the map must follow the flag and not the store.
//!
//! The daemon is the real `tumultd serve`, in a process of its own, on a
//! lake in a temporary folder and on loopback ports.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};
use tumult_lake::{EntityEventKind, EntityEventRow, EntityLimits, Store, WireForm};

/// The workload of the deployment `shop/checkout`.
const WORKLOAD: &str = "wl:shop/deployment/checkout";

/// A loopback port nobody listens on right now.
fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .expect("a free loopback port")
        .port()
}

/// Store one live deployment, `shop/checkout`, in the lake at `lake`.
fn seed(lake: &Path) {
    let since_epoch = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let now = i64::try_from(since_epoch.as_nanos()).unwrap();
    let row = EntityEventRow {
        kind: EntityEventKind::State,
        ts_ns: now,
        received_at_ns: now,
        entity_type: "k8s.deployment".into(),
        entity_id: vec![("k8s.deployment.uid".into(), "checkout-uid".into())],
        description: json!({"k8s.namespace.name": "shop", "k8s.deployment.name": "checkout"}),
        relationships: json!([]),
        interval_s: Some(0),
        delete_reason: None,
        wire_form: WireForm::Spec,
        observer: "token:default".into(),
        schema_url: None,
        environment: String::new(),
    };
    let store = Store::open(lake).expect("a lake");
    store
        .writer()
        .expect("a writer")
        .apply_entity_events(&[row], &EntityLimits::default())
        .expect("the entity is stored");
}

/// A plain HTTP GET on loopback: the head and the body of the answer.
fn http_get(port: u16, path: &str) -> std::io::Result<(String, String)> {
    let mut stream = TcpStream::connect(("127.0.0.1", port))?;
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
    )?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer)?;
    let (head, body) = answer.split_once("\r\n\r\n").unwrap_or((&answer, ""));
    Ok((head.to_string(), body.to_string()))
}

/// A running `tumultd serve`, killed when dropped.
struct Daemon(Child);

impl Drop for Daemon {
    fn drop(&mut self) {
        // Cleanup of a test: a daemon that is gone already is fine.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// `tumultd serve` on the lake in `dir` with entity events on or off,
/// and the port of its HTTP listener.
fn serve(dir: &Path, entity_events: bool) -> (Daemon, u16) {
    let http_port = free_port();
    let mut command = Command::new(env!("CARGO_BIN_EXE_tumultd"));
    command
        .arg("serve")
        .env("HOME", dir)
        .env("TUMULT_LAKE_PATH", dir.join("lake.duckdb"))
        .env("KRONIKA_METRICS_DIR", dir.join("metrics"))
        .env("KRONIKA_LAKE_INTERVAL", "off")
        .env(
            "KRONIKA_OTLP_GRPC_ADDR",
            format!("127.0.0.1:{}", free_port()),
        )
        .env("KRONIKA_OTLP_HTTP_ADDR", format!("127.0.0.1:{http_port}"))
        .env_remove("KRONIKA_DB")
        .env_remove("KRONIKA_INGEST_TOKEN")
        .env_remove("KRONIKA_REPORT_INTERVAL")
        .env_remove("KRONIKA_BOOTSTRAP_ADMIN_PASSWORD")
        .env_remove("KRONIKA_BOOTSTRAP_TOKEN")
        .env_remove("KRONIKA_ENTITY_EVENTS")
        .env_remove("OTEL_EXPORTER_OTLP_ENDPOINT")
        .env_remove("RUST_LOG")
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if entity_events {
        command.env("KRONIKA_ENTITY_EVENTS", "1");
    }
    (Daemon(command.spawn().expect("start tumultd")), http_port)
}

/// The workload node of `shop/checkout` on the Star Map a daemon with
/// entity events on or off answers for the lake in `dir`; `None` when
/// the map has no such node.
fn workload_on_the_map(dir: &Path, entity_events: bool) -> Option<Value> {
    let (mut daemon, port) = serve(dir, entity_events);
    let deadline = Instant::now() + Duration::from_secs(60);
    let body = loop {
        let answer = http_get(port, "/api/starmap?range=30d").ok();
        if let Some((_, body)) = answer.filter(|(head, _)| head.contains(" 200 OK")) {
            break body;
        }
        let exited = daemon.0.try_wait().expect("the daemon process");
        assert!(exited.is_none(), "the daemon exited: {exited:?}");
        assert!(
            Instant::now() < deadline,
            "the daemon did not serve the map within 60 s"
        );
        // sleep: poll interval of a bounded wait for the daemon to serve.
        std::thread::sleep(Duration::from_millis(100));
    };
    drop(daemon);
    let map: Value = serde_json::from_str(&body).expect("the map is JSON");
    map["nodes"]
        .as_array()
        .expect("nodes")
        .iter()
        .find(|node| node["id"] == WORKLOAD)
        .cloned()
}

#[test]
fn the_map_shows_a_stored_deployment_only_while_entity_events_are_on() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("metrics")).expect("a metrics folder");
    seed(&dir.path().join("lake.duckdb"));

    let on = workload_on_the_map(dir.path(), true).expect("the deployment with the flag on");
    assert_eq!(on["kind"], "workload");
    assert_eq!(on["liveness"], "live");
    assert_eq!(
        workload_on_the_map(dir.path(), false),
        None,
        "with the flag off the stored deployment stays off the map"
    );
}

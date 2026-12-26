use crate::common::*;
use serde_json::{json, Value};
use tumult_lake::SpanRow;

// ---------------------------------------------------------------------------
// GET /api/starmap: the spine comes from resource attributes, evidence from
// the seeded runs, and a scoped principal never sees another environment.

struct Svc<'a> {
    service: &'a str,
    system: &'a str,
    env: &'a str,
    entity: &'a str,
    owner: Option<&'a str>,
    component: Option<&'a str>,
    parent: Option<&'a str>,
    age_s: i64,
}

impl Default for Svc<'_> {
    fn default() -> Self {
        Self {
            service: "",
            system: "",
            env: "demo",
            entity: "",
            owner: None,
            component: None,
            parent: None,
            age_s: 300,
        }
    }
}

/// One server span of an instrumented service, as the OTLP receiver stores
/// it: the target triple promoted to columns, the ICT spine left in
/// `resource_attrs`.
fn service_span(s: &Svc) -> SpanRow {
    let attr = |k: &str, v: &str| (k.to_string(), v.to_string());
    let mut resource_attrs = vec![
        attr("ict.schema.version", "1"),
        attr("ict.entity.id", s.entity),
        attr("ict.entity.tier", "critical"),
        attr("k8s.namespace.name", s.env),
        attr("k8s.deployment.name", s.service),
    ];
    resource_attrs.extend(s.owner.map(|o| attr("ict.entity.owner", o)));
    resource_attrs.extend(s.component.map(|c| attr("resilience.target.component", c)));
    SpanRow {
        ts_ns: now_ns() - s.age_s * NS,
        trace_id: format!("trace-{}", s.service),
        span_id: format!("span-{}", s.service),
        parent_span_id: s.parent.map(|p| format!("span-{p}")),
        span_name: "GET /".into(),
        span_kind: "Server".into(),
        duration_ns: NS / 100,
        status_code: "Ok".into(),
        status_message: String::new(),
        service_name: s.service.into(),
        service_version: Some("1.4.0".into()),
        experiment_id: None,
        experiment_name: None,
        outcome_status: None,
        fault_type: None,
        fault_subtype: None,
        fault_severity: None,
        blast_radius: None,
        target_system: Some(s.system.into()),
        target_technology: Some("http".into()),
        target_environment: Some(s.env.into()),
        plugin_name: None,
        hypothesis_met: None,
        recovery_time_s: None,
        span_attrs: vec![],
        resource_attrs,
        events: "[]".into(),
    }
}

/// One client span of the service `s`, under its server span and in its
/// trace, with the span attributes `attrs`. No span answers it unless a
/// test stores one with this span as its parent.
fn client_span(s: &Svc, id: &str, attrs: &[(&str, &str)]) -> SpanRow {
    SpanRow {
        span_id: format!("client-{id}"),
        parent_span_id: Some(format!("span-{}", s.service)),
        span_name: "query".into(),
        span_kind: "Client".into(),
        span_attrs: attrs
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect(),
        ..service_span(s)
    }
}

/// The service `checkout` as [`seed_services`] stores it.
fn checkout() -> Svc<'static> {
    Svc {
        service: "checkout",
        system: "shop",
        entity: "CIF-0042",
        owner: Some("db-team"),
        component: Some("api"),
        ..Svc::default()
    }
}

/// The service `ledger` as [`seed_services`] stores it.
fn ledger() -> Svc<'static> {
    Svc {
        service: "ledger",
        system: "ledger",
        entity: "cif-0043",
        parent: Some("checkout"),
        ..Svc::default()
    }
}

async fn insert_spans(srv: &TestServer, rows: Vec<SpanRow>) {
    exec_write(srv, move |w| {
        w.insert_spans(&rows).map_err(|e| e.to_string())
    })
    .await;
}

/// The ids of the external peers on the map, sorted.
fn ext_ids(body: &Value) -> Vec<String> {
    let mut found: Vec<String> = ids(body)
        .into_iter()
        .filter(|id| id.starts_with("ext:"))
        .collect();
    found.sort();
    found
}

/// `checkout` (demo, entity CIF-0042 owned by db-team) calls `ledger`
/// (demo); `billing` runs in prod; `archive` was last seen ten days ago.
pub(crate) async fn seed_services(srv: &TestServer) {
    let rows = vec![
        service_span(&Svc {
            service: "checkout",
            system: "shop",
            entity: "CIF-0042",
            owner: Some("db-team"),
            component: Some("api"),
            ..Svc::default()
        }),
        service_span(&Svc {
            service: "ledger",
            system: "ledger",
            entity: "cif-0043",
            parent: Some("checkout"),
            ..Svc::default()
        }),
        service_span(&Svc {
            service: "billing",
            system: "payments",
            env: "prod",
            entity: "cif-0099",
            ..Svc::default()
        }),
        service_span(&Svc {
            service: "archive",
            system: "archive",
            entity: "cif-0050",
            age_s: 10 * 86_400,
            ..Svc::default()
        }),
    ];
    exec_write(srv, move |w| {
        w.insert_spans(&rows).map_err(|e| e.to_string())
    })
    .await;
}

/// The root span of one completed run against `system` in `env`.
fn run_span(id: &str, experiment: &str, system: &str, env: &str) -> SpanRow {
    SpanRow {
        ts_ns: now_ns() - 900 * NS,
        trace_id: format!("trace-{id}"),
        span_id: format!("span-{id}-root"),
        parent_span_id: None,
        span_name: "resilience.experiment".into(),
        span_kind: "Internal".into(),
        duration_ns: 5 * NS,
        status_code: "Unset".into(),
        status_message: String::new(),
        service_name: "tumult".into(),
        service_version: Some("2.22.0".into()),
        experiment_id: Some(id.into()),
        experiment_name: Some(experiment.into()),
        outcome_status: Some("Completed".into()),
        fault_type: None,
        fault_subtype: None,
        fault_severity: None,
        blast_radius: None,
        target_system: Some(system.into()),
        target_technology: Some("http".into()),
        target_environment: Some(env.into()),
        plugin_name: None,
        hypothesis_met: None,
        recovery_time_s: None,
        span_attrs: vec![],
        resource_attrs: vec![],
        events: "[]".into(),
    }
}

/// `shared` is one system name in two environments: a chaos run in demo
/// and a disaster-recovery run in prod.
async fn seed_shared_system(srv: &TestServer) {
    let rows = vec![
        run_span("shared-demo", "shared-chaos", "shared", "demo"),
        run_span("shared-prod", "shared-dr", "shared", "prod"),
    ];
    exec_write(srv, move |w| {
        w.insert_spans(&rows).map_err(|e| e.to_string())?;
        w.execute(
            "INSERT INTO experiments (experiment_id, title, status, started_at_ns, \
             ended_at_ns, duration_ms, method_step_count, rollback_count, test_kind) \
             VALUES ('shared-prod', 'shared-dr', 'completed', 1, 2, 1, 1, 0, 'dr')",
            (),
        )
        .map(|_| ())
        .map_err(|e| e.to_string())
    })
    .await;
}

pub(crate) fn node<'a>(body: &'a Value, id: &str) -> Option<&'a Value> {
    body["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == id)
}

fn edge<'a>(body: &'a Value, id: &str) -> Option<&'a Value> {
    body["edges"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == id)
}

fn ids(body: &Value) -> Vec<String> {
    body["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["id"].as_str().unwrap().to_string())
        .collect()
}

/// G3: the Star Map has a compliance node for every article of the
/// requirement table. A verified record that cites a row of an article
/// with no catalogue citation (Art. 5), an old row id or an RTS row
/// shows on the node of its article.
#[tokio::test]
async fn a_record_citing_any_row_of_the_table_shows_on_the_node_of_its_article() {
    let srv = spawn_server().await;
    let record = tumult_lake::NewManualExperiment {
        experiment_name: "board-review".into(),
        exercise_type: tumult_lake::ExerciseType::Other,
        executed_at_ns: now_ns() - 3600 * NS,
        hypothesis: "the board reviews the framework".into(),
        method: "by hand".into(),
        outcome: tumult_lake::ManualOutcome::Passed,
        hypothesis_met: Some(true),
        findings: None,
        action_items: vec![],
        target_system: Some("payments".into()),
        target_environment: Some("demo".into()),
        blast_radius: None,
        recovery_time_s: None,
        duration_s: None,
        entered_by: "alice".into(),
        attestation: "attested".into(),
        renewal_due_ns: None,
        framework_refs: vec![
            "dora.art5.2".into(),
            "dora.art10.1.spof".into(),
            "rts1774.art40".into(),
        ],
        exercise: tumult_lake::ExerciseDetail::default(),
    };
    exec_write(&srv, move |writer| {
        let id = writer
            .create_manual_draft(&record)
            .map_err(|e| e.to_string())?;
        writer
            .submit_manual(&id, None, "alice")
            .map_err(|e| e.to_string())?;
        writer
            .verify_manual(&id, "bob", None)
            .map_err(|e| e.to_string())
    })
    .await;
    let (status, body) = get(&srv.base, "/api/starmap?include=runs").await;
    assert_eq!(status, 200, "{body}");
    // The label comes from the node the lake holds for the article.
    for (article, label) in [
        ("compliance:DORA/Art.5", "DORA Art. 5"),
        ("compliance:DORA/Art.10", "DORA Art. 10"),
        (
            "compliance:DORA/RTS2024/1774Art.40",
            "DORA RTS 2024/1774 Art. 40",
        ),
    ] {
        let found = node(&body, article).unwrap_or_else(|| panic!("{article}: {body}"));
        assert_eq!(found["kind"], "article", "{found}");
        assert_eq!(found["label"], label, "{found}");
    }
}

#[tokio::test]
async fn starmap_builds_the_spine_from_resource_attributes() {
    let srv = spawn_server().await;
    seed_services(&srv).await;
    let (status, body) = get(&srv.base, "/api/starmap").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["range"], "7d");

    // Entity ids compare without regard to case, so the node id is the
    // lower-case form; the label is the id as reported, and one that
    // does not have the agreed form is flagged. The owner comes from
    // telemetry.
    assert!(node(&body, "ent:CIF-0042").is_none(), "one node per id");
    let entity = node(&body, "ent:cif-0042").expect("entity node");
    assert_eq!(entity["kind"], "entity");
    assert_eq!(entity["label"], "CIF-0042");
    assert_eq!(entity["flags"], json!(["malformed_id"]));
    assert_eq!(entity["tier"], "critical");
    assert_eq!(entity["parent"], "org:data/db-team");
    let owns = edge(&body, "org:data/db-team|owns|ent:cif-0042").expect("owns edge");
    assert_eq!(owns["source"], "telemetry");
    assert_eq!(node(&body, "ent:cif-0043").unwrap()["flags"], json!([]));
    assert_eq!(entity["rollup"]["systems"], 1);
    assert_eq!(entity["rollup"]["untested_systems"], 1);

    // The system is keyed on the promoted target column and environment.
    let system = node(&body, "sys:demo/shop").expect("system node");
    assert_eq!(system["kind"], "system");
    assert_eq!(system["env"], "demo");
    assert_eq!(system["parent"], "ent:cif-0042");
    assert_eq!(system["gap"], "missing", "nothing ever tested it");
    let component = node(&body, "cmp:demo/shop/api").expect("component node");
    assert_eq!(component["parent"], "sys:demo/shop");
    let service = node(&body, "svc:checkout").expect("service node");
    assert_eq!(service["parent"], "cmp:demo/shop/api");
    assert_eq!(service["conformance"], "spine");
    assert!(edge(&body, "svc:checkout|implements|ent:cif-0042").is_some());
    assert!(edge(&body, "ent:cif-0042|implements|sys:demo/shop").is_some());

    // Observed calls keep their traffic numbers.
    let calls = edge(&body, "svc:checkout|calls|svc:ledger").expect("calls edge");
    assert_eq!(calls["source"], "observed");
    assert_eq!(calls["weight"], 1);
    assert_eq!(calls["errors"], 0);

    // The seeded runs are evidence on the tested system and its definitions.
    let tested = node(&body, "sys:demo/database").expect("tested system");
    assert_eq!(tested["evidence"]["runs"], 2);
    assert_eq!(tested["evidence"]["failed"], 1);
    assert_eq!(tested["parent"], "org:data/db-team", "pg-* assignment");
    // A definition known only by name can never take a registry id.
    assert_eq!(node(&body, "def:name/pg-failover").unwrap()["kind"], "def");
    assert!(edge(&body, "sys:demo/database|tested_by|def:name/pg-failover").is_some());
    let broke = edge(&body, "def:name/cache-stampede|broke|sys:demo/database").expect("broke edge");
    assert_eq!(broke["source"], "evidence");
    assert!(
        edge(&body, "def:name/pg-failover|broke|sys:demo/database").is_none(),
        "a passing run breaks nothing"
    );
    // The org unit counts what hangs below it.
    let team = node(&body, "org:data/db-team").expect("team node");
    assert_eq!(team["rollup"]["systems"], 2, "{team}");
    assert_eq!(team["rollup"]["untested_systems"], 1, "{team}");
    assert_eq!(team["rollup"]["failed"], 1, "{team}");
    assert!(body["counts"]["risks_unplaced"].is_u64(), "{body}");

    // The runner does not implement the system it tests, and the old
    // plugin-path target ids are gone.
    assert_eq!(
        node(&body, "svc:tumult").unwrap()["parent"],
        "org:(unassigned)"
    );
    let all = ids(&body);
    assert!(all.iter().all(|id| !id.starts_with("tgt:")), "{all:?}");
    assert!(all.iter().all(|id| !id.starts_with("run:")), "{all:?}");
}

#[tokio::test]
async fn starmap_reports_overlays_that_do_not_exist_yet_as_null_blocks() {
    let srv = spawn_server().await;
    seed_services(&srv).await;
    let (status, body) = get(&srv.base, "/api/starmap").await;
    assert_eq!(status, 200, "{body}");
    assert!(body["maturity"].is_null());
    let nodes = body["nodes"].as_array().unwrap();
    assert!(!nodes.is_empty());
    for n in nodes {
        let object = n.as_object().unwrap();
        for block in ["slo", "dora", "maturity"] {
            assert!(object.contains_key(block), "{block} missing on {n}");
            assert!(n[block].is_null(), "{block} on {n}");
        }
    }
    assert!(body["disclaimer"].as_str().is_some_and(|d| !d.is_empty()));
}

#[tokio::test]
async fn starmap_stays_under_the_node_budget() {
    let srv = spawn_server().await;
    seed_services(&srv).await;
    let (_, full) = get(&srv.base, "/api/starmap").await;
    let count = full["nodes"].as_array().unwrap().len();
    assert_eq!(full["counts"]["nodes"], count);
    assert_eq!(
        full["counts"]["edges"],
        full["edges"].as_array().unwrap().len()
    );
    assert!(count <= 1500);
    assert_eq!(full["counts"]["clustered"], 0);

    let (status, small) = get(&srv.base, "/api/starmap?budget=8").await;
    assert_eq!(status, 200, "{small}");
    let nodes = small["nodes"].as_array().unwrap();
    assert!(nodes.len() < count, "{} of {count}", nodes.len());
    assert!(small["counts"]["clustered"].as_u64().unwrap() > 0);
    assert!(nodes.iter().any(|n| n["kind"] == "cluster"));
    assert!(!small["clusters"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn starmap_prunes_by_range() {
    let srv = spawn_server().await;
    seed_services(&srv).await;
    let (_, week) = get(&srv.base, "/api/starmap?range=7d").await;
    assert!(node(&week, "svc:archive").is_none());
    assert!(node(&week, "svc:checkout").is_some());
    for range in ["14d", "30d"] {
        let (status, body) = get(&srv.base, &format!("/api/starmap?range={range}")).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(body["range"], range);
        assert!(node(&body, "svc:archive").is_some(), "{range}");
    }
    let (status, body) = get(&srv.base, "/api/starmap?range=1y").await;
    assert_eq!(status, 400, "{body}");
}

#[tokio::test]
async fn starmap_validates_its_parameters() {
    let srv = spawn_server().await;
    seed_services(&srv).await;
    for bad in [
        "focus=svc:checkout&depth=0",
        "focus=svc:checkout&depth=5",
        "kinds=service,planet",
        "budget=0",
        "budget=5001",
        "include=everything",
    ] {
        let (status, body) = get(&srv.base, &format!("/api/starmap?{bad}")).await;
        assert_eq!(status, 400, "{bad}: {body}");
        assert!(body["error"].is_string(), "{bad}: {body}");
    }

    let (status, body) = get(&srv.base, "/api/starmap?kinds=service,system").await;
    assert_eq!(status, 200, "{body}");
    let nodes = body["nodes"].as_array().unwrap();
    assert!(!nodes.is_empty());
    assert!(nodes
        .iter()
        .all(|n| n["kind"] == "service" || n["kind"] == "system"));

    let (status, body) = get(&srv.base, "/api/starmap?include=runs").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(node(&body, "run:exp-fail").unwrap()["kind"], "run");
    assert!(edge(&body, "run:exp-fail|broke|sys:demo/database").is_some());

    // Focus keeps the neighbourhood and the spine above it.
    let (status, body) = get(&srv.base, "/api/starmap?focus=svc:ledger&depth=1").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["focus"], "svc:ledger");
    assert_eq!(body["depth"], 1);
    assert!(node(&body, "svc:checkout").is_some());
    assert!(node(&body, "sys:demo/database").is_none());
    assert!(body["counts"]["pruned"].as_u64().unwrap() > 0);
}

#[tokio::test]
async fn starmap_refuses_an_environment_outside_the_scopes() {
    let srv = spawn_server().await;
    seed_services(&srv).await;
    let token = add_scoped_token(&srv, "demo-viewer", "viewer", &["demo"]).await;
    let (status, body) = get_auth(&srv.base, "/api/starmap?env=prod", &token).await;
    assert_eq!(status, 403, "{body}");
    let (status, body) = get_auth(&srv.base, "/api/starmap?env=demo", &token).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["env"], "demo");
}

#[tokio::test]
async fn scoped_principal_never_sees_another_environment() {
    let srv = spawn_server().await;
    seed_services(&srv).await;
    let token = add_scoped_token(&srv, "demo-only", "viewer", &["demo"]).await;
    let admin = add_scoped_token(&srv, "everything", "viewer", &[]).await;

    let (_, open) = get_auth(&srv.base, "/api/starmap", &admin).await;
    assert!(node(&open, "svc:billing").is_some(), "unscoped sees prod");
    assert!(node(&open, "sys:prod/payments").is_some());

    let leaked = |body: &Value| -> Vec<String> {
        let text = |v: &Value| v.to_string();
        let mut found: Vec<String> = body["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|n| n["env"] == "prod" || n["env"].is_null() && n["kind"] == "service")
            .map(text)
            .collect();
        let raw = body.to_string();
        for needle in ["billing", "payments", "cif-0099", "\"prod\"", "prod/"] {
            if raw.contains(needle) {
                found.push(needle.to_string());
            }
        }
        found
    };

    let (status, scoped) = get_auth(&srv.base, "/api/starmap", &token).await;
    assert_eq!(status, 200, "{scoped}");
    assert!(node(&scoped, "svc:checkout").is_some());
    assert!(node(&scoped, "sys:demo/database").is_some());
    assert_eq!(leaked(&scoped), Vec::<String>::new());

    // Focusing on a node of another environment reveals nothing, at any
    // depth and with runs included.
    for focus in ["svc:billing", "sys:prod/payments", "ent:cif-0099"] {
        let path = format!("/api/starmap?focus={focus}&depth=4&include=runs");
        let (status, body) = get_auth(&srv.base, &path, &token).await;
        assert_eq!(status, 200, "{body}");
        assert!(body["nodes"].as_array().unwrap().is_empty(), "{focus}");
        assert!(body["edges"].as_array().unwrap().is_empty(), "{focus}");
    }
    let (_, around) = get_auth(
        &srv.base,
        "/api/starmap?focus=org:&depth=4&include=runs",
        &token,
    )
    .await;
    assert!(node(&around, "svc:checkout").is_some());
    assert_eq!(leaked(&around), Vec::<String>::new());
}

#[tokio::test]
async fn a_run_that_was_aborted_or_interrupted_is_neither_a_run_nor_a_failure_of_its_system() {
    let srv = spawn_server().await;
    let ended = |id: &str, status: &str, age_s: i64| SpanRow {
        ts_ns: now_ns() - age_s * NS,
        outcome_status: Some(status.into()),
        ..run_span(id, "gate-check", "gate", "demo")
    };
    let rows = vec![
        ended("gate-1", "completed", 900),
        ended("gate-2", "aborted", 600),
        ended("gate-3", "Interrupted", 300),
    ];
    exec_write(&srv, move |w| {
        w.insert_spans(&rows).map_err(|e| e.to_string())
    })
    .await;

    let (status, body) = get(&srv.base, "/api/starmap").await;

    assert_eq!(status, 200, "{body}");
    let gate = node(&body, "sys:demo/gate").expect("tested system");
    assert_eq!(
        (&gate["evidence"]["runs"], &gate["evidence"]["failed"]),
        (&json!(1), &json!(0)),
        "{gate}"
    );
    assert!(edge(&body, "sys:demo/gate|tested_by|def:name/gate-check").is_some());
    assert!(
        edge(&body, "def:name/gate-check|broke|sys:demo/gate").is_none(),
        "{body}"
    );
}

#[tokio::test]
async fn one_system_name_in_two_environments_keeps_its_own_coverage() {
    let srv = spawn_server().await;
    seed_shared_system(&srv).await;
    let (status, body) = get(&srv.base, "/api/starmap").await;
    assert_eq!(status, 200, "{body}");
    let demo = node(&body, "sys:demo/shared").expect("demo system");
    let prod = node(&body, "sys:prod/shared").expect("prod system");
    let discipline = |n: &Value, kind: &str| n["evidence"]["by_discipline"][kind].clone();
    assert_eq!(discipline(demo, "chaos"), "covered", "{demo}");
    assert_eq!(discipline(demo, "robustness"), "missing", "{demo}");
    assert_eq!(discipline(prod, "robustness"), "covered", "{prod}");
    assert_eq!(discipline(prod, "chaos"), "missing", "{prod}");
    assert!(demo["gap"].is_null() && prod["gap"].is_null());
    assert_eq!(demo["evidence"]["runs"], 1);
    assert_eq!(prod["evidence"]["runs"], 1);
    for (system, own, other) in [
        ("sys:demo/shared", "shared-chaos", "shared-dr"),
        ("sys:prod/shared", "shared-dr", "shared-chaos"),
    ] {
        let tested = |name: &str| edge(&body, &format!("{system}|tested_by|def:name/{name}"));
        assert!(tested(own).is_some(), "{system} is tested by {own}");
        assert!(tested(other).is_none(), "{system} was never run by {other}");
    }

    // The risk scan and the posture keep one row per environment too.
    let envs_of = |rows: &Value| -> Vec<String> {
        let mut envs: Vec<String> = rows
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| t["target"] == "shared")
            .map(|t| t["environment"].as_str().unwrap().to_string())
            .collect();
        envs.sort();
        envs
    };
    let (_, risks) = get(&srv.base, "/api/risks").await;
    assert_eq!(envs_of(&risks["coverage"]["targets"]), ["demo", "prod"]);
    let (_, posture) = get(&srv.base, "/api/posture").await;
    assert_eq!(envs_of(&posture["posture"]["targets"]), ["demo", "prod"]);
    let (_, scoped) = get(&srv.base, "/api/posture?env=prod").await;
    assert_eq!(envs_of(&scoped["posture"]["targets"]), ["prod"]);
}

/// `shop-team` claims every `CIF-*` entity, written the way people write
/// it; telemetry says `db-team` owns CIF-0042.
pub(crate) const ENTITY_ORG_YAML: &str = "
nodes:
  - {name: data, kind: domain}
  - {name: db-team, parent: data}
  - {name: shop-team, parent: data}
assignments:
  - team: db-team
    targets: [\"pg-*\"]
  - team: shop-team
    entities: [\"CIF-*\"]
";

#[tokio::test]
async fn org_patterns_assign_entities_whatever_their_case() {
    let srv = spawn_server_with_org(ENTITY_ORG_YAML).await;
    seed_services(&srv).await;
    let (status, body) = get(&srv.base, "/api/starmap").await;
    assert_eq!(status, 200, "{body}");

    // One matcher reads org.yaml: an upper-case pattern claims a
    // lower-case id, exactly as the scorecard's org tree does.
    let ledger = node(&body, "ent:cif-0043").expect("entity node");
    assert_eq!(ledger["parent"], "org:data/shop-team", "{ledger}");
    let owns = edge(&body, "org:data/shop-team|owns|ent:cif-0043").expect("owns edge");
    assert_eq!(owns["source"], "declared");
    assert_eq!(ledger["flags"], json!([]));

    // Telemetry still wins, and the disagreement is flagged.
    let shop = node(&body, "ent:cif-0042").expect("entity node");
    assert_eq!(shop["label"], "CIF-0042");
    assert_eq!(shop["parent"], "org:data/db-team", "{shop}");
    assert_eq!(shop["flags"], json!(["malformed_id", "owner_conflict"]));
}

/// `ENTITY_ORG_YAML` with a new unit, `pay-team`, that now claims every
/// `CIF-*` entity.
pub(crate) const PAY_TEAM_ORG_YAML: &str = "
nodes:
  - {name: data, kind: domain}
  - {name: db-team, parent: data}
  - {name: shop-team, parent: data}
  - {name: pay-team, parent: data}
assignments:
  - team: db-team
    targets: [\"pg-*\"]
  - team: pay-team
    entities: [\"CIF-*\"]
";

/// An edit to the units and assignments of the org file shows after the
/// daemon's next reload, though the map from before it is still young
/// enough to be served from the cache. A refused file changes nothing.
#[tokio::test]
async fn a_reloaded_org_file_shows_the_new_owner_on_the_map_and_the_scores_tree() {
    let dir = tempfile::TempDir::new().unwrap();
    let org_file = dir.path().join("org.yaml");
    std::fs::write(&org_file, ENTITY_ORG_YAML).unwrap();
    let (srv, runtime) = spawn_server_with_org_file(org_file.clone()).await;
    seed_services(&srv).await;
    let owner = |body: &Value| node(body, "ent:cif-0043").expect("entity node")["parent"].clone();
    let (status, body) = get(&srv.base, "/api/starmap").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(owner(&body), "org:data/shop-team");
    let (status, _) = get(&srv.base, "/api/scores/tree?node=data/pay-team").await;
    assert_eq!(status, 400, "no such unit yet");

    std::fs::write(&org_file, PAY_TEAM_ORG_YAML).unwrap();
    runtime.check(now_ns());
    let (_, body) = get(&srv.base, "/api/starmap").await;
    assert_eq!(owner(&body), "org:data/pay-team", "the cached map is gone");
    let owns = edge(&body, "org:data/pay-team|owns|ent:cif-0043").expect("owns edge");
    assert_eq!(owns["source"], "declared");
    let (status, tree) = get(&srv.base, "/api/scores/tree?node=data/pay-team").await;
    assert_eq!(status, 200, "{tree}");

    // A refused file keeps the units of the last valid one.
    std::fs::write(&org_file, "nodes: [{name: data}, {name: data}]").unwrap();
    runtime.check(now_ns());
    let (_, body) = get(&srv.base, "/api/starmap").await;
    assert_eq!(owner(&body), "org:data/pay-team");
    let (status, _) = get(&srv.base, "/api/scores/tree?node=data/pay-team").await;
    assert_eq!(status, 200);
}

#[tokio::test]
async fn starmap_answers_from_a_short_cache_with_an_etag() {
    let srv = spawn_server().await;
    seed_services(&srv).await;
    let (status, headers, first) = get_with(&srv.base, "/api/starmap", &[]).await;
    assert_eq!(status, 200, "{first}");
    let etag = headers["etag"].to_str().unwrap().to_string();
    assert!(etag.starts_with('"') && etag.ends_with('"'), "{etag}");
    assert_eq!(headers["cache-control"], "private, no-cache");

    // Inside the 30 s window the same request is answered from the cache:
    // byte-identical, the assembly time included.
    let (_, again_headers, again) = get_with(&srv.base, "/api/starmap", &[]).await;
    assert_eq!(again, first);
    assert_eq!(again_headers["etag"].to_str().unwrap(), etag);

    // A matching validator gets 304 and no body.
    let (status, headers, body) =
        get_with(&srv.base, "/api/starmap", &[("If-None-Match", &etag)]).await;
    assert_eq!(status, 304);
    assert_eq!(headers["etag"].to_str().unwrap(), etag);
    assert!(body.is_empty(), "{body}");
    let (status, _, _) =
        get_with(&srv.base, "/api/starmap", &[("If-None-Match", "\"other\"")]).await;
    assert_eq!(status, 200);

    // Another parameter set is another entry.
    let (_, _, small) = get_with(&srv.base, "/api/starmap?budget=8", &[]).await;
    assert_ne!(small, first);

    // `Cache-Control: no-cache` cannot force a lake read on every
    // request: a response younger than two seconds is good enough.
    let refresh = [("Cache-Control", "no-cache")];
    let (status, _, at_once) = get_with(&srv.base, "/api/starmap", &refresh).await;
    assert_eq!(status, 200);
    assert_eq!(at_once, first);

    // Past that floor it reads the lake again, and the result is what
    // plain requests are then served.
    srv.starmap_ahead_ms
        .store(2_100, std::sync::atomic::Ordering::SeqCst);
    let (status, _, fresh) = get_with(&srv.base, "/api/starmap", &refresh).await;
    assert_eq!(status, 200);
    let as_of = |raw: &str| serde_json::from_str::<Value>(raw).unwrap()["as_of_ns"].clone();
    assert_ne!(as_of(&fresh), as_of(&first));
    let (_, _, plain) = get_with(&srv.base, "/api/starmap", &[]).await;
    assert_eq!(plain, fresh);
}

#[tokio::test]
async fn the_cache_never_serves_one_principal_the_map_of_another() {
    let srv = spawn_server().await;
    seed_services(&srv).await;
    let admin = add_scoped_token(&srv, "everything", "viewer", &[]).await;
    let demo = add_scoped_token(&srv, "demo-only", "viewer", &["demo"]).await;
    let prod = add_scoped_token(&srv, "prod-only", "viewer", &["prod"]).await;

    // The unscoped principal fills the cache first, for the same URL.
    let (_, open) = get_auth(&srv.base, "/api/starmap", &admin).await;
    assert!(node(&open, "svc:billing").is_some());
    let (_, scoped) = get_auth(&srv.base, "/api/starmap", &demo).await;
    assert!(node(&scoped, "svc:billing").is_none(), "prod leaked");
    assert!(node(&scoped, "svc:checkout").is_some());
    let (_, other) = get_auth(&srv.base, "/api/starmap", &prod).await;
    assert!(node(&other, "svc:billing").is_some());
    assert!(node(&other, "svc:checkout").is_none(), "demo leaked");
}

#[tokio::test]
async fn a_suppression_shows_on_the_map_at_once() {
    let srv = spawn_server().await;
    let (_, before) = get(&srv.base, "/api/starmap").await;
    assert_eq!(before["counts"]["risks_suppressed"], 0, "{before}");
    let open = before["counts"]["risks_open"].as_u64().unwrap();
    assert!(open > 0, "{before}");

    let (_, risks) = get(&srv.base, "/api/risks").await;
    let id = risks["risks"][0]["id"].as_str().unwrap();
    let resp = reqwest::Client::new()
        .post(format!("{}/api/risks/{id}/suppress", srv.base))
        .json(&json!({"reason": "accepted", "actor": "ops"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 201);

    // The write drops the cached maps; nobody waits 30 s to see it.
    let (_, after) = get(&srv.base, "/api/starmap").await;
    let counts = &after["counts"];
    let placed = counts["risks_suppressed"].as_u64().unwrap();
    assert_eq!(
        counts["risks_open"].as_u64().unwrap() + placed,
        open,
        "{counts}"
    );
    assert_eq!(placed, 1, "{counts}");
}

#[tokio::test]
async fn a_focus_that_is_not_on_the_map_says_so() {
    let srv = spawn_server().await;
    seed_services(&srv).await;
    let (status, body) = get(&srv.base, "/api/starmap?focus=svc:nowhere").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["focus_found"], false);
    assert!(body["nodes"].as_array().unwrap().is_empty());
    let (_, body) = get(&srv.base, "/api/starmap?focus=svc:ledger").await;
    assert_eq!(body["focus_found"], true);
    let (_, body) = get(&srv.base, "/api/starmap").await;
    assert!(body["focus_found"].is_null());
}

/// A system and a service whose names carry the id separators.
async fn seed_awkward_names(srv: &TestServer) {
    let rows = vec![service_span(&Svc {
        service: "edge/proxy",
        system: "pay|ments/eu",
        env: "-",
        entity: "cif-0077",
        ..Svc::default()
    })];
    exec_write(srv, move |w| {
        w.insert_spans(&rows).map_err(|e| e.to_string())
    })
    .await;
}

#[tokio::test]
async fn topology_and_the_star_map_share_escaped_ids() {
    let srv = spawn_server().await;
    seed_awkward_names(&srv).await;
    let (_, map) = get(&srv.base, "/api/starmap").await;
    let system = node(&map, "sys:%2D/pay%7Cments%2Feu").expect("escaped system id");
    assert_eq!(system["label"], "pay|ments/eu");
    assert_eq!(system["env"], "-");
    assert!(node(&map, "svc:edge%2Fproxy").is_some(), "{:?}", ids(&map));
    for e in map["edges"].as_array().unwrap() {
        let id = e["id"].as_str().unwrap();
        assert_eq!(id.matches('|').count(), 2, "{id}");
    }

    let (status, topology) = get(&srv.base, "/api/topology").await;
    assert_eq!(status, 200, "{topology}");
    let found = ids(&topology);
    for id in ["sys:%2D/pay%7Cments%2Feu", "svc:edge%2Fproxy"] {
        assert!(found.iter().any(|f| f == id), "{id} not in {found:?}");
    }
}

// ---------------------------------------------------------------------------
// External peers: a client span that no span of another service answers
// names a database, a broker or a vendor API by its peer attributes.

#[tokio::test]
async fn a_client_span_that_nothing_answers_is_an_external_peer() {
    let srv = spawn_server().await;
    seed_services(&srv).await;
    let peer = [("peer.service", "payments-db")];
    let failed = SpanRow {
        status_code: "Error".into(),
        ..client_span(&checkout(), "co-2", &peer)
    };
    insert_spans(
        &srv,
        vec![
            client_span(&checkout(), "co-1", &peer),
            failed,
            client_span(&ledger(), "le-1", &peer),
            client_span(&ledger(), "le-2", &peer),
            client_span(&ledger(), "le-3", &peer),
        ],
    )
    .await;

    let (status, body) = get(&srv.base, "/api/starmap?range=24h").await;

    assert_eq!(status, 200, "{body}");
    let db = node(&body, "ext:payments-db").expect("external peer");
    assert_eq!(db["kind"], "ext");
    assert_eq!(db["label"], "payments-db");
    assert_eq!(db["env"], "demo", "the environment of its callers");
    assert_eq!(db["parent"], "svc:ledger", "three calls beat two");
    assert_eq!(db["declared"], false);
    let calls = edge(&body, "svc:checkout|calls|ext:payments-db").expect("calls edge");
    assert_eq!(calls["source"], "observed");
    assert_eq!((&calls["weight"], &calls["errors"]), (&json!(2), &json!(1)));
    let other = edge(&body, "svc:ledger|calls|ext:payments-db").expect("calls edge");
    assert_eq!((&other["weight"], &other["errors"]), (&json!(3), &json!(0)));
    // The call between the two services is still a call between them.
    let services = edge(&body, "svc:checkout|calls|svc:ledger").expect("calls edge");
    assert_eq!(services["weight"], 1);
    assert_eq!(ext_ids(&body), ["ext:payments-db"]);
}

/// The external peers the client span of `checkout` with `attrs` gives,
/// on a lake that holds nothing else.
async fn peers_named_by(attrs: &[(&str, &str)]) -> Vec<String> {
    let srv = spawn_server().await;
    insert_spans(&srv, vec![client_span(&checkout(), "co-1", attrs)]).await;
    let (status, body) = get(&srv.base, "/api/starmap?range=24h").await;
    assert_eq!(status, 200, "{body}");
    ext_ids(&body)
}

/// The peer keys after `server.service.name`, each with a value that
/// must lose to the keys before it.
const LATER_KEYS: [(&str, &str); 4] = [
    ("service.peer.name", "lost-1"),
    ("peer.service", "lost-2"),
    ("db.namespace", "lost-3"),
    ("server.address", "lost-4"),
];

#[tokio::test]
async fn server_service_name_names_the_peer_first() {
    let mut attrs = vec![("server.service.name", "orders-api")];
    attrs.extend(LATER_KEYS);
    assert_eq!(peers_named_by(&attrs).await, ["ext:orders-api"]);
}

#[tokio::test]
async fn service_peer_name_names_the_peer_second() {
    let mut attrs = vec![("service.peer.name", "billing-api")];
    attrs.extend(&LATER_KEYS[1..]);
    assert_eq!(peers_named_by(&attrs).await, ["ext:billing-api"]);
}

#[tokio::test]
async fn peer_service_names_the_peer_third() {
    let mut attrs = vec![("peer.service", "card-gateway")];
    attrs.extend(&LATER_KEYS[2..]);
    assert_eq!(peers_named_by(&attrs).await, ["ext:card-gateway"]);
}

#[tokio::test]
async fn db_namespace_names_the_peer_fourth() {
    let mut attrs = vec![("db.namespace", "orders")];
    attrs.extend(&LATER_KEYS[3..]);
    assert_eq!(peers_named_by(&attrs).await, ["ext:orders"]);
}

#[tokio::test]
async fn server_address_names_the_peer_last_in_lower_case_and_without_its_port() {
    for (address, peer) in [
        ("payments-db", "ext:payments-db"),
        ("Cache-1.Internal:6379", "ext:cache-1.internal"),
        ("[FD00::1]:5432", "ext:fd00::1"),
        ("fd00::2", "ext:fd00::2"),
    ] {
        let attrs = [("server.address", address)];
        assert_eq!(peers_named_by(&attrs).await, [peer], "{address}");
    }
}

#[tokio::test]
async fn the_database_system_is_a_label_of_the_peer_and_names_nothing() {
    let srv = spawn_server().await;
    let labelled = [
        ("db.system.name", "postgresql"),
        ("server.address", "payments-db"),
    ];
    insert_spans(
        &srv,
        vec![
            client_span(&checkout(), "co-1", &labelled),
            client_span(&checkout(), "co-2", &[("db.system.name", "mysql")]),
            client_span(&checkout(), "co-3", &[("peer.service", "card-gateway")]),
        ],
    )
    .await;

    let (status, body) = get(&srv.base, "/api/starmap?range=24h").await;

    assert_eq!(status, 200, "{body}");
    assert_eq!(ext_ids(&body), ["ext:card-gateway", "ext:payments-db"]);
    let db = node(&body, "ext:payments-db").unwrap();
    assert_eq!(db["technology"], "postgresql");
    assert!(node(&body, "ext:card-gateway").unwrap()["technology"].is_null());
    assert!(!body.to_string().contains("mysql"), "a label names nothing");
}

#[tokio::test]
async fn the_client_spans_of_the_runner_name_no_peer() {
    let srv = spawn_server().await;
    seed_services(&srv).await;
    let target = [
        ("db.system.name", "clickhouse"),
        ("server.address", "clickhouse"),
    ];
    let runner = Svc {
        service: "tumult",
        system: "clickhouse",
        ..Svc::default()
    };
    insert_spans(
        &srv,
        vec![
            client_span(&runner, "probe", &target),
            client_span(&checkout(), "co-1", &[("server.address", "warehouse")]),
        ],
    )
    .await;

    let (status, body) = get(&srv.base, "/api/starmap?range=24h").await;

    assert_eq!(status, 200, "{body}");
    assert_eq!(ext_ids(&body), ["ext:warehouse"]);
}

#[tokio::test]
async fn the_client_spans_of_each_runner_name_no_peer() {
    let srv = spawn_server().await;
    seed_services(&srv).await;
    // The daemon runs what a person or an agent asked for, and reports as
    // `tumultd`. The CLI in the container of the MCP server of the demo
    // reports as `tumult-mcp`.
    let target = [
        ("db.system.name", "postgresql"),
        ("server.address", "demo-postgres"),
    ];
    let runner = |service| Svc {
        service,
        system: "demo-postgres",
        ..Svc::default()
    };
    insert_spans(
        &srv,
        vec![
            client_span(&runner("tumult-mcp"), "probe", &target),
            client_span(&runner("tumultd"), "probe-2", &target),
            client_span(&checkout(), "co-1", &[("db.namespace", "orders")]),
        ],
    )
    .await;

    let (status, body) = get(&srv.base, "/api/starmap?range=24h").await;

    assert_eq!(status, 200, "{body}");
    assert_eq!(ext_ids(&body), ["ext:orders"]);
}

#[tokio::test]
async fn a_client_span_that_a_service_answers_is_a_call_and_not_a_peer() {
    let srv = spawn_server().await;
    seed_services(&srv).await;
    // A guard: the server span of `ledger` answers the client span of
    // `checkout` in the same trace, so the call is between the services.
    let answer = SpanRow {
        span_id: "answer".into(),
        trace_id: "trace-checkout".into(),
        parent_span_id: Some("client-co-1".into()),
        ..service_span(&ledger())
    };
    insert_spans(
        &srv,
        vec![
            client_span(&checkout(), "co-1", &[("peer.service", "ledger")]),
            answer,
        ],
    )
    .await;

    let (status, body) = get(&srv.base, "/api/starmap?range=24h").await;

    assert_eq!(status, 200, "{body}");
    let calls = edge(&body, "svc:checkout|calls|svc:ledger").expect("calls edge");
    assert_eq!(calls["source"], "observed");
    assert_eq!(calls["weight"], 2, "the seeded call and this one");
    assert_eq!(ext_ids(&body), Vec::<String>::new());
}

#[tokio::test]
async fn a_scoped_user_sees_a_peer_only_through_calls_in_its_environments() {
    let srv = spawn_server().await;
    seed_services(&srv).await;
    let billing = Svc {
        service: "billing",
        system: "payments",
        env: "prod",
        entity: "cif-0099",
        ..Svc::default()
    };
    insert_spans(
        &srv,
        vec![
            client_span(&checkout(), "co-1", &[("peer.service", "payments-db")]),
            client_span(&billing, "bi-1", &[("peer.service", "billing-db")]),
        ],
    )
    .await;
    let demo = add_scoped_token(&srv, "demo-only", "viewer", &["demo"]).await;
    let admin = add_scoped_token(&srv, "everything", "viewer", &[]).await;

    let (_, open) = get_auth(&srv.base, "/api/starmap?range=24h", &admin).await;
    let (status, scoped) = get_auth(&srv.base, "/api/starmap?range=24h", &demo).await;

    assert_eq!(ext_ids(&open), ["ext:billing-db", "ext:payments-db"]);
    let prod = node(&open, "ext:billing-db").unwrap();
    assert_eq!(
        (&prod["env"], &prod["parent"]),
        (&json!("prod"), &json!("svc:billing"))
    );
    assert_eq!(status, 200, "{scoped}");
    assert_eq!(ext_ids(&scoped), ["ext:payments-db"]);
    assert_eq!(node(&scoped, "ext:payments-db").unwrap()["env"], "demo");
    assert!(!scoped.to_string().contains("billing-db"), "{scoped}");
}

#[tokio::test]
async fn a_peer_is_untested_until_a_system_of_its_name_has_evidence() {
    let srv = spawn_server().await;
    seed_services(&srv).await;
    insert_spans(
        &srv,
        vec![
            client_span(&checkout(), "co-1", &[("peer.service", "payments-db")]),
            client_span(&checkout(), "co-2", &[("peer.service", "cache-db")]),
            run_span("pay-1", "payments-db-failover", "payments-db", "demo"),
        ],
    )
    .await;

    let (status, body) = get(&srv.base, "/api/starmap?range=24h").await;

    assert_eq!(status, 200, "{body}");
    let tested = node(&body, "ext:payments-db").expect("external peer");
    assert!(tested["gap"].is_null(), "{tested}");
    let untested = node(&body, "ext:cache-db").expect("external peer");
    assert_eq!(untested["gap"], "missing", "{untested}");
}

#[tokio::test]
async fn a_map_with_more_peers_than_it_reads_says_it_is_truncated() {
    let srv = spawn_server().await;
    let (_, before) = get(&srv.base, "/api/starmap?range=24h").await;
    assert_eq!(before["truncated"], false, "nothing was cut yet");
    // One row more than the read takes: the largest node budget.
    let addresses: Vec<String> = (0..=5_000).map(|n| format!("db-{n:04}")).collect();
    let rows = addresses
        .iter()
        .enumerate()
        .map(|(n, address)| {
            client_span(
                &checkout(),
                &format!("co-{n}"),
                &[("server.address", address.as_str())],
            )
        })
        .collect();
    insert_spans(&srv, rows).await;

    let (status, body) = get(&srv.base, "/api/starmap?range=24h&budget=5000").await;

    assert_eq!(status, 200);
    assert_eq!(body["truncated"], true);
}

// ---------------------------------------------------------------------------
// Untested external peers in the risk scan: a peer that nothing tests is a
// risk of its own, and its `ext` node carries it.

/// The `untested_dependency` findings of `report` about `target`.
fn untested<'a>(report: &'a Value, target: &str) -> Vec<&'a Value> {
    report["risks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["rule"] == "untested_dependency" && r["target"] == target)
        .collect()
}

/// The names of the untested external peers in `report`, sorted.
fn untested_peers(report: &Value) -> Vec<String> {
    let mut found: Vec<String> = report["risks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["rule"] == "untested_dependency" && r["subject"] == "external")
        .map(|r| r["target"].as_str().unwrap().to_string())
        .collect();
    found.sort();
    found
}

/// The open risks the node `id` of the map `body` carries.
fn open_risks(body: &Value, id: &str) -> Value {
    let found = node(body, id).unwrap_or_else(|| panic!("no node {id} in {body}"));
    found["risks"]["open"].clone()
}

#[tokio::test]
async fn an_external_peer_that_nothing_tests_is_an_untested_dependency_of_its_own() {
    let srv = spawn_server().await;
    let peer = [("peer.service", "payments-db")];
    insert_spans(&srv, vec![client_span(&checkout(), "co-1", &peer)]).await;

    let (status, report) = get(&srv.base, "/api/risks").await;

    assert_eq!(status, 200, "{report}");
    let found = untested(&report, "payments-db");
    assert_eq!(found.len(), 1, "{report}");
    let risk = found[0];
    assert_eq!(risk["subject"], "external");
    assert_eq!(risk["environment"], Value::Null);
    assert_eq!(risk["evidence"], json!(["callers=1", "calls=1"]));
    assert_eq!(
        risk["title"],
        "payments-db is called by 1 service(s) but never tested"
    );
    let detail = risk["detail"].as_str().unwrap();
    assert!(detail.contains("the external peer payments-db"), "{detail}");
}

#[tokio::test]
async fn the_risk_scan_takes_no_untested_peer_from_a_run_of_the_daemon() {
    let srv = spawn_server().await;
    // A run of the daemon reports as `tumultd`. Its probe of the database
    // it tests is not a call of the system.
    let runner = Svc {
        service: "tumultd",
        system: "demo-postgres",
        ..Svc::default()
    };
    let probe = [
        ("db.system.name", "postgresql"),
        ("server.address", "demo-postgres"),
    ];
    insert_spans(
        &srv,
        vec![
            client_span(&runner, "probe", &probe),
            client_span(&checkout(), "co-1", &[("db.namespace", "orders")]),
        ],
    )
    .await;

    let (status, report) = get(&srv.base, "/api/risks").await;

    assert_eq!(status, 200, "{report}");
    assert_eq!(untested_peers(&report), ["orders"]);
}

#[tokio::test]
async fn an_untested_external_peer_carries_its_risk_on_the_map() {
    let srv = spawn_server().await;
    let peer = [("peer.service", "payments-db")];
    insert_spans(&srv, vec![client_span(&checkout(), "co-1", &peer)]).await;

    let (status, body) = get(&srv.base, "/api/starmap").await;

    assert_eq!(status, 200, "{body}");
    assert_eq!(open_risks(&body, "ext:payments-db"), 1, "{body}");
    let db = node(&body, "ext:payments-db").unwrap();
    assert_eq!(db["risks"]["worst"], "medium", "{db}");
    assert_eq!(body["counts"]["risks_unplaced"], 0, "{body}");
}

#[tokio::test]
async fn a_service_and_an_external_peer_of_one_name_are_two_risks_on_two_nodes() {
    let srv = spawn_server().await;
    // checkout calls the service payments-db; ledger calls a peer that
    // goes by the same name and sends nothing.
    let service = Svc {
        service: "payments-db",
        system: "payments",
        parent: Some("checkout"),
        ..Svc::default()
    };
    let peer = [("peer.service", "payments-db")];
    insert_spans(
        &srv,
        vec![
            service_span(&checkout()),
            service_span(&service),
            service_span(&ledger()),
            client_span(&ledger(), "le-1", &peer),
        ],
    )
    .await;

    let (status, report) = get(&srv.base, "/api/risks").await;

    assert_eq!(status, 200, "{report}");
    let found = untested(&report, "payments-db");
    let mut subjects: Vec<&str> = found
        .iter()
        .map(|r| r["subject"].as_str().unwrap())
        .collect();
    subjects.sort_unstable();
    assert_eq!(subjects, ["dependency", "external"], "{report}");
    assert_ne!(found[0]["id"], found[1]["id"]);
    let (_, body) = get(&srv.base, "/api/starmap").await;
    assert_eq!(open_risks(&body, "svc:payments-db"), 1, "{body}");
    assert_eq!(open_risks(&body, "ext:payments-db"), 1, "{body}");
    assert_eq!(body["counts"]["risks_unplaced"], 0, "{body}");
}

#[tokio::test]
async fn a_run_against_a_system_of_the_peer_name_in_any_case_clears_the_risk_and_the_gap() {
    let srv = spawn_server().await;
    insert_spans(
        &srv,
        vec![
            client_span(&checkout(), "co-1", &[("peer.service", "payments-db")]),
            client_span(&checkout(), "co-2", &[("peer.service", "cache-db")]),
            run_span("pay-1", "payments-db-failover", "Payments-DB", "demo"),
        ],
    )
    .await;

    let (status, report) = get(&srv.base, "/api/risks").await;

    assert_eq!(status, 200, "{report}");
    assert_eq!(untested_peers(&report), ["cache-db"]);
    let (_, body) = get(&srv.base, "/api/starmap").await;
    let tested = node(&body, "ext:payments-db").expect("external peer");
    assert_eq!(tested["gap"], Value::Null, "{tested}");
    assert_eq!(tested["risks"]["open"], 0, "{tested}");
    let untested = node(&body, "ext:cache-db").expect("external peer");
    assert_eq!(untested["gap"], "missing", "{untested}");
    assert_eq!(untested["risks"]["open"], 1, "{untested}");
}

#[tokio::test]
async fn the_risk_list_reads_peers_over_the_default_map_range_and_a_map_over_its_own() {
    let srv = spawn_server().await;
    let days_ago = |days: i64| Svc {
        age_s: days * 86_400,
        ..checkout()
    };
    insert_spans(
        &srv,
        vec![
            // checkout is on every map, whatever its range.
            service_span(&checkout()),
            client_span(&days_ago(6), "co-6", &[("peer.service", "recent-db")]),
            client_span(&days_ago(8), "co-8", &[("peer.service", "older-db")]),
        ],
    )
    .await;

    let (status, report) = get(&srv.base, "/api/risks").await;
    assert_eq!(status, 200, "{report}");
    assert_eq!(untested_peers(&report), ["recent-db"], "the last 7 days");

    let (_, week) = get(&srv.base, "/api/starmap").await;
    assert_eq!(ext_ids(&week), ["ext:recent-db"]);
    assert_eq!(open_risks(&week, "ext:recent-db"), 1, "{week}");
    assert_eq!(week["counts"]["risks_unplaced"], 0, "{week}");

    let (_, day) = get(&srv.base, "/api/starmap?range=24h").await;
    assert_eq!(ext_ids(&day), Vec::<String>::new());
    assert_eq!(day["counts"]["risks_unplaced"], 0, "{day}");

    let (_, month) = get(&srv.base, "/api/starmap?range=30d").await;
    assert_eq!(ext_ids(&month), ["ext:older-db", "ext:recent-db"]);
    assert_eq!(open_risks(&month, "ext:older-db"), 1, "{month}");
    assert_eq!(open_risks(&month, "ext:recent-db"), 1, "{month}");
}

// ---------------------------------------------------------------------------
// The function register of `org.yaml` on the map, read from the lake.

/// The org tree and a register in one file. `platform/edge` owns the
/// critical function cif-0042, which every `checkout*` service serves.
/// cif-0043 names one service that sends nothing, a glob nothing matches
/// and an empty name. cif-0045 has two licensed activities, so the lake
/// keeps two rows of it.
const REGISTER_ORG_YAML: &str = "
nodes:
  - {name: platform, kind: domain}
  - {name: edge, kind: unit, parent: platform}
  - {name: edge-team, parent: edge}
  - {name: data, kind: unit, parent: platform}
  - {name: data-team, parent: data}
legal_entities:
  - lei: 529900T8BM49AURSDO55
    name: Demo Firm
    profile: simplified
functions:
  - id: cif-0042
    tier: critical
    org_unit: platform/edge
    services: [\"checkout*\"]
  - id: cif-0043
    tier: important
    org_unit: platform/data
    services: [order-archive, \"ledger*\", \"\"]
  - id: cif-0045
    tier: important
    org_unit: platform/data
    licensed_activities: [payment-services, e-money]
";

/// Write the register of the org file `yaml` to the lake, the way the
/// daemon's reload writes it.
async fn sync_register(srv: &TestServer, yaml: &str) {
    let declared = tumult_compliance::dora::register::parse(yaml).unwrap();
    let at = now_ns();
    exec_write(srv, move |w| {
        w.sync_ict_register(&declared.ict, at)
            .map(|_| ())
            .map_err(|e| e.to_string())
    })
    .await;
}

/// A server whose org file is `yaml`, with the register of the same file
/// in its lake.
async fn spawn_with_register(yaml: &str) -> TestServer {
    let srv = spawn_server_with_org(yaml).await;
    sync_register(&srv, yaml).await;
    srv
}

/// A server span of `service` in `env` that names no system and carries
/// no ICT attribute.
fn plain_span(service: &str, env: &str) -> SpanRow {
    SpanRow {
        resource_attrs: vec![],
        target_system: None,
        ..service_span(&Svc {
            service,
            env,
            ..Svc::default()
        })
    }
}

async fn insert(srv: &TestServer, rows: Vec<SpanRow>) {
    exec_write(srv, move |w| {
        w.insert_spans(&rows).map_err(|e| e.to_string())
    })
    .await;
}

fn service_ids(body: &Value) -> Vec<String> {
    let mut found: Vec<String> = ids(body)
        .into_iter()
        .filter(|id| id.starts_with("svc:"))
        .collect();
    found.sort();
    found
}

#[tokio::test]
async fn a_register_function_that_sends_nothing_is_a_declared_entity_owned_by_its_unit() {
    let srv = spawn_with_register(REGISTER_ORG_YAML).await;
    let (status, body) = get(&srv.base, "/api/starmap").await;
    assert_eq!(status, 200, "{body}");

    let function = node(&body, "ent:cif-0042").expect("register function on the map");
    assert_eq!(function["kind"], "entity");
    assert_eq!(function["declared"], true, "{function}");
    assert_eq!(function["tier"], "critical");
    assert_eq!(function["gap"], "missing", "nothing tests it");
    assert_eq!(function["parent"], "org:platform/edge");
    let owns = edge(&body, "org:platform/edge|owns|ent:cif-0042").expect("owns edge");
    assert_eq!(owns["source"], "declared");

    // `checkout*` matches no service, so it draws none.
    let services = service_ids(&body);
    assert!(
        services.iter().all(|id| !id.starts_with("svc:checkout")),
        "{services:?}"
    );
}

#[tokio::test]
async fn a_service_a_register_glob_matches_implements_the_function() {
    let srv = spawn_with_register(REGISTER_ORG_YAML).await;
    insert(
        &srv,
        vec![
            plain_span("checkout-api", "demo"),
            plain_span("billing-api", "demo"),
        ],
    )
    .await;
    let (status, body) = get(&srv.base, "/api/starmap").await;
    assert_eq!(status, 200, "{body}");

    let implements =
        edge(&body, "svc:checkout-api|implements|ent:cif-0042").expect("implements edge");
    assert_eq!(implements["source"], "declared");
    let service = node(&body, "svc:checkout-api").expect("service node");
    assert_eq!(service["declared"], false, "seen in telemetry");
    assert_eq!(service["parent"], "ent:cif-0042", "{service}");
    assert!(
        edge(&body, "svc:billing-api|implements|ent:cif-0042").is_none(),
        "the glob is anchored at its start"
    );
    // The function itself is still known only from the register.
    assert_eq!(node(&body, "ent:cif-0042").unwrap()["declared"], true);
}

#[tokio::test]
async fn a_literal_register_service_with_no_spans_is_a_declared_service_node() {
    let srv = spawn_with_register(REGISTER_ORG_YAML).await;
    let (status, body) = get(&srv.base, "/api/starmap").await;
    assert_eq!(status, 200, "{body}");

    let archive = node(&body, "svc:order-archive").expect("declared service node");
    assert_eq!(archive["kind"], "service");
    assert_eq!(archive["declared"], true, "{archive}");
    assert_eq!(archive["parent"], "ent:cif-0043", "{archive}");
    let implements =
        edge(&body, "svc:order-archive|implements|ent:cif-0043").expect("implements edge");
    assert_eq!(implements["source"], "declared");
    // A glob is not a name: `ledger*` with no match draws nothing, and
    // neither does an empty name.
    let services = service_ids(&body);
    assert!(
        services.iter().all(|id| !id.starts_with("svc:ledger")),
        "{services:?}"
    );
    assert!(!services.contains(&"svc:".to_string()), "{services:?}");
}

#[tokio::test]
async fn a_function_gone_from_the_register_leaves_nothing_and_one_of_two_activities_is_one_node() {
    // An earlier version of the file declared cif-0044. The lake keeps
    // its row, inactive, so its register code is never reused.
    let earlier = REGISTER_ORG_YAML.replace(
        "functions:\n",
        "functions:\n  - {id: cif-0044, tier: critical, services: [old-batch]}\n",
    );
    let srv = spawn_server_with_org(REGISTER_ORG_YAML).await;
    sync_register(&srv, &earlier).await;
    sync_register(&srv, REGISTER_ORG_YAML).await;
    let (status, body) = get(&srv.base, "/api/starmap").await;
    assert_eq!(status, 200, "{body}");

    assert!(node(&body, "ent:cif-0044").is_none(), "{:?}", ids(&body));
    assert!(node(&body, "svc:old-batch").is_none(), "{:?}", ids(&body));

    let all = ids(&body);
    let count = all.iter().filter(|id| *id == "ent:cif-0045").count();
    assert_eq!(count, 1, "{all:?}");
    assert_eq!(node(&body, "ent:cif-0045").unwrap()["tier"], "important");
}

/// Owners from three places. edge-team is assigned cif-0051 and cif-0053;
/// the register names a unit for all four functions.
const OWNER_ORG_YAML: &str = "
nodes:
  - {name: platform, kind: domain}
  - {name: edge, kind: unit, parent: platform}
  - {name: edge-team, parent: edge}
  - {name: data, kind: unit, parent: platform}
  - {name: data-team, parent: data}
assignments:
  - team: edge-team
    entities: [cif-0051, cif-0053]
legal_entities:
  - lei: 529900T8BM49AURSDO55
    name: Demo Firm
    profile: simplified
functions:
  - {id: cif-0051, tier: critical, org_unit: platform/data}
  - {id: cif-0052, tier: critical, org_unit: platform/data}
  - {id: cif-0053, tier: critical, org_unit: platform/edge}
  - {id: cif-0054, tier: critical, org_unit: platform/data}
";

#[tokio::test]
async fn owners_that_disagree_across_telemetry_assignments_and_the_register_are_flagged() {
    let srv = spawn_with_register(OWNER_ORG_YAML).await;
    insert(
        &srv,
        vec![
            service_span(&Svc {
                service: "edge-proxy",
                system: "edge",
                entity: "cif-0052",
                owner: Some("edge-team"),
                ..Svc::default()
            }),
            service_span(&Svc {
                service: "store",
                system: "store",
                entity: "cif-0054",
                owner: Some("data-team"),
                ..Svc::default()
            }),
        ],
    )
    .await;
    let (status, body) = get(&srv.base, "/api/starmap").await;
    assert_eq!(status, 200, "{body}");
    let placed = |id: &str| {
        let n = node(&body, id).unwrap_or_else(|| panic!("{id} missing: {body}"));
        (n["parent"].clone(), n["flags"].clone())
    };

    // The assignment comes before the register, and they disagree.
    assert_eq!(
        placed("ent:cif-0051"),
        (
            json!("org:platform/edge/edge-team"),
            json!(["owner_conflict"])
        )
    );
    // Telemetry comes first, and it disagrees with the register.
    assert_eq!(
        placed("ent:cif-0052"),
        (
            json!("org:platform/edge/edge-team"),
            json!(["owner_conflict"])
        )
    );
    // A team inside the register's unit agrees with it.
    assert_eq!(
        placed("ent:cif-0053"),
        (json!("org:platform/edge/edge-team"), json!([]))
    );
    assert_eq!(
        placed("ent:cif-0054"),
        (json!("org:platform/data/data-team"), json!([]))
    );
}

#[tokio::test]
async fn a_scoped_caller_sees_a_register_function_only_through_a_service_in_its_environments() {
    let srv = spawn_with_register(REGISTER_ORG_YAML).await;
    insert(&srv, vec![plain_span("checkout-api", "demo")]).await;
    let demo = add_scoped_token(&srv, "demo-only", "viewer", &["demo"]).await;
    let admin = add_scoped_token(&srv, "everything", "viewer", &[]).await;

    let (_, open) = get_auth(&srv.base, "/api/starmap", &admin).await;
    assert!(node(&open, "ent:cif-0043").is_some(), "unscoped sees it");
    assert!(node(&open, "svc:order-archive").is_some());

    let (status, scoped) = get_auth(&srv.base, "/api/starmap", &demo).await;
    assert_eq!(status, 200, "{scoped}");
    assert!(
        node(&scoped, "ent:cif-0042").is_some(),
        "{:?}",
        ids(&scoped)
    );
    assert!(edge(&scoped, "svc:checkout-api|implements|ent:cif-0042").is_some());
    // A function nothing in the caller's environments serves is not
    // shown, and neither is its service with no environment.
    assert!(
        node(&scoped, "ent:cif-0043").is_none(),
        "{:?}",
        ids(&scoped)
    );
    assert!(node(&scoped, "svc:order-archive").is_none());
}

// ---------------------------------------------------------------------------
// Concentration: the critical or important functions of the register that
// reach an external peer through the calls on the map.

/// Three critical functions and one of tier `other`, each served by one
/// service of its own.
const CONCENTRATION_ORG_YAML: &str = "
legal_entities:
  - lei: 529900T8BM49AURSDO55
    name: Demo Firm
    profile: simplified
functions:
  - {id: cif-0101, tier: critical, services: [orders]}
  - {id: cif-0102, tier: critical, services: [checkout]}
  - {id: cif-0103, tier: critical, services: [billing]}
  - {id: cif-0104, tier: other, services: [reports]}
";

/// A client span of `service` that no span answers, to the peer `peer`.
fn call_out(service: &str, id: &str, peer: &str) -> SpanRow {
    SpanRow {
        span_id: format!("client-{id}"),
        parent_span_id: Some(format!("span-{service}")),
        span_kind: "Client".into(),
        span_attrs: vec![("peer.service".to_string(), peer.to_string())],
        ..plain_span(service, "demo")
    }
}

#[tokio::test]
async fn an_external_peer_counts_the_critical_functions_that_reach_it_through_calls() {
    let srv = spawn_with_register(CONCENTRATION_ORG_YAML).await;
    // checkout reaches the database through ledger.
    let ledger = SpanRow {
        parent_span_id: Some("span-checkout".into()),
        ..plain_span("ledger", "demo")
    };
    let mut rows: Vec<SpanRow> = ["orders", "checkout", "billing", "reports"]
        .into_iter()
        .map(|service| plain_span(service, "demo"))
        .collect();
    rows.extend([
        ledger,
        call_out("orders", "or-1", "payments-db"),
        call_out("ledger", "le-1", "payments-db"),
        call_out("billing", "bi-1", "payments-db"),
        call_out("reports", "re-1", "payments-db"),
        call_out("reports", "re-2", "cache"),
    ]);
    insert(&srv, rows).await;

    let (status, body) = get(&srv.base, "/api/starmap?range=24h").await;

    assert_eq!(status, 200, "{body}");
    let db = node(&body, "ext:payments-db").expect("external peer");
    assert_eq!(
        db["dora"],
        json!({
            "critical_functions": 3,
            "functions": ["ent:cif-0101", "ent:cif-0102", "ent:cif-0103"],
        }),
        "{db}"
    );
    let cache = node(&body, "ext:cache").expect("external peer");
    assert!(
        cache["dora"].is_null(),
        "only tier other reaches it: {cache}"
    );
    let nodes = body["nodes"].as_array().unwrap();
    for n in nodes.iter().filter(|n| n["kind"] != "ext") {
        assert!(n["dora"].is_null(), "{n}");
    }
}

// ---------------------------------------------------------------------------
// Possibly the same: two names that may be one thing, listed for a person
// to review. A pair changes nothing on the map.

/// The register names the database `payments-db` as a service of a
/// function, so the map has a declared service of that name.
const SAME_ORG_YAML: &str = "
legal_entities:
  - lei: 529900T8BM49AURSDO55
    name: Demo Firm
    profile: simplified
functions:
  - {id: cif-0201, tier: critical, services: [payments-db]}
";

/// A server span of `service` in demo that reports the Kubernetes
/// `namespace` and `deployment`.
fn deployed(service: &str, namespace: &str, deployment: &str) -> SpanRow {
    SpanRow {
        resource_attrs: vec![
            ("k8s.namespace.name".to_string(), namespace.to_string()),
            ("k8s.deployment.name".to_string(), deployment.to_string()),
        ],
        ..plain_span(service, "demo")
    }
}

#[tokio::test]
async fn two_names_of_one_thing_are_listed_as_possibly_the_same_and_stay_two_nodes() {
    let srv = spawn_with_register(SAME_ORG_YAML).await;
    insert(
        &srv,
        vec![
            deployed("checkout", "shop", "checkout"),
            deployed("checkout-svc", "shop", "checkout"),
            plain_span("api", "demo"),
            plain_span("api-gw", "demo"),
            call_out("checkout", "co-1", "payments-db"),
        ],
    )
    .await;
    let demo = add_scoped_token(&srv, "demo-only", "viewer", &["demo"]).await;
    let admin = add_scoped_token(&srv, "everything", "viewer", &[]).await;

    let (status, body) = get_auth(&srv.base, "/api/starmap?range=24h", &admin).await;

    assert_eq!(status, 200, "{body}");
    let checkout = json!({
        "a": "svc:checkout",
        "b": "svc:checkout-svc",
        "reasons": [
            {"signal": "k8s_deployment", "value": "shop/checkout", "shared": 1, "of": 1},
            {"signal": "name", "value": "checkout", "shared": null, "of": null},
        ],
    });
    let database = json!({
        "a": "ext:payments-db",
        "b": "svc:payments-db",
        "reasons": [
            {"signal": "peer_name", "value": "paymentsdb", "shared": null, "of": null},
        ],
    });
    assert_eq!(
        body["possibly_same"],
        json!({"pairs": [checkout, database], "truncated": false})
    );
    // A pair is a suggestion: both names stay on the map, and no edge
    // joins them.
    for id in [
        "svc:checkout",
        "svc:checkout-svc",
        "ext:payments-db",
        "svc:payments-db",
    ] {
        assert!(node(&body, id).is_some(), "{id}: {:?}", ids(&body));
    }
    assert!(edge(&body, "svc:checkout|calls|svc:checkout-svc").is_none());
    assert!(edge(&body, "svc:checkout-svc|calls|svc:checkout").is_none());

    // The declared service has no environment, so a caller confined to
    // demo sees neither it nor its pair.
    let (status, scoped) = get_auth(&srv.base, "/api/starmap?range=24h", &demo).await;
    assert_eq!(status, 200, "{scoped}");
    assert_eq!(
        scoped["possibly_same"],
        json!({"pairs": [checkout], "truncated": false})
    );
}

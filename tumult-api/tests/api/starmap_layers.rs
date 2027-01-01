//! How each service on the Star Map was seen. It is the answer of the table
//! of the coverage by layer, so the two never say two things of one service.

use serde_json::{json, Value};
use tumult_core::types::Layer;
use tumult_lake::SpanRow;

use crate::common::*;
use crate::layers::{cases, from, passed, row, said, send, store, DAY};
use crate::looks::{sent, write};

async fn map(srv: &TestServer, query: &str, token: Option<&str>) -> Value {
    let path = format!("/api/starmap{query}");
    let (status, body) = match token {
        Some(token) => get_auth(&srv.base, &path, token).await,
        None => get(&srv.base, &path).await,
    };
    assert_eq!(status, 200, "{body}");
    body
}

/// How the node `id` was seen.
fn seen<'a>(map: &'a Value, id: &str) -> &'a Value {
    let found = &map["layers"]["nodes"][id];
    assert!(found.is_object(), "no {id} in {}", map["layers"]);
    found
}

/// A server with a service for each row of the two rules, each tested in
/// staging.
async fn tested() -> TestServer {
    let srv = spawn_server().await;
    for case in cases() {
        store(&srv, case.target, Some("staging"), case.runs).await;
        for layer in case.sends {
            send(&srv, case.target, *layer).await;
        }
    }
    srv
}

#[tokio::test]
async fn the_map_says_of_a_service_what_the_table_says() {
    let srv = tested().await;
    let (_, table) = get(&srv.base, "/api/coverage/layers").await;

    // Also when the map shows a shorter time than the 30 days of the table,
    // or one environment.
    for query in ["?range=30d", "", "?range=7d&env=staging"] {
        let map = map(&srv, query, None).await;

        assert_eq!(map["layers"]["days"], table["days"]);
        // A run that was aborted puts no system on the map.
        for case in cases().iter().filter(|case| case.target != "aborted") {
            let id = format!("sys:staging/{}", case.target);
            assert_eq!(
                seen(&map, &id),
                row(&table, case.target, Some("staging")),
                "{id} {query}"
            );
        }
    }
}

#[tokio::test]
async fn only_a_node_that_is_a_service_says_how_it_was_seen() {
    let srv = tested().await;
    exec_write(&srv, |w| {
        write(w, now_ns() - NS, &sent("cart", Some("staging"), 0));
        write(w, now_ns() - NS, &sent("tumultd", Some("staging"), 0));
        w.insert_spans(&[SpanRow {
            ts_ns: now_ns() - NS,
            trace_id: "t-call".into(),
            span_id: "call".into(),
            span_kind: "Client".into(),
            service_name: "cart".into(),
            target_environment: Some("staging".into()),
            span_attrs: vec![("server.address".into(), "orders-db".into())],
            events: "[]".into(),
            ..SpanRow::default()
        }])
        .map_err(|e| e.to_string())
    })
    .await;

    let map = map(&srv, "", None).await;

    let (states, gaps) = said(seen(&map, "svc:cart"));
    assert_eq!(states, ["none", "recorded", "recorded"], "never tested");
    assert!(gaps.is_empty());
    // Its callers saw it. That stands with what they say, not here.
    assert_eq!(said(seen(&map, "ext:orders-db")).0, ["none"; 3]);
    let nodes = map["nodes"].as_array().unwrap();
    assert!(nodes.iter().any(|node| node["id"] == "svc:tumultd"));
    for node in nodes {
        let id = node["id"].as_str().unwrap();
        let is_service = ["system", "service", "ext"].contains(&node["kind"].as_str().unwrap());
        let is_tumult = ["svc:tumult", "svc:tumultd"].contains(&id);
        assert_eq!(
            map["layers"]["nodes"].get(id).is_some(),
            is_service && !is_tumult,
            "{id}"
        );
    }
}

/// A service that names no environment of its own shows how it was seen in
/// the environment of the map, or else where a run tested it.
#[tokio::test]
async fn a_service_without_an_environment_says_where_it_was_seen() {
    let srv = spawn_server().await;
    let declared = reqwest::Client::new()
        .post(format!("{}/api/topology", srv.base))
        .body(
            "[[service]]\nname = \"shop\"\ndepends_on = [\"orders\"]\n[[service]]\nname = \"orders\"",
        )
        .send()
        .await
        .unwrap();
    assert_eq!(declared.status().as_u16(), 200);
    for (environment, layer) in [("prod", Layer::Black), ("staging", Layer::Grey)] {
        let runs = vec![passed(from(&[layer]))];
        store(&srv, "orders", Some(environment), runs).await;
    }
    let (_, table) = get(&srv.base, "/api/coverage/layers").await;

    let whole = map(&srv, "", None).await;
    let staging = map(&srv, "?view=blast&focus=svc:orders&env=staging", None).await;

    let of = |environment| row(&table, "orders", Some(environment));
    assert_eq!(seen(&whole, "svc:orders"), of("prod"));
    assert_eq!(seen(&staging, "svc:orders"), of("staging"));
    let shop = seen(&whole, "svc:shop");
    assert_eq!(shop["environment"], Value::Null);
    assert_eq!(said(shop).0, ["none", "none", "none"]);
}

#[tokio::test]
async fn a_viewer_sees_on_the_map_only_what_his_environments_say() {
    let srv = spawn_server().await;
    for environment in ["prod", "staging"] {
        let runs = vec![passed(from(&[Layer::Grey]))];
        store(&srv, "orders", Some(environment), runs).await;
    }
    exec_write(&srv, |w| {
        write(w, now_ns() - DAY, &sent("orders", Some("prod"), 0));
        write(w, now_ns() - DAY, &sent("orders", None, 0));
        Ok(())
    })
    .await;
    let token = add_scoped_token(&srv, "sam", "viewer", &["staging"]).await;
    let every = add_scoped_token(&srv, "ann", "viewer", &[]).await;
    // The map of a person who sees everything is kept first.
    let all = map(&srv, "", Some(&every)).await;

    let own = map(&srv, "", Some(&token)).await;

    assert_eq!(
        said(seen(&all, "sys:staging/orders")).0,
        ["gap", "checked", "recorded"]
    );
    assert_eq!(
        said(seen(&own, "sys:staging/orders")).0,
        ["gap", "checked", "none"]
    );
    assert!(!own["layers"].to_string().contains("prod"), "{own}");
    let (_, table) = get_auth(&srv.base, "/api/coverage/layers", &token).await;
    assert_eq!(
        json!([seen(&own, "sys:staging/orders")]),
        table["targets"],
        "the table of the same person"
    );
}

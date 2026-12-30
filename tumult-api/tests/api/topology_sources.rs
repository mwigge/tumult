use crate::common::*;
use crate::starmap::node;
use serde_json::{json, Value};

// ---------------------------------------------------------------------------
// The declared topology by source: an import replaces what its own source
// declared, a node keeps what each source says of it, and the answers name
// the source and the time.

/// The file of the platform team: `shop` depends on `orders-db`.
const PLATFORM: &str = "[[service]]\nname = \"shop\"\ndepends_on = [\"orders-db\"]\n\
     owner = \"team-shop\"\ntier = \"service\"\n\n\
     [[service]]\nname = \"orders-db\"\nowner = \"team-data\"\n";

/// The file of the catalog: `shop` too, with another owner, and `mail`.
const CATALOG: &str = "[[service]]\nname = \"shop\"\ndepends_on = [\"orders-db\", \"mail\"]\n\
     owner = \"team-web\"\n\n\
     [[service]]\nname = \"orders-db\"\n\n[[service]]\nname = \"mail\"\n";

/// Send `body` to `path`, with a bearer token when one is given.
async fn send(
    method: reqwest::Method,
    srv: &TestServer,
    path: &str,
    token: Option<&str>,
    body: &str,
) -> (u16, Value) {
    let mut request = reqwest::Client::new()
        .request(method, format!("{}{path}", srv.base))
        .body(body.to_string());
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    let answer = request.send().await.unwrap();
    let status = answer.status().as_u16();
    let text = answer.text().await.unwrap();
    (
        status,
        serde_json::from_str(&text).unwrap_or(Value::String(text)),
    )
}

/// Import `body` as the source `source`, which must be taken.
async fn import(srv: &TestServer, source: &str, body: &str) -> Value {
    let path = format!("/api/topology?source={source}");
    let (status, answer) = send(reqwest::Method::POST, srv, &path, None, body).await;
    assert_eq!(status, 200, "{answer}");
    answer
}

async fn remove(srv: &TestServer, source: &str) -> (u16, Value) {
    let path = format!("/api/topology/sources/{source}");
    send(reqwest::Method::DELETE, srv, &path, None, "").await
}

async fn sources(srv: &TestServer) -> Value {
    let (status, body) = get(&srv.base, "/api/topology/sources").await;
    assert_eq!(status, 200, "{body}");
    body
}

async fn star_map(srv: &TestServer) -> Value {
    let (status, body) = get(&srv.base, "/api/starmap").await;
    assert_eq!(status, 200, "{body}");
    body
}

/// `value` with each time of an import taken out, once it is a time of now.
fn without_times(mut value: Value) -> Value {
    fn walk(value: &mut Value) {
        match value {
            Value::Object(map) => {
                if let Some(at) = map.remove("imported_at_ns") {
                    let age = now_ns() - at.as_i64().expect("the time of an import");
                    assert!((0..600 * NS).contains(&age), "{age} ns ago");
                }
                map.values_mut().for_each(walk);
            }
            Value::Array(items) => items.iter_mut().for_each(walk),
            _ => {}
        }
    }
    walk(&mut value);
    value
}

fn edge<'a>(map: &'a Value, id: &str) -> Option<&'a Value> {
    map["edges"]
        .as_array()
        .unwrap()
        .iter()
        .find(|edge| edge["id"] == id)
}

/// What the services of the answer say of `service`.
fn service<'a>(listed: &'a Value, service: &str) -> &'a Value {
    listed["services"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["service"] == service)
        .unwrap_or_else(|| panic!("no service {service} in {listed}"))
}

#[tokio::test]
async fn an_import_replaces_its_own_source_and_leaves_the_other_as_it_is() {
    let srv = spawn_server().await;
    let answer = import(&srv, "platform", PLATFORM).await;
    assert_eq!(answer["source"], "platform", "{answer}");
    import(&srv, "catalog", CATALOG).await;
    let of_catalog = |listed: &Value| {
        let rows = listed["sources"].as_array().unwrap();
        rows.iter().find(|row| row["source"] == "catalog").cloned()
    };
    let before = of_catalog(&sources(&srv).await).expect("the catalog");

    import(&srv, "platform", "[[service]]\nname = \"billing\"\n").await;

    let listed = sources(&srv).await;
    assert_eq!(of_catalog(&listed), Some(before), "{listed}");
    let map = star_map(&srv).await;
    for id in ["svc:billing", "svc:shop", "svc:orders-db", "svc:mail"] {
        assert!(node(&map, id).is_some(), "{id}: {map}");
    }
    assert!(edge(&map, "svc:shop|depends_on|svc:mail").is_some());
    assert_eq!(
        without_times(service(&listed, "shop")["declared_by"].clone()),
        json!([{"source": "catalog", "owner": "team-web", "tier": null}]),
        "{listed}"
    );
}

/// `file` counts first, then the others by name: whichever came last.
#[tokio::test]
async fn two_sources_that_differ_are_both_named_and_the_first_in_order_counts() {
    let srv = spawn_server().await;
    import(&srv, "file", PLATFORM).await;
    import(&srv, "catalog", CATALOG).await;

    let listed = without_times(sources(&srv).await);
    assert_eq!(
        listed["sources"],
        json!([
            {"source": "file", "services": 2, "dependencies": 1},
            {"source": "catalog", "services": 3, "dependencies": 2},
        ])
    );
    assert_eq!(
        *service(&listed, "shop"),
        json!({
            "service": "shop",
            "owner": "team-shop",
            "tier": "service",
            "sources_differ": true,
            "declared_by": [
                {"source": "file", "owner": "team-shop", "tier": "service"},
                {"source": "catalog", "owner": "team-web", "tier": null},
            ],
        })
    );
    assert_eq!(
        service(&listed, "orders-db")["sources_differ"],
        false,
        "a source that names no owner does not differ: {listed}"
    );
    assert_eq!(
        listed["dependencies"],
        json!([
            {"from": "shop", "to": "mail", "declared_by": [{"source": "catalog"}]},
            {"from": "shop", "to": "orders-db",
             "declared_by": [{"source": "file"}, {"source": "catalog"}]},
        ])
    );
}

#[tokio::test]
async fn the_star_map_says_who_declared_a_node_and_an_edge_and_when() {
    let srv = spawn_server().await;
    import(&srv, "file", PLATFORM).await;
    import(&srv, "catalog", CATALOG).await;

    let map = star_map(&srv).await;

    let shop = node(&map, "svc:shop").expect("shop");
    assert_eq!(
        without_times(shop["declared_by"].clone()),
        json!([
            {"source": "file", "owner": "team-shop", "tier": "service"},
            {"source": "catalog", "owner": "team-web", "tier": null},
        ])
    );
    assert_eq!(shop["flags"], json!(["sources_differ"]), "{shop}");
    assert_eq!(node(&map, "svc:orders-db").unwrap()["flags"], json!([]));
    let to_db = edge(&map, "svc:shop|depends_on|svc:orders-db").expect("the edge");
    assert_eq!(to_db["source"], "declared", "{to_db}");
    assert_eq!(
        without_times(to_db["declared_by"].clone()),
        json!([{"source": "file"}, {"source": "catalog"}])
    );
}

#[tokio::test]
async fn a_node_stays_while_one_source_still_declares_it() {
    let srv = spawn_server().await;
    import(&srv, "platform", PLATFORM).await;
    import(&srv, "catalog", CATALOG).await;
    star_map(&srv).await;

    let (status, body) = remove(&srv, "platform").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        body,
        json!({"source": "platform", "services": 2, "dependencies": 1})
    );
    let map = star_map(&srv).await;
    let shop = node(&map, "svc:shop").expect("the catalog still declares shop");
    assert_eq!(
        without_times(shop["declared_by"].clone()),
        json!([{"source": "catalog", "owner": "team-web", "tier": null}])
    );
    assert_eq!(shop["flags"], json!([]));

    let (status, body) = remove(&srv, "catalog").await;
    assert_eq!(status, 200, "{body}");
    let map = star_map(&srv).await;
    assert!(node(&map, "svc:shop").is_none(), "{map}");
    assert_eq!(
        sources(&srv).await,
        json!({"sources": [], "services": [], "dependencies": []})
    );
}

#[tokio::test]
async fn an_import_that_names_no_source_is_the_source_file() {
    let srv = spawn_server().await;
    let (status, body) = send(reqwest::Method::POST, &srv, "/api/topology", None, PLATFORM).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["source"], "file", "{body}");
    assert_eq!(sources(&srv).await["sources"][0]["source"], "file");
}

#[tokio::test]
async fn a_name_that_is_no_source_is_refused_and_changes_nothing() {
    let srv = spawn_server().await;
    import(&srv, "file", PLATFORM).await;
    let before = sources(&srv).await;

    for name in ["Team", "a%20b", "-a", "", "%3Cb%3E", &"a".repeat(64)] {
        let path = format!("/api/topology?source={name}");
        let (status, body) = send(reqwest::Method::POST, &srv, &path, None, CATALOG).await;
        assert_eq!(status, 400, "{name}: {body}");
        let error = body["error"].as_str().unwrap();
        assert!(error.contains("lower-case letters"), "{error}");
    }
    let (status, body) = remove(&srv, "nobody").await;
    assert_eq!(status, 404, "{body}");
    assert_eq!(
        body["error"],
        "no source named nobody declares anything. The sources are: file"
    );
    let (status, _) = remove(&srv, "No%20body").await;
    assert_eq!(status, 400);
    assert_eq!(sources(&srv).await, before);
}

/// A declared service belongs to every environment, so a principal of some
/// environments may neither read the list nor take a source away.
#[tokio::test]
async fn who_may_read_the_sources_and_who_may_take_one_away() {
    let srv = spawn_server().await;
    import(&srv, "platform", PLATFORM).await;
    let viewer = add_scoped_token(&srv, "vicky", "viewer", &[]).await;
    let approver = add_scoped_token(&srv, "anna", "approver", &[]).await;
    let scoped = add_scoped_token(&srv, "sam", "admin", &["demo"]).await;
    let admin = add_scoped_token(&srv, "root", "admin", &[]).await;
    let path = "/api/topology/sources/platform";
    let delete = |token: String| {
        let srv = &srv;
        async move { send(reqwest::Method::DELETE, srv, path, Some(&token), "").await }
    };

    let (status, body) = get_auth(&srv.base, "/api/topology/sources", &viewer).await;
    assert_eq!(status, 200, "{body}");
    let (status, body) = get_auth(&srv.base, "/api/topology/sources", &scoped).await;
    assert_eq!(status, 403, "{body}");
    for token in [&viewer, &approver, &scoped] {
        let (status, body) = delete(token.clone()).await;
        assert_eq!(status, 403, "{body}");
    }
    let (status, body) = delete(admin).await;
    assert_eq!(status, 200, "{body}");
}

/// A suggestion holds what one source declares, so an import of it does not
/// copy the services of the others into that source.
#[tokio::test]
async fn a_suggestion_keeps_one_source_and_leaves_out_what_another_declares() {
    let srv = spawn_server().await;
    import(&srv, "file", PLATFORM).await;
    import(&srv, "catalog", CATALOG).await;
    let read = |path: &'static str| {
        let base = srv.base.clone();
        async move { get_with(&base, path, &[]).await }
    };

    let (status, _, text) = read("/api/topology/suggest").await;
    assert_eq!(status, 200, "{text}");
    let doc = tumult_graph::parse_topology(&text).expect("the suggestion parses");
    let names: Vec<&str> = doc.services.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["orders-db", "shop"], "{text}");

    let (status, _, text) = read("/api/topology/suggest?source=catalog").await;
    assert_eq!(status, 200, "{text}");
    let doc = tumult_graph::parse_topology(&text).expect("the suggestion parses");
    assert_eq!(doc.services.len(), 3, "{text}");
    assert!(
        text.contains("`tumult topology import --source catalog`"),
        "{text}"
    );
    let (status, _, text) = read("/api/topology/suggest?source=No").await;
    assert_eq!(status, 400, "{text}");
}

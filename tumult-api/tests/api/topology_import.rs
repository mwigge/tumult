use crate::common::*;
use crate::starmap::node;
use serde_json::{json, Value};

// ---------------------------------------------------------------------------
// POST /api/topology: a topology TOML checked with the parser of
// `tumult topology import`, stored through the daemon's writer, and on the
// Star Map at once.

const TOPOLOGY: &str = "/api/topology";

const SHOP: &str = "\
[[service]]
name = \"shop\"
depends_on = [\"orders-db\"]
tier = \"service\"

[[service]]
name = \"orders-db\"
tier = \"data\"
";

/// POST `body` to `/api/topology`, with a bearer token when one is given.
async fn post_topology(base: &str, token: Option<&str>, body: &'static str) -> (u16, Value) {
    let mut request = reqwest::Client::new()
        .post(format!("{base}{TOPOLOGY}"))
        .header("content-type", "application/toml")
        .body(body);
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    let resp = request.send().await.unwrap();
    let status = resp.status().as_u16();
    let text = resp.text().await.unwrap();
    (
        status,
        serde_json::from_str(&text).unwrap_or(Value::String(text)),
    )
}

fn depends_on<'a>(map: &'a Value, from: &str, to: &str) -> Option<&'a Value> {
    let id = format!("{from}|depends_on|{to}");
    map["edges"]
        .as_array()
        .and_then(|edges| edges.iter().find(|edge| edge["id"] == id.as_str()))
}

/// The map built before the import is not served: the declared services
/// and their edge show on the next request.
#[tokio::test]
async fn a_posted_topology_is_on_the_star_map_at_once() {
    let srv = spawn_server().await;
    let (status, before) = get(&srv.base, "/api/starmap").await;
    assert_eq!(status, 200, "{before}");
    assert!(node(&before, "svc:shop").is_none());

    let (status, body) = post_topology(&srv.base, None, SHOP).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        body,
        json!({
            "source": "file",
            "services": 2,
            "dependencies": 1,
            "service_ids": ["svc:orders-db", "svc:shop"],
        })
    );

    let (status, map) = get(&srv.base, "/api/starmap").await;
    assert_eq!(status, 200, "{map}");
    let shop = node(&map, "svc:shop").expect("declared service");
    assert_eq!(shop["declared"], true);
    let edge = depends_on(&map, "svc:shop", "svc:orders-db").expect("declared edge");
    assert_eq!(edge["source"], "declared");
}

/// An import replaces what its source declared, as the command does.
#[tokio::test]
async fn a_second_topology_takes_the_place_of_the_first() {
    let srv = spawn_server().await;
    let (status, body) = post_topology(&srv.base, None, SHOP).await;
    assert_eq!(status, 200, "{body}");
    let next = "[[service]]\nname = \"shop\"\n";
    let (status, body) = post_topology(&srv.base, None, next).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["dependencies"], 0);

    let (_, map) = get(&srv.base, "/api/starmap").await;
    assert!(node(&map, "svc:shop").is_some());
    assert!(
        node(&map, "svc:orders-db").is_none(),
        "left out, so taken back"
    );
    assert!(depends_on(&map, "svc:shop", "svc:orders-db").is_none());
}

#[tokio::test]
async fn a_topology_the_parser_refuses_changes_nothing() {
    let srv = spawn_server().await;
    let (status, body) = post_topology(&srv.base, None, SHOP).await;
    assert_eq!(status, 200, "{body}");

    let unknown = "[[service]]\nname = \"shop\"\ndepends_on = [\"nowhere\"]\n";
    for refused in [unknown, "not toml at all [", ""] {
        let (status, body) = post_topology(&srv.base, None, refused).await;
        assert_eq!(status, 400, "{body}");
        assert!(body["error"].is_string(), "{body}");
    }

    let (_, map) = get(&srv.base, "/api/starmap").await;
    assert!(depends_on(&map, "svc:shop", "svc:orders-db").is_some());
}

/// The words of the parser, which `tumult topology import` and the tool
/// `tumult_topology_import` say too.
#[tokio::test]
async fn a_topology_too_large_or_not_text_is_refused_in_the_words_of_the_parser() {
    let srv = spawn_server().await;
    let send = |body: Vec<u8>| async {
        let resp = reqwest::Client::new()
            .post(format!("{}{TOPOLOGY}", srv.base))
            .body(body)
            .send()
            .await
            .unwrap();
        let status = resp.status().as_u16();
        (status, resp.json::<Value>().await.unwrap())
    };

    let mut largest = SHOP.as_bytes().to_vec();
    largest.push(b'#');
    largest.resize(2_097_152, b'x');
    let (status, body) = send(largest.clone()).await;
    assert_eq!(status, 200, "{body}");

    largest.push(b'x');
    let (status, body) = send(largest).await;
    assert_eq!(status, 413, "{body}");
    assert_eq!(
        body["error"],
        "the topology file is larger than 2 MiB (2097152 bytes)"
    );
    let (status, body) = send(vec![0xff, 0xfe]).await;
    assert_eq!(status, 400, "{body}");
    assert_eq!(body["error"], "the topology file is not UTF-8");
}

/// A service may call itself, and two may call each other: real systems
/// do. The same file twice changes nothing.
#[tokio::test]
async fn a_circle_in_the_topology_is_drawn_once_however_often_it_is_sent() {
    const CIRCLE: &str = "[[service]]\nname = \"a\"\ndepends_on = [\"a\", \"b\", \"b\"]\n\
                          [[service]]\nname = \"b\"\ndepends_on = [\"a\"]\n";
    let srv = spawn_server().await;
    let mut drawn = Vec::new();
    for _ in 0..2 {
        let (status, body) = post_topology(&srv.base, None, CIRCLE).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(body["dependencies"], 3, "{body}");
        let (status, map) = get(&srv.base, "/api/starmap").await;
        assert_eq!(status, 200, "{map}");
        drawn.push(
            map["edges"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|edge| edge["rel"] == "depends_on")
                .map(|edge| edge["id"].clone())
                .collect::<Vec<_>>(),
        );
    }
    assert_eq!(drawn[0], drawn[1]);
    assert!(depends_on(&get(&srv.base, "/api/starmap").await.1, "svc:b", "svc:a").is_some());
}

/// The log says who replaced the topology.
#[tokio::test]
async fn an_import_is_logged_with_the_name_of_the_admin() {
    let capture = tumult_otel::logging::testing::LogCapture::start(tracing::Level::INFO);
    let srv = spawn_server().await;
    let admin = add_scoped_token(&srv, "root", "admin", &[]).await;

    let (status, body) = post_topology(&srv.base, Some(&admin), SHOP).await;
    assert_eq!(status, 200, "{body}");

    let logs = capture.snapshot();
    let imported = logs.named("topology.imported");
    assert_eq!(imported.len(), 1, "{}", logs.raw);
    assert_eq!(imported[0]["user.name"], "root");
    assert_eq!(imported[0]["resilience.topology.services"], 2);
    assert_eq!(imported[0]["resilience.topology.source"], "file");
}

#[tokio::test]
async fn only_an_unscoped_admin_may_replace_the_declared_topology() {
    let srv = spawn_server().await;
    let viewer = add_scoped_token(&srv, "vicky", "viewer", &[]).await;
    let operator = add_scoped_token(&srv, "olga", "operator", &[]).await;
    let scoped_admin = add_scoped_token(&srv, "sam", "admin", &["demo"]).await;
    let admin = add_scoped_token(&srv, "root", "admin", &[]).await;

    for token in [&viewer, &operator, &scoped_admin] {
        let (status, body) = post_topology(&srv.base, Some(token), SHOP).await;
        assert_eq!(status, 403, "{body}");
    }
    let (_, map) = get_auth(&srv.base, "/api/starmap", &admin).await;
    assert!(node(&map, "svc:shop").is_none(), "nothing was declared");

    let (status, body) = post_topology(&srv.base, Some(&admin), SHOP).await;
    assert_eq!(status, 200, "{body}");
}

/// The file the seed of the web UI demo sends is one the daemon takes,
/// and every service of it is on the map, also the two with no
/// dependency.
#[tokio::test]
async fn the_topology_of_the_demos_is_taken_and_drawn_whole() {
    const DEMO: &str = include_str!("../../../demo/kronika/topology.toml");
    let srv = spawn_server().await;
    let (status, body) = post_topology(&srv.base, None, DEMO).await;
    assert_eq!(status, 200, "{body}");
    let ids: Vec<&str> = body["service_ids"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(ids.len(), 18, "{body}");

    let (_, map) = get(&srv.base, "/api/starmap").await;
    for id in &ids {
        assert!(node(&map, id).is_some(), "{id} is not on the map");
    }
    let declared = map["edges"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|edge| edge["rel"] == "depends_on")
        .count();
    assert_eq!(declared, body["dependencies"].as_u64().unwrap() as usize);
    assert!(depends_on(&map, "svc:demo-app", "svc:demo-postgres").is_some());
}

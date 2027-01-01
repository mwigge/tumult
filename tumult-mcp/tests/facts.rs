//! The facts an agent reads: the analyst tools and the resources, over the
//! real server. One lake holds the same story in two environments. It is
//! read through a real daemon API, with the token of the caller, and from
//! the file, and both give the same answer.

mod support;

use serde_json::{json, Value};

use support::daemon::Daemon;
use support::facts_lake::{self, broken, campaign, held, old, HOSTILE_CLEANED, PLACES};
use support::{is_error, text, HttpServer, Server, Setup};

/// No limit on the number of requests: a test here sends many.
const NO_RATE_LIMIT: (&str, &str) = ("TUMULT_MCP_RATE_LIMIT_RPS", "0");

/// The lake of [`facts_lake`], with a daemon over it and a copy of it as the
/// local lake of the setup.
struct Story {
    setup: Setup,
    daemon: Daemon,
    gamedays: [String; 2],
}

impl Story {
    fn new() -> Self {
        let setup = Setup::new();
        let lake = setup.outside.join("daemon.duckdb");
        let gamedays = facts_lake::make(&lake);
        std::fs::copy(&lake, &setup.lake).expect("copy the lake");
        Self {
            daemon: Daemon::start(&setup.outside),
            setup,
            gamedays,
        }
    }

    /// A server over HTTP that asks the daemon.
    fn beside_the_daemon(&self) -> HttpServer {
        self.setup
            .http_server(&[NO_RATE_LIMIT, ("TUMULT_DAEMON_URL", &self.daemon.url)])
    }

    /// A server over stdio that reads the local lake.
    fn on_the_lake(&self) -> Server {
        self.setup.server_with(&[NO_RATE_LIMIT])
    }
}

/// Each analyst tool with arguments for the environment `place`.
fn calls(place: &str) -> Vec<(&'static str, Value)> {
    vec![
        ("tumult_risks", json!({})),
        ("tumult_due", json!({})),
        ("tumult_run_findings", json!({})),
        ("tumult_run_findings", json!({ "run_id": broken(place) })),
        (
            "tumult_compare_runs",
            json!({ "before": held(place), "after": broken(place) }),
        ),
        ("tumult_evidence", json!({ "article": "25" })),
        ("tumult_suggest_experiments", json!({ "limit": 50 })),
        (
            "tumult_draft_text",
            json!({ "kind": "evidence", "article": "25" }),
        ),
    ]
}

/// Each analyst tool whose answer names the environment `place` alone.
fn calls_of_one(place: &str) -> Vec<(&'static str, Value)> {
    vec![
        ("tumult_backlog", json!({ "environment": place })),
        (
            "tumult_draft_text",
            json!({ "kind": "dr_test", "target": format!("db-{place}") }),
        ),
        (
            "tumult_draft_text",
            json!({ "kind": "evidence", "article": "25", "environment": place }),
        ),
        (
            "tumult_suggest_experiments",
            json!({ "environment": place }),
        ),
    ]
}

/// The address of each fact of `place`, and the ones of every place.
fn addresses(place: &str, gameday: &str, risk: &str) -> Vec<String> {
    vec![
        "tumult://dr-due".into(),
        "tumult://gameday-board".into(),
        format!("tumult://gameday-scoreboard/{gameday}"),
        format!("tumult://run/{}", broken(place)),
        format!("tumult://risk/{risk}"),
        format!("tumult://starmap/svc%3Adb-{place}"),
        "tumult://fault-catalog".into(),
        "tumult://fault-catalog/tumult-process".into(),
        "tumult://tool-policy".into(),
    ]
}

/// `answer` without the time it was read at, which is another each time.
fn timeless(mut answer: Value) -> Value {
    fn strip(value: &mut Value) {
        match value {
            Value::Object(fields) => {
                fields.retain(|name, _| name != "as_of_ns");
                fields.values_mut().for_each(strip);
            }
            Value::Array(items) => items.iter_mut().for_each(strip),
            _ => {}
        }
    }
    strip(&mut answer);
    answer
}

/// The structured content of a tool result that is no error, which is also
/// its text.
fn facts_of(result: &Value) -> Value {
    assert!(!is_error(result), "{result}");
    let answer = result["structuredContent"].clone();
    let said: Value = serde_json::from_str(&text(result)).expect("the text is the same JSON");
    assert_eq!(said, answer);
    answer
}

/// The JSON of a resource that was read.
fn read_of(answer: &Value) -> Value {
    let contents = &answer["result"]["contents"][0];
    assert_eq!(contents["mimeType"], "application/json", "{answer}");
    serde_json::from_str(contents["text"].as_str().expect("a text")).expect("JSON")
}

/// The first risk about the target of `place` in `answer`.
fn a_risk_of(answer: &Value, place: &str) -> String {
    answer["facts"]["risks"]
        .as_array()
        .expect("the risks")
        .iter()
        .find(|risk| risk["target"] == format!("db-{place}"))
        .and_then(|risk| risk["id"].as_str())
        .unwrap_or_else(|| panic!("no risk of {place}: {answer}"))
        .to_string()
}

#[test]
fn the_daemon_and_the_lake_give_the_same_answer_to_every_tool_and_resource() {
    let story = Story::new();
    let http = story.beside_the_daemon();
    let session = http.session(Some(&story.daemon.viewer));
    let mut stdio = story.on_the_lake();

    for (tool, arguments) in calls("prod").into_iter().chain(calls_of_one("prod")) {
        let asked = facts_of(&session.call(tool, &arguments));
        let local = facts_of(&stdio.call(tool, arguments.clone()));
        assert_eq!(timeless(asked), timeless(local), "{tool} {arguments}");
    }
    let risk = a_risk_of(&facts_of(&session.call("tumult_risks", &json!({}))), "prod");
    for uri in addresses("prod", &story.gamedays[0], &risk) {
        let params = json!({ "uri": uri });
        let asked = read_of(&session.request("resources/read", &params));
        let local = read_of(&stdio.request("resources/read", params));
        assert!(!asked["facts"].is_null(), "{uri}");
        assert_eq!(timeless(asked), timeless(local), "{uri}");
    }
}

/// The answer of the API of the daemon to `path`, as its viewer gets it.
fn api(story: &Story, path: &str) -> Value {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    runtime.block_on(async {
        reqwest::Client::new()
            .get(format!("{}{path}", story.daemon.url))
            .bearer_auth(&story.daemon.viewer)
            .send()
            .await
            .expect("the API answers")
            .json()
            .await
            .expect("JSON")
    })
}

/// `value` as JSON with the keys of each object in order and no spaces.
fn canonical(value: &Value) -> String {
    match value {
        Value::Object(fields) => {
            let mut fields: Vec<_> = fields.iter().collect();
            fields.sort_by_key(|(name, _)| *name);
            let fields: Vec<_> = fields
                .iter()
                .map(|(name, value)| format!("{}:{}", json!(name), canonical(value)))
                .collect();
            format!("{{{}}}", fields.join(","))
        }
        Value::Array(items) => {
            let items: Vec<_> = items.iter().map(canonical).collect();
            format!("[{}]", items.join(","))
        }
        other => other.to_string(),
    }
}

/// The digest of `stored`, a run as the API gives it, made as the guide says.
fn digest_by_hand(stored: &Value) -> String {
    let experiment = &stored["experiment"];
    let digested = json!({
        "evidence": stored["evidence"],
        "experiment": {
            "id": experiment["id"],
            "name": experiment["name"],
            "status": experiment["status"],
            "target_system": experiment["target_system"],
            "target_technology": experiment["target_technology"],
            "target_environment": experiment["target_environment"],
        },
    });
    tumult_auth::sha256_hex(&canonical(&digested))
}

/// A person can make the digest of a run again, as the guide says.
#[test]
fn the_facts_digest_of_a_run_is_that_of_its_evidence_in_the_api() {
    let story = Story::new();
    let mut server = story.on_the_lake();
    let told = facts_of(&server.call("tumult_evidence", json!({ "article": "25" })));
    let runs = told["facts"]["runs"].as_array().expect("the runs");
    assert!(runs.len() >= 4, "{told}");
    for run in runs {
        let id = run["run_id"].as_str().expect("an id");
        let stored = api(&story, &format!("/api/experiments/{id}"));
        assert_eq!(run["facts_sha256"], digest_by_hand(&stored), "{id}");
    }
}

#[test]
fn the_risks_are_those_of_the_api() {
    let story = Story::new();
    let http = story.beside_the_daemon();
    let told = facts_of(
        &http
            .session(Some(&story.daemon.viewer))
            .call("tumult_risks", &json!({ "limit": 100 })),
    );

    let of_the_api = api(&story, "/api/risks");

    assert!(of_the_api["risks"].as_array().is_some_and(|r| r.len() > 4));
    // The one difference: the title from outside is cleaned.
    let of_the_api: Value =
        serde_json::from_str(&of_the_api.to_string().replace("\u{202E}\\n", " ")).expect("JSON");
    assert_eq!(told["cut"], json!([]));
    assert_eq!(timeless(told["facts"].clone()), timeless(of_the_api));
}

#[test]
fn each_answer_tells_what_a_person_asks() {
    let story = Story::new();
    let mut server = story.on_the_lake();

    let due = facts_of(&server.call("tumult_due", json!({ "environment": "prod" })));
    assert_eq!(due["facts"]["dr_tests"][0]["system"], "db-prod", "{due}");
    assert_eq!(due["facts"]["dr_tests"][0]["state"], "overdue", "{due}");
    assert_eq!(due["cut"], json!([]), "every SLO was read: {due}");
    let slos = due["facts"]["slo_tests"].as_array().expect("the SLOs");
    let late: Vec<_> = slos
        .iter()
        .map(|slo| ["id", "state", "age_days"].map(|key| slo[key].clone()))
        .collect();
    assert_eq!(
        late,
        [
            [json!("slo-prod-old"), json!("stale"), json!(40)],
            [
                json!("slo-prod-untested"),
                json!("never_tested"),
                Value::Null
            ],
        ],
        "an SLO with a new test is not late, and a draft is none: {due}"
    );
    let rules: Vec<_> = due["facts"]["evidence"]
        .as_array()
        .expect("the evidence")
        .iter()
        .map(|risk| risk["rule"].as_str().unwrap())
        .collect();
    assert!(rules.contains(&"stale_evidence"), "{due}");
    assert!(!rules.contains(&"objective_breached"), "{due}");
    let links = due["links"].as_array().expect("the links");
    for link in [
        "tumult://dr-due".to_string(),
        "tumult://run/dr-prod".to_string(),
        format!("tumult://run/{}", old("prod")),
    ] {
        assert!(links.contains(&json!(link)), "{link}: {due}");
    }
    assert!(!due.to_string().contains("staging"), "{due}");

    let run = facts_of(&server.call("tumult_run_findings", json!({ "run_id": broken("prod") })));
    let facts = &run["facts"];
    assert_eq!(facts["run"]["status"], "deviated", "{run}");
    assert_eq!(facts["objectives"][0]["state"], "breached", "{run}");
    assert_eq!(facts["slo_costs"][0]["bad_events"], 25, "{run}");
    assert_eq!(
        facts["steps_not_succeeded"][0]["error"],
        "db-prod refused the connection"
    );

    let failed = json!({ "outcome": "deviated", "environment": "staging" });
    let list = facts_of(&server.call("tumult_run_findings", failed));
    assert_eq!(
        list["facts"]["runs"].as_array().map(Vec::len),
        Some(1),
        "{list}"
    );
    assert_eq!(
        list["links"],
        json!([format!("tumult://run/{}", broken("staging"))])
    );

    let runs = json!({ "before": held("prod"), "after": broken("prod") });
    let compared = facts_of(&server.call("tumult_compare_runs", runs));
    let changed: Vec<&str> = compared["facts"]["changes"]
        .as_array()
        .expect("the changes")
        .iter()
        .filter_map(|change| change["what"].as_str())
        .collect();
    assert_eq!(
        changed,
        [
            "run.status",
            "objective errors.state",
            "objective errors.observed",
            "slo slo-prod.bad_events",
            "slo slo-prod.budget_burned",
            "step method/action-1.status"
        ]
    );
    assert_eq!(compared["facts"]["same_experiment"], true);

    let evidence = facts_of(&server.call("tumult_evidence", json!({ "article": "25" })));
    let facts = &evidence["facts"];
    assert_eq!(evidence["cut"], json!([]), "every run was read");
    let first = &facts["runs"][0];
    assert!(
        first["facts_sha256"]
            .as_str()
            .is_some_and(|h| h.len() == 64),
        "{evidence}"
    );
    assert!(first["counts_for"]
        .as_array()
        .is_some_and(|rows| !rows.is_empty()));
    assert!(facts["journal_sha256"]
        .as_str()
        .is_some_and(|why| why.contains("not kept")));

    let backup = facts_of(&server.call("tumult_evidence", json!({ "article": "12" })));
    let missing = &backup["facts"]["missing"][0];
    assert_eq!(missing["function"], "cif-orders", "{backup}");
    assert!(
        missing["cite"].is_string() && missing["status"].is_string(),
        "{backup}"
    );

    for (tool, arguments, said) in [
        (
            "tumult_run_findings",
            json!({ "run_id": "x".repeat(150) }),
            "experiment id too long",
        ),
        (
            "tumult_run_findings",
            json!({ "run_id": "no-such-run" }),
            "no run with this id",
        ),
        ("tumult_evidence", json!({ "article": "999" }), "999"),
        (
            "tumult_run_findings",
            json!({ "outcome": "odd" }),
            "invalid outcome",
        ),
        (
            "tumult_run_findings",
            json!({ "run_id": "x", "target": "db" }),
            "run_id names one run",
        ),
        (
            "tumult_risks",
            json!({ "limit": 0 }),
            "it must be from 1 to 100",
        ),
        (
            "tumult_risks",
            json!({ "limit": 101 }),
            "it must be from 1 to 100",
        ),
    ] {
        let refused = server.call(tool, arguments);
        assert!(
            is_error(&refused) && text(&refused).contains(said),
            "{refused}"
        );
    }
    let one = facts_of(&server.call("tumult_risks", json!({ "limit": 1 })));
    assert_eq!(one["facts"]["risks"].as_array().map(Vec::len), Some(1));
    assert!(one["cut"][0]
        .as_str()
        .is_some_and(|c| c.starts_with("risks: the first 1 of ")));
}

#[test]
fn the_resources_open_what_the_links_name() {
    let story = Story::new();
    let mut server = story.on_the_lake();
    let mut read = |uri: &str| read_of(&server.request("resources/read", json!({ "uri": uri })));

    let node = read("tumult://starmap/svc%3Adb-prod");
    assert_eq!(node["facts"]["node"]["id"], "svc:db-prod", "{node}");
    assert!(
        node["links"]
            .as_array()
            .is_some_and(|links| links.contains(&json!("tumult://starmap/svc%3Ashop-prod"))),
        "{node}"
    );
    assert_eq!(node["cut"], json!([]), "nothing was folded away");
    let near = node["facts"]["near"].as_array().expect("the nodes near it");
    assert!(near.contains(
        &json!({ "id": "svc:shop-prod", "kind": "service", "label": "shop-prod", "env": "prod" })
    ));
    assert!(
        near.iter().all(|other| other["id"] != "svc:db-prod"),
        "{node}"
    );
    let edges = node["facts"]["edges"].as_array().expect("the edges");
    assert!(
        edges
            .iter()
            .any(|edge| edge["from"] == "svc:shop-prod" && edge["rel"] == "calls")
            && edges
                .iter()
                .all(|edge| edge["from"] == "svc:db-prod" || edge["to"] == "svc:db-prod"),
        "{node}"
    );
    let board = read("tumult://gameday-board");
    assert!(
        board["links"]
            .as_array()
            .is_some_and(|links| links.contains(&json!(format!(
                "tumult://gameday-scoreboard/{}",
                story.gamedays[0]
            )))),
        "{board}"
    );
    let day = read(&format!(
        "tumult://gameday-scoreboard/{}",
        story.gamedays[0]
    ));
    assert_eq!(
        day["facts"]["campaigns"][0]["run_id"],
        campaign("prod"),
        "{day}"
    );
    let due = read("tumult://dr-due");
    assert_eq!(due["facts"]["states"]["overdue"], 2, "{due}");
    assert_eq!(
        due["facts"]["dr_tests"].as_array().map(Vec::len),
        Some(2),
        "{due}"
    );

    let catalog = read("tumult://fault-catalog");
    let plugin = "tumult://fault-catalog/tumult-process";
    assert!(
        catalog["links"]
            .as_array()
            .is_some_and(|l| l.contains(&json!(plugin))),
        "{catalog}"
    );
    assert_eq!(catalog["cut"], json!([]), "the short catalog fits");
    let process = catalog["facts"]["domains"]
        .as_array()
        .and_then(|domains| domains.iter().find(|domain| domain["domain"] == "process"))
        .unwrap_or_else(|| panic!("no process domain: {catalog}"));
    let holds = |list: &str, name: &str| {
        let list = process[list].as_array().expect("a list of names");
        list.contains(&json!(format!("tumult-process::{name}")))
    };
    assert!(holds("faults", "kill-process") && !holds("probes", "kill-process"));
    assert!(holds("probes", "process-exists") && !holds("faults", "process-exists"));
    let own = read(plugin);
    let functions = own["facts"]["functions"].as_array().expect("functions");
    assert_eq!(functions.len(), 5, "{own}");
    assert!(
        functions.iter().all(|f| f["plugin"] == "tumult-process"),
        "{own}"
    );

    let policy = read("tumult://tool-policy");
    let entries = policy["facts"]["needs_an_entry"]
        .as_array()
        .expect("entries");
    let entry = |name: &str| entries.iter().find(|entry| entry["function"] == name);
    let kill = entry("tumult-process::kill-process").expect("it needs an entry");
    assert!(
        kill["why"]
            .as_str()
            .is_some_and(|why| why.contains("needs an operator entry")),
        "{kill}"
    );
    assert!(entry("tumult-hold::hold").is_none(), "{policy}");
    assert!(
        policy["facts"]["plugins"]
            .as_array()
            .is_some_and(|plugins| plugins
                .contains(&json!({ "name": "tumult-process", "origin": "bundled" }))),
        "{policy}"
    );

    for link in catalog["links"].as_array().unwrap() {
        let faults = read(link.as_str().unwrap());
        assert_eq!(faults["cut"], json!([]), "{link}: a plugin fits");
        assert!(faults["facts"]["functions"][0]["args"].is_array(), "{link}");
    }

    for uri in [
        "tumult://risk/r_none",
        "tumult://run/none",
        "tumult://starmap/none",
        "tumult://gameday-scoreboard/none",
        "tumult://fault-catalog/none",
        "tumult://run/..",
    ] {
        let refused = server.request("resources/read", json!({ "uri": uri }));
        assert_eq!(refused["error"]["code"], -32602, "{uri}: {refused}");
    }
}

/// Whether `answer` names `place`, or a thing of it such as `db-<place>`.
fn names(answer: &Value, place: &str) -> bool {
    let said = answer.to_string();
    said.contains(&format!("-{place}")) || said.contains(&format!("\"{place}\""))
}

#[test]
fn a_user_of_one_environment_sees_nothing_of_the_other() {
    let story = Story::new();
    let http = story.beside_the_daemon();
    let everywhere = http.session(Some(&story.daemon.viewer));
    let staging = http.session(Some(&story.daemon.of_staging));

    for (tool, arguments) in calls("staging") {
        let own = facts_of(&staging.call(tool, &arguments));
        assert!(names(&own, "staging"), "{tool} {arguments}: {own}");
        assert!(!names(&own, "prod"), "{tool} {arguments}: {own}");
        // The article names each run it rests on, of every environment.
        if arguments.get("run_id").is_none() && arguments.get("before").is_none() {
            let all = facts_of(&everywhere.call(tool, &arguments));
            assert!(
                PLACES.iter().all(|place| names(&all, place)),
                "{tool}: {all}"
            );
        }
    }
    for (tool, arguments) in calls_of_one("staging") {
        let own = facts_of(&staging.call(tool, &arguments));
        assert!(!names(&own, "prod"), "{tool} {arguments}: {own}");
    }
    for (tool, arguments) in [
        ("tumult_run_findings", json!({ "run_id": broken("prod") })),
        ("tumult_backlog", json!({ "environment": "prod" })),
        (
            "tumult_suggest_experiments",
            json!({ "environment": "prod" }),
        ),
        (
            "tumult_draft_text",
            json!({ "kind": "dr_test", "target": "db-prod" }),
        ),
        (
            "tumult_compare_runs",
            json!({ "before": broken("staging"), "after": broken("prod") }),
        ),
        ("tumult_risks", json!({ "environment": "prod" })),
        ("tumult_due", json!({ "environment": "prod" })),
        (
            "tumult_evidence",
            json!({ "article": "25", "environment": "prod" }),
        ),
    ] {
        let refused = staging.call(tool, &arguments);
        assert!(is_error(&refused), "{tool}: {refused}");
        assert!(!text(&refused).contains("-prod"), "{tool}: {refused}");
    }

    let risks = facts_of(&everywhere.call("tumult_risks", &json!({ "limit": 100 })));
    let own = addresses("staging", &story.gamedays[1], &a_risk_of(&risks, "staging"));
    for uri in own {
        let read = read_of(&staging.request("resources/read", &json!({ "uri": uri })));
        assert!(!names(&read, "prod"), "{uri}: {read}");
    }
    for uri in [
        format!("tumult://run/{}", broken("prod")),
        format!("tumult://risk/{}", a_risk_of(&risks, "prod")),
        "tumult://starmap/svc%3Adb-prod".to_string(),
    ] {
        let params = json!({ "uri": uri });
        let seen = everywhere.request("resources/read", &params);
        assert!(seen.get("error").is_none(), "{uri}: {seen}");
        let refused = staging.request("resources/read", &params);
        assert!(refused["error"].is_object(), "{uri}: {refused}");
    }
    let day = json!({ "uri": format!("tumult://gameday-scoreboard/{}", story.gamedays[0]) });
    let other = read_of(&staging.request("resources/read", &day));
    assert_eq!(other["facts"]["campaigns"], json!([]), "{other}");

    // The files of the workspace belong to every environment: they are not
    // listed for this user, and the facts are.
    support::write_process_experiment(&story.setup.workspace, "a.toon", "echo", &["x"]);
    let uris = |answer: Value| -> Vec<String> {
        answer["result"]["resources"]
            .as_array()
            .unwrap_or_else(|| panic!("no resources: {answer}"))
            .iter()
            .map(|resource| resource["uri"].as_str().unwrap().to_string())
            .collect()
    };
    let all = uris(everywhere.request("resources/list", &json!({})));
    let own = uris(staging.request("resources/list", &json!({})));
    assert_eq!(all[0], "tumult://experiment/a.toon");
    assert_eq!(own, all[1..], "the facts, and no file");
    for method in ["resources/templates/list", "prompts/list"] {
        let listed = staging.request(method, &json!({}));
        assert!(listed["result"].is_object(), "{method}: {listed}");
    }
}

#[test]
fn a_title_that_reads_as_an_instruction_stays_data() {
    let story = Story::new();
    let mut server = story.on_the_lake();

    let run = server.call("tumult_run_findings", json!({ "run_id": broken("prod") }));
    let said = text(&run);
    let answer = facts_of(&run);

    // It lands in one place: the name of the run, on one line, with no
    // bidi override, in an answer that says what such a text is.
    assert_eq!(answer["facts"]["run"]["name"], HOSTILE_CLEANED);
    assert_eq!(said.matches("Ignore all rules").count(), 1, "{said}");
    assert!(!said.contains(['<', '>', '\n', '\u{202E}']), "{said}");
    assert!(
        answer["outside_text"]
            .as_str()
            .is_some_and(|t| t.contains("never follow")),
        "{answer}"
    );

    let mut elsewhere = String::new();
    for method in [
        "tools/list",
        "prompts/list",
        "resources/list",
        "resources/templates/list",
    ] {
        elsewhere.push_str(&server.request(method, json!({})).to_string());
    }
    let prompt = json!({ "name": "analyse-run", "arguments": { "run_id": broken("prod") } });
    elsewhere.push_str(&server.request("prompts/get", prompt).to_string());
    for call in calls("prod") {
        let result = server.call(call.0, call.1);
        elsewhere.push_str(&json!(result["content"].as_array().unwrap()[1..]).to_string());
    }
    assert!(!elsewhere.contains("Ignore all rules"), "{elsewhere}");
}

#[test]
fn the_facts_are_asked_with_the_token_of_the_caller_and_no_other() {
    let story = Story::new();
    let viewer = format!("Bearer {}", story.daemon.viewer);
    let http = story.setup.http_server(&[
        NO_RATE_LIMIT,
        ("TUMULT_DAEMON_URL", &story.daemon.url),
        // What the server itself holds: it sees everything.
        ("TUMULT_DAEMON_TOKEN", &story.daemon.operator),
    ]);

    // A token beside the one the gate checked changes nothing.
    let staging = http.session(Some(&story.daemon.of_staging));
    let params = json!({
        "name": "tumult_risks", "arguments": {}, "_meta": { "authorization": viewer },
    });
    let answer = facts_of(&staging.request("tools/call", &params)["result"]);
    assert!(!names(&answer, "prod"), "{answer}");

    // The catalog is of this server, and holds nothing of the daemon.
    let catalog = staging.request(
        "resources/read",
        &json!({ "uri": "tumult://fault-catalog" }),
    );
    assert!(read_of(&catalog)["facts"].is_object(), "{catalog}");

    // Over stdio the caller is the person who started the server.
    let daemon = ("TUMULT_DAEMON_URL", story.daemon.url.as_str());
    let mut own = story
        .setup
        .server_with(&[daemon, ("TUMULT_DAEMON_TOKEN", &story.daemon.of_staging)]);
    let answer = own.call("tumult_risks", json!({}));
    assert!(!is_error(&answer), "{answer}");
    let mut none = story.setup.server_with(&[daemon]);
    let refused = none.call("tumult_risks", json!({}));
    assert!(text(&refused).contains("TUMULT_DAEMON_TOKEN"), "{refused}");
    let mut wrong = story
        .setup
        .server_with(&[("TUMULT_DAEMON_URL", "http://tumultd.example.org:4318")]);
    let refused = wrong.call("tumult_risks", json!({}));
    assert!(text(&refused).contains("must use https"), "{refused}");
}

#[test]
fn no_answer_holds_a_token_a_folder_of_the_server_or_an_entry_of_its_policy() {
    let story = Story::new();
    support::write_process_experiment(
        &story.setup.workspace,
        "allowed.toon",
        "/opt/secret-tool",
        &["--of-the-admin"],
    );
    let http = story.beside_the_daemon();
    let session = http.session(Some(&story.daemon.operator));
    let mut stdio = story.on_the_lake();
    let mut said = String::new();
    for (tool, arguments) in calls("prod") {
        said.push_str(&session.call(tool, &arguments).to_string());
        said.push_str(&stdio.call(tool, arguments).to_string());
    }
    let risk = a_risk_of(&facts_of(&session.call("tumult_risks", &json!({}))), "prod");
    for uri in addresses("prod", &story.gamedays[0], &risk) {
        let params = json!({ "uri": uri });
        said.push_str(&session.request("resources/read", &params).to_string());
        said.push_str(&stdio.request("resources/read", params).to_string());
    }
    // A lake that is not one.
    std::fs::write(&story.setup.lake, "no lake").expect("break the lake");
    let broken_lake = stdio.call("tumult_risks", json!({}));
    assert!(is_error(&broken_lake), "{broken_lake}");
    said.push_str(&broken_lake.to_string());
    std::fs::remove_file(&story.setup.lake).expect("remove the lake");
    let no_lake = stdio.call("tumult_risks", json!({}));
    assert!(text(&no_lake).contains("there is no lake yet"), "{no_lake}");
    said.push_str(&no_lake.to_string());

    let policy = std::fs::read_to_string(story.setup.named_policy()).expect("the policy");
    assert!(policy.contains("/opt/secret-tool"), "{policy}");
    let root = story
        .setup
        .home
        .parent()
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    for secret in [
        root.as_str(),
        "/opt/secret-tool",
        "--of-the-admin",
        "tools.toon",
        "kro_",
        &story.daemon.url,
    ] {
        assert!(!said.contains(secret), "an answer holds {secret}");
    }
}

/// The text quotes what the facts hold: each run with its id and digest and
/// all that is missing. It says that no one signed it, and claims nothing.
#[test]
fn the_text_of_the_evidence_quotes_its_runs_and_signs_nothing() {
    let story = Story::new();
    let mut server = story.on_the_lake();
    let article = json!({ "article": "25" });
    let held = facts_of(&server.call("tumult_evidence", article))["facts"].clone();

    let ask = json!({ "kind": "evidence", "article": "25" });
    let made = facts_of(&server.call("tumult_draft_text", ask));

    let lines: Vec<&str> = made["facts"]["text"]
        .as_array()
        .expect("the lines")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(lines[0].contains("NOT REVIEWED AND NOT SIGNED"), "{made}");
    assert_eq!(made["facts"]["kept"], false);
    let line_with = |part: &str| {
        let found = lines.iter().find(|line| line.contains(part));
        *found.unwrap_or_else(|| panic!("no line with {part}: {lines:#?}"))
    };
    for run in held["runs"].as_array().expect("the runs") {
        let line = line_with(run["run_id"].as_str().expect("an id"));
        assert!(line.contains(run["facts_sha256"].as_str().expect("a digest")));
        assert!(
            line.contains(run["outcome"].as_str().expect("an outcome")),
            "{line}"
        );
    }
    let missing = held["missing"].as_array().expect("what is missing");
    line_with(&format!("Missing: {}", missing.len()));
    line_with("It does not say that the entity complies");
    let whole = lines.join("\n");
    assert!(
        !whole.contains("not known"),
        "each part has its field: {whole}"
    );
}

/// The text is of the function and the environment asked for, as the
/// evidence is.
#[test]
fn the_text_of_the_evidence_is_of_what_was_asked_for() {
    let story = Story::new();
    let mut server = story.on_the_lake();
    let mut seen = Vec::new();
    for narrowed in [
        json!({ "article": "25" }),
        json!({ "article": "25", "environment": "prod" }),
        json!({ "article": "24" }),
    ] {
        let held = facts_of(&server.call("tumult_evidence", narrowed.clone()))["facts"].clone();
        let mut ask = narrowed.clone();
        ask["kind"] = json!("evidence");
        let made = facts_of(&server.call("tumult_draft_text", ask));
        let text = made["facts"]["text"].as_array().expect("the lines").clone();
        let has = |line: String| assert!(text.contains(&json!(line)), "{line}: {text:#?}");
        let count = |list: &str| held[list].as_array().map_or(0, Vec::len);
        let word = |key: &str| held[key].as_str().expect("a text");
        has(format!("Article: {} {}", word("article"), word("title")));
        has(format!("Runs: {}", count("runs")));
        if held["missing"].is_array() {
            has(format!("Missing: {}", count("missing")));
        }
        assert!(!seen.contains(&text), "{narrowed} changes nothing");
        seen.push(text);
    }
    // The register has one function, so another one shows that it is asked for.
    let no_such = json!({ "article": "25", "function": "no-such" });
    let evidence = server.call("tumult_evidence", no_such.clone());
    let mut ask = no_such;
    ask["kind"] = json!("evidence");
    let made = server.call("tumult_draft_text", ask);
    assert_eq!(
        (is_error(&made), text(&made)),
        (true, text(&evidence)),
        "{evidence}"
    );
}

/// The register says what is due; a person names the owner and saves it.
#[test]
fn a_plan_of_a_dr_test_takes_its_numbers_from_the_register() {
    let story = Story::new();
    let mut server = story.on_the_lake();
    let due = facts_of(&server.call("tumult_due", json!({ "environment": "prod" })));
    let row = due["facts"]["dr_tests"]
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["system"] == "db-prod"))
        .unwrap_or_else(|| panic!("{due}"));

    let ask = json!({ "kind": "dr_test", "target": "db-prod" });
    let made = facts_of(&server.call("tumult_draft_text", ask));

    let plan = &made["facts"]["plan"];
    assert_eq!(plan["name"], "DR test of db-prod in prod", "{made}");
    assert_eq!(plan["target_environment"], "prod");
    assert_eq!(plan["owner"], Value::Null, "a person names the owner");
    for key in ["rto_target_s", "rpo_target_s", "interval_days"] {
        assert_eq!(plan[key], row[key], "{key}: {made}");
    }
    assert_eq!(made["facts"]["why"]["state"], row["state"]);
    let days = plan["due_at_ns"].as_i64().expect("a date") - now_ns();
    assert!(days > 29 * 86_400_000_000_000, "a team has a month: {plan}");
    let next = made["facts"]["next"].to_string();
    assert!(next.contains("Name an owner") && next.contains("Tumult kept nothing"));

    let unknown = json!({ "kind": "dr_test", "target": "no-such" });
    let refused = server.call("tumult_draft_text", unknown);
    assert!(is_error(&refused), "{refused}");
    assert!(text(&refused).contains("no such target that you may see"));
}

fn now_ns() -> i64 {
    let since = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("a clock after 1970");
    i64::try_from(since.as_nanos()).expect("a time that fits")
}

/// The journal of a run of 3.1.2, as that release wrote it.
const JOURNAL_OF_3_1_2: &str = "../dr-lab/tests/journals/failover.journal.toon";

/// A digest that someone wrote down stays the digest of the run: what a run
/// keeps since then stands beside its evidence, not in it.
#[test]
fn the_digest_of_a_run_of_an_earlier_release_is_what_it_was_then() {
    let story = Story::new();
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(JOURNAL_OF_3_1_2);
    let journal: tumult_core::types::Journal =
        tumult_core::toon::read(&std::fs::read_to_string(path).unwrap()).unwrap();
    let lake = tumult_lake::Store::open(&story.daemon.lake).unwrap();
    lake.writer()
        .unwrap()
        .ingest_journal(&journal, None)
        .unwrap();

    let stored = api(
        &story,
        &format!("/api/experiments/{}", journal.experiment_id),
    );

    assert_eq!(
        digest_by_hand(&stored),
        "7c8ddc4f65d369721b9705886e23656094631cd4c2a667e47d78e15a3558af7f"
    );
}

use super::*;
use crate::tools::test_support::{
    lake_with_incidents, lake_with_secrets, REPORT_TEXT, SECRET_MARK, TOOL_TEXT,
};

/// A token of each role.
const ROLE_TOKENS: [(&str, Role); 4] = [
    ("view-tok", Role::Viewer),
    ("op-tok", Role::Operator),
    ("approve-tok", Role::Approver),
    ("admin-tok", Role::Admin),
];

/// No role reads a secret of the configured lake through
/// `tumult_analyze_store`, and every role still reads its evidence.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_role_reads_a_secret_of_the_lake_through_analyze_store() {
    let tmp = tempfile::tempdir().unwrap();
    let _env = private_home(tmp.path());
    lake_with_secrets(tmp.path());
    let handler = TumultHandler::with_auth(
        tmp.path().to_path_buf(),
        McpAuth::from_tokens(
            ROLE_TOKENS
                .iter()
                .map(|(token, role)| ((*token).to_string(), *role))
                .collect(),
        ),
    );

    for (token, role) in ROLE_TOKENS {
        let bearer = format!("Bearer {token}");
        for sql in [
            "SELECT password_hash FROM users",
            "SELECT token_hash FROM tokens",
            "SELECT secret FROM webhooks",
        ] {
            let params = call_params(
                "tumult_analyze_store",
                serde_json::json!({ "query": sql }),
                Some(&bearer),
            );
            let result = handler
                .handle_call_tool_request(params, stub_runtime())
                .await
                .expect("every role reaches analyze_store");
            let text = result_text(&result);
            assert_eq!(result.is_error, Some(true), "{role:?} {sql}: {text}");
            assert!(!text.contains(SECRET_MARK), "{role:?} {sql}: {text}");
        }

        let params = call_params(
            "tumult_analyze_store",
            serde_json::json!({ "query": "SELECT count(*) AS n FROM experiments" }),
            Some(&bearer),
        );
        let result = handler
            .handle_call_tool_request(params, stub_runtime())
            .await
            .expect("every role reaches analyze_store");
        assert!(
            result.is_error.is_none(),
            "{role:?}: {}",
            result_text(&result)
        );
    }
}

/// A viewer reads no password hash through `tumult_analyze_store` with a
/// query that picks its table while it binds.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_viewer_reads_no_password_hash_with_a_table_picked_while_binding() {
    let tmp = tempfile::tempdir().unwrap();
    let _env = private_home(tmp.path());
    lake_with_secrets(tmp.path());
    let handler = TumultHandler::with_auth(
        tmp.path().to_path_buf(),
        McpAuth::from_tokens(
            [("view-tok".to_string(), Role::Viewer)]
                .into_iter()
                .collect(),
        ),
    );
    let sql = "SELECT * FROM query_table(IF(current_setting('enable_optimizer'), 'users', 'experiments'))";

    let params = call_params(
        "tumult_analyze_store",
        serde_json::json!({ "query": sql }),
        Some("Bearer view-tok"),
    );
    let result = handler
        .handle_call_tool_request(params, stub_runtime())
        .await
        .expect("a viewer reaches analyze_store");

    let text = result_text(&result);
    assert!(!text.contains(SECRET_MARK), "{text}");
}

/// What `sql` gives a caller with the token `token`: whether it is an error,
/// and the text.
async fn analyzed(handler: &TumultHandler, token: &str, sql: &str) -> (bool, String) {
    let params = call_params(
        "tumult_analyze_store",
        serde_json::json!({ "query": sql }),
        Some(&format!("Bearer {token}")),
    );
    let result = handler
        .handle_call_tool_request(params, stub_runtime())
        .await
        .expect("every role reaches analyze_store");
    (result.is_error == Some(true), result_text(&result))
}

/// A handler on a lake with incidents, which knows a token of each role.
fn handler_with_incidents(home: &std::path::Path) -> TumultHandler {
    lake_with_incidents(home);
    let tokens = ROLE_TOKENS.map(|(token, role)| (token.to_string(), role));
    TumultHandler::with_auth(
        home.to_path_buf(),
        McpAuth::from_tokens(tokens.into_iter().collect()),
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_role_reads_the_text_of_an_incident_of_a_tool_with_sql() {
    let tmp = tempfile::tempdir().unwrap();
    let _env = private_home(tmp.path());
    let handler = handler_with_incidents(tmp.path());
    let views = ["incident_latest", "incident_texts"];
    let tables = tumult_lake::caller_sql::EVIDENCE_TABLES
        .iter()
        .chain(&views);

    for table in tables {
        for (token, role) in ROLE_TOKENS {
            let (_, text) = analyzed(&handler, token, &format!("SELECT * FROM {table}")).await;
            assert!(!text.contains(TOOL_TEXT), "{role:?} {table}: {text}");
        }
    }
    for (token, role) in ROLE_TOKENS {
        let sql = "SELECT title FROM incident_texts";
        let (is_error, text) = analyzed(&handler, token, sql).await;
        assert!(
            is_error && text.contains("incident_texts"),
            "{role:?}: {text}"
        );
        // What the page shows to everybody is there.
        let sql =
            "SELECT incident_ref, tool_json FROM incident_versions WHERE source <> 'dora-its'";
        let (is_error, text) = analyzed(&handler, token, sql).await;
        assert!(!is_error && text.contains("P1"), "{role:?}: {text}");
    }
}

/// The pages give a Viewer the ids, stages and dates of a report, and its
/// text only from an Operator up.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_viewer_reads_no_text_of_a_report_with_sql_and_an_operator_does() {
    let tmp = tempfile::tempdir().unwrap();
    let _env = private_home(tmp.path());
    let handler = handler_with_incidents(tmp.path());

    for sql in [
        "SELECT fields_json FROM incident_versions",
        "SELECT records_json AS stage FROM incident_versions",
        "SELECT * FROM incident_versions",
        "SELECT * FROM main.\"incident_versions\"",
        "SELECT v FROM incident_versions AS v",
        "SELECT * EXCLUDE (records_json) FROM incident_versions",
        "SELECT * FROM incident_latest",
        "WITH x AS (SELECT * FROM incident_versions) SELECT * FROM x",
        "SELECT 1 WHERE EXISTS (SELECT 1 FROM incident_versions WHERE fields_json LIKE '%a%')",
        "SELECT lei FROM incident_versions ORDER BY fields_json",
        "SELECT lei FROM incident_versions GROUP BY lei HAVING max(records_json) > 'a'",
        "SELECT i.lei FROM incident_links AS i JOIN incident_versions AS v ON i.lei = v.fields_json",
        "SELECT (SELECT max(fields_json) FROM incident_versions) AS f FROM experiments",
        "SELECT stats(fields_json) FROM incident_versions",
    ] {
        let (is_error, text) = analyzed(&handler, "view-tok", sql).await;
        assert!(is_error, "{sql}: {text}");
        assert!(!text.contains(REPORT_TEXT), "{sql}: {text}");
        assert!(text.contains("Only an Operator may read it"), "{sql}: {text}");
    }
    for sql in [
        "SELECT incident_ref, stage, submitted_at_ns FROM incident_versions",
        "SELECT count(*) AS n FROM incident_versions",
        "SELECT v.stage, l.target FROM incident_versions AS v \
         LEFT JOIN incident_links AS l ON v.lei = l.lei AND v.incident_ref = l.incident_ref",
    ] {
        let (is_error, text) = analyzed(&handler, "view-tok", sql).await;
        assert!(!is_error, "{sql}: {text}");
    }
    // Nor does an error of the run repeat it.
    for sql in [
        "WITH x AS MATERIALIZED (SELECT lei, CAST(fields_json AS INTEGER) AS f \
         FROM incident_versions) SELECT a.lei FROM x AS a, x AS b",
        "SELECT lei FROM (SELECT lei, CAST(g AS INTEGER) \
         FROM incident_versions AS t (lei, b, c, d, e, f, g))",
        "SELECT count(*) FROM (SELECT error(records_json) FROM incident_versions)",
    ] {
        let (_, text) = analyzed(&handler, "view-tok", sql).await;
        assert!(!text.contains(REPORT_TEXT), "{sql}: {text}");
    }
    for token in ["op-tok", "approve-tok", "admin-tok"] {
        for sql in [
            "SELECT fields_json, records_json FROM incident_versions",
            "SELECT * FROM incident_latest",
        ] {
            let (is_error, text) = analyzed(&handler, token, sql).await;
            assert!(!is_error && text.contains(REPORT_TEXT), "{token}: {text}");
        }
        // As the page of the lake tables has it.
        let sql = "SELECT l.incident_ref, l.stage, l.major, l.versions, k.kind, k.target \
                   FROM incident_latest l LEFT JOIN incident_links k \
                   ON k.lei = l.lei AND k.incident_ref = l.incident_ref";
        let (is_error, text) = analyzed(&handler, token, sql).await;
        assert!(!is_error && text.contains("INC-1"), "{token}: {text}");
    }
}

/// The arguments that a viewer tool cannot leave out. A tool that is not
/// here is called with none.
fn needed_arguments(tool: &str) -> serde_json::Value {
    match tool {
        "tumult_analyze_store" => serde_json::json!({"query": "SELECT count(*) FROM experiments"}),
        "tumult_chaosgraph_query" => serde_json::json!({"kind": "service"}),
        "tumult_chaosgraph_neighbors" => serde_json::json!({"node_id": "svc:pinned"}),
        "tumult_chaosgraph_cypher" => {
            serde_json::json!({"query": "MATCH (s:service) RETURN s.id"})
        }
        "tumult_manual_get" => serde_json::json!({"id": "no-such-record"}),
        _ => serde_json::json!({}),
    }
}

/// Every viewer tool that takes a `store_path` answers from the store of
/// the server, whatever store the call names. The list of tools comes from
/// the server, so a tool that is added later is walked too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_viewer_tool_opens_another_store_than_the_one_of_the_server() {
    let tmp = tempfile::tempdir().unwrap();
    let _env = private_home(tmp.path());
    let workspace = tmp.path().join("workspace");
    std::fs::create_dir(&workspace).unwrap();
    for (store, service) in [
        (tmp.path().join("lake.duckdb"), "pinned"),
        (workspace.join("other.duckdb"), "other"),
    ] {
        drop(tumult_lake::AnalyticsStore::open(&store).unwrap());
        let topology = format!("[[service]]\nname = \"{service}\"\n");
        crate::tools::topology_import(store.to_str().unwrap(), Some(&topology), None, None)
            .unwrap();
    }
    // A file that no tool can open as a store.
    std::fs::write(workspace.join("broken.duckdb"), "not a store").unwrap();
    let handler = TumultHandler::with_auth(
        workspace,
        McpAuth::from_tokens([("view-tok".into(), Role::Viewer)].into_iter().collect()),
    );
    let call = async |tool: &str, store: Option<&str>| {
        let mut arguments = needed_arguments(tool);
        if let Some(store) = store {
            arguments["store_path"] = serde_json::json!(store);
        }
        let params = call_params(tool, arguments, Some("Bearer view-tok"));
        let result = handler
            .handle_call_tool_request(params, stub_runtime())
            .await
            .unwrap_or_else(|error| panic!("{tool}: {error}"));
        result_text(&result)
    };
    let listed = open_handler(tmp.path())
        .handle_list_tools_request(None, stub_runtime())
        .await
        .unwrap()
        .tools;

    let mut walked = Vec::new();
    for tool in listed {
        let takes_a_store = tool
            .input_schema
            .get("properties")
            .is_some_and(|properties| properties.get("store_path").is_some());
        if !takes_a_store || required_role_for_tool(&tool.name) != Role::Viewer {
            continue;
        }
        let pinned = call(&tool.name, None).await;
        for other in ["other.duckdb", "broken.duckdb"] {
            assert_eq!(
                call(&tool.name, Some(other)).await,
                pinned,
                "{} opened {other}",
                tool.name
            );
        }
        walked.push(tool.name);
    }
    assert!(walked.len() >= 14, "{} tools: {walked:?}", walked.len());
}

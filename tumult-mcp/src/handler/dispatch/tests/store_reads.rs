use super::*;
use crate::tools::test_support::{lake_with_secrets, SECRET_MARK};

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

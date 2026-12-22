//! The real API of the daemon over a lake in a temp dir, for a test where
//! the MCP server asks the daemon who a token for MCP names.

use std::path::Path;

/// A daemon with an operator and a viewer for every environment and a
/// viewer for `staging` only, each with a token for MCP.
pub struct Daemon {
    pub url: String,
    pub operator: String,
    pub viewer: String,
    pub of_staging: String,
    _runtime: tokio::runtime::Runtime,
}

/// A user with `role` and a token for MCP of that user; its secret.
fn user_with_a_token(writer: &tumult_lake::Writer, name: &str, role: &str) -> String {
    let user = tumult_lake::UserRow {
        id: format!("u-{name}"),
        username: name.into(),
        // No one signs in with a password here, and a real hash is slow.
        password_hash: "none".into(),
        role: role.into(),
        must_change: false,
        disabled: false,
        created_at_ns: 1,
    };
    writer.create_user(&user).unwrap();
    let secret = tumult_auth::new_token();
    let token = tumult_lake::TokenRow {
        id: format!("t-{name}"),
        user_id: user.id,
        name: format!("agent of {name}"),
        token_hash: tumult_auth::sha256_hex(&secret),
        created_at_ns: 1,
        last_used_at_ns: None,
        revoked: false,
        expires_at_ns: None,
        kind: tumult_lake::TOKEN_FOR_MCP.into(),
    };
    writer.create_token(&token).unwrap();
    secret
}

impl Daemon {
    /// Serve the API over the lake `daemon.duckdb` in `dir`, a new one when
    /// it is not there.
    pub fn start(dir: &Path) -> Self {
        std::fs::create_dir_all(dir).unwrap();
        let lake = dir.join("daemon.duckdb");
        let store = tumult_lake::Store::open(&lake).unwrap();
        let writer = store.writer().unwrap();
        let operator = user_with_a_token(&writer, "olga", "operator");
        let viewer = user_with_a_token(&writer, "vera", "viewer");
        let of_staging = user_with_a_token(&writer, "sam", "viewer");
        writer
            .set_user_env_scopes("u-sam", &["staging".to_string()])
            .unwrap();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("a runtime");
        let url = runtime.block_on(async {
            let ingest = tumult_ingest::IngestWriter::spawn(writer, 16).0;
            let reports = dir.join("reports");
            std::fs::create_dir_all(&reports).unwrap();
            let metrics = Path::new(env!("CARGO_MANIFEST_DIR")).join("../metrics");
            // No model is asked anything here: a closed port stands in for one.
            let llm = std::sync::Arc::new(tumult_intelligence::llm::OpenAiCompatClient::new(
                "http://127.0.0.1:1".into(),
                None,
                "test-model".into(),
            ));
            let state = tumult_api::ApiState::new(
                lake,
                metrics,
                reports,
                llm,
                tumult_compliance::OrgTree::empty(),
                Some(ingest),
                None,
                None,
                false,
            );
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            tokio::spawn(async move {
                axum::serve(listener, tumult_api::router(state))
                    .await
                    .expect("the API serves");
            });
            format!("http://{addr}")
        });
        Self {
            url,
            operator,
            viewer,
            of_staging,
            _runtime: runtime,
        }
    }
}

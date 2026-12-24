//! The real API of the daemon over a lake in a temp dir, for a test where
//! the MCP server asks the daemon who a token for MCP names.

use std::path::Path;

use serde_json::Value;

/// A daemon with an operator and a viewer for every environment and a
/// viewer for `staging` only, each with a token for MCP.
pub struct Daemon {
    pub url: String,
    pub operator: String,
    pub viewer: String,
    pub of_staging: String,
    /// The lake of the daemon.
    pub lake: std::path::PathBuf,
    runtime: tokio::runtime::Runtime,
}

/// A user with `role` and a token for MCP of that user; its secret.
fn user_with_a_token(writer: &tumult_lake::Writer, name: &str, role: &str) -> String {
    user_with(writer, name, role, tumult_lake::TOKEN_FOR_MCP)
}

/// A user with `role` and a token of `kind`; its secret.
fn user_with(writer: &tumult_lake::Writer, name: &str, role: &str, kind: &str) -> String {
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
    token_of(writer, name, kind)
}

/// A token of `kind` for the user `name`; its secret.
fn token_of(writer: &tumult_lake::Writer, name: &str, kind: &str) -> String {
    let secret = tumult_auth::new_token();
    let token = tumult_lake::TokenRow {
        id: format!("t-{name}-{kind}"),
        user_id: format!("u-{name}"),
        name: format!("agent of {name}"),
        token_hash: tumult_auth::sha256_hex(&secret),
        created_at_ns: 1,
        last_used_at_ns: None,
        revoked: false,
        expires_at_ns: None,
        kind: kind.into(),
    };
    writer.create_token(&token).unwrap();
    secret
}

impl Daemon {
    /// Serve the API over the lake `daemon.duckdb` in `dir`, a new one when
    /// it is not there.
    pub fn start(dir: &Path) -> Self {
        Self::serve(dir, None, None).0
    }

    /// [`Daemon::start`], with the run queue of the daemon under the tool
    /// policy file `policy`, and more people.
    pub fn that_runs(dir: &Path, policy: &Path) -> (Self, People) {
        Self::serve(dir, Some(policy), None)
    }

    /// [`Daemon::that_runs`], where the operator says that the daemon runs
    /// in `environment`.
    #[allow(dead_code)] // each test binary uses its own part
    pub fn that_runs_in(environment: &str, dir: &Path, policy: &Path) -> (Self, People) {
        Self::serve(dir, Some(policy), Some(environment.to_string()))
    }

    fn serve(
        dir: &Path,
        policy: Option<&Path>,
        environment: Option<String>,
    ) -> (Self, People) {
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
        let people = policy.map_or_else(People::default, |_| {
            let sven = user_with_a_token(&writer, "sven", "operator");
            let scopes = ["staging".to_string()];
            writer.set_user_env_scopes("u-sven", &scopes).unwrap();
            People {
                olga_api: token_of(&writer, "olga", tumult_lake::TOKEN_FOR_API),
                root_api: user_with(&writer, "root", "admin", tumult_lake::TOKEN_FOR_API),
                root_mcp: token_of(&writer, "root", tumult_lake::TOKEN_FOR_MCP),
                sven,
            }
        });
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("a runtime");
        let kept = lake.clone();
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
            let queue = policy.map(|policy| run_queue(&ingest, &lake, policy));
            let state = tumult_api::ApiState::new(
                lake,
                metrics,
                reports,
                llm,
                tumult_compliance::OrgTree::empty(),
                Some(ingest),
                queue,
                None,
                false,
            )
            .with_own_environment(environment);
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            tokio::spawn(async move {
                axum::serve(listener, tumult_api::router(state))
                    .await
                    .expect("the API serves");
            });
            format!("http://{addr}")
        });
        let daemon = Self {
            url,
            operator,
            viewer,
            of_staging,
            lake: kept,
            runtime,
        };
        (daemon, people)
    }

    /// The status and the JSON of a request to `path` with `token`: a `POST`
    /// of `body`, or a `GET` without one.
    pub fn ask(&self, token: &str, path: &str, body: Option<&Value>) -> (u16, Value) {
        self.runtime.block_on(async {
            let client = reqwest::Client::builder().no_proxy().build().unwrap();
            let url = format!("{}{path}", self.url);
            let request = match body {
                Some(body) => client.post(url).json(body),
                None => client.get(url),
            };
            let answer = request.bearer_auth(token).send().await.unwrap();
            let status = answer.status().as_u16();
            (status, answer.json().await.unwrap_or_default())
        })
    }
}

/// More people of a daemon that runs, each with a secret.
#[derive(Default)]
pub struct People {
    /// For the API, of the operator.
    pub olga_api: String,
    /// For the API, of the admin.
    pub root_api: String,
    /// For MCP, of the admin.
    pub root_mcp: String,
    /// For MCP, of an operator who may act in `staging` only.
    pub sven: String,
}

/// The run queue of `tumultd` over `lake`: its executor, its check and its
/// reader of the policy file `policy`.
fn run_queue(
    ingest: &tumult_ingest::IngestWriter,
    lake: &Path,
    policy: &Path,
) -> tumult_ingest::RunQueue {
    use std::sync::Arc;
    let reader = tumult_core::tool_policy::Reader::Service {
        operator: Some(policy.to_path_buf()),
    };
    let (for_steps, for_check) = (reader.clone(), reader.clone());
    tumult_ingest::RunQueue::spawn_serving(
        ingest.clone(),
        lake.to_path_buf(),
        tumult_ingest::RunQueueConfig {
            concurrency: 1,
            queue_depth: 4,
            sweep_interval: std::time::Duration::from_secs(3600),
        },
        Arc::new(move |env| tumult_exec::for_service(&for_steps, env)),
        Arc::new(move |experiment, vars| {
            let policy = tumult_exec::take_policy(&for_check)?;
            tumult_exec::check::check_under(experiment, vars, &policy, |_| ())
                .map_err(|e| e.to_string())
        }),
        Arc::new(move || tumult_exec::take_policy(&reader)),
    )
}

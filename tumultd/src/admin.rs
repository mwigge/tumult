use std::path::PathBuf;

use anyhow::{Context, Result};
use tumult_auth::SignInRules;
use tumult_ingest::{Config, ManualImporter};
use tumult_lake::{Hold, Store, TokenRow, UserRow};

#[allow(clippy::print_stdout)] // the import summary is this subcommand's output, not a log event
pub(crate) fn import(file: PathBuf, label: Option<String>) -> Result<()> {
    let config = Config::from_env().map_err(anyhow::Error::msg)?;
    let (_, writer) = Store::open_to_write(&config.db_path, Hold::OneWrite)
        .context("open store (stop the daemon first if it is running, or set TUMULT_LAKE_PATH)")?;
    let summary = ManualImporter::new(&writer)
        .import_file(&file, label)
        .with_context(|| format!("import {}", file.display()))?;
    println!("{}", import_line(&summary));
    Ok(())
}

/// What `tumultd import` prints for `summary`: a journal holds one run,
/// a CSV file span rows.
fn import_line(summary: &tumult_ingest::ImportSummary) -> String {
    let batch = &summary.batch_id;
    match (summary.format, summary.rows) {
        ("json", 0) => format!("the store holds the run of the journal already (batch {batch})"),
        ("json", _) => format!("imported 1 run from the journal (batch {batch})"),
        (_, 1) => format!("imported 1 span row from the CSV file (batch {batch})"),
        (_, rows) => format!("imported {rows} span rows from the CSV file (batch {batch})"),
    }
}

/// Current time as epoch nanoseconds (row timestamps).
fn now_ns() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as i64)
}

/// Insert a user row with `password` hashed via argon2id. By the strict
/// `rules` it is a one-time password that has to be rotated on first login.
fn insert_user(
    writer: &tumult_lake::Writer,
    username: &str,
    password: &str,
    role: &str,
    rules: SignInRules,
) -> Result<UserRow> {
    let user = UserRow {
        id: uuid::Uuid::new_v4().to_string(),
        username: username.to_string(),
        password_hash: tumult_auth::hash_password(password)
            .map_err(|e| anyhow::anyhow!(e.to_string()))?,
        role: role.to_string(),
        must_change: rules.must_change(),
        disabled: false,
        created_at_ns: now_ns(),
    };
    writer.create_user(&user)?;
    Ok(user)
}

/// `tumultd create-admin`: generate a one-time password and create the admin
/// user. The password is printed to stdout exactly once and never logged:
/// do not turn these prints into log events, which are exported and retained.
#[allow(clippy::print_stdout)] // the one-time password must reach the operator and never the logs
pub(crate) fn create_admin(username: &str, db: Option<PathBuf>) -> Result<()> {
    let rules = crate::sign_in::rules_of_this_process()?;
    let config = Config::from_env().map_err(anyhow::Error::msg)?;
    let db_path = db.unwrap_or(config.db_path);
    let (store, writer) = Store::open_to_write(&db_path, Hold::OneWrite).context(
        "open store (stop the daemon first if it is running, or create the user through it \
         with POST /api/users, or set TUMULT_LAKE_PATH)",
    )?;
    if store
        .read_only()
        .context("open store read-only")?
        .user_by_username(username)
        .context("check existing users")?
        .is_some()
    {
        anyhow::bail!("user {username:?} already exists");
    }
    let password = tumult_auth::new_password();
    insert_user(&writer, username, &password, "admin", rules)?;
    println!("created admin user: {username}");
    if !rules.must_change() {
        println!("password: {password}");
        return Ok(());
    }
    println!("one-time password: {password}");
    println!("this password must be changed on first login");
    Ok(())
}

/// Secure-by-default bind policy plus the demo bootstrap paths, run in
/// `serve` before any server binds (the store is open; the writer is the
/// same one the ingest channel then takes over). "Zero users" below means
/// zero *real* users — the v6 `legacy` backfill identity (disabled,
/// unverifiable) does not count, so an upgraded pre-auth store still
/// bootstraps instead of locking itself out:
///
/// * HTTP bind on a non-loopback host with zero users and no
///   `KRONIKA_BOOTSTRAP_ADMIN_PASSWORD` → refuse to start: the daemon will
///   not expose an unauthenticated API on a network interface.
/// * `KRONIKA_BOOTSTRAP_ADMIN_PASSWORD` set with zero users → create the
///   `admin` user with that exact password (`must_change = true`: the admin
///   changes it at the first sign in). The password must be at least 12 characters (the same
///   floor as every other user password); anything shorter refuses startup.
///   A demo ([`SignInRules::Demo`]) takes any password and asks for no change.
///   Ignored (logged) when users already exist.
/// * `KRONIKA_BOOTSTRAP_TOKEN` set in that same zero-users bootstrap →
///   provision a `kro_`-prefixed API token for the bootstrap admin. The
///   value must start with `kro_` and carry at least 20 characters after
///   the prefix: tokens are stored as their sha256 (lookup is by hash, like
///   every minted token), and an unsalted hash of a low-entropy,
///   operator-chosen token would be offline-brute-forceable if the store
///   file leaked — minted `tumult_auth::new_token()` values carry 256 bits
///   and need no salt. Anything weaker refuses startup before any write.
///   When no bootstrap admin is created (no password set), the token env
///   var is ignored with a warning: there is no user to own it.
/// * `KRONIKA_BOOTSTRAP_TOKEN` set when users exist → ignored, but in a
///   demo: there `admin` gets the token when the lake does not know it. The
///   lake may be of another clone of the repository, whose settings had
///   another token, and the health check and the seed of the demo use this
///   one.
/// * Loopback bind with zero users → start unauthenticated (dev mode), with
///   a warning.
pub(crate) fn enforce_bind_guard(
    writer: &tumult_lake::Writer,
    store: &Store,
    config: &Config,
    rules: SignInRules,
) -> Result<()> {
    let http_loopback = tumult_auth::host_is_loopback(&config.otlp_http_addr.ip().to_string());
    let bootstrap_password = std::env::var("KRONIKA_BOOTSTRAP_ADMIN_PASSWORD")
        .ok()
        .filter(|p| !p.is_empty());
    let bootstrap_token = std::env::var("KRONIKA_BOOTSTRAP_TOKEN")
        .ok()
        .filter(|t| !t.is_empty());
    let users_exist = store
        .read_only()
        .context("open store read-only")?
        .real_users_exist()
        .context("check for existing users")?;

    if users_exist {
        if bootstrap_password.is_some() {
            tracing::info!(
                name: "auth.bootstrap.password.ignored",
                { config.key = "KRONIKA_BOOTSTRAP_ADMIN_PASSWORD", reason = "users_exist" },
                "KRONIKA_BOOTSTRAP_ADMIN_PASSWORD ignored: users already exist"
            );
        }
        let Some(token) = bootstrap_token else {
            return Ok(());
        };
        if rules == SignInRules::Demo {
            return give_admin_the_token(writer, store, &token);
        }
        tracing::info!(
            name: "auth.bootstrap.token.ignored",
            { config.key = "KRONIKA_BOOTSTRAP_TOKEN", reason = "users_exist" },
            "KRONIKA_BOOTSTRAP_TOKEN ignored: users already exist"
        );
        return Ok(());
    }

    if let Some(password) = bootstrap_password {
        // Validate both secrets before writing anything: a weak value must
        // not leave a half-provisioned bootstrap behind.
        if let Err(wrong) = rules.check(&password) {
            anyhow::bail!("KRONIKA_BOOTSTRAP_ADMIN_PASSWORD {wrong}; refusing to start");
        }
        if let Some(token) = bootstrap_token.as_deref() {
            check_token(token)?;
        }
        let admin = insert_user(writer, "admin", &password, "admin", rules)?;
        announce_the_bootstrap_admin(&admin);
        if let Some(token) = bootstrap_token {
            provision_token(writer, &admin, &token)?;
        }
        return Ok(());
    }

    if bootstrap_token.is_some() {
        tracing::warn!(
            name: "auth.bootstrap.token.ignored",
            { config.key = "KRONIKA_BOOTSTRAP_TOKEN", reason = "no_bootstrap_admin" },
            "KRONIKA_BOOTSTRAP_TOKEN ignored: no bootstrap admin was created \
             (set KRONIKA_BOOTSTRAP_ADMIN_PASSWORD too)"
        );
    }
    if !http_loopback {
        anyhow::bail!(
            "refusing to serve the API on non-loopback address {} without authentication: \
             run `tumultd create-admin` (with the daemon stopped) or set \
             KRONIKA_BOOTSTRAP_ADMIN_PASSWORD for a demo bootstrap, or bind \
             KRONIKA_OTLP_HTTP_ADDR to 127.0.0.1 for local-only access",
            config.otlp_http_addr
        );
    }
    tracing::warn!(
        name: "auth.disabled.loopback",
        "no users exist: the API is running unauthenticated on loopback (dev mode); \
         run `tumultd create-admin` to enable authentication"
    );
    Ok(())
}

/// Say in the log that `admin` was made, and what comes next.
fn announce_the_bootstrap_admin(admin: &UserRow) {
    if !admin.must_change {
        tracing::warn!(
            name: "auth.bootstrap.admin.created",
            { user.name = admin.username.as_str() },
            "created the admin of a demo from KRONIKA_BOOTSTRAP_ADMIN_PASSWORD, who keeps this \
             password"
        );
        return;
    }
    tracing::warn!(
        name: "auth.bootstrap.admin.created",
        { user.name = admin.username.as_str() },
        "created bootstrap admin from KRONIKA_BOOTSTRAP_ADMIN_PASSWORD; it must change \
         the password at the first sign in. Remove the setting once you have your own users"
    );
}

/// Refuse a bootstrap token that is too weak to store as a plain sha256.
fn check_token(token: &str) -> Result<()> {
    if token.starts_with("kro_") && token.len() - "kro_".len() >= 20 {
        return Ok(());
    }
    anyhow::bail!(
        "KRONIKA_BOOTSTRAP_TOKEN must start with \"kro_\" and carry at least \
         20 characters after the prefix (it is stored as an unsalted sha256, so \
         a low-entropy token would be brute-forceable); refusing to start"
    )
}

/// Store the bootstrap `token` as an API token of `admin`.
fn provision_token(writer: &tumult_lake::Writer, admin: &UserRow, token: &str) -> Result<()> {
    writer.create_token(&TokenRow {
        id: uuid::Uuid::new_v4().to_string(),
        user_id: admin.id.clone(),
        name: "bootstrap".into(),
        token_hash: tumult_auth::sha256_hex(token),
        created_at_ns: now_ns(),
        last_used_at_ns: None,
        revoked: false,
        expires_at_ns: None,
        kind: tumult_lake::TOKEN_FOR_API.into(),
        environment: None,
    })?;
    tracing::warn!(
        name: "auth.bootstrap.token.provisioned",
        { user.name = admin.username.as_str() },
        "provisioned bootstrap API token for the bootstrap admin"
    );
    Ok(())
}

/// Make `token` one of `admin` in the lake of a demo that has users and does
/// not know it. A token that an admin revoked stays revoked, and a user
/// `admin` who is disabled or has another role gets none.
fn give_admin_the_token(writer: &tumult_lake::Writer, store: &Store, token: &str) -> Result<()> {
    let reader = store.read_only().context("open store read-only")?;
    let hash = tumult_auth::sha256_hex(token);
    let tokens = reader.list_tokens().context("list the tokens")?;
    if tokens.iter().any(|known| known.token_hash == hash) {
        return Ok(());
    }
    let admin = reader
        .user_by_username("admin")
        .context("look up the user admin")?
        .filter(|user| user.role == "admin" && !user.disabled);
    let Some(admin) = admin else {
        tracing::warn!(
            name: "auth.bootstrap.token.ignored",
            { config.key = "KRONIKA_BOOTSTRAP_TOKEN", reason = "no_admin" },
            "KRONIKA_BOOTSTRAP_TOKEN ignored: this demo has no user admin with the role admin \
             who can sign in"
        );
        return Ok(());
    };
    drop(reader);
    check_token(token)?;
    provision_token(writer, &admin, token)
}

// ---------------------------------------------------------------------------
// Tests

#[cfg(test)]
mod tests {
    use tumult_test_utils::EnvGuard;

    use super::*;

    /// One experiment span row in the manual-import CSV shape.
    const SPAN_CSV: &str =
        "ts_ns,span_name,service_name,experiment_name\n123,resilience.experiment,demo,exp-1\n";

    /// An initialised (empty) store inside a tempdir; no connection is held.
    fn temp_db() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("lake.duckdb");
        Store::open(&db_path).unwrap();
        (dir, db_path)
    }

    /// A store plus its single read-write connection, for the bind guard.
    fn temp_store() -> (tempfile::TempDir, Store, tumult_lake::Writer) {
        let (dir, db_path) = temp_db();
        let store = Store::open(&db_path).unwrap();
        let writer = store.writer().unwrap();
        (dir, store, writer)
    }

    /// Guard-test config: loopback gRPC, caller-chosen HTTP bind.
    fn config(http_addr: &str) -> Config {
        Config {
            db_path: PathBuf::from("/tmp/db.duckdb"),
            otlp_grpc_addr: "127.0.0.1:4317".parse().unwrap(),
            otlp_http_addr: http_addr.parse().unwrap(),
            metrics_dir: PathBuf::from("metrics"),
            ingest_token: None,
            tls_cert: None,
            tls_key: None,
        }
    }

    /// The environment with no bootstrap setting in it, for one test.
    fn env_lock() -> EnvGuard {
        let mut env = EnvGuard::lock();
        env.remove("KRONIKA_BOOTSTRAP_ADMIN_PASSWORD")
            .remove("KRONIKA_BOOTSTRAP_TOKEN")
            .remove("KRONIKA_DEMO_SIGN_IN")
            .remove("TUMULT_ENVIRONMENT");
        env
    }

    /// The bind guard of every server but a demo.
    fn enforce_bind_guard(
        writer: &tumult_lake::Writer,
        store: &Store,
        config: &Config,
    ) -> Result<()> {
        super::enforce_bind_guard(writer, store, config, SignInRules::Strict)
    }

    /// The bind guard of a demo, which listens on every address of its
    /// container.
    fn bind_guard_of_a_demo(writer: &tumult_lake::Writer, store: &Store) -> Result<()> {
        super::enforce_bind_guard(writer, store, &config("0.0.0.0:4318"), SignInRules::Demo)
    }

    fn user_count(store: &Store) -> u64 {
        let rows = store
            .read_only()
            .unwrap()
            .query_json_rows("SELECT count(*) AS c FROM users")
            .unwrap();
        rows[0]["c"].as_u64().unwrap()
    }

    // -- create_admin ----------------------------------------------------------

    #[test]
    fn create_admin_creates_the_user_and_refuses_duplicates() {
        let (_dir, db_path) = temp_db();
        create_admin("admin", Some(db_path.clone())).unwrap();

        let store = Store::at(&db_path);
        let user = store
            .read_only()
            .unwrap()
            .user_by_username("admin")
            .unwrap()
            .expect("admin row exists");
        assert_eq!(user.role, "admin");
        assert!(
            user.must_change,
            "the one-time password must be rotated on first login"
        );
        assert!(!user.disabled);
        assert!(!user.password_hash.is_empty());

        let err = create_admin("admin", Some(db_path)).unwrap_err();
        assert!(format!("{err:#}").contains("already exists"), "{err:#}");
    }

    #[test]
    fn create_admin_without_db_flag_uses_the_configured_store_path() {
        let mut env = env_lock();
        let (_dir, db_path) = temp_db();
        env.set("TUMULT_LAKE_PATH", &db_path);
        create_admin("boss", None).unwrap();

        let store = Store::at(&db_path);
        assert!(store
            .read_only()
            .unwrap()
            .user_by_username("boss")
            .unwrap()
            .is_some());
    }

    /// A lake whose ledger of schema steps does not fit this build: the
    /// error names the step, in the form the daemon prints an error.
    #[test]
    fn create_admin_names_the_schema_step_of_a_lake_that_does_not_fit() {
        let (_dir, db_path) = temp_db();
        Store::open(&db_path)
            .unwrap()
            .writer()
            .unwrap()
            .execute(
                "UPDATE schema_ledger SET checksum = 'edited' WHERE step = 27",
                [],
            )
            .unwrap();

        let err = create_admin("admin", Some(db_path)).unwrap_err();

        let message = format!("{err:#}");
        assert!(
            message.starts_with(
                "open store (stop the daemon first if it is running, or create the user through \
                 it with POST /api/users, or set TUMULT_LAKE_PATH): \
                 lake schema step 27 (break glass default) was applied from other SQL"
            ),
            "{message}"
        );
    }

    // -- import ----------------------------------------------------------------

    #[test]
    fn import_loads_a_csv_into_the_store() {
        let mut env = env_lock();
        let (dir, db_path) = temp_db();
        env.set("TUMULT_LAKE_PATH", &db_path);

        let csv = dir.path().join("spans.csv");
        std::fs::write(&csv, SPAN_CSV).unwrap();
        import(csv, Some("manual".to_string())).unwrap();

        let store = Store::at(&db_path);
        let reader = store.read_only().unwrap();
        let spans = reader
            .query_json_rows("SELECT count(*) AS c FROM spans")
            .unwrap();
        assert_eq!(spans[0]["c"].as_u64(), Some(1));
        let batches = reader
            .query_json_rows("SELECT count(*) AS c FROM import_batches")
            .unwrap();
        assert_eq!(batches[0]["c"].as_u64(), Some(1));
    }

    #[test]
    fn import_of_a_journal_keeps_the_target_and_outcome_of_the_run() {
        let mut env = env_lock();
        let (dir, db_path) = temp_db();
        env.set("TUMULT_LAKE_PATH", &db_path);
        let mut journal = tumult_lake::duckdb_store::sample_journal(
            "exp-1",
            tumult_core::types::ExperimentStatus::Completed,
        );
        journal.target = Some(tumult_core::types::ExperimentTarget {
            system: "echo-svc".into(),
            technology: None,
            environment: Some("staging".into()),
            criticality: None,
            namespace: None,
            version: None,
        });
        let file = dir.path().join("journal.json");
        std::fs::write(&file, serde_json::to_string(&journal).unwrap()).unwrap();

        import(file, None).unwrap();

        let reader = Store::at(&db_path).read_only().unwrap();
        let runs = reader
            .query_json_rows(
                "SELECT e.status, r.target_system, r.target_environment \
                 FROM experiments e JOIN run_roots r USING (experiment_id)",
            )
            .unwrap();
        assert_eq!(runs.len(), 1, "{runs:?}");
        assert_eq!(runs[0]["status"], "completed");
        assert_eq!(runs[0]["target_system"], "echo-svc");
        assert_eq!(runs[0]["target_environment"], "staging");
    }

    #[test]
    fn import_rejects_missing_and_unrecognised_files() {
        let mut env = env_lock();
        let (dir, db_path) = temp_db();
        env.set("TUMULT_LAKE_PATH", &db_path);

        let missing = import(dir.path().join("nope.csv"), None).unwrap_err();
        assert!(format!("{missing:#}").contains("import"), "{missing:#}");

        let garbage = dir.path().join("notes.txt");
        std::fs::write(&garbage, "plain text without commas\n").unwrap();
        assert!(import(garbage, None).is_err());
    }

    #[test]
    fn the_import_line_counts_the_run_of_a_journal_and_the_rows_of_a_csv() {
        let summary = |format, rows| tumult_ingest::ImportSummary {
            batch_id: "b-1".into(),
            format,
            rows,
        };
        assert_eq!(
            import_line(&summary("json", 1)),
            "imported 1 run from the journal (batch b-1)"
        );
        // Before a journal was stored as its run, its rows were its spans.
        assert_eq!(
            import_line(&summary("json", 7)),
            "imported 1 run from the journal (batch b-1)"
        );
        assert_eq!(
            import_line(&summary("json", 0)),
            "the store holds the run of the journal already (batch b-1)"
        );
        assert_eq!(
            import_line(&summary("csv", 1)),
            "imported 1 span row from the CSV file (batch b-1)"
        );
        assert_eq!(
            import_line(&summary("csv", 3)),
            "imported 3 span rows from the CSV file (batch b-1)"
        );
    }

    // -- enforce_bind_guard ----------------------------------------------------

    #[test]
    fn bind_guard_allows_unauthenticated_loopback_dev_mode() {
        let _env = env_lock();
        let (_dir, store, writer) = temp_store();
        enforce_bind_guard(&writer, &store, &config("127.0.0.1:4318")).unwrap();
        assert!(!store.read_only().unwrap().real_users_exist().unwrap());
    }

    #[test]
    fn bind_guard_refuses_an_unauthenticated_network_bind() {
        let _env = env_lock();
        let (_dir, store, writer) = temp_store();
        let err = enforce_bind_guard(&writer, &store, &config("0.0.0.0:4318")).unwrap_err();
        assert!(
            format!("{err:#}").contains("refusing to serve the API"),
            "{err:#}"
        );
    }

    #[test]
    fn bind_guard_bootstrap_password_creates_the_admin_on_a_network_bind() {
        let mut env = env_lock();
        let (_dir, store, writer) = temp_store();
        env.set(
            "KRONIKA_BOOTSTRAP_ADMIN_PASSWORD",
            "s3cret-bootstrap-password",
        );
        enforce_bind_guard(&writer, &store, &config("0.0.0.0:4318")).unwrap();

        let user = store
            .read_only()
            .unwrap()
            .user_by_username("admin")
            .unwrap()
            .expect("bootstrap admin exists");
        assert_eq!(user.role, "admin");
        assert!(
            user.must_change,
            "the bootstrap admin changes the password at the first sign in"
        );
        assert!(tumult_auth::verify_password(
            &user.password_hash,
            "s3cret-bootstrap-password"
        ));
    }

    #[test]
    fn a_restart_with_the_bootstrap_env_keeps_the_password_the_admin_chose() {
        let mut env = env_lock();
        let (_dir, store, writer) = temp_store();
        env.set(
            "KRONIKA_BOOTSTRAP_ADMIN_PASSWORD",
            "s3cret-bootstrap-password",
        );
        enforce_bind_guard(&writer, &store, &config("0.0.0.0:4318")).unwrap();
        let admin = store
            .read_only()
            .unwrap()
            .user_by_username("admin")
            .unwrap()
            .expect("bootstrap admin exists");
        let chosen = tumult_auth::hash_password("the-password-the-admin-chose").unwrap();
        writer.set_user_password(&admin.id, &chosen).unwrap();

        enforce_bind_guard(&writer, &store, &config("0.0.0.0:4318")).unwrap();

        let after = store
            .read_only()
            .unwrap()
            .user_by_username("admin")
            .unwrap()
            .expect("the admin is still there");
        assert!(tumult_auth::verify_password(
            &after.password_hash,
            "the-password-the-admin-chose"
        ));
        assert!(!after.must_change, "no new change is asked for");
        assert_eq!(user_count(&store), 1);
    }

    #[test]
    fn bind_guard_rejects_a_token_without_the_kro_prefix_before_writing() {
        let mut env = env_lock();
        let (_dir, store, writer) = temp_store();
        env.set(
            "KRONIKA_BOOTSTRAP_ADMIN_PASSWORD",
            "s3cret-bootstrap-password",
        );
        env.set("KRONIKA_BOOTSTRAP_TOKEN", "not-a-kro-token");
        let err = enforce_bind_guard(&writer, &store, &config("0.0.0.0:4318")).unwrap_err();
        assert!(format!("{err:#}").contains("kro_"), "{err:#}");
        assert_eq!(
            user_count(&store),
            0,
            "a rejected token must not leave a half-provisioned admin behind"
        );
    }

    #[test]
    fn bind_guard_rejects_a_short_bootstrap_password_before_writing() {
        let mut env = env_lock();
        let (_dir, store, writer) = temp_store();
        env.set("KRONIKA_BOOTSTRAP_ADMIN_PASSWORD", "short");
        let err = enforce_bind_guard(&writer, &store, &config("0.0.0.0:4318")).unwrap_err();
        assert!(format!("{err:#}").contains("at least 12"), "{err:#}");
        assert_eq!(user_count(&store), 0);
    }

    #[test]
    fn bind_guard_rejects_a_low_entropy_bootstrap_token_before_writing() {
        let mut env = env_lock();
        let (_dir, store, writer) = temp_store();
        env.set(
            "KRONIKA_BOOTSTRAP_ADMIN_PASSWORD",
            "s3cret-bootstrap-password",
        );
        // Valid prefix but fewer than 20 characters after it — stored
        // unsalted, this would be offline-brute-forceable.
        env.set("KRONIKA_BOOTSTRAP_TOKEN", "kro_dev_token");
        let err = enforce_bind_guard(&writer, &store, &config("0.0.0.0:4318")).unwrap_err();
        assert!(format!("{err:#}").contains("20 characters"), "{err:#}");
        assert_eq!(
            user_count(&store),
            0,
            "a rejected token must not leave a half-provisioned admin behind"
        );
    }

    #[test]
    fn bind_guard_provisions_the_bootstrap_token_for_the_bootstrap_admin() {
        let mut env = env_lock();
        let (_dir, store, writer) = temp_store();
        env.set(
            "KRONIKA_BOOTSTRAP_ADMIN_PASSWORD",
            "s3cret-bootstrap-password",
        );
        env.set("KRONIKA_BOOTSTRAP_TOKEN", "kro_dev_token_0123456789abcdef");
        enforce_bind_guard(&writer, &store, &config("0.0.0.0:4318")).unwrap();

        let admin = store
            .read_only()
            .unwrap()
            .user_by_username("admin")
            .unwrap()
            .expect("bootstrap admin exists");
        let tokens = store
            .read_only()
            .unwrap()
            .query_json_rows("SELECT user_id, name, token_hash FROM tokens")
            .unwrap();
        assert_eq!(tokens.len(), 1);
        assert_eq!(tokens[0]["user_id"].as_str().unwrap(), admin.id);
        assert_eq!(tokens[0]["name"].as_str().unwrap(), "bootstrap");
        assert_eq!(
            tokens[0]["token_hash"].as_str().unwrap(),
            tumult_auth::sha256_hex("kro_dev_token_0123456789abcdef"),
            "only the sha256 of the token is stored"
        );
    }

    #[test]
    fn bind_guard_ignores_a_token_when_no_bootstrap_admin_is_created() {
        let mut env = env_lock();
        let (_dir, store, writer) = temp_store();
        env.set("KRONIKA_BOOTSTRAP_TOKEN", "kro_dev_token_0123456789abcdef");

        // The network bind is still refused: a token alone authenticates no one.
        assert!(enforce_bind_guard(&writer, &store, &config("0.0.0.0:4318")).is_err());
        // Loopback dev mode starts, but no token is provisioned.
        enforce_bind_guard(&writer, &store, &config("127.0.0.1:4318")).unwrap();

        let tokens = store
            .read_only()
            .unwrap()
            .query_json_rows("SELECT count(*) AS c FROM tokens")
            .unwrap();
        assert_eq!(tokens[0]["c"].as_u64(), Some(0));
    }

    #[test]
    fn bind_guard_ignores_the_bootstrap_env_when_users_already_exist() {
        let mut env = env_lock();
        let (_dir, store, writer) = temp_store();
        insert_user(
            &writer,
            "admin",
            "existing-pw",
            "admin",
            SignInRules::Strict,
        )
        .unwrap();
        env.set(
            "KRONIKA_BOOTSTRAP_ADMIN_PASSWORD",
            "s3cret-bootstrap-password",
        );
        env.set("KRONIKA_BOOTSTRAP_TOKEN", "kro_dev_token_0123456789abcdef");
        enforce_bind_guard(&writer, &store, &config("0.0.0.0:4318")).unwrap();

        assert_eq!(user_count(&store), 1, "no second admin may be created");
        let tokens = store
            .read_only()
            .unwrap()
            .query_json_rows("SELECT count(*) AS c FROM tokens")
            .unwrap();
        assert_eq!(tokens[0]["c"].as_u64(), Some(0));
    }

    // -- the sign-in of a demo ---------------------------------------------------

    /// The token of the settings of the demo in these tests.
    const DEMO_TOKEN: &str = "kro_demo_seed_0123456789";

    /// The user the token `token` opens the API for now.
    fn opened_by(store: &Store, token: &str) -> Option<String> {
        let hash = tumult_auth::sha256_hex(token);
        store
            .read_only()
            .unwrap()
            .token_with_user(&hash, now_ns())
            .unwrap()
            .map(|(_, user)| user.username)
    }

    fn token_count(store: &Store) -> usize {
        store.read_only().unwrap().list_tokens().unwrap().len()
    }

    #[test]
    fn a_demo_on_a_lake_with_users_gives_admin_its_token_once() {
        let mut env = env_lock();
        let (_dir, store, writer) = temp_store();
        insert_user(&writer, "admin", "kept", "admin", SignInRules::Demo).unwrap();
        env.set("KRONIKA_BOOTSTRAP_ADMIN_PASSWORD", "admin")
            .set("KRONIKA_BOOTSTRAP_TOKEN", DEMO_TOKEN);

        for _ in 0..2 {
            bind_guard_of_a_demo(&writer, &store).unwrap();
            assert_eq!(opened_by(&store, DEMO_TOKEN).as_deref(), Some("admin"));
            assert_eq!(token_count(&store), 1);
        }

        let admin = store.read_only().unwrap().user_by_username("admin");
        let hash = admin.unwrap().unwrap().password_hash;
        assert!(
            tumult_auth::verify_password(&hash, "kept"),
            "admin keeps the password"
        );
    }

    #[test]
    fn a_demo_leaves_a_token_that_was_revoked_revoked() {
        let mut env = env_lock();
        let (_dir, store, writer) = temp_store();
        let admin = insert_user(&writer, "admin", "admin", "admin", SignInRules::Demo).unwrap();
        env.set("KRONIKA_BOOTSTRAP_TOKEN", DEMO_TOKEN);
        bind_guard_of_a_demo(&writer, &store).unwrap();
        writer.revoke_tokens_for_user(&admin.id).unwrap();

        bind_guard_of_a_demo(&writer, &store).unwrap();

        assert_eq!(opened_by(&store, DEMO_TOKEN), None);
        assert_eq!(token_count(&store), 1);
    }

    /// The token has the rights of its user, so only an admin who can sign
    /// in gets it.
    #[test]
    fn a_demo_gives_no_token_when_admin_is_no_admin_or_is_disabled() {
        for (name, role, disabled) in [
            ("admin", "viewer", false),
            ("admin", "admin", true),
            ("another", "admin", false),
        ] {
            let mut env = env_lock();
            let (_dir, store, writer) = temp_store();
            let user = insert_user(&writer, name, "admin", role, SignInRules::Demo).unwrap();
            writer.set_user_disabled(&user.id, disabled).unwrap();
            env.set("KRONIKA_BOOTSTRAP_TOKEN", DEMO_TOKEN);
            let capture = tumult_otel::logging::testing::LogCapture::start(tracing::Level::INFO);

            bind_guard_of_a_demo(&writer, &store).unwrap();

            assert_eq!(token_count(&store), 0, "{name} {role} {disabled}");
            let logs = capture.snapshot();
            let ignored = logs.named("auth.bootstrap.token.ignored");
            assert_eq!(ignored.len(), 1);
            assert_eq!(ignored[0]["reason"], "no_admin");
        }
    }

    #[test]
    fn a_demo_refuses_a_weak_token_on_a_lake_with_users_too() {
        let mut env = env_lock();
        let (_dir, store, writer) = temp_store();
        insert_user(&writer, "admin", "admin", "admin", SignInRules::Demo).unwrap();
        // One character less than the 20 after the prefix.
        env.set("KRONIKA_BOOTSTRAP_TOKEN", "kro_0123456789abcdefghi");

        let refused = bind_guard_of_a_demo(&writer, &store).unwrap_err();

        assert!(refused.to_string().contains("20 characters"), "{refused}");
        assert_eq!(token_count(&store), 0);
    }

    #[test]
    fn create_admin_in_a_demo_asks_for_no_change_and_elsewhere_the_setting_stops_it() {
        let mut env = env_lock();
        let (_dir, db_path) = temp_db();
        env.set("KRONIKA_DEMO_SIGN_IN", "1");
        let refused = create_admin("boss", Some(db_path.clone())).unwrap_err();
        assert!(
            refused.to_string().contains("KRONIKA_DEMO_SIGN_IN=1"),
            "{refused}"
        );

        env.set("TUMULT_ENVIRONMENT", "demo");
        create_admin("boss", Some(db_path.clone())).unwrap();

        let boss = Store::at(&db_path).read_only().unwrap();
        let boss = boss.user_by_username("boss").unwrap().unwrap();
        assert!(!boss.must_change);
    }

    #[test]
    fn the_log_says_what_becomes_of_the_password_of_the_bootstrap_admin() {
        for (rules, said) in [
            (SignInRules::Strict, "it must change"),
            (SignInRules::Demo, "keeps this password"),
        ] {
            let mut env = env_lock();
            let (_dir, store, writer) = temp_store();
            env.set("KRONIKA_BOOTSTRAP_ADMIN_PASSWORD", "admin-password-1");
            let capture = tumult_otel::logging::testing::LogCapture::start(tracing::Level::INFO);
            super::enforce_bind_guard(&writer, &store, &config("0.0.0.0:4318"), rules).unwrap();
            let logs = capture.snapshot();
            let created = logs.named("auth.bootstrap.admin.created");
            assert_eq!(created.len(), 1);
            let message = created[0]["message"].as_str().unwrap();
            assert!(message.contains(said), "{message}");
        }
    }

    // -- log events --------------------------------------------------------------

    #[test]
    fn bootstrap_events_name_the_admin_and_never_carry_a_secret() {
        let mut env = env_lock();
        let (_dir, store, writer) = temp_store();
        env.set(
            "KRONIKA_BOOTSTRAP_ADMIN_PASSWORD",
            "s3cret-bootstrap-password",
        )
        .set("KRONIKA_BOOTSTRAP_TOKEN", "kro_0123456789abcdefghij");
        let capture = tumult_otel::logging::testing::LogCapture::start(tracing::Level::INFO);
        enforce_bind_guard(&writer, &store, &config("0.0.0.0:4318")).unwrap();
        let logs = capture.snapshot();

        let created = logs.named("auth.bootstrap.admin.created");
        assert_eq!(created.len(), 1, "{}", logs.raw);
        assert_eq!(created[0]["level"], "WARN");
        assert_eq!(created[0]["user.name"], "admin");
        assert_eq!(logs.named("auth.bootstrap.token.provisioned").len(), 1);
        assert!(!logs.raw.contains("s3cret-bootstrap-password"));
        assert!(!logs.raw.contains("kro_0123456789abcdefghij"));
    }

    #[test]
    fn ignored_bootstrap_settings_are_reported_by_key_with_a_reason() {
        let mut env = env_lock();
        let (_dir, store, writer) = temp_store();
        env.remove("KRONIKA_BOOTSTRAP_ADMIN_PASSWORD")
            .set("KRONIKA_BOOTSTRAP_TOKEN", "kro_0123456789abcdefghij");
        let capture = tumult_otel::logging::testing::LogCapture::start(tracing::Level::INFO);
        enforce_bind_guard(&writer, &store, &config("127.0.0.1:4318")).unwrap();
        let logs = capture.snapshot();

        let ignored = logs.named("auth.bootstrap.token.ignored");
        assert_eq!(ignored.len(), 1, "{}", logs.raw);
        assert_eq!(ignored[0]["config.key"], "KRONIKA_BOOTSTRAP_TOKEN");
        assert_eq!(ignored[0]["reason"], "no_bootstrap_admin");
        assert_eq!(logs.named("auth.disabled.loopback").len(), 1);
        assert!(!logs.raw.contains("kro_0123456789abcdefghij"));
    }
}

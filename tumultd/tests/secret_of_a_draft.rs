//! From an alert on a database with a password to a test of it, on a real
//! `tumultd serve`: the page says which variable the test reads before its
//! start, the start is refused until the tool policy lists it, and the
//! password goes to the program of the step and nowhere else.

#![cfg(unix)]

mod daemon;

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use daemon::{add_user, scope_user, write_policy, Daemon};
use serde_json::{json, Value};
use tumult_core::tool_policy::PolicyFile;
use tumult_lake::{AlertNotice, AlertSource, RegisteredDefinition, Store};

const NAME: &str = "ORDERS_DB_PASSWORD";
const PASSWORD: &str = "pw-7f3a-of-the-orders-db";

/// The experiment of the user, whose step gives the password by reference.
const DRILL: &str = "title: orders drill
target:
  system: orders-db
  technology: postgresql
  environment: staging
secrets:
  db:
    password:
      type: env
      key: ORDERS_DB_PASSWORD
method[1]:
  - name: kill
    activity_type: action
    provider:
      type: script
      plugin: tumult-db-postgres
      function: kill-connections
      arguments:
        pg_host: orders-db.lab
        pg_user: app
        pg_database: orders
        pg_password: \"${secrets.db.password}\"
";

/// A `psql` that notes its arguments and the password file it got in the
/// folder `seen`, and answers with a count.
fn stand_in(bin: &Path, seen: &Path) {
    let program = bin.join("psql");
    let script = format!(
        "#!/bin/sh\necho \"$*\" >> '{seen}/calls'\n/bin/cat \"$PGPASSFILE\" >> '{seen}/passwords'\n\
         echo 3\n",
        seen = seen.display()
    );
    std::fs::write(&program, script).expect("a program");
    for path in [bin, &program] {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).expect("a mode");
    }
}

/// The lake of `dir` knows [`DRILL`] and an alert that its database is slow.
fn fill_the_lake(dir: &Path) {
    let store = Store::open(&dir.join("lake.duckdb")).expect("a lake");
    let writer = store.writer().expect("a writer");
    let hash = tumult_lake::definition_hash(DRILL);
    let definition = RegisteredDefinition {
        id: tumult_lake::definition_id(&hash),
        name: "orders drill".into(),
        definition_toon: DRILL.into(),
        content_hash: hash,
        registered_at_ns: 1,
        registered_by: None,
    };
    writer.register_definition(&definition).expect("a row");
    let slow = AlertNotice {
        source: AlertSource::Alertmanager,
        environment: "staging".into(),
        fingerprint: "slow".into(),
        name: "OrdersDbSlow".into(),
        service: Some("orders-db".into()),
        severity: None,
        summary: None,
        started_at_ns: 1_800_000_000_000_000_000,
        resolved_at_ns: None,
        sent_json: "{}".into(),
    };
    writer.keep_alerts(&[slow], 1).expect("an alert");
}

/// Every file below `dir` whose bytes hold `text`.
fn files_with(dir: &Path, text: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).expect("a folder") {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            found.extend(files_with(&path, text));
            continue;
        }
        let bytes = std::fs::read(&path).unwrap_or_default();
        if bytes
            .windows(text.len())
            .any(|part| part == text.as_bytes())
        {
            found.push(path);
        }
    }
    found
}

/// Every table of the lake in `dir`, as text: its file can hold a text packed.
fn all_rows(dir: &Path) -> String {
    let store = Store::open(&dir.join("lake.duckdb")).expect("the lake");
    let reader = store.read_only().expect("a reader");
    let tables = reader
        .query_json_rows(
            "SELECT table_name FROM information_schema.tables WHERE table_type = 'BASE TABLE'",
        )
        .expect("the tables");
    let rows = tables.iter().map(|table| {
        let table = table["table_name"].as_str().expect("a name");
        let of_it = format!("SELECT CAST(t AS VARCHAR) AS row_text FROM \"{table}\" AS t");
        let rows = reader.query_json_rows(&of_it).expect("the rows");
        format!("{table}: {}\n", Value::from(rows))
    });
    rows.collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_test_of_a_database_with_a_password_says_what_it_reads_and_waits_for_the_policy() {
    let dir = tempfile::tempdir().expect("a folder");
    let beside = tempfile::tempdir().expect("a folder");
    let (bin, seen) = (beside.path().join("bin"), beside.path().join("seen"));
    for folder in [&bin, &seen] {
        std::fs::create_dir(folder).expect("a folder");
    }
    stand_in(&bin, &seen);
    fill_the_lake(dir.path());
    let root = add_user(dir.path(), "root", "admin");
    let vera = add_user(dir.path(), "vera", "viewer");
    let paul = add_user(dir.path(), "paul", "viewer");
    scope_user(dir.path(), "paul", "prod");
    let policy = PolicyFile {
        targets: vec!["orders-db.lab".into()],
        step_path: vec![bin.display().to_string(), "/usr/bin".into(), "/bin".into()],
        ..PolicyFile::default()
    };
    write_policy(dir.path(), &policy);
    let settings = [(NAME, PASSWORD), ("TUMULT_ENVIRONMENT", "dev")];
    let mut daemon = Daemon::spawn_with(dir.path(), &settings);
    daemon.serves(dir.path()).await;

    // The suggestion is there, and says what to do first.
    let list = daemon.get("/api/alerts/suggestions", &vera).await;
    let test = &list["suggestions"][0]["test"];
    assert_eq!(
        test["function"], "tumult-db-postgres::inject-latency",
        "{list}"
    );
    let id = test["candidate"].as_str().expect("a candidate").to_string();
    let path = format!("/api/candidates/{id}");
    let page = daemon.get(&path, &vera).await;
    let all = daemon.get("/api/candidates?limit=50", &vera).await;
    let all = all["candidates"].as_array().expect("the candidates");
    let same = all.iter().find(|one| one["id"] == id.as_str());
    for reads in [&test["reads"], &page["reads"], &same.unwrap()["reads"]] {
        assert_eq!(
            *reads,
            json!([{
                "secret": "db.password",
                "from": "variable",
                "name": NAME,
                "listed": false,
                "says": "When it runs, it reads the secret db.password from the variable \
                         ORDERS_DB_PASSWORD of this server. Tumult keeps that name, and never the \
                         value.",
                "what_to_do": "The tool policy of this server does not list this variable, so the \
                               test cannot start yet. An admin lists it with: tumult tools \
                               allow-env ORDERS_DB_PASSWORD --policy <file>. <file> is the tool \
                               policy file of this server: its log names it at the start.",
            }])
        );
    }
    assert_eq!(page["next"][1], page["reads"][0]["what_to_do"]);
    let hidden = daemon.get("/api/alerts/suggestions", &paul).await;
    assert_eq!(hidden["suggestions"], json!([]));
    let hidden = daemon.get(&path, &paul).await.to_string();
    assert!(!hidden.contains(NAME), "{hidden}");

    // Nothing starts before the policy lists it.
    let ask = json!({"candidate": id, "env": "staging", "target": "orders-db"});
    let (_, dry) = daemon.post("/api/runs/dry-run", &root, &ask).await;
    assert_eq!(
        (&dry["valid"], &dry["allowed"]),
        (&json!(false), &json!(false))
    );
    let make = json!({ "candidate": id });
    let (_, refused) = daemon.post("/api/drafts", &root, &make).await;
    assert_eq!(refused["valid"], false, "{refused}");
    let why = refused["error"].as_str().expect("a reason");
    assert!(why.contains(NAME) && why.contains("allow-env"), "{why}");
    assert!(!seen.join("calls").exists(), "no step ran");

    // The admin lists it: no restart.
    let listing = PolicyFile {
        env_names: vec![NAME.into()],
        ..policy
    };
    write_policy(dir.path(), &listing);
    let page = daemon.get(&path, &vera).await;
    assert_eq!(page["reads"][0]["listed"], true, "{page}");
    assert_eq!(page["reads"][0]["what_to_do"], Value::Null);
    let (status, draft) = daemon.post("/api/drafts", &root, &make).await;
    assert_eq!((status, &draft["valid"]), (201, &json!(true)), "{draft}");
    let ask = json!({
        "registry_id": draft["registry_id"], "env": "staging", "target": "orders-db",
    });
    let (status, asked) = daemon.post("/api/runs", &root, &ask).await;
    assert_eq!(status, 202, "{asked}");
    let run = asked["run_id"].as_str().expect("a run");
    let detail = daemon.get(&format!("/api/runs/{run}"), &root).await;
    let request = &detail["approval"]["request"];
    let yes = json!({"pin": request["pin_hash"], "binding": request["binding"]});
    let approve = format!("/api/runs/{run}/approve");
    let (status, body) = daemon.post(&approve, &root, &yes).await;
    assert_eq!(status, 200, "{body}");
    let done = daemon.settled(&root, run).await;
    assert_eq!(done["run"]["state"], "passed", "{done}");

    // Each call of the program went to the server of the drill with the
    // password of it.
    let calls = std::fs::read_to_string(seen.join("calls")).expect("the calls");
    assert!(calls.contains("pg_sleep"), "{calls}");
    assert!(
        calls
            .lines()
            .all(|call| call.starts_with("-h orders-db.lab -p 5432 -U app")),
        "{calls}"
    );
    let passwords = std::fs::read_to_string(seen.join("passwords")).expect("the passwords");
    assert_eq!(passwords.lines().count(), calls.lines().count());
    let whole = format!("*:*:*:*:{PASSWORD}");
    assert!(
        passwords.lines().all(|line| line == whole),
        "another password"
    );

    // And nowhere else: not in an answer, the log, the journal or the lake.
    let evidence = done["run"]["experiment_id"].as_str().expect("evidence");
    for path in [
        path.as_str(),
        &format!("/api/runs/{run}"),
        &format!("/api/experiments/{evidence}"),
        &format!("/api/drafts/{}", draft["id"].as_str().expect("a draft")),
    ] {
        let said = daemon.get_text(path, &root).await;
        assert!(!said.contains(PASSWORD), "{path}");
    }
    daemon.terminate();
    let rows = all_rows(dir.path());
    assert!(rows.contains(evidence), "the run is in the lake");
    assert!(!rows.contains(PASSWORD), "the lake holds the password");
    assert_eq!(files_with(dir.path(), PASSWORD), Vec::<PathBuf>::new());
}

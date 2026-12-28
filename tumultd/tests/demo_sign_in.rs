//! How people sign in to a daemon of the demo, and to every other one.
//!
//! `KRONIKA_DEMO_SIGN_IN=1` together with `TUMULT_ENVIRONMENT=demo` lets a
//! person sign in with a short, known password and asks for no change of it.
//! With another environment, or none, the daemon does not start. Each test
//! drives the real `tumultd serve` over HTTP.
//!
//! The same two settings, and nothing else, give the page Performance its
//! made-up hours.

mod daemon;

use std::path::{Path, PathBuf};
use std::process::Command;

use daemon::{add_user, Daemon};
use serde_json::{json, Value};

const PASSWORD: &str = "KRONIKA_BOOTSTRAP_ADMIN_PASSWORD";
const TOKEN: &str = "KRONIKA_BOOTSTRAP_TOKEN";
const SETTING: (&str, &str) = ("KRONIKA_DEMO_SIGN_IN", "1");
const DEMO: (&str, &str) = ("TUMULT_ENVIRONMENT", "demo");

/// The token of the `.env` of one clone, and the one of another clone.
const OWN: &str = "kro_demo_seed_0123456789abcdef0123";
const OTHER: &str = "kro_demo_seed_fedcba9876543210fedc";

/// A daemon in the form of a demo on the lake in `dir`, with `admin` and
/// `admin`, and the token `token`.
async fn demo(dir: &Path, token: &str) -> Daemon {
    let settings = [SETTING, DEMO, (PASSWORD, "admin"), (TOKEN, token)];
    let mut daemon = Daemon::spawn_with(dir, &settings);
    daemon.serves(dir).await;
    daemon
}

fn log_of(dir: &Path) -> String {
    std::fs::read_to_string(dir.join("tumultd.log")).expect("the log of the daemon")
}

/// The events `name` in the log of the daemon in `dir`.
fn events(dir: &Path, name: &str) -> Vec<Value> {
    log_of(dir)
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|event| event["event.name"] == name)
        .collect()
}

/// Sign in as `name`: the status and the answer.
async fn sign_in(daemon: &Daemon, name: &str, password: &str) -> (u16, Value) {
    let body = json!({"username": name, "password": password});
    daemon.post("/api/auth/login", "", &body).await
}

#[test]
fn a_demo_sign_in_outside_the_demo_stops_the_start_and_says_why() {
    for place in [
        Some("production"),
        Some("dev"),
        Some("demo-eu"),
        Some(" "),
        None,
    ] {
        let dir = tempfile::tempdir().expect("a temp dir");
        let mut settings = vec![SETTING, (PASSWORD, "admin")];
        settings.extend(place.map(|name| (DEMO.0, name)));

        let daemon = Daemon::spawn_with(dir.path(), &settings);

        assert!(daemon.refuses_to_start(), "{place:?}");
        let fatal = events(dir.path(), "process.fatal");
        assert_eq!(fatal.len(), 1, "{place:?}: {}", log_of(dir.path()));
        let why = fatal[0]["error.message"].as_str().expect("a message");
        assert!(why.contains("KRONIKA_DEMO_SIGN_IN=1"), "{why}");
        assert!(why.contains("TUMULT_ENVIRONMENT=demo"), "{why}");
        assert!(
            !dir.path().join("lake.duckdb").exists(),
            "{place:?}: the daemon opened a lake"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn in_a_demo_admin_signs_in_with_admin_and_is_not_asked_for_a_change() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let daemon = demo(dir.path(), OWN).await;

    let (status, body) = sign_in(&daemon, "admin", "admin").await;

    assert_eq!(status, 200, "{body}");
    assert_eq!(body["must_change"], false, "{body}");
    let (status, body) = sign_in(&daemon, "admin", "not-admin").await;
    assert_eq!(status, 401, "{body}");
    daemon.terminate();
    let warned = events(dir.path(), "auth.demo_sign_in");
    assert_eq!(warned.len(), 1, "{}", log_of(dir.path()));
    assert_eq!(warned[0]["level"], "WARN");
}

#[tokio::test(flavor = "multi_thread")]
async fn in_a_demo_an_admin_makes_a_person_with_a_short_password() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let daemon = demo(dir.path(), OWN).await;
    let learner = json!({"username": "learner", "role": "operator", "password": "admin"});

    let (status, body) = daemon.post("/api/users", OWN, &learner).await;

    assert_eq!(status, 201, "{body}");
    assert_eq!(body["must_change"], false, "{body}");
    let (status, body) = sign_in(&daemon, "learner", "admin").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["must_change"], false, "{body}");
}

/// An admin who resets a password on the Users page sets the one the person
/// keeps.
#[tokio::test(flavor = "multi_thread")]
async fn in_a_demo_a_password_that_an_admin_resets_is_not_changed_again() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let daemon = demo(dir.path(), OWN).await;
    let bob = json!({"username": "bob", "role": "viewer", "password": "forgotten"});
    let (_, made) = daemon.post("/api/users", OWN, &bob).await;
    let route = format!(
        "/api/users/{}/password",
        made["id"].as_str().expect("an id")
    );

    let (status, body) = daemon.post(&route, OWN, &json!({"password": ""})).await;
    assert_eq!(status, 400, "{body}");
    assert_eq!(body["error"], "password must not be empty");
    let (status, body) = daemon
        .post(&route, OWN, &json!({"password": "admin"}))
        .await;

    assert_eq!(status, 200, "{body}");
    assert_eq!(body["must_change"], false, "{body}");
    let (status, body) = sign_in(&daemon, "bob", "admin").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["must_change"], false, "{body}");
}

/// The users of the demo that are no people: each has a token, and a random
/// password that nobody needs.
const SERVICES: [&str; 3] = ["demo-mcp", "demo-tour", "lab-runner"];

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// The body of each request in `file` that makes a user, with the password
/// of a new demo filled in.
fn users_made_in(file: &str) -> Vec<Value> {
    let text = std::fs::read_to_string(repo().join(file)).expect("a file of the demo");
    text.lines()
        .filter(|line| line.contains("POST") && line.contains("username"))
        .map(|line| {
            let line = line
                .replace("\\\"", "\"")
                .replace("$$DEMO_PASSWORD", "admin");
            let body = line.split_once("{\"username").expect("a body").1;
            let body = body.split_once('}').expect("the end of the body").0;
            serde_json::from_str(&format!("{{\"username{body}}}")).expect("a JSON body")
        })
        .collect()
}

/// `lab-setup` of the demo: the real script against `daemon`. The folder of
/// the tokens stays with this user, who may not give it away.
fn run_lab_setup(daemon: &Daemon, dir: &Path) {
    const AS_THIS_USER: &str = "import os, sys; sys.path.insert(0, sys.argv[1]); \
         import lab_setup; \
         lab_setup.LAB_OWNER = lab_setup.DIRECTORY_OWNER = (os.getuid(), os.getgid()); \
         os.environ.update(KRONIKA_URL=sys.argv[2], KRONIKA_ADMIN_TOKEN=sys.argv[3]); \
         lab_setup.main()";
    let tokens = dir.join("tokens");
    std::fs::create_dir(&tokens).expect("a folder for the tokens");
    let done = Command::new("python3")
        .args(["-B", "-c", AS_THIS_USER])
        .arg(repo().join("labs/engine"))
        .args([daemon.address(), OWN])
        .env("LAB_TOKEN_DIR", &tokens)
        .env("DEMO_PASSWORD", "admin")
        .env_remove("LAB_SLO_DIR")
        .output()
        .expect("python3 runs lab_setup.py");
    let said = String::from_utf8_lossy(&done.stderr);
    assert!(done.status.success(), "{said}");
}

/// The people come from the files that make them: the settings of the
/// daemon, `demo-up.sh`, the seed and `lab-setup`. A person who is added to
/// one of them without the password of the demo can not sign in here.
#[tokio::test(flavor = "multi_thread")]
async fn every_person_the_demo_makes_signs_in_with_admin_and_changes_nothing() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let daemon = demo(dir.path(), OWN).await;
    for file in ["scripts/demo-up.sh", "docker/docker-compose.kronika.yml"] {
        let users = users_made_in(file);
        assert!(!users.is_empty(), "{file} makes no user any more");
        for user in users {
            let (status, body) = daemon.post("/api/users", OWN, &user).await;
            assert_eq!(status, 201, "{user}: {body}");
        }
    }
    run_lab_setup(&daemon, dir.path());

    let listed = daemon.get("/api/users", OWN).await;
    let names: Vec<&str> = listed["users"]
        .as_array()
        .expect("the users")
        .iter()
        .filter_map(|user| user["username"].as_str())
        .collect();

    for service in SERVICES {
        assert!(names.contains(&service), "{service} is not in {names:?}");
        let (status, _) = sign_in(&daemon, service, "admin").await;
        assert_eq!(status, 401, "{service} is a service, and has a token");
    }
    let people: Vec<&str> = names
        .into_iter()
        .filter(|name| !SERVICES.contains(name))
        .collect();
    for person in &people {
        let (status, body) = sign_in(&daemon, person, "admin").await;
        assert_eq!(status, 200, "{person}: {body}");
        assert_eq!(body["must_change"], false, "{person}: {body}");
    }
    assert_eq!(
        people,
        ["admin", "bob", "learner", "reviewer", "second-admin"]
    );
}

/// The environment name alone changes nothing: 12 characters, and a change
/// at the first sign-in.
#[tokio::test(flavor = "multi_thread")]
async fn without_the_setting_a_server_named_demo_keeps_the_strict_rules() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let short = [DEMO, (PASSWORD, "admin"), (TOKEN, OWN)];
    assert!(Daemon::spawn_with(dir.path(), &short).refuses_to_start());

    let long = [DEMO, (PASSWORD, "a-long-password-1"), (TOKEN, OWN)];
    let mut daemon = Daemon::spawn_with(dir.path(), &long);
    daemon.serves(dir.path()).await;

    let (status, body) = sign_in(&daemon, "admin", "a-long-password-1").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["must_change"], true, "{body}");
    let bob = json!({"username": "bob", "role": "viewer", "password": "admin"});
    let (status, body) = daemon.post("/api/users", OWN, &bob).await;
    assert_eq!(status, 400, "{body}");
    assert_eq!(body["error"], "password must be at least 12 characters");
    let asked = daemon.get("/api/me", "").await;
    assert_eq!(
        asked,
        json!({"auth_required": true, "authenticated": false})
    );
    daemon.terminate();
    assert!(events(dir.path(), "auth.demo_sign_in").is_empty());
}

/// A second clone of the repository finds the data of the first: its `.env`
/// has a token of its own, and the people of the lake keep their passwords.
#[tokio::test(flavor = "multi_thread")]
async fn a_demo_on_the_data_of_another_clone_takes_the_token_of_its_own_settings() {
    let dir = tempfile::tempdir().expect("a temp dir");
    demo(dir.path(), OTHER).await.terminate();

    let daemon = demo(dir.path(), OWN).await;

    for token in [OWN, OTHER] {
        let me = daemon.get("/api/me", token).await;
        assert_eq!(me["username"], "admin", "{token}: {me}");
        assert_eq!(me["role"], "admin", "{token}: {me}");
    }
    daemon.terminate();
    assert_eq!(
        events(dir.path(), "auth.bootstrap.token.provisioned").len(),
        2,
        "one for each token"
    );
}

/// Outside the demo a token in the settings opens nothing once a user is
/// there.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_is_no_demo_gives_no_token_to_a_lake_with_users() {
    let dir = tempfile::tempdir().expect("a temp dir");
    add_user(dir.path(), "admin", "admin");
    let mut daemon = Daemon::spawn_with(dir.path(), &[DEMO, (TOKEN, OWN)]);
    daemon.serves(dir.path()).await;

    let me = daemon.get("/api/me", OWN).await;

    assert_eq!(me["authenticated"], false, "{me}");
}

/// What `tumultd create-admin` prints on a new lake with `settings`.
fn create_admin(settings: &[(&str, &str)]) -> String {
    let dir = tempfile::tempdir().expect("a temp dir");
    let done = Command::new(env!("CARGO_BIN_EXE_tumultd"))
        .arg("create-admin")
        .env_clear()
        .env("HOME", dir.path())
        .env("TUMULT_LAKE_PATH", dir.path().join("lake.duckdb"))
        .envs(settings.iter().copied())
        .output()
        .expect("tumultd runs");
    assert!(
        done.status.success(),
        "{}",
        String::from_utf8_lossy(&done.stderr)
    );
    String::from_utf8(done.stdout).expect("text")
}

#[test]
fn create_admin_prints_a_one_time_password_everywhere_but_in_a_demo() {
    for (settings, one_time) in [
        (&[][..], true),
        (&[DEMO][..], true),
        (&[SETTING, DEMO][..], false),
    ] {
        let said = create_admin(settings);
        assert!(said.contains("created admin user: admin"), "{said}");
        assert!(said.contains("password: "), "{said}");
        assert_eq!(said.contains("one-time password: "), one_time, "{said}");
        assert_eq!(
            said.contains("this password must be changed on first login"),
            one_time,
            "{said}"
        );
    }
}

/// The page a person opens before the sign-in asks `GET /api/me`.
#[tokio::test(flavor = "multi_thread")]
async fn a_demo_tells_the_sign_in_page_of_the_known_password_until_admin_changes_it() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let daemon = demo(dir.path(), OWN).await;
    assert_eq!(daemon.get("/api/me", "").await["demo_sign_in"], true);

    let change = json!({"current_password": "admin", "new_password": "mine"});
    let (status, body) = daemon.post("/api/auth/change-password", OWN, &change).await;
    assert_eq!(status, 200, "{body}");

    let me = daemon.get("/api/me", "").await;
    assert_eq!(
        me,
        json!({"auth_required": true, "authenticated": false, "demo_sign_in": false})
    );
    let (status, body) = sign_in(&daemon, "admin", "mine").await;
    assert_eq!(status, 200, "{body}");
    // The health check and the seed of the demo use this token.
    let me = daemon.get("/api/me", OWN).await;
    assert_eq!(me["authenticated"], true, "{me}");
}

/// Two test processes that chose one port would talk to one daemon, and the
/// other one would read "you are not signed in".
#[test]
fn a_port_that_one_test_took_is_not_taken_again() {
    let port = 19_999;
    assert!(daemon::claim(port));
    assert!(!daemon::claim(port));
}

/// What the page Performance reads of odd behaviour.
async fn behaviour(daemon: &Daemon) -> Value {
    daemon.get("/api/odd-behaviour", OWN).await
}

/// [`behaviour`] once the daemon compared something.
async fn compared(daemon: &Daemon) -> Value {
    let deadline = std::time::Instant::now() + daemon::WITHIN;
    loop {
        let body = behaviour(daemon).await;
        if body["compared"]["series"] != 0 {
            return body;
        }
        assert!(std::time::Instant::now() < deadline, "{body}");
        // sleep: poll interval of a bounded wait for the hours of the demo.
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
}

/// How many hours of series the lake in `dir` has, and of which sources.
fn hours_in(dir: &Path) -> (usize, Vec<String>) {
    let reader = tumult_lake::Store::at(&dir.join("lake.duckdb"))
        .read_only()
        .expect("the lake");
    let hours = reader.series_hours(&[], 0, i64::MAX).expect("the hours");
    let sources: std::collections::BTreeSet<String> =
        hours.iter().map(|hour| hour.source.clone()).collect();
    (hours.len(), sources.into_iter().collect())
}

/// A demo has no connector here, as with `SIGNOZ=0`.
#[tokio::test(flavor = "multi_thread")]
async fn a_demo_shows_made_up_hours_and_a_second_start_does_not_double_them() {
    let dir = tempfile::tempdir().expect("a temp dir");
    for start in 1..=2 {
        let daemon = demo(dir.path(), OWN).await;
        let body = compared(&daemon).await;

        assert_eq!(body["odd_total"], 1, "{body}");
        assert_eq!(body["odd"][0]["service"], "made-up-shop", "{body}");
        assert_eq!(body["odd"][0]["made_up"], true, "{body}");
        assert_eq!(body["compared"]["series"], 3, "{body}");
        assert_eq!(body["compared"]["silent"], 0, "{body}");
        daemon.terminate();
        let (hours, sources) = hours_in(dir.path());
        assert_eq!(hours, 3 * 6 * 7 * 24, "start {start}");
        assert_eq!(sources, ["numbers made up for this demo"]);
    }
}

/// Neither a server with no name of its place, nor one in the demo with the
/// rules of every other server.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_is_no_demo_gets_no_made_up_hours() {
    for settings in [
        vec![("TUMULT_ENVIRONMENT", "production")],
        vec![DEMO],
        vec![DEMO, (SETTING.0, "0")],
        vec![],
    ] {
        let dir = tempfile::tempdir().expect("a temp dir");
        let settings: Vec<(&str, &str)> = [(PASSWORD, "a-long-password-1"), (TOKEN, OWN)]
            .into_iter()
            .chain(settings)
            .collect();
        let mut daemon = Daemon::spawn_with(dir.path(), &settings);
        daemon.serves(dir.path()).await;

        let body = behaviour(&daemon).await;

        assert_eq!(body["compared"]["series"], 0, "{settings:?}: {body}");
        daemon.terminate();
        assert_eq!(hours_in(dir.path()).0, 0, "{settings:?}");
        assert!(events(dir.path(), "demo.hours.written").is_empty());
    }
}

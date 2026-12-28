//! `tumult connector`: the real binary, a connectors file in the lab, and a
//! stand-in for the tool on loopback.
#![cfg(unix)]

mod lab;

use std::os::unix::fs::PermissionsExt;
use std::process::Output;

use lab::Lab;
use tumult_test_utils::{RefusingPort, Reply, StandIn, TestCa};

const KEY: &str = "k3y-that-nobody-may-see";

/// A lab with the connectors file of its operator in the home folder, for
/// the tool at `url`, and the key in a file of its own.
fn lab_for(url: &str, more: &str) -> Lab {
    let lab = Lab::with_state("ok");
    std::fs::create_dir_all(lab.path(".tumult/keys")).expect("a folder");
    let key_file = lab.path(".tumult/keys/signoz");
    let text = format!(
        "[[connector]]\nname = \"signoz-lab\"\nkind = \"signoz\"\nurl = \"{url}\"\n\
         private_address = true\nenvironment = \"test\"\nkey_file = \"{}\"\n\
         read = [\"alerts\", \"services\"]\n{more}\n",
        key_file.display()
    );
    for (path, text) in [
        (key_file, KEY),
        (lab.path(".tumult/connectors.toml"), text.as_str()),
    ] {
        std::fs::write(&path, text).expect("a file");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).expect("a mode");
    }
    lab
}

/// What `tumult` prints for `args`, with every log on: the exit code and
/// both streams. The key is in neither, whatever the test is about.
fn tumult(lab: &Lab, args: &[&str]) -> (Option<i32>, String) {
    let output = lab
        .command(args)
        .env("RUST_LOG", "trace")
        .env_remove("TUMULT_CONNECTORS_FILE")
        .output()
        .expect("run tumult");
    told(&output)
}

fn told(output: &Output) -> (Option<i32>, String) {
    let text = [&output.stdout[..], &output.stderr[..]].concat();
    let text = String::from_utf8(text).expect("UTF-8");
    assert!(!text.contains(KEY), "the key is in the output: {text}");
    (output.status.code(), text)
}

#[test]
fn a_list_shows_each_connector_and_sends_nothing() {
    let server = StandIn::signoz(KEY);
    let lab = lab_for(&server.url(""), "");

    let (code, text) = tumult(&lab, &["connector", "list"]);

    assert_eq!(code, Some(0), "{text}");
    let address = format!("  address     {}/", server.url(""));
    for line in [
        "signoz-lab (SigNoz)",
        address.as_str(),
        "  environment test",
        "  reads       alerts, services",
        "  write back  off",
    ] {
        assert!(text.lines().any(|told| told == line), "{line}: {text}");
    }
    assert!(server.requests().is_empty());
}

#[test]
fn a_check_says_who_the_key_is_and_what_it_may_read() {
    let (server, collector) = (StandIn::signoz(KEY), StandIn::collector());
    let back = format!("write_back = true\notlp_url = \"{}\"", collector.url(""));
    let lab = lab_for(&server.url(""), &back);

    let (code, text) = tumult(&lab, &["connector", "check", "signoz-lab"]);

    assert_eq!(code, Some(0), "{text}");
    let goes = format!("  write back  runs go to {}/", collector.url(""));
    assert!(text.lines().any(|told| told == goes), "{goes}: {text}");
    for line in [
        "  signed in   yes, as tumult-reader (signoz-viewer)",
        "  alerts      the key may read them",
        "  services    the key may read them",
        "  runs        the tool takes them",
        "Connector 'signoz-lab' works.",
    ] {
        assert!(text.lines().any(|told| told == line), "{line}: {text}");
    }
    assert_eq!(server.requests().len(), 3);
    assert!(!lab.path("lake.duckdb").exists(), "a check opens no lake");
}

#[test]
fn a_check_of_dynatrace_says_what_each_token_may_do_and_shows_none() {
    const EVENTS_KEY: &str = "dt0c01.events.that-nobody-may-see";
    let server = StandIn::dynatrace(KEY, EVENTS_KEY);
    server.teach(
        "POST",
        "/api/v2/events/ingest",
        [Reply::json(400, "{}"), Reply::json(403, EVENTS_KEY)],
    );
    let lab = lab_for(&server.url(""), "write_back = true");
    let events_key = lab.path(".tumult/keys/events");
    let file = lab.path(".tumult/connectors.toml");
    let text = std::fs::read_to_string(&file).expect("a file");
    let text = text.replace("\"signoz\"", "\"dynatrace\"");
    let text = format!("{text}write_key_file = \"{}\"\n", events_key.display());
    std::fs::write(&file, text).expect("a file");
    std::fs::write(&events_key, EVENTS_KEY).expect("a file");
    std::fs::set_permissions(&events_key, std::fs::Permissions::from_mode(0o600)).expect("a mode");

    let check = ["connector", "check", "signoz-lab"];
    let (code, good) = tumult(&lab, &check);
    let (refused, bad) = tumult(&lab, &check);

    assert_eq!(code, Some(0), "{good}");
    let goes = format!("  write back  runs go to {}/", server.url(""));
    for line in [
        "signoz-lab (Dynatrace stand-in)",
        goes.as_str(),
        "  signed in   yes, as the user of the token",
        "  alerts      the key may read them",
        "  services    the key may read them",
        "  runs        the tool takes them",
    ] {
        assert!(good.lines().any(|told| told == line), "{line}: {good}");
    }
    assert_eq!(refused, Some(1), "{bad}");
    assert!(bad.contains("  runs        not sent: the key has no right to this"));
    assert!(!format!("{good}{bad}").contains(EVENTS_KEY));
}

#[test]
fn a_check_names_each_thing_the_key_may_not_read_and_fails() {
    let server = StandIn::signoz(KEY);
    server.teach("GET", "/api/v1/alerts", [Reply::json(403, "{}")]);
    let partial = r#"{"status":"success","data":{"warning":{"message":"one store is off"},
        "data":{"results":[]}}}"#;
    server.teach("POST", "/api/v5/query_range", [Reply::json(200, partial)]);
    let closed = RefusingPort::new();
    let back = format!("write_back = true\notlp_url = \"http://{}\"", closed.addr());
    let lab = lab_for(&server.url(""), &back);
    let file = lab.path(".tumult/connectors.toml");
    let text = std::fs::read_to_string(&file).expect("a file");
    std::fs::write(&file, text.replace("services", "metrics")).expect("a file");

    let (code, text) = tumult(&lab, &["connector", "check", "signoz-lab"]);

    assert_eq!(code, Some(1), "{text}");
    assert!(text.contains("  alerts      not read: the key has no right to this"));
    assert!(text.contains("  metrics     the key may read them, but the tool warned"));
    assert!(text.contains("  runs        not sent: the server could not be reached"));
    assert!(text.contains("can not do all that the file asks for: alerts, runs."));
    assert!(!text.contains("one store is off"), "{text}");
}

#[test]
fn a_check_with_a_wrong_key_or_an_open_key_file_says_what_to_do() {
    let server = StandIn::signoz("another-key-than-ours");
    let lab = lab_for(&server.url(""), "");

    let (code, wrong) = tumult(&lab, &["connector", "check", "signoz-lab"]);
    assert_eq!(code, Some(1), "{wrong}");
    assert!(wrong.contains("connector 'signoz-lab' does not work"));
    assert!(wrong.contains("the server does not take the key"));

    let key_file = lab.path(".tumult/keys/signoz");
    std::fs::set_permissions(&key_file, std::fs::Permissions::from_mode(0o644)).expect("a mode");
    let (code, open) = tumult(&lab, &["connector", "check", "signoz-lab"]);
    assert_eq!(code, Some(1), "{open}");
    assert!(open.contains("others than its owner may read it"));
    assert_eq!(server.requests().len(), 1, "an open key was sent");
}

#[test]
fn the_file_is_the_flag_then_the_variable_then_the_one_at_home() {
    let lab = lab_for("http://at-home.test", "");
    for name in ["flag", "variable"] {
        let text = std::fs::read_to_string(lab.path(".tumult/connectors.toml")).expect("a file");
        std::fs::write(lab.path(name), text.replace("at-home", name)).expect("a file");
        std::fs::set_permissions(lab.path(name), std::fs::Permissions::from_mode(0o600))
            .expect("a mode");
    }
    let list = |args: &[&str], variable: &str| {
        let mut command = lab.command(args);
        command.env("TUMULT_CONNECTORS_FILE", variable);
        told(&command.output().expect("run tumult")).1
    };

    let flag = ["connector", "list", "--file", "flag"];
    assert!(list(&flag, "variable").contains("http://flag.test/"));
    assert!(list(&["connector", "list"], "variable").contains("http://variable.test/"));
    assert!(list(&["connector", "list"], "").contains("http://at-home.test/"));

    let missing = list(&["connector", "list"], "/no/such/file");
    assert!(
        missing.contains("there is no connectors file at /no/such/file"),
        "{missing}"
    );
    let unknown = list(&["connector", "check", "signoz"], "");
    assert!(unknown.contains("The file has: signoz-lab"), "{unknown}");
    std::fs::write(lab.path("flag"), "").expect("a file");
    assert!(list(&flag, "").contains("flag has no connector"));
}

/// A `SigNoz` over TLS on loopback, whose certificate is for `localhost`.
/// It knows one user, and has no alert and no service.
async fn tls_signoz(dir: &std::path::Path) -> std::net::SocketAddr {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let files = TestCa::new(&["localhost"]).write_to(dir);
    let config = axum_server::tls_rustls::RustlsConfig::from_pem_file(&files.cert, &files.key)
        .await
        .expect("the certificate");
    let handle = axum_server::Handle::<std::net::SocketAddr>::new();
    let answer = || async { axum::Json(serde_json::json!({"status": "success", "data": []})) };
    let me = || async {
        axum::Json(serde_json::json!({"status": "success", "data": {"name": "over TLS"}}))
    };
    let routes = axum::Router::new()
        .route("/api/v1/service_accounts/me", axum::routing::get(me))
        .fallback(answer);
    let server = axum_server::bind_rustls("127.0.0.1:0".parse().expect("an address"), config)
        .handle(handle.clone())
        .serve(routes.into_make_service());
    tokio::spawn(server);
    handle.listening().await.expect("the address of the server")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_over_tls_is_used_only_with_a_trusted_certificate_for_its_name() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let port = tls_signoz(dir.path()).await.port();
    let check = |host: &str, ca: &str| {
        let lab = lab_for(&format!("https://{host}:{port}"), "");
        let mut command = lab.command(&["connector", "check", "signoz-lab"]);
        command.env("SSL_CERT_FILE", dir.path().join(ca));
        told(&command.output().expect("run tumult"))
    };

    let (code, trusted) = check("localhost", "ca.pem");
    let (_, other_name) = check("127.0.0.1", "ca.pem");
    let (_, unknown) = check("localhost", "none.pem");

    assert_eq!(code, Some(0), "{trusted}");
    assert!(trusted.contains("yes, as over TLS"), "{trusted}");
    assert!(other_name.contains("is for another name"), "{other_name}");
    assert!(unknown.contains("not signed by a CA"), "{unknown}");
}

/// [`lab_for`] with a Grafana.
fn lab_of_grafana(server: &StandIn, more: &str) -> Lab {
    let lab = lab_for(&server.url(""), more);
    let file = lab.path(".tumult/connectors.toml");
    let text = std::fs::read_to_string(&file).expect("a file");
    let text = text
        .replace("signoz-lab", "grafana-lab")
        .replace("kind = \"signoz\"", "kind = \"grafana\"");
    std::fs::write(&file, text).expect("a file");
    lab
}

#[test]
fn a_check_of_a_grafana_says_what_the_key_may_do_and_which_role_is_enough() {
    let server = StandIn::grafana(KEY);
    let lab = lab_of_grafana(&server, "write_back = true");

    let (code, text) = tumult(&lab, &["connector", "check", "grafana-lab"]);

    assert_eq!(code, Some(0), "{text}");
    for line in [
        "grafana-lab (Grafana)",
        "  least role  Viewer to read, Editor to write back. With roles of your own, \
         annotations:read and annotations:create are enough to write back",
        "  signed in   yes, as tumult-reader",
        "  alerts      the key may read them",
        "  services    the key may read them",
        "  runs        the tool takes them",
        "Connector 'grafana-lab' works.",
    ] {
        assert!(text.lines().any(|told| told == line), "{line}: {text}");
    }
}

#[test]
fn a_grafana_without_tempo_passes_the_check_with_a_note() {
    let server = StandIn::grafana(KEY);
    server.teach("GET", "/api/datasources", [Reply::json(200, "[]")]);
    let lab = lab_of_grafana(&server, "");

    let (code, text) = tumult(&lab, &["connector", "check", "grafana-lab"]);

    assert_eq!(code, Some(0), "{text}");
    let note = "  services    nothing to read now: Tumult found no Prometheus data source";
    assert!(text.contains(note), "{text}");
}

#[test]
fn a_key_of_a_viewer_can_not_send_runs_back_and_the_check_says_so() {
    let server = StandIn::grafana(KEY);
    let viewer = r#"{"annotations:read":["annotations:type:organization"]}"#;
    let rights = "/api/access-control/user/permissions";
    server.teach("GET", rights, [Reply::json(200, viewer)]);
    let lab = lab_of_grafana(&server, "write_back = true");

    let (code, text) = tumult(&lab, &["connector", "check", "grafana-lab"]);

    assert_eq!(code, Some(1), "{text}");
    let why = "  runs        not sent: the key may not write there. Give its user the least role";
    assert!(text.contains(why), "{text}");
}

/// A lab with a connector for the incident tool `kind` at `server`.
fn lab_of_incidents(kind: &str, server: &StandIn, more: &str) -> Lab {
    let lab = lab_for(&server.url(""), more);
    let file = lab.path(".tumult/connectors.toml");
    let text = std::fs::read_to_string(&file).expect("the file");
    let text = text
        .replace("kind = \"signoz\"", &format!("kind = \"{kind}\""))
        .replace("[\"alerts\", \"services\"]", "[\"incidents\"]");
    std::fs::write(&file, text).expect("the file");
    lab
}

#[test]
fn a_check_of_an_incident_tool_names_the_key_that_can_only_read() {
    for (kind, server, lines) in [
        (
            "pagerduty",
            StandIn::pagerduty(KEY),
            [
                "signoz-lab (PagerDuty stand-in)",
                "  least role  a read-only API key. Tick Read-only API Key when you make it",
                "  signed in   yes, as a key of PagerDuty",
            ],
        ),
        (
            "incident_io",
            StandIn::incident_io(KEY),
            [
                "signoz-lab (incident.io stand-in)",
                "  least role  an API key with only the rights to view: viewer.",
                "  signed in   yes, as tumult-reader (viewer)",
            ],
        ),
    ] {
        let lab = lab_of_incidents(kind, &server, "");
        let (code, told) = tumult(&lab, &["connector", "check", "signoz-lab"]);
        assert_eq!(code, Some(0), "{told}");
        for line in lines {
            assert!(told.contains(line), "{line}: {told}");
        }
        assert!(told.contains("  write back  off"), "{told}");
        assert!(
            told.contains("  incidents   the key may read them\n"),
            "{told}"
        );

        server.teach("GET", "/incidents/reviews", [Reply::json(403, "{}")]);
        server.teach("GET", "/v1/postmortem_documents", [Reply::json(403, "{}")]);
        let (code, told) = tumult(&lab, &["connector", "check", "signoz-lab"]);
        assert_eq!(code, Some(0), "the incidents come: {told}");
        let but = "  incidents   the key may read them, but the key may not read the post-mortems";
        assert!(told.contains(but), "{told}");
    }
}

#[test]
fn an_incident_tool_that_should_be_written_to_is_refused_before_anything_is_sent() {
    let server = StandIn::pagerduty(KEY);
    let lab = lab_of_incidents("pagerduty", &server, "write_back = true");
    let (code, told) = tumult(&lab, &["connector", "check", "signoz-lab"]);
    assert_eq!(code, Some(1), "{told}");
    let why = "Tumult only reads from PagerDuty and sends nothing back. Take write_back out";
    assert!(told.contains(why), "{told}");
    assert!(server.requests().is_empty());
}

//! Where a request goes, and what it does with the key.

use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;

use tumult_core::tool_policy::AddressKind;
use tumult_test_utils::{Reply, StandIn, TestCa};

use super::{asked, quick, signs_in_with, write_private, Names, Operator, KEY, ME};
use crate::{open_with, Certificate, Problem};

/// The problem of a check of `url`, whose host has `addresses`.
async fn refused(url: &str, addresses: &[&str], more: &str) -> Problem {
    let operator = Operator::new();
    let more = format!("read = [\"alerts\"]\n{more}");
    let connector = operator.connector(url, &more);
    let names = Arc::new(Names::with("tool.test", addresses));
    open_with(&connector, quick(), names)
        .check()
        .await
        .unwrap_err()
}

#[tokio::test]
async fn a_name_that_leads_to_a_refused_address_is_refused_whatever_the_file_says() {
    let private = "private_address = true";
    for (addresses, kind) in [
        (&["169.254.169.254"][..], AddressKind::Metadata),
        (&["fd00:ec2::254"], AddressKind::Metadata),
        (&["::ffff:169.254.169.254"], AddressKind::Metadata),
        (&["0.0.0.0"], AddressKind::NoHost),
    ] {
        for more in ["", private] {
            let problem = refused("https://tool.test", addresses, more).await;
            assert_eq!(problem, Problem::Address(kind), "{addresses:?} {more}");
        }
    }
    // One refused address among good ones refuses the request.
    assert_eq!(
        refused("https://tool.test", &["127.0.0.1", "169.254.0.1"], private).await,
        Problem::Address(AddressKind::Metadata)
    );
    assert_eq!(
        refused("https://tool.test", &["10.0.0.1"], "").await,
        Problem::Address(AddressKind::Private)
    );
    assert_eq!(
        refused("https://10.0.0.1", &[], "").await,
        Problem::Address(AddressKind::Private)
    );
    assert_eq!(
        refused("http://tool.test", &["9.9.9.9"], private).await,
        Problem::Address(AddressKind::Public)
    );
}

#[tokio::test]
async fn a_name_that_leads_nowhere_is_not_found() {
    for name in ["tool.test", "other.test"] {
        let problem = refused(&format!("https://{name}"), &[], "").await;
        assert_eq!(problem, Problem::NameNotFound, "{name}");
    }
}

#[test]
fn each_refused_address_has_a_message_that_says_what_to_do() {
    let told = |kind| Problem::Address(kind).to_string();
    assert!(told(AddressKind::Metadata).contains("metadata address"));
    assert!(told(AddressKind::NoHost).contains("no single machine"));
    assert!(told(AddressKind::Private).contains("add private_address = true"));
    assert!(told(AddressKind::Public).contains("Use https in url"));
}

#[tokio::test]
async fn a_server_is_reached_by_its_name_below_the_path_of_the_url() {
    let server = StandIn::signoz(KEY);
    let me = r#"{"status":"success","data":{"name":"x"}}"#;
    server.teach("GET", &format!("/tools{ME}"), [Reply::json(200, me)]);
    let operator = Operator::new();
    let url = format!("http://tool.test:{}/tools/", server.port());
    let connector = operator.connector(&url, "private_address = true\nread = [\"alerts\"]");
    let names = Arc::new(Names::with("tool.test", &["127.0.0.1"]));

    let checked = open_with(&connector, quick(), names).check().await;

    assert_eq!(checked.unwrap().signed_in_as.as_str(), "x");
    assert_eq!(asked(&server, &format!("/tools{ME}")), 1);
}

#[tokio::test]
async fn a_certificate_of_an_unknown_ca_is_refused_and_no_request_is_sent() {
    // The test binary links two rustls providers.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let dir = tempfile::tempdir().unwrap();
    let files = TestCa::new(&["127.0.0.1"]).write_to(dir.path());
    let config = axum_server::tls_rustls::RustlsConfig::from_pem_file(&files.cert, &files.key)
        .await
        .unwrap();
    let handle = axum_server::Handle::<std::net::SocketAddr>::new();
    let server = axum_server::bind_rustls("127.0.0.1:0".parse().unwrap(), config)
        .handle(handle.clone())
        .serve(axum::Router::new().into_make_service());
    let serving = tokio::spawn(server);
    let address = handle.listening().await.unwrap();

    let private = "private_address = true";
    let unknown = refused(&format!("https://{address}"), &[], private).await;
    serving.abort();
    let plain = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("https://{}", plain.local_addr().unwrap());
    std::thread::spawn(move || {
        let (mut stream, _) = plain.accept().unwrap();
        std::io::Write::write_all(&mut stream, b"HTTP/1.1 400 Bad Request\r\n\r\n")
    });
    let no_tls = refused(&url, &[], private).await;

    assert_eq!(unknown, Problem::Certificate(Certificate::UnknownIssuer));
    assert!(unknown.to_string().contains("the key was not sent"));
    assert_eq!(no_tls, Problem::Certificate(Certificate::Other));
}

#[tokio::test]
async fn the_key_goes_out_in_its_header_and_a_new_key_is_taken_at_once() {
    let server = StandIn::signoz(KEY);
    let operator = Operator::new();
    let source = operator.source(&server, quick());
    write_private(&operator.key_file(), "an-older-key");

    let older = source.check().await;
    write_private(&operator.key_file(), &format!("{KEY}\r\n"));
    let newer = source.check().await;

    assert_eq!(older, Err(Problem::SignInRefused));
    assert!(newer.is_ok(), "{newer:?}");
    let lines = server.requests()[1].to_ascii_lowercase();
    assert_eq!(lines.matches(KEY).count(), 1, "{lines}");
    assert!(lines.contains(&format!("signoz-api-key: {KEY}")), "{lines}");
}

#[tokio::test]
async fn a_server_that_sends_the_key_back_does_not_bring_it_into_an_answer() {
    let me = format!(
        r#"{{"status":"success","{KEY}":1,"data":{{"name":"for {KEY}","serviceAccountRoles":[
            {{"role":{{"name":"{KEY}"}}}},{{"role":{{"name":"k3y\u002dthat-nobody-may-see"}}}}]}}}}"#
    );
    let server = signs_in_with([Reply::json(200, &me)]);

    let checked = Operator::new()
        .source(&server, quick())
        .check()
        .await
        .unwrap();

    assert_eq!(checked.signed_in_as.as_str(), "for [key]");
    assert_eq!(checked.roles[0].as_str(), "[key]");
    assert!(!format!("{checked:?}").contains(KEY), "{checked:?}");
}

#[tokio::test]
async fn a_key_file_that_breaks_a_rule_sends_nothing_and_is_told_without_the_key() {
    let server = StandIn::signoz(KEY);
    let operator = Operator::new();
    let source = operator.source(&server, quick());
    let path = operator.key_file();

    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    let open = source.check().await.unwrap_err().to_string();
    assert!(open.contains("others than its owner may read it"), "{open}");
    assert!(open.contains("chmod 600"), "{open}");
    assert!(!open.contains(KEY), "{open}");

    for text in [
        "",
        "\n",
        "short-7",
        "two words of a key",
        "one-line-1\ntwo-lines",
    ] {
        write_private(&path, text);
        let problem = source.check().await.unwrap_err();
        assert_eq!(problem, Problem::NoKey { path: path.clone() }, "{text:?}");
    }
    assert!(server.requests().is_empty());

    // Eight characters are enough: the server judges the rest.
    write_private(&path, "eight-ch");
    assert_eq!(source.check().await, Err(Problem::SignInRefused));
}

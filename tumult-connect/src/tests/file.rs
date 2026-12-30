//! The connectors file: what is taken, and what is refused with which words.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use tumult_test_utils::EnvGuard;

use super::write_private;
use crate::{home_file, named_file, Connectors, Feed, FileError, Kind, CONNECTORS_VARIABLE};

const WHOLE: &str = r#"
[[connector]]
name = "signoz-demo"
kind = "signoz"
url = "http://signoz:8080"
browser_url = "http://localhost:3301"
private_address = true
environment = "demo"
key_file = "/etc/tumult/keys/signoz"
read = ["alerts", "services", "calls", "metrics"]
write_back = true
otlp_url = "http://signoz-ingester:4318"
kronika_url = "http://localhost:14318"

[[connector]]
name = "signoz.cloud_2"
kind = "signoz"
url = "https://team.signoz.example"
environment = "production"
key_file = "/etc/tumult/keys/cloud"
read = ["alerts"]
"#;

fn read(text: &str) -> Result<Connectors, FileError> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("connectors.toml");
    write_private(&path, text);
    Connectors::read(&path)
}

/// Why `text` is not valid.
fn refused(text: &str) -> String {
    match read(text) {
        Err(FileError::NotValid { reason, .. }) => reason,
        other => panic!("it was not refused as not valid: {other:?}"),
    }
}

#[test]
fn a_file_gives_each_connector_as_it_is_written_and_write_back_is_off_when_not_said() {
    let connectors = read(WHOLE).unwrap();

    let [demo, cloud] = connectors.all() else {
        panic!("{connectors:?}");
    };
    assert_eq!(demo.name, "signoz-demo");
    assert_eq!(demo.kind, Kind::Signoz);
    assert_eq!(demo.kind.title(), "SigNoz");
    assert_eq!(demo.url.as_str(), "http://signoz:8080/");
    assert_eq!(demo.browser_url.as_str(), "http://localhost:3301/");
    assert_eq!(cloud.browser_url, cloud.url);
    assert_eq!(demo.environment, "demo");
    assert_eq!(demo.key_file, Path::new("/etc/tumult/keys/signoz"));
    let names: Vec<&str> = demo.read.iter().map(|feed| feed.name()).collect();
    assert_eq!(names, ["alerts", "services", "calls", "metrics"]);
    let back = demo.write_back.as_ref().unwrap();
    assert_eq!(back.url.as_str(), "http://signoz-ingester:4318/");
    assert_eq!(back.key_file, None);
    let kronika = back.kronika_url.as_ref().unwrap();
    assert_eq!(kronika.as_str(), "http://localhost:14318/");
    assert!(demo.private_address && !cloud.private_address);
    assert_eq!(cloud.write_back, None);
    assert_eq!(cloud.every, Duration::from_secs(300));
    assert_eq!(cloud.read, [Feed::Alerts]);
    assert_eq!(connectors.find("signoz.cloud_2").unwrap(), cloud);
}

#[test]
fn a_name_that_is_not_in_the_file_is_told_with_the_names_that_are() {
    let told = read(WHOLE).unwrap().find("signoz").unwrap_err().to_string();
    assert!(told.contains("the name 'signoz'"), "{told}");
    assert!(
        told.ends_with("The file has: signoz-demo, signoz.cloud_2"),
        "{told}"
    );

    let empty = read("").unwrap().find("signoz").unwrap_err().to_string();
    assert!(empty.ends_with("The file has no connector"), "{empty}");
}

/// [`WHOLE`] with `new` for each `old`.
fn with(old: &str, new: &str) -> String {
    assert!(WHOLE.contains(old), "{old}");
    WHOLE.replace(old, new)
}

#[test]
fn each_entry_that_is_not_valid_is_refused_with_what_to_write() {
    let long = "n".repeat(65);
    for (text, words) in [
        (
            with("signoz.cloud_2", "signoz-demo"),
            "two connectors have the name 'signoz-demo'",
        ),
        (
            with("signoz.cloud_2", "my signoz"),
            "connector 2 has a name that is not valid",
        ),
        (
            with("signoz.cloud_2", ""),
            "connector 2 has a name that is not valid",
        ),
        (
            with("signoz.cloud_2", &long),
            "connector 2 has a name that is not valid",
        ),
        (with("private_address = true", ""), "Use https"),
        (
            with("http://signoz:8080", "ftp://signoz"),
            "url is not valid",
        ),
        (
            with("http://signoz:8080", "http:signoz"),
            "url is not valid",
        ),
        (
            with("http://signoz:8080", "http://169.254.169.254"),
            "metadata address",
        ),
        (
            with("http://signoz:8080", "http://signoz/?key=abc"),
            "after ? or #",
        ),
        (
            with("http://signoz:8080", "http://signoz/#abc"),
            "after ? or #",
        ),
        (with("\"demo\"", "\"my demo\""), "environment is not valid"),
        (with("[\"alerts\"]", "[]"), "read is empty"),
        (
            with("otlp_url = \"http://signoz-ingester:4318\"\n", ""),
            "write_back is on, and otlp_url is not there",
        ),
        (
            with("http://signoz-ingester:4318", "http://169.254.169.254"),
            "otlp_url is a link-local",
        ),
        (
            with("http://localhost:3301", "localhost"),
            "browser_url is not valid",
        ),
        (
            with("http://localhost:14318", "localhost"),
            "kronika_url is not valid",
        ),
        (
            with("write_back = true", "write_key_file = \"key\""),
            "write_key_file must be the full path",
        ),
        (
            with("[\"alerts\"]", "[\"alerts\"]\notlp_url = \"http://a\""),
            "otlp_url starts with http",
        ),
        (
            with("write_back = true", "every_minutes = 0"),
            "every_minutes is not valid",
        ),
        (
            with("write_back = true", "every_minutes = 61"),
            "a number from 1 to 60",
        ),
    ] {
        let reason = refused(&text);
        assert!(reason.contains(words), "{words}: {reason}");
    }
    assert!(refused(&with("[\"alerts\"]", "[]")).starts_with("connector 'signoz.cloud_2': "));
    let longest = "n".repeat(64);
    assert!(read(&with("signoz.cloud_2", &longest)).is_ok());
}

#[test]
fn a_field_that_is_not_known_or_not_there_is_refused_with_its_line() {
    let unknown = refused(&with("write_back = true", "wirte_back = true"));
    assert!(
        unknown.starts_with("line 11: unknown field `wirte_back`"),
        "{unknown}"
    );
    let outside = refused("hosts = []");
    assert!(
        outside.starts_with("line 1: unknown field `hosts`"),
        "{outside}"
    );
    let missing = refused(&with("environment = \"demo\"\n", ""));
    assert!(missing.contains("missing field `environment`"), "{missing}");
}

#[test]
fn a_key_in_the_wrong_place_is_not_repeated() {
    const KEY: &str = "k3y-in-the-wrong-place";
    for (old, new) in [
        ("\"/etc/tumult/keys/signoz\"", format!("\"{KEY}\"")),
        ("write_back = true", format!("write_back = \"{KEY}\"")),
        (
            "private_address = true",
            format!("private_address = \"{KEY}\""),
        ),
        (
            "\"http://signoz:8080\"",
            format!("\"http://u:{KEY}@signoz\""),
        ),
        (
            "\"http://signoz:8080\"",
            format!("\"http://signoz?key={KEY}\""),
        ),
        ("\"signoz\"", format!("\"{KEY}\"")),
        ("\"metrics\"", format!("\"{KEY}\"")),
        ("\"demo\"", format!("\"{KEY} \"")),
        ("write_back = true", format!("write_back = {KEY}")),
    ] {
        let error = read(&with(old, &new)).unwrap_err();
        assert!(!format!("{error} {error:?}").contains(KEY), "{error}");
    }
    let relative = refused(&with("/etc/tumult/keys/signoz", KEY));
    assert!(relative.contains("full path"), "{relative}");
    let kind = refused(&with("\"signoz\"", "\"zabbix\""));
    assert_eq!(
        kind,
        "line 4: a value is not one of `signoz`, `grafana`, `dynatrace`, `pagerduty`, \
         `incident_io`"
    );
}

#[test]
fn a_file_that_others_may_write_or_that_is_no_file_is_not_taken() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("connectors.toml");
    let missing = Connectors::read(&path).unwrap_err();
    assert_eq!(missing, FileError::Missing(path.clone()));
    assert!(missing.to_string().contains("Make one"), "{missing}");

    write_private(&path, WHOLE);
    assert_eq!(Connectors::read(&path).unwrap().path(), path);
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o666)).unwrap();
    let open = Connectors::read(&path).unwrap_err().to_string();
    assert!(
        open.contains("others than its owner may write the connectors file"),
        "{open}"
    );
    let folder = Connectors::read(dir.path()).unwrap_err().to_string();
    assert!(
        folder.contains("the connectors file is not a regular file"),
        "{folder}"
    );

    std::fs::write(&path, [0xff, 0xfe]).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    let binary = Connectors::read(&path).unwrap_err().to_string();
    assert!(binary.contains("not UTF-8"), "{binary}");
}

#[test]
fn a_flag_names_the_file_before_the_variable_and_an_empty_name_is_none() {
    let mut env = EnvGuard::lock();
    env.set(CONNECTORS_VARIABLE, "/from/the/variable");
    assert_eq!(
        named_file(Some(PathBuf::from("/from/the/flag"))),
        Some(PathBuf::from("/from/the/flag"))
    );
    assert_eq!(named_file(None), Some(PathBuf::from("/from/the/variable")));
    env.set(CONNECTORS_VARIABLE, "");
    assert_eq!(named_file(None), None);
    env.set("HOME", "/home-of-the-test");
    assert_eq!(
        home_file(),
        Some(PathBuf::from("/home-of-the-test/.tumult/connectors.toml"))
    );
}

#[test]
fn the_minutes_between_two_reads_are_those_of_the_file() {
    for (written, minutes) in [("1", 1), ("60", 60)] {
        let text = with("write_back = true", &format!("every_minutes = {written}"));
        let every = read(&text).unwrap().all()[0].every;
        assert_eq!(every, Duration::from_secs(minutes * 60));
    }
}

const GRAFANA: &str = r#"
[[connector]]
name = "grafana-team"
kind = "grafana"
url = "https://team.grafana.example/base"
environment = "production"
key_file = "/etc/tumult/keys/grafana"
read = ["alerts", "services", "calls", "metrics"]
metrics_source = "prom-1_A"
write_back = true
write_key_file = "/etc/tumult/keys/grafana-write"
kronika_url = "https://tumult.example.com"
"#;

#[test]
fn a_grafana_takes_its_runs_at_its_own_address_with_a_key_of_their_own() {
    let connectors = read(GRAFANA).unwrap();

    let grafana = &connectors.all()[0];
    assert_eq!(grafana.kind, Kind::Grafana);
    assert_eq!(grafana.title(), "Grafana");
    let role = Kind::Grafana.least_role();
    assert!(role.starts_with("Viewer to read, Editor to write back"));
    assert_eq!(Kind::Signoz.least_role(), "signoz-viewer to read");
    assert_eq!(grafana.metrics_source.as_deref(), Some("prom-1_A"));
    let back = grafana.write_back.as_ref().unwrap();
    assert_eq!(back.url, grafana.url);
    let write_key = Path::new("/etc/tumult/keys/grafana-write");
    assert_eq!(back.key_file.as_deref(), Some(write_key));
    let kronika = back.kronika_url.as_ref().unwrap();
    assert_eq!(kronika.as_str(), "https://tumult.example.com/");

    // With one key for both, that one writes too.
    let one = GRAFANA.replace("write_key_file = \"/etc/tumult/keys/grafana-write\"\n", "");
    let connectors = read(&one).unwrap();
    let grafana = &connectors.all()[0];
    let back = grafana.write_back.as_ref().unwrap();
    assert_eq!(back.key_file.as_ref(), Some(&grafana.key_file));

    let off = GRAFANA.replace("write_back = true", "write_back = false");
    assert_eq!(read(&off).unwrap().all()[0].write_back, None);
}

#[test]
fn each_kind_says_its_least_role_why_an_answer_is_a_part_and_how_far_back_it_looks() {
    let week = Duration::from_secs(604_800);
    for (kind, role, why, looks_back) in [
        (Kind::Signoz, "signoz-viewer", "One of its stores", None),
        (Kind::Grafana, "Viewer", "The Prometheus or the Mimir", None),
        (Kind::Dynatrace, "storage:events:read", "1 GB", Some(week)),
        (Kind::PagerDuty, "read-only", "more incidents", None),
        (Kind::IncidentIo, "viewer", "more incidents", None),
    ] {
        assert!(kind.least_role().contains(role), "{kind:?}");
        assert!(kind.why_a_part().contains(why), "{kind:?}");
        assert_eq!(kind.looks_back_for_alerts(), looks_back, "{kind:?}");
    }
}

#[test]
fn a_server_that_is_not_at_an_address_of_the_incident_tool_is_called_a_stand_in() {
    let title = |kind: &str, url: &str| {
        let text = format!(
            "[[connector]]\nname = \"one\"\nkind = \"{kind}\"\nurl = \"{url}\"\n\
             private_address = true\nenvironment = \"demo\"\n\
             key_file = \"/etc/tumult/keys/one\"\nread = [\"incidents\"]\n"
        );
        read(&text).unwrap().all()[0].title()
    };
    for (kind, name, addresses) in [
        (
            "pagerduty",
            "PagerDuty",
            ["https://api.pagerduty.com", "https://api.eu.pagerduty.com"],
        ),
        (
            "incident_io",
            "incident.io",
            ["https://api.incident.io", "https://api.incident.io/"],
        ),
    ] {
        for address in addresses {
            assert_eq!(title(kind, address), name, "{address}");
        }
        let stand_in = format!("{name} stand-in");
        for address in [
            "http://incident-stand-ins:8080",
            "https://not-pagerduty.com",
            "https://not-incident.io",
            "https://api.pagerduty.com.example.com",
            "https://api.incident.io.example.com",
        ] {
            assert_eq!(title(kind, address), stand_in, "{address}");
        }
    }
}

#[test]
fn a_field_of_another_kind_of_tool_is_refused() {
    let in_grafana = |old: &str, new: &str| {
        assert!(GRAFANA.contains(old), "{old}");
        GRAFANA.replace(old, new)
    };
    for (text, words) in [
        (
            in_grafana("metrics_source = \"prom-1_A\"", "otlp_url = \"https://a\""),
            "otlp_url is not for Grafana",
        ),
        (
            with("write_back = true", "metrics_source = \"prom\""),
            "metrics_source is not for SigNoz",
        ),
        (
            in_grafana("/etc/tumult/keys/grafana-write", "key"),
            "write_key_file must be the full path",
        ),
        (
            in_grafana("prom-1_A", "../../admin"),
            "metrics_source is not valid",
        ),
        (in_grafana("prom-1_A", ""), "metrics_source is not valid"),
        (
            in_grafana("prom-1_A", &"u".repeat(41)),
            "metrics_source is not valid",
        ),
    ] {
        let reason = refused(&text);
        assert!(reason.contains(words), "{words}: {reason}");
    }
    assert!(read(&in_grafana("prom-1_A", &"u".repeat(40))).is_ok());
}

/// An entry for the incident tool `kind`, with the lines `more`.
fn incident_tool(kind: &str, more: &str) -> String {
    format!(
        "[[connector]]\nname = \"team\"\nkind = \"{kind}\"\nurl = \"https://api.example.com\"\n\
         environment = \"production\"\nkey_file = \"/key\"\n{more}\n"
    )
}

const INCIDENTS: &str = "read = [\"incidents\"]";

#[test]
fn an_incident_tool_is_read_only_and_gives_incidents() {
    for (name, kind, title, role) in [
        (
            "pagerduty",
            Kind::PagerDuty,
            "PagerDuty",
            "read-only API key",
        ),
        (
            "incident_io",
            Kind::IncidentIo,
            "incident.io",
            "only the rights to view",
        ),
    ] {
        let connectors = read(&incident_tool(name, INCIDENTS)).unwrap();
        let tool = &connectors.all()[0];
        assert_eq!((tool.kind, tool.kind.title()), (kind, title));
        assert!(tool.kind.least_role().contains(role));
        assert_eq!(tool.read, [Feed::Incidents]);
        assert_eq!(tool.write_back, None);
        let off = format!("{INCIDENTS}\nwrite_back = false");
        assert!(read(&incident_tool(name, &off)).is_ok());

        for (more, words) in [
            (
                format!("{INCIDENTS}\nwrite_back = true"),
                format!(
                    "Tumult only reads from {title} and sends nothing back. Take write_back out"
                ),
            ),
            (
                "read = [\"incidents\", \"alerts\"]".into(),
                format!("Tumult reads only incidents from {title}. Write read = [\"incidents\"]"),
            ),
            (
                format!("{INCIDENTS}\notlp_url = \"https://x.example\""),
                format!("otlp_url is not for {title}"),
            ),
            (
                format!("{INCIDENTS}\nmetrics_source = \"prom\""),
                format!("metrics_source is not for {title}"),
            ),
            (
                format!("{INCIDENTS}\nkronika_url = \"https://x.example\""),
                format!("kronika_url is not for {title}"),
            ),
        ] {
            let told = refused(&incident_tool(name, &more));
            assert!(told.contains(&words), "{told}");
        }
    }
}

#[test]
fn incidents_are_read_from_an_incident_tool_only() {
    for (kind, title) in [("signoz", "SigNoz"), ("grafana", "Grafana")] {
        let told = refused(&incident_tool(kind, INCIDENTS));
        let words = format!("Tumult reads no incidents from {title}. Take incidents out of read");
        assert!(told.contains(&words), "{told}");
    }
}

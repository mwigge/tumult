use std::collections::HashMap;
use std::net::IpAddr;

use super::*;
use crate::tool_policy::{PolicyFile, Rule, StepFacts, ToolPolicy, Verdict};
use crate::types::Provider;

fn rules(hosts: &[&str], seat: Seat) -> HttpRules {
    let hosts: Vec<String> = hosts.iter().map(|host| (*host).to_string()).collect();
    HttpRules::new(&hosts, seat)
}

fn judged(rules: &HttpRules, url: &str, carries: bool) -> Result<(), HttpRule> {
    rules.judge_url(url, carries).map(drop)
}

/// Each way to write the metadata address of the clouds.
const METADATA_FORMS: [&str; 8] = [
    "http://169.254.169.254/latest/meta-data/",
    "http://2852039166/",
    "http://0xa9fea9fe/",
    "http://0251.0376.0251.0376/",
    "http://169.254.169.254./",
    "http://[::ffff:169.254.169.254]/",
    "http://[::ffff:a9fe:a9fe]/",
    "http://[fd00:ec2::254]/",
];

#[test]
fn a_metadata_address_in_any_form_is_refused_on_the_cli_and_on_a_service() {
    for seat in [Seat::Cli, Seat::Service] {
        for url in METADATA_FORMS.iter().chain(&["http://[fe80::1]:8080/"]) {
            assert_eq!(
                judged(&rules(&[], seat), url, false),
                Err(HttpRule::MetadataAddress),
                "{url} on {seat:?}"
            );
        }
    }
}

#[test]
fn a_metadata_address_whose_host_is_listed_may_be_reached() {
    let listed = rules(&["169.254.169.254", "[fd00:ec2::254]:80"], Seat::Service);
    for url in [
        "http://169.254.169.254/",
        "http://2852039166/",
        "http://[::ffff:169.254.169.254]/",
        "http://[fd00:ec2::254]/",
    ] {
        assert_eq!(judged(&listed, url, false), Ok(()), "{url}");
    }
    assert_eq!(
        judged(&listed, "http://[fd00:ec2::254]:81/", false),
        Err(HttpRule::MetadataAddress)
    );
}

#[test]
fn loopback_is_open_to_the_cli_and_closed_to_a_service() {
    for url in [
        "http://127.0.0.1:8080/",
        "http://127.1.2.3/",
        "http://[::1]/",
        "http://0.0.0.0/",
        "http://[::]/",
        "http://[::ffff:127.0.0.1]/",
        "http://2130706433/",
    ] {
        assert_eq!(judged(&rules(&[], Seat::Cli), url, false), Ok(()), "{url}");
        assert_eq!(
            judged(&rules(&[], Seat::Service), url, false),
            Err(HttpRule::LocalAddress),
            "{url}"
        );
    }
    let listed = rules(&["127.0.0.1:8080"], Seat::Service);
    assert_eq!(judged(&listed, "http://127.0.0.1:8080/", false), Ok(()));
    assert_eq!(
        judged(&listed, "http://127.0.0.1:8081/", false),
        Err(HttpRule::LocalAddress)
    );
}

#[test]
fn a_request_without_a_server_value_may_go_to_any_other_host() {
    for seat in [Seat::Cli, Seat::Service] {
        for url in [
            "https://example.com/",
            "http://10.0.0.5:9000/health",
            "http://shop.test/",
        ] {
            assert_eq!(judged(&rules(&[], seat), url, false), Ok(()), "{url}");
        }
    }
}

#[test]
fn a_request_with_a_server_value_goes_only_to_a_listed_host() {
    let listed = rules(
        &["api.test", "*.lab.test", "pay.test:8443", "[2001:db8::1]"],
        Seat::Cli,
    );
    for url in [
        "http://api.test/",
        "https://api.test:9999/",
        "http://a.lab.test/",
        "http://a.b.lab.test:81/",
        "https://pay.test:8443/",
        "http://[2001:db8::1]:8080/",
    ] {
        assert_eq!(judged(&listed, url, true), Ok(()), "{url}");
    }
    for url in [
        "http://lab.test/",
        "http://xlab.test/",
        "http://ablab.test/",
        "https://pay.test/",
        "http://other.test/",
        "http://api.test.evil.example/",
        "http://127.0.0.1/",
    ] {
        assert_eq!(
            judged(&listed, url, true),
            Err(HttpRule::HostNotListed),
            "{url}"
        );
    }
    // An empty label before the suffix is no name under it.
    assert_ne!(judged(&listed, "http://.lab.test/", true), Ok(()));
}

#[test]
fn a_url_must_be_http_or_https_with_a_host_and_no_user() {
    for url in [
        "ftp://example.com/",
        "file:///etc/passwd",
        "http://user:pass@example.com/",
        "http://user@example.com/",
        "not a url",
        "unix:/run/docker.sock",
    ] {
        assert_eq!(
            judged(&rules(&[], Seat::Cli), url, false),
            Err(HttpRule::UrlNotValid),
            "{url}"
        );
    }
}

#[test]
fn each_address_a_name_resolves_to_is_judged_as_that_address() {
    let url = Url::parse("http://shop.test:8080/").unwrap();
    let service = rules(&[], Seat::Service);
    let address = |text: &str| text.parse::<IpAddr>().unwrap();
    assert_eq!(service.judge_address(&url, address("10.1.2.3")), Ok(()));
    assert_eq!(
        service.judge_address(&url, address("169.254.169.254")),
        Err(HttpRule::MetadataAddress)
    );
    assert_eq!(
        service.judge_address(&url, address("::ffff:169.254.169.254")),
        Err(HttpRule::MetadataAddress)
    );
    assert_eq!(
        service.judge_address(&url, address("127.0.0.1")),
        Err(HttpRule::LocalAddress)
    );
    assert_eq!(
        rules(&["shop.test"], Seat::Service).judge_address(&url, address("127.0.0.1")),
        Ok(())
    );
}

#[test]
fn a_redirect_is_judged_as_a_request_and_keeps_a_server_value_on_its_origin() {
    let from = Url::parse("http://api.test/login").unwrap();
    let to = |text: &str| Url::parse(text).unwrap();
    let listed = rules(&["api.test", "other.test"], Seat::Cli);
    assert_eq!(
        listed.judge_redirect(&from, &to("http://api.test/next"), true),
        Ok(())
    );
    for target in [
        "http://other.test/next",
        "https://api.test/next",
        "http://api.test:81/next",
    ] {
        assert_eq!(
            listed.judge_redirect(&from, &to(target), true),
            Err(HttpRule::RedirectCarries),
            "{target}"
        );
    }
    assert_eq!(
        listed.judge_redirect(&from, &to("http://other.test/next"), false),
        Ok(())
    );
    assert_eq!(
        listed.judge_redirect(&from, &to("http://169.254.169.254/"), false),
        Err(HttpRule::MetadataAddress)
    );
}

#[test]
fn an_entry_of_http_hosts_is_a_host_with_an_optional_port() {
    for entry in [
        "api.test",
        "*.lab.test:8443",
        "10.0.0.1:80",
        "[::1]:8080",
        "[::1]",
    ] {
        assert!(HostPattern::parse(entry).is_ok(), "{entry}");
    }
    for entry in [
        "",
        "api.test:",
        "api.test:http",
        "*.10.0.0.1",
        "[::1",
        "[::1]x",
        "http://api.test",
        "a b",
    ] {
        assert!(HostPattern::parse(entry).is_err(), "{entry}");
    }
    let refused = PolicyFile::from_bytes(b"http_hosts[1]: \"api.test:http\"\n").unwrap_err();
    assert!(refused.contains("api.test:http"), "{refused}");
}

/// No folder and no image: the facts of a native step.
struct NoFacts;

impl StepFacts for NoFacts {
    fn plugin_folder(&self, _plugin: &str) -> Option<std::path::PathBuf> {
        None
    }

    fn images(&self, _plugin: &str, _function: &str) -> Vec<crate::tool_policy::Image> {
        Vec::new()
    }
}

fn http_step(url: &str, carries: bool) -> Provider {
    let mut arguments = HashMap::from([("url".to_string(), serde_json::json!(url))]);
    if carries {
        arguments.insert(CARRIES_SERVER_VALUE.into(), serde_json::json!(true));
    }
    Provider::Native {
        plugin: HTTP_PLUGIN.into(),
        function: "check".into(),
        arguments,
    }
}

fn verdict(policy: &ToolPolicy, step: &Provider) -> Verdict {
    policy.judge(step, &NoFacts)
}

#[test]
fn the_judge_of_the_policy_refuses_an_http_step_by_the_host_rules() {
    let file = PolicyFile::from_bytes(b"http_hosts[1]: api.test\n").unwrap();
    let policy = ToolPolicy::without_file(Vec::new());
    let cli = ToolPolicy::without_file(Vec::new()).on_seat(Seat::Cli);
    let provided = Verdict::Cleared { admin: None };
    let refused = |rule| Verdict::Refused {
        rule: Rule::Http(rule),
    };

    assert_eq!(
        verdict(&policy, &http_step("http://api.test/", false)),
        provided
    );
    assert_eq!(
        verdict(&policy, &http_step("http://api.test/", true)),
        refused(HttpRule::HostNotListed)
    );
    assert_eq!(
        verdict(&policy, &http_step("http://127.0.0.1/", false)),
        refused(HttpRule::LocalAddress)
    );
    assert_eq!(
        verdict(&cli, &http_step("http://127.0.0.1/", false)),
        provided
    );
    assert_eq!(
        verdict(&cli, &http_step("http://2852039166/", false)),
        refused(HttpRule::MetadataAddress)
    );
    let no_url = Provider::Native {
        plugin: HTTP_PLUGIN.into(),
        function: "check".into(),
        arguments: HashMap::new(),
    };
    assert_eq!(verdict(&policy, &no_url), refused(HttpRule::UrlNotValid));
    assert_eq!(file.http_hosts, ["api.test"]);
    assert_eq!(
        HttpRules::new(&file.http_hosts, Seat::Service).judge_url("http://api.test/", true),
        Ok(Url::parse("http://api.test/").unwrap())
    );
}

#[test]
fn a_policy_takes_its_seat_from_its_reader() {
    let service = crate::tool_policy::Reader::Service { operator: None };
    assert_eq!(ToolPolicy::load(&service).unwrap().seat(), Seat::Service);
    assert_eq!(
        ToolPolicy::load(&crate::tool_policy::Reader::Cli)
            .unwrap()
            .seat(),
        Seat::Cli
    );
    assert_eq!(ToolPolicy::without_file(Vec::new()).seat(), Seat::Service);
}

#[test]
fn the_refusal_names_no_value_of_the_step() {
    for rule in [
        HttpRule::UrlNotValid,
        HttpRule::MetadataAddress,
        HttpRule::LocalAddress,
        HttpRule::HostNotListed,
        HttpRule::RedirectCarries,
    ] {
        let text = Rule::Http(rule).to_string();
        assert!(text.starts_with("an HTTP step"), "{text}");
        assert!(!text.contains("://"), "{text}");
    }
}

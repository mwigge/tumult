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
fn on_the_cli_a_request_without_a_server_value_may_go_to_any_other_host() {
    for url in [
        "https://example.com/",
        "http://10.0.0.5:9000/health",
        "http://shop.test/",
    ] {
        assert_eq!(judged(&rules(&[], Seat::Cli), url, false), Ok(()), "{url}");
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
    for entry in ["api.test", "*.lab.test:8443", "10.0.0.1:80", "[::1]:8080"] {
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
    fn plugin_source(&self, _plugin: &str) -> Option<crate::tool_policy::PluginSource> {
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
    let policy = ToolPolicy::without_file();
    let cli = ToolPolicy::without_file().on_seat(Seat::Cli);
    let provided = Verdict::Cleared { admin: None };
    let refused = |rule| Verdict::Refused {
        rule: Rule::Http(rule),
    };

    assert_eq!(
        verdict(&policy, &http_step("http://api.test/", false)),
        refused(HttpRule::ServiceHostNotListed)
    );
    assert_eq!(
        verdict(&cli, &http_step("http://api.test/", false)),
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
    assert_eq!(ToolPolicy::without_file().seat(), Seat::Service);
}

#[test]
fn the_refusal_names_no_value_of_the_step() {
    for rule in [
        HttpRule::UrlNotValid,
        HttpRule::MetadataAddress,
        HttpRule::LocalAddress,
        HttpRule::HostNotListed,
        HttpRule::ServiceHostNotListed,
        HttpRule::HeaderNotAllowed,
        HttpRule::RedirectCarries,
    ] {
        let text = Rule::Http(rule).to_string();
        assert!(text.starts_with("the step "), "{text}");
        // The one address is the example of a url.
        let text = text.replace("http://localhost:8080/health", "");
        let text = text.replace("http:// or https://", "");
        assert!(!text.contains("://"), "{text}");
    }
}

// ── Fix round 1: every host listed on a service, wildcards, more
// metadata addresses and the IPv4 inside IPv6 ─────────────────────────

/// The refusal of `url` on `rules`, as text, or `None` when it is taken.
fn refusal(rules: &HttpRules, url: &str, carries: bool) -> Option<String> {
    rules
        .judge_url(url, carries)
        .err()
        .map(|rule| rule.to_string())
}

#[test]
fn a_service_sends_every_request_only_to_a_listed_host() {
    let service = rules(&["shop.test", "10.0.0.5:9000"], Seat::Service);
    for url in [
        "https://example.com/",
        "http://10.0.0.5:9001/health",
        "http://192.168.1.10/",
        "http://other.test/",
    ] {
        let refused = refusal(&service, url, false).unwrap_or_else(|| panic!("{url} is taken"));
        assert!(
            refused.contains("This server calls only the hosts that an admin listed"),
            "{url}: {refused}"
        );
    }
    for url in ["http://shop.test/", "http://10.0.0.5:9000/health"] {
        assert_eq!(judged(&service, url, false), Ok(()), "{url}");
    }
    assert_eq!(
        judged(&rules(&[], Seat::Cli), "http://other.test/", false),
        Ok(())
    );
    let from = Url::parse("http://shop.test/").unwrap();
    let to = Url::parse("http://other.test/").unwrap();
    assert!(service.judge_redirect(&from, &to, false).is_err());
}

#[test]
fn a_wildcard_entry_never_lifts_the_address_rules() {
    let address = |text: &str| text.parse::<IpAddr>().unwrap();
    let url = Url::parse("http://a.lab.test/").unwrap();
    for seat in [Seat::Cli, Seat::Service] {
        let wildcard = rules(&["*.lab.test"], seat);
        assert_eq!(judged(&wildcard, "http://a.lab.test/", true), Ok(()));
        assert_eq!(wildcard.judge_address(&url, address("10.1.2.3")), Ok(()));
        assert_eq!(
            wildcard.judge_address(&url, address("169.254.169.254")),
            Err(HttpRule::MetadataAddress),
            "{seat:?}"
        );
        for local in ["127.0.0.1", "::1", "0.0.0.0"] {
            assert_eq!(
                wildcard.judge_address(&url, address(local)),
                Err(HttpRule::LocalAddress),
                "{local} on {seat:?}"
            );
        }
        let exact = rules(&["a.lab.test"], seat);
        assert_eq!(exact.judge_address(&url, address("127.0.0.1")), Ok(()));
        assert_eq!(
            exact.judge_address(&url, address("169.254.169.254")),
            Ok(())
        );
    }
}

#[test]
fn a_wildcard_entry_needs_two_labels_after_its_star() {
    for entry in ["*.lab.test", "*.a.b.c:8443"] {
        assert!(HostPattern::parse(entry).is_ok(), "{entry}");
    }
    for entry in ["*.com", "*.com:443", "*.test.", "*."] {
        assert!(HostPattern::parse(entry).is_err(), "{entry}");
    }
}

/// Each form of a metadata address that the review listed: the other
/// clouds, and an IPv4 metadata address inside an IPv6 address.
const MORE_METADATA_FORMS: [&str; 12] = [
    "http://100.100.100.200/",
    "http://192.0.0.192/",
    "http://168.63.129.16/",
    "http://[::169.254.169.254]/",
    "http://[::a9fe:a9fe]/",
    "http://[64:ff9b::169.254.169.254]/",
    "http://[2002:a9fe:a9fe::1]/",
    "http://[2001:0:a9fe:a9fe::1]/",
    "http://[2001:0:4136:e378:8000:63bf:5601:5601]/",
    "http://[2001:0:4136:e378:8000:63bf:57c0:7eef]/",
    "http://[::ffff:100.100.100.200]/",
    "http://[64:ff9b::a83f:8110]/",
];

/// Each form of a loopback, unspecified or site-local address inside or
/// beside the plain forms.
const MORE_LOCAL_FORMS: [&str; 6] = [
    "http://[::127.0.0.1]/",
    "http://[64:ff9b::7f00:1]/",
    "http://[2002:7f00:1::]/",
    "http://[2001:0:7f00:1::]/",
    "http://[fec0::1]/",
    "http://[feff::1]/",
];

#[test]
fn every_metadata_and_local_form_is_judged_by_the_address_inside_it() {
    for seat in [Seat::Cli, Seat::Service] {
        for url in MORE_METADATA_FORMS {
            assert_eq!(
                judged(&rules(&[], seat), url, false),
                Err(HttpRule::MetadataAddress),
                "{url} on {seat:?}"
            );
        }
    }
    for url in MORE_LOCAL_FORMS {
        assert_eq!(judged(&rules(&[], Seat::Cli), url, false), Ok(()), "{url}");
        assert_eq!(
            judged(&rules(&[], Seat::Service), url, false),
            Err(HttpRule::LocalAddress),
            "{url}"
        );
    }
    let url = Url::parse("http://shop.test/").unwrap();
    let service = rules(&["shop.test"], Seat::Service);
    let unlisted = rules(&[], Seat::Service);
    for text in [
        "fc00::1",
        "fd12:3456::1",
        "2001:db8::1",
        "64:ff9b::a00:5",
        "2002:a00:5::",
    ] {
        let address = text.parse::<IpAddr>().unwrap();
        assert_eq!(unlisted.judge_address(&url, address), Ok(()), "{text}");
        assert_eq!(service.judge_address(&url, address), Ok(()), "{text}");
    }
    for text in [
        "2002:a9fe:a9fe::",
        "::ffff:168.63.129.16",
        "2001:0:4136:e378:8000:63bf:5601:5601",
    ] {
        let address = text.parse::<IpAddr>().unwrap();
        assert_eq!(
            unlisted.judge_address(&url, address),
            Err(HttpRule::MetadataAddress),
            "{text}"
        );
    }
}

fn native_step(plugin: &str, function: &str, keys: &[&str]) -> Provider {
    Provider::Native {
        plugin: plugin.into(),
        function: function.into(),
        arguments: keys
            .iter()
            .map(|key| ((*key).to_string(), serde_json::json!("http://api.test/")))
            .collect(),
    }
}

#[test]
fn a_placeholder_in_the_function_or_an_argument_name_of_a_native_step_is_refused() {
    let file = PolicyFile::from_bytes(b"http_hosts[1]: api.test\n").unwrap();
    for policy in [
        ToolPolicy::without_file(),
        ToolPolicy::without_file().on_seat(Seat::Cli),
        ToolPolicy {
            file: file.clone(),
            source: None,
            seat: Seat::Service,
            own: Vec::new(),
            function_lines: Vec::new(),
            environment: None,
        },
    ] {
        for step in [
            native_step(HTTP_PLUGIN, "${secrets.api.fn}", &["url"]),
            native_step(HTTP_PLUGIN, "check", &["url", "${secrets.api.key}"]),
            native_step(HTTP_PLUGIN, "check", &["url", "x-$${config.key}"]),
            native_step("tumult-net", "${config.fn}", &["listen"]),
            native_step("tumult-net", "inject_latency", &["${config.key}"]),
        ] {
            assert!(
                matches!(verdict(&policy, &step), Verdict::Refused { .. }),
                "{step:?}"
            );
        }
        assert_eq!(
            verdict(
                &policy,
                &native_step("tumult-net", "inject_latency", &["listen"])
            ),
            Verdict::Cleared { admin: None }
        );
    }
}

#[test]
fn a_header_that_the_client_sets_is_refused_before_the_run() {
    let step = |name: &str| Provider::Native {
        plugin: HTTP_PLUGIN.into(),
        function: "send".into(),
        arguments: HashMap::from([
            ("url".to_string(), serde_json::json!("http://api.test/")),
            ("headers".to_string(), serde_json::json!({ name: "x" })),
        ]),
    };
    let cli = ToolPolicy::without_file().on_seat(Seat::Cli);
    for name in [
        "Host",
        "content-length",
        "Transfer-Encoding",
        "CONNECTION",
        "upgrade",
        "TE",
        "trailer",
        "Keep-Alive",
        "proxy-authorization",
        "Proxy-Connection",
        "proxy-anything",
    ] {
        assert!(
            matches!(verdict(&cli, &step(name)), Verdict::Refused { .. }),
            "{name}"
        );
    }
    for name in [
        "x-api-key",
        "authorization",
        "content-type",
        "accept",
        "x-proxy",
    ] {
        assert_eq!(
            verdict(&cli, &step(name)),
            Verdict::Cleared { admin: None },
            "{name}"
        );
    }
}

#[test]
fn a_refusal_of_an_unlisted_host_says_how_an_admin_allows_it() {
    use crate::tool_policy::{Place, PlanRefusal, RefusedStep};
    let service_rule = rules(&[], Seat::Service)
        .judge_url("http://shop.test/", false)
        .unwrap_err();
    for rule in [HttpRule::HostNotListed, service_rule] {
        let refusal = PlanRefusal::Steps(vec![RefusedStep {
            place: Place::Method(0),
            rule: Rule::Http(rule),
        }]);
        let text = refusal.to_string();
        assert!(
            text.contains("sk an admin, who can list ")
                && text.ends_with(" with: tumult tools allow-host <host>"),
            "{text}"
        );
    }
}

/// A send step with `arguments` beside its URL.
fn http_step_with(extra: serde_json::Value) -> Provider {
    let serde_json::Value::Object(extra) = extra else {
        panic!("the arguments are an object");
    };
    let mut arguments: HashMap<String, serde_json::Value> = extra.into_iter().collect();
    arguments.insert("url".into(), serde_json::json!("http://api.test/"));
    Provider::Native {
        plugin: HTTP_PLUGIN.into(),
        function: "check".into(),
        arguments,
    }
}

#[test]
fn a_body_regex_too_costly_to_run_is_refused_before_the_run() {
    let cli = ToolPolicy::without_file().on_seat(Seat::Cli);
    for pattern in [
        "(?:(?:a?){300}){300}b",
        "(?:a?){400}b",
        "(?:a|aa|aaa|b){40}c",
        "(?:a*){80}b",
        "[a-zA-Z0-9_]{300}!",
    ] {
        let step = http_step_with(serde_json::json!({ "body_regex": pattern }));
        assert!(
            matches!(verdict(&cli, &step), Verdict::Refused { .. }),
            "{pattern}"
        );
    }
    let past_the_cap = format!("[{}]", "a".repeat(1023));
    let step = http_step_with(serde_json::json!({ "body_regex": past_the_cap }));
    assert!(matches!(verdict(&cli, &step), Verdict::Refused { .. }));
    let at_the_cap = format!("[{}]", "a".repeat(1022));
    for pattern in [
        "\"version\":\"3\\.",
        "ready|ok",
        "${config.pattern}",
        at_the_cap.as_str(),
    ] {
        let step = http_step_with(serde_json::json!({ "body_regex": pattern }));
        assert!(
            matches!(verdict(&cli, &step), Verdict::Cleared { admin: None }),
            "{pattern}"
        );
    }
}

#[test]
fn a_body_regex_sees_the_first_64_kib() {
    let body = vec![b'a'; 70_000];

    assert_eq!(body_regex_window(&body).len(), 65_536);
    assert_eq!(body_regex_window(&body[..100]).len(), 100);
}

#[test]
fn a_header_name_that_is_not_an_http_token_is_refused_before_the_run() {
    let cli = ToolPolicy::without_file().on_seat(Seat::Cli);
    for name in ["x y", "x:y", "x\ny", "", "caf\u{e9}", "a(b)", "x\"y"] {
        let step = http_step_with(serde_json::json!({ "headers": { name: "v" } }));
        assert!(
            matches!(verdict(&cli, &step), Verdict::Refused { .. }),
            "{name:?}"
        );
    }
    for name in ["X-Request-Id", "authorization", "x_trace.1!#$%&'*+^`|~"] {
        let step = http_step_with(serde_json::json!({ "headers": { name: "v" } }));
        assert!(
            matches!(verdict(&cli, &step), Verdict::Cleared { admin: None }),
            "{name:?}"
        );
    }
}

#[test]
fn a_name_with_an_empty_label_is_held_by_no_wildcard() {
    let cli = rules(&["*.lab.test"], Seat::Cli);
    assert_eq!(judged(&cli, "http://a.lab.test/", true), Ok(()));
    for url in [
        "http://a..lab.test/",
        "http://..lab.test/",
        "http://a.b..lab.test/",
    ] {
        assert_eq!(
            judged(&cli, url, true),
            Err(HttpRule::HostNotListed),
            "{url}"
        );
    }
}

/// The NAT64 forms of local use and the SIIT form, each holding a
/// metadata or a loopback address.
#[test]
fn the_local_use_nat64_and_the_siit_forms_are_judged_by_the_address_inside() {
    for seat in [Seat::Cli, Seat::Service] {
        for url in [
            "http://[64:ff9b:1::a9fe:a9fe]/",
            "http://[64:ff9b:1:a9fe:a9:fe00::]/",
            "http://[64:ff9b:1:6464:64:c800::]/",
            "http://[::ffff:0:a9fe:a9fe]/",
            "http://[::ffff:0:169.254.169.254]/",
        ] {
            assert_eq!(
                judged(&rules(&[], seat), url, false),
                Err(HttpRule::MetadataAddress),
                "{url}"
            );
        }
    }
    for url in [
        "http://[64:ff9b:1::7f00:1]/",
        "http://[64:ff9b:1:7f00:0:100::]/",
        "http://[::ffff:0:127.0.0.1]/",
    ] {
        assert_eq!(
            judged(&rules(&[], Seat::Service), url, false),
            Err(HttpRule::LocalAddress),
            "{url}"
        );
    }
}

/// The names that mean this machine, as the review listed them.
const THIS_MACHINE: [&str; 13] = [
    "localhost",
    "app.localhost",
    "127.0.0.1",
    "[::1]",
    "0.0.0.0",
    "[::]",
    "ip6-localhost",
    "ip6-loopback",
    "localhost.localdomain",
    "host.docker.internal",
    "host.containers.internal",
    "gateway.docker.internal",
    "kubernetes.docker.internal",
];

/// The wildcard entries that hold a name of this machine.
const THIS_MACHINE_WILDCARDS: [&str; 3] = [
    "*.dev.localhost",
    "*.docker.internal",
    "*.containers.internal",
];

#[test]
fn an_entry_of_this_machine_without_a_port_holds_on_the_cli_only() {
    for entry in THIS_MACHINE.iter().chain(&THIS_MACHINE_WILDCARDS) {
        let pattern = HostPattern::parse(entry).unwrap_or_else(|e| panic!("{entry}: {e}"));
        assert!(pattern.names_every_port_of_this_machine(), "{entry}");
        let with_port = HostPattern::parse(&format!("{entry}:8080")).unwrap();
        assert!(
            !with_port.names_every_port_of_this_machine(),
            "{entry}:8080"
        );
    }
    for entry in ["*.lab.test", "api.test", "*.internal.test"] {
        assert!(!HostPattern::parse(entry)
            .unwrap()
            .names_every_port_of_this_machine());
    }
    // On the CLI the entry holds every port, as before; on a service it
    // holds none.
    let cli = rules(&["localhost"], Seat::Cli);
    assert_eq!(judged(&cli, "http://localhost:8080/", true), Ok(()));
    let service = rules(&["localhost"], Seat::Service);
    assert_eq!(
        judged(&service, "http://localhost:8080/", false),
        Err(HttpRule::ServiceHostNotListed)
    );
    let wildcard = rules(&["*.dev.localhost"], Seat::Service);
    assert_eq!(
        judged(&wildcard, "http://app.dev.localhost:8080/", false),
        Err(HttpRule::ServiceHostNotListed)
    );
}

#[test]
fn a_service_refuses_a_file_with_an_entry_of_this_machine_without_a_port_and_the_cli_takes_it() {
    let dir = tempfile::tempdir().unwrap();
    for (entry, line) in [("localhost", 2), ("*.dev.localhost", 2), ("[::1]", 2)] {
        let path = dir.path().join("tools.toon");
        std::fs::write(
            &path,
            format!("images[1]: demo\nhttp_hosts[2]: \"api.test:80\", \"{entry}\"\n"),
        )
        .unwrap();
        let cli = ToolPolicy::load_first_on(std::slice::from_ref(&path), Seat::Cli).unwrap();
        assert_eq!(cli.seat(), Seat::Cli);
        let error = ToolPolicy::load_first_on(&[path], Seat::Service)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains(&format!("line {line}: ")),
            "{entry}: {error}"
        );
        assert!(error.contains("every port of this machine"), "{error}");
    }
}

#[test]
fn a_url_without_slashes_after_its_scheme_is_refused_on_every_seat() {
    for seat in [Seat::Cli, Seat::Service] {
        let listed = rules(&["api.test:80"], seat);
        for url in [
            "http:api.test/",
            "http:/api.test/",
            "https:api.test",
            "http:\\api.test/",
        ] {
            assert_eq!(
                judged(&listed, url, false),
                Err(HttpRule::UrlNotValid),
                "{url}"
            );
        }
        assert_eq!(judged(&listed, "http://api.test/", false), Ok(()));
    }
}

#[test]
fn a_port_in_an_entry_is_plain() {
    for entry in [
        "api.test:+80",
        "api.test:080",
        "api.test:0",
        "api.test:65536",
        "[::1]:+80",
    ] {
        assert!(HostPattern::parse(entry).is_err(), "{entry}");
    }
    let listed = rules(&["api.test:80"], Seat::Service);
    assert_eq!(
        listed.judge_url("http://api.test:80/", false).map(|_| ()),
        Ok(())
    );
    for url in ["http://api.test:080/", "http://api.test:0080/"] {
        assert_eq!(
            listed.judge_url(url, false).map(|_| ()),
            Err(HttpRule::UrlNotValid),
            "{url}"
        );
    }
}

#[test]
fn an_address_has_the_strictest_kind_of_each_form_it_holds() {
    use AddressKind::{Metadata, NoHost, Private, Public};
    for (address, kind) in [
        ("169.254.169.254", Metadata),
        ("169.254.0.1", Metadata),
        ("100.100.100.200", Metadata),
        ("192.0.0.192", Metadata),
        ("168.63.129.16", Metadata),
        ("fe80::1", Metadata),
        ("fd00:ec2::254", Metadata),
        ("::ffff:169.254.169.254", Metadata),
        ("64:ff9b::a9fe:a9fe", Metadata),
        ("0.0.0.0", NoHost),
        ("0.1.2.3", NoHost),
        ("::", NoHost),
        ("224.0.0.1", NoHost),
        ("255.255.255.255", NoHost),
        ("ff02::1", NoHost),
        ("127.0.0.1", Private),
        ("::1", Private),
        ("::ffff:127.0.0.1", Private),
        ("10.1.2.3", Private),
        ("172.16.0.1", Private),
        ("192.168.1.1", Private),
        ("100.64.0.1", Private),
        ("100.127.255.255", Private),
        ("192.0.0.1", Private),
        ("198.18.0.1", Private),
        ("198.19.255.255", Private),
        ("240.0.0.1", Private),
        ("fd12::1", Private),
        ("fec0::1", Private),
        ("2002:a00:1::1", Private),
        ("9.9.9.9", Public),
        ("100.63.255.255", Public),
        ("100.128.0.1", Public),
        ("192.0.1.1", Public),
        ("198.17.255.255", Public),
        ("198.20.0.1", Public),
        ("2620:fe::fe", Public),
        ("64:ff9b::909:909", Public),
    ] {
        assert_eq!(address_kind(address.parse().unwrap()), kind, "{address}");
    }
}

use super::super::{
    Image, PluginSource, PolicyFile, Rule, Seat, StepFacts, TargetArgument, TargetKind,
    TargetPattern, ToolPolicy, Verdict,
};
use crate::types::Provider;

/// A bundled plugin whose one function has the target arguments `targets`.
struct Facts {
    targets: Vec<TargetArgument>,
}

impl StepFacts for Facts {
    fn plugin_source(&self, _plugin: &str) -> Option<PluginSource> {
        Some(PluginSource::Bundled)
    }

    fn images(&self, _plugin: &str, _function: &str) -> Vec<Image> {
        Vec::new()
    }

    fn targets(&self, _plugin: &str, _function: &str) -> Vec<TargetArgument> {
        self.targets.clone()
    }
}

fn argument(name: &str, kind: TargetKind, default: Option<&str>) -> TargetArgument {
    TargetArgument {
        name: name.into(),
        kind,
        default: default.map(str::to_string),
    }
}

fn policy(text: &str, seat: Seat) -> ToolPolicy {
    ToolPolicy {
        file: PolicyFile::from_bytes(text.as_bytes()).unwrap(),
        source: None,
        seat,
    }
}

fn script(arguments: serde_json::Value) -> Provider {
    let serde_json::Value::Object(map) = arguments else {
        panic!("arguments are an object");
    };
    Provider::Script {
        plugin: "tumult-db-redis".into(),
        function: "redis-ping".into(),
        arguments: map.into_iter().collect(),
        timeout_s: None,
    }
}

fn native(plugin: &str, arguments: serde_json::Value) -> Provider {
    let serde_json::Value::Object(map) = arguments else {
        panic!("arguments are an object");
    };
    Provider::Native {
        plugin: plugin.into(),
        function: "act".into(),
        arguments: map.into_iter().collect(),
    }
}

fn judged(policy: &ToolPolicy, targets: Vec<TargetArgument>, step: &Provider) -> Verdict {
    let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 20).unwrap();
    policy.judge_on(step, &Facts { targets }, today)
}

fn cleared(verdict: &Verdict) -> bool {
    matches!(verdict, Verdict::Cleared { .. })
}

fn not_listed(argument: &str) -> Verdict {
    Verdict::Refused {
        rule: Rule::TargetNotListed {
            argument: argument.into(),
        },
    }
}

const LISTED: &str = r#"targets[6]: demo-redis, "demo-kafka:9092", "10.20.0.0/16", "fd00:ab::/32", "demo-*", "[::1]:6379"
"#;

#[test]
fn an_entry_of_targets_is_a_host_an_address_a_range_or_a_container_prefix() {
    for entry in [
        "demo-redis",
        "demo-redis:6379",
        "10.0.0.7",
        "10.0.0.0/8",
        "fd00::/8",
        "[::1]:80",
        "demo-*",
        "demo_db",
    ] {
        assert!(TargetPattern::parse(entry).is_ok(), "{entry}");
    }
    for entry in [
        "",
        "*",
        "a b",
        "10.0.0.0/33",
        "fd00::/129",
        "demo:port",
        "http://demo",
        "*.lab.test",
        "-demo*",
        "demo-redis:6379/8",
    ] {
        let error = TargetPattern::parse(entry).unwrap_err();
        assert_eq!(
            error,
            format!(
                "the targets entry `{entry}` is not a host, an address, a range or a container"
            ),
        );
    }
}

#[test]
fn a_policy_file_with_a_bad_target_entry_is_refused_and_one_without_targets_still_reads() {
    let error = PolicyFile::from_bytes(b"targets[1]: \"a b\"\n").unwrap_err();
    let old = PolicyFile::from_bytes(b"http_hosts[1]: \"demo-app:8080\"\n").unwrap();
    let cloud = PolicyFile::from_bytes(b"cloud: true\n").unwrap();

    assert!(error.contains("`a b`"), "{error}");
    assert!(old.targets.is_empty() && !old.cloud);
    assert!(cloud.cloud);
    assert_eq!(cloud.to_toon().unwrap().trim(), "cloud: true");
}

#[test]
fn on_a_service_a_host_must_be_held_by_an_entry_without_a_port() {
    let service = policy(LISTED, Seat::Service);
    let host = || vec![argument("redis_host", TargetKind::Host, None)];

    for value in ["demo-redis", "DEMO-REDIS", "10.20.3.4"] {
        let step = script(serde_json::json!({ "redis_host": value }));
        assert!(cleared(&judged(&service, host(), &step)), "{value}");
    }
    for value in [
        "demo-kafka",
        "demo-kafka-0",
        "other",
        "10.21.0.1",
        "demo-redis:6379",
        "",
    ] {
        let step = script(serde_json::json!({ "redis_host": value }));
        assert_eq!(
            judged(&service, host(), &step),
            not_listed("redis_host"),
            "{value}"
        );
    }
}

#[test]
fn a_host_and_port_needs_its_port_and_every_one_of_a_list_is_judged() {
    let service = policy(LISTED, Seat::Service);
    let bootstrap = || vec![argument("kafka_bootstrap", TargetKind::HostPort, None)];

    for value in [
        "demo-kafka:9092",
        "demo-redis:1234",
        "demo-redis:1,demo-kafka:9092",
        "[::1]:6379",
    ] {
        let step = script(serde_json::json!({ "kafka_bootstrap": value }));
        assert!(cleared(&judged(&service, bootstrap(), &step)), "{value}");
    }
    for value in [
        "demo-kafka:9093",
        "demo-kafka",
        "demo-redis:1,other:9092",
        "[::1]:6380",
        "demo-redis:1,",
    ] {
        let step = script(serde_json::json!({ "kafka_bootstrap": value }));
        assert_eq!(
            judged(&service, bootstrap(), &step),
            not_listed("kafka_bootstrap"),
            "{value}"
        );
    }
}

#[test]
fn an_address_is_held_by_its_range_and_a_list_needs_every_address_held() {
    let service = policy(LISTED, Seat::Service);
    let list = || vec![argument("cluster_ips", TargetKind::AddressList, None)];
    let one = || vec![argument("target_ip", TargetKind::Address, None)];

    let held = script(serde_json::json!({ "cluster_ips": "10.20.0.1, 10.20.255.254" }));
    let half = script(serde_json::json!({ "cluster_ips": "10.20.0.1,10.30.0.1" }));
    let v6 = script(serde_json::json!({ "target_ip": "fd00:ab::9" }));
    let far_in_v6 = script(serde_json::json!({ "target_ip": "fd00:ab:ffff::1" }));
    let v6_host = script(serde_json::json!({ "target_host": "fd00:ab:ffff::1" }));
    let host = || vec![argument("target_host", TargetKind::Host, None)];
    let name = script(serde_json::json!({ "target_ip": "demo-redis" }));

    assert!(cleared(&judged(&service, list(), &held)));
    assert_eq!(judged(&service, list(), &half), not_listed("cluster_ips"));
    assert!(cleared(&judged(&service, one(), &v6)));
    assert!(cleared(&judged(&service, one(), &far_in_v6)));
    assert!(cleared(&judged(&service, host(), &v6_host)));
    assert_eq!(judged(&service, one(), &name), not_listed("target_ip"));
}

#[test]
fn a_container_is_held_by_its_exact_name_or_a_prefix() {
    let service = policy(LISTED, Seat::Service);
    let container = || vec![argument("container_id", TargetKind::Container, None)];

    for value in ["demo-redis", "demo-postgres", "demo-"] {
        let step = script(serde_json::json!({ "container_id": value }));
        assert!(cleared(&judged(&service, container(), &step)), "{value}");
    }
    for value in ["tumult-postgres", "Demo-redis", "xdemo-a"] {
        let step = script(serde_json::json!({ "container_id": value }));
        assert_eq!(
            judged(&service, container(), &step),
            not_listed("container_id"),
            "{value}"
        );
    }
}

#[test]
fn a_url_follows_the_http_hosts_of_the_policy() {
    let service = policy("http_hosts[1]: \"demo-app:8080\"\n", Seat::Service);
    let url = || vec![argument("otel_endpoint", TargetKind::Url, None)];

    let listed = script(serde_json::json!({ "otel_endpoint": "http://demo-app:8080/v1" }));
    let other = script(serde_json::json!({ "otel_endpoint": "http://demo-app:9090/v1" }));

    assert!(cleared(&judged(&service, url(), &listed)));
    assert!(matches!(
        judged(&service, url(), &other),
        Verdict::Refused {
            rule: Rule::Http(_)
        }
    ));
}

#[test]
fn a_missing_argument_is_judged_by_its_default_and_any_case_of_its_name() {
    let service = policy(LISTED, Seat::Service);
    let local = || vec![argument("redis_host", TargetKind::Host, Some("localhost"))];
    let none = || vec![argument("redis_host", TargetKind::Host, None)];

    let empty = script(serde_json::json!({}));
    let upper = script(serde_json::json!({ "REDIS_HOST": "other" }));

    assert_eq!(judged(&service, local(), &empty), not_listed("redis_host"));
    assert!(cleared(&judged(&service, none(), &empty)));
    assert_eq!(judged(&service, none(), &upper), not_listed("redis_host"));
}

#[test]
fn the_cli_names_any_target_but_a_metadata_address() {
    let cli = policy("", Seat::Cli);
    let listed = policy("targets[1]: \"169.254.169.254\"\n", Seat::Cli);
    let host = || {
        vec![
            argument("target_host", TargetKind::Host, None),
            argument("cluster_ips", TargetKind::AddressList, None),
        ]
    };

    let anywhere =
        script(serde_json::json!({ "target_host": "example.org", "cluster_ips": "10.0.0.1" }));
    assert!(cleared(&judged(&cli, host(), &anywhere)));
    for (name, value) in [
        ("target_host", "169.254.169.254"),
        ("target_host", "fe80::1"),
        ("target_host", "[fd00:ec2::254]:80"),
        ("cluster_ips", "10.0.0.1,100.100.100.200"),
    ] {
        let step = script(serde_json::json!({ name: value }));
        assert_eq!(
            judged(&cli, host(), &step),
            Verdict::Refused {
                rule: Rule::TargetMetadata {
                    argument: name.into()
                }
            },
            "{value}"
        );
    }
    let exact = script(serde_json::json!({ "target_host": "169.254.169.254" }));
    assert!(cleared(&judged(&listed, host(), &exact)));
    // An entry of another host does not let the metadata address through.
    let other = policy("targets[1]: demo-redis\n", Seat::Cli);
    assert_eq!(
        judged(&other, host(), &exact),
        Verdict::Refused {
            rule: Rule::TargetMetadata {
                argument: "target_host".into()
            }
        }
    );
}

#[test]
fn a_number_is_judged_as_its_digits() {
    let service = policy("targets[1]: \"1234\"\n", Seat::Service);
    let container = || vec![argument("container_id", TargetKind::Container, None)];

    let digits = script(serde_json::json!({ "container_id": 1234 }));
    let other = script(serde_json::json!({ "container_id": 99 }));

    assert!(cleared(&judged(&service, container(), &digits)));
    assert_eq!(
        judged(&service, container(), &other),
        not_listed("container_id")
    );
}

#[test]
fn a_refusal_names_the_argument_and_the_command_but_not_the_value() {
    let service = policy("", Seat::Service);
    let step = script(serde_json::json!({ "redis_host": "secret-host-7731" }));

    let Verdict::Refused { rule } = judged(
        &service,
        vec![argument("redis_host", TargetKind::Host, None)],
        &step,
    ) else {
        panic!("the step was cleared");
    };
    let text = rule.to_string();

    assert!(text.contains("redis_host"), "{text}");
    assert!(
        text.contains("tumult tools allow-target <target>"),
        "{text}"
    );
    assert!(!text.contains("secret-host-7731"), "{text}");
}

#[test]
fn a_native_step_is_judged_by_its_target_arguments_too() {
    let service = policy(LISTED, Seat::Service);
    let upstream = || vec![argument("upstream", TargetKind::HostPort, None)];

    let held = native(
        "tumult-net",
        serde_json::json!({ "upstream": "demo-kafka:9092" }),
    );
    let other = native(
        "tumult-net",
        serde_json::json!({ "upstream": "other:9092" }),
    );

    assert!(cleared(&judged(&service, upstream(), &held)));
    assert_eq!(judged(&service, upstream(), &other), not_listed("upstream"));
}

#[test]
fn a_service_runs_tumult_cloud_only_when_the_policy_says_cloud_true() {
    let step = native("tumult-cloud", serde_json::json!({}));
    let refused = Verdict::Refused {
        rule: Rule::CloudNotAllowed,
    };

    assert_eq!(
        judged(&policy("", Seat::Service), Vec::new(), &step),
        refused
    );
    assert!(cleared(&judged(
        &policy("cloud: true\n", Seat::Service),
        Vec::new(),
        &step
    )));
    assert!(cleared(&judged(&policy("", Seat::Cli), Vec::new(), &step)));
}

fn load(tool: crate::types::LoadTool, script: &str) -> crate::types::LoadConfig {
    crate::types::LoadConfig {
        tool,
        script: script.into(),
        vus: None,
        duration_s: None,
        thresholds: std::collections::HashMap::new(),
        profile: None,
    }
}

#[test]
fn the_url_of_an_oha_load_follows_the_http_hosts_of_the_policy() {
    use crate::types::LoadTool;
    let service = policy("http_hosts[1]: \"demo-app:8080\"\n", Seat::Service);
    let cli = policy("", Seat::Cli);

    let listed = load(LoadTool::Oha, "http://demo-app:8080/api");
    let other = load(LoadTool::Oha, "http://other:8080/api");
    let metadata = load(LoadTool::Oha, "http://169.254.169.254/latest");
    let k6 = load(LoadTool::K6, "http://other:8080/api");

    assert!(cleared(&service.judge_load_target(&listed)));
    assert!(matches!(
        service.judge_load_target(&other),
        Verdict::Refused {
            rule: Rule::Http(_)
        }
    ));
    assert!(cleared(&cli.judge_load_target(&other)));
    assert!(matches!(
        cli.judge_load_target(&metadata),
        Verdict::Refused {
            rule: Rule::Http(_)
        }
    ));
    assert!(cleared(&service.judge_load_target(&k6)));
}

#[test]
fn a_default_host_is_not_judged_when_the_step_names_a_container() {
    let service = policy("targets[1]: demo-postgres\n", Seat::Service);
    let both = || {
        vec![
            argument("container_id", TargetKind::Container, None),
            argument("pg_host", TargetKind::Host, Some("localhost")),
        ]
    };

    let inside = script(serde_json::json!({ "container_id": "demo-postgres" }));
    let named = script(serde_json::json!({ "container_id": "demo-postgres", "pg_host": "other" }));
    let outside = script(serde_json::json!({}));

    assert!(cleared(&judged(&service, both(), &inside)));
    assert_eq!(judged(&service, both(), &named), not_listed("pg_host"));
    assert_eq!(judged(&service, both(), &outside), not_listed("pg_host"));

    // The default of a second container is judged all the same.
    let two = vec![
        argument("container_id", TargetKind::Container, None),
        argument("sidecar", TargetKind::Container, Some("other-box")),
    ];
    assert_eq!(judged(&service, two, &inside), not_listed("sidecar"));
}

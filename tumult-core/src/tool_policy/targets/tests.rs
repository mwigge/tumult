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

    fn targets(&self, plugin: &str, _function: &str) -> Vec<TargetArgument> {
        // The SSH step itself names its host by allow_remote, not here.
        if plugin == "tumult-ssh" {
            return Vec::new();
        }
        self.targets.clone()
    }
}

fn argument(name: &str, kind: TargetKind, default: Option<&str>) -> TargetArgument {
    TargetArgument {
        name: name.into(),
        kind,
        default: default.map(str::to_string),
        inside_container: false,
        port: None,
        absent_all: false,
    }
}

/// A target argument that the function reaches from inside the container
/// a step names.
fn inside(name: &str, kind: TargetKind, default: Option<&str>) -> TargetArgument {
    TargetArgument {
        inside_container: true,
        ..argument(name, kind, default)
    }
}

fn refused(rule: Rule) -> Verdict {
    Verdict::Refused { rule }
}

fn not_a_host(argument: &str) -> Verdict {
    refused(Rule::TargetNotAHost {
        argument: argument.into(),
    })
}

fn policy(text: &str, seat: Seat) -> ToolPolicy {
    ToolPolicy {
        file: PolicyFile::from_bytes(text.as_bytes()).unwrap(),
        source: None,
        seat,
        own: Vec::new(),
        function_lines: Vec::new(),
        environment: None,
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
        "fd00::/32",
        "fd00::7",
        "[::1]:80",
        "demo-*",
        "demo_db",
        "namespace:shop-prod",
        "namespace:kube-system",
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
        "namespace:",
        "namespace:Shop",
        "namespace:shop-",
        "namespace:*",
        "10.0.0.010",
        "010.0.0.1/8",
        "+10.0.0.1",
        "10.0.0.0/+8",
    ] {
        let error = TargetPattern::parse(entry).unwrap_err();
        assert_eq!(
            error,
            format!(
                "the targets entry `{entry}` is not a host, an address, a range, a container or \
                 a namespace"
            ),
        );
    }
}

#[test]
fn a_policy_file_with_a_bad_target_entry_is_refused_and_one_without_targets_still_reads() {
    let error = PolicyFile::from_bytes(b"targets[1]: \"a b\"\n").unwrap_err();
    let old = PolicyFile::from_bytes(b"http_hosts[1]: \"demo-app:8080\"\n").unwrap();
    let cloud = PolicyFile::from_bytes(b"cloud[1]: aws/ec2_stop_instance\n").unwrap();

    assert!(error.contains("`a b`"), "{error}");
    assert!(error.starts_with("line 1: "), "{error}");
    assert!(old.targets.is_empty() && old.cloud.is_empty());
    assert_eq!(cloud.cloud, ["aws/ec2_stop_instance"]);
    assert_eq!(
        cloud.to_toon().unwrap().trim(),
        "cloud[1]: aws/ec2_stop_instance"
    );
}

#[test]
fn on_a_service_a_host_must_be_held_by_an_entry_without_a_port() {
    let service = policy(LISTED, Seat::Service);
    let host = || vec![argument("redis_host", TargetKind::Host, None)];

    for value in ["demo-redis", "DEMO-REDIS", "10.20.3.4", "fd00:ab::7"] {
        let step = script(serde_json::json!({ "redis_host": value }));
        assert!(cleared(&judged(&service, host(), &step)), "{value}");
    }
    for value in [
        "demo-kafka",
        "demo-kafka-0",
        "other",
        "10.21.0.1",
        "fd00:ac::7",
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
    assert_eq!(judged(&service, one(), &name), not_a_host("target_ip"));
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
fn a_missing_argument_is_judged_by_its_default_and_a_name_in_another_case_is_refused() {
    let service = policy(LISTED, Seat::Service);
    let local = || vec![argument("redis_host", TargetKind::Host, Some("localhost"))];
    let none = || vec![argument("redis_host", TargetKind::Host, None)];

    let empty = script(serde_json::json!({}));
    let upper = script(serde_json::json!({ "REDIS_HOST": "other" }));

    assert_eq!(judged(&service, local(), &empty), not_listed("redis_host"));
    assert!(cleared(&judged(&service, none(), &empty)));
    assert_eq!(
        judged(&service, none(), &upper),
        Verdict::Refused {
            rule: Rule::ArgumentNameCase {
                argument: "redis_host".into()
            }
        }
    );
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
        ("target_host", "[fd00:ec2::254]"),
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

fn load(tool: crate::types::LoadTool, script: &str) -> crate::types::LoadConfig {
    crate::types::LoadConfig {
        tool,
        script: script.into(),
        vus: None,
        duration_s: None,
        thresholds: std::collections::HashMap::new(),
        profile: None,
        max_rps: None,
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
fn a_range_that_names_too_many_addresses_is_refused_with_the_line_of_the_file() {
    for (entry, least) in [
        ("0.0.0.0/0", 8),
        ("10.0.0.0/7", 8),
        ("::/0", 32),
        ("fd00::/31", 32),
    ] {
        assert_eq!(
            TargetPattern::parse(entry).unwrap_err(),
            format!(
                "the targets entry `{entry}` names too many addresses: a range is /{least} or \
                 longer"
            )
        );
    }
    let error = PolicyFile::from_bytes(b"http_hosts[1]: shop\ntargets[2]: demo, \"0.0.0.0/0\"\n")
        .unwrap_err();
    assert!(error.starts_with("line 2: "), "{error}");
    assert!(error.contains("`0.0.0.0/0`"), "{error}");
}

#[test]
fn a_range_never_lets_a_loopback_link_local_metadata_or_unspecified_address_through() {
    let ranges = r#"targets[4]: "127.0.0.0/8", "169.254.0.0/16", "0.0.0.0/8", "fe80::/32"
"#;
    let service = policy(ranges, Seat::Service);
    let cli = policy(ranges, Seat::Cli);
    let host = || vec![argument("target_host", TargetKind::Host, None)];

    for value in ["127.0.0.1", "0.0.0.0", "::ffff:127.0.0.1"] {
        let step = script(serde_json::json!({ "target_host": value }));
        assert_eq!(
            judged(&service, host(), &step),
            not_listed("target_host"),
            "{value}"
        );
    }
    for value in ["169.254.169.254", "fe80::1"] {
        let step = script(serde_json::json!({ "target_host": value }));
        let metadata = refused(Rule::TargetMetadata {
            argument: "target_host".into(),
        });
        assert_eq!(judged(&service, host(), &step), metadata, "{value}");
        assert_eq!(judged(&cli, host(), &step), metadata, "{value}");
    }
    let at_80 = || vec![with_port("target_host", None, "port", Some("80"))];
    let exact = policy(
        "targets[2]: \"127.0.0.1:80\", \"localhost:80\"\n",
        Seat::Service,
    );
    for value in ["127.0.0.1", "localhost"] {
        let step = script(serde_json::json!({ "target_host": value }));
        assert!(cleared(&judged(&exact, at_80(), &step)), "{value}");
    }
    let step = script(serde_json::json!({ "target_host": "localhost" }));
    assert_eq!(
        judged(
            &policy("targets[1]: \"127.0.0.1:80\"\n", Seat::Service),
            at_80(),
            &step
        ),
        not_listed("target_host")
    );
}

#[test]
fn a_host_written_as_a_number_in_another_form_is_refused_on_every_seat() {
    let host = || {
        vec![
            argument("target_host", TargetKind::Host, None),
            argument("kafka_bootstrap", TargetKind::HostPort, None),
            argument("target_ip", TargetKind::Address, None),
        ]
    };
    for (name, value) in [
        ("target_host", "2852039166"),
        ("target_host", "0xa9fea9fe"),
        ("target_host", "0XA9FEA9FE"),
        ("target_host", "169.254.43518"),
        ("target_host", "0251.0376.0251.0376"),
        ("target_host", "0x7f.1"),
        ("target_host", "169.254.169.254.example.0x1"),
        ("target_host", "[169.254.169.254]"),
        ("target_host", "fe80::1%eth0"),
        ("target_host", "demo_db"),
        ("target_host", "-demo"),
        ("target_host", "demo..lab"),
        ("target_host", "demo.lab."),
        ("target_host", "demo:80"),
        ("kafka_bootstrap", "2852039166:80"),
        ("kafka_bootstrap", "demo-kafka:9092,"),
        ("target_ip", "demo-redis"),
        ("target_ip", "10.0.0.07"),
    ] {
        let step = script(serde_json::json!({ name: value }));
        for seat in [Seat::Cli, Seat::Service] {
            let everything = policy(LISTED, seat);
            assert_eq!(
                judged(&everything, host(), &step),
                not_a_host(name),
                "{value} on {seat:?}"
            );
        }
    }
}

#[test]
fn an_address_that_holds_a_metadata_address_is_judged_as_it_on_the_cli() {
    let cli = policy("", Seat::Cli);
    let host = || vec![argument("target_host", TargetKind::Host, None)];

    for value in [
        "::ffff:169.254.169.254",
        "[::ffff:a9fe:a9fe]",
        "64:ff9b::a9fe:a9fe",
        "::169.254.169.254",
    ] {
        let step = script(serde_json::json!({ "target_host": value }));
        assert_eq!(
            judged(&cli, host(), &step),
            refused(Rule::TargetMetadata {
                argument: "target_host".into()
            }),
            "{value}"
        );
    }
}

#[test]
fn the_plain_form_of_a_host_is_one_text_for_one_host() {
    use super::super::canonical_host;
    use url::Host;

    assert_eq!(
        canonical_host("Demo-Redis.Lab"),
        Some(Host::Domain("demo-redis.lab".into()))
    );
    assert_eq!(
        canonical_host("::ffff:10.0.0.1"),
        Some(Host::Ipv4("10.0.0.1".parse().unwrap()))
    );
    assert_eq!(
        canonical_host("[fd00::1]"),
        Some(Host::Ipv6("fd00::1".parse().unwrap()))
    );
    assert_eq!(
        canonical_host("0.0.0.0"),
        Some(Host::Ipv4("0.0.0.0".parse().unwrap()))
    );
    assert_eq!(
        canonical_host("db1.lab9"),
        Some(Host::Domain("db1.lab9".into()))
    );
    assert_eq!(canonical_host(&"a".repeat(64)), None);
    assert!(canonical_host(&format!("{}.lab", "a".repeat(63))).is_some());
    let longest = format!("{}.lab", ["abcd"; 50].join("."));
    assert_eq!(longest.len(), 253);
    assert!(canonical_host(&longest).is_some());
    assert_eq!(canonical_host(&["ab"; 85].join(".")), None);
    assert_eq!(canonical_host("demo-"), None);
    assert_eq!(canonical_host("1.2.3.256"), None);
    assert_eq!(canonical_host("1.2.3"), None);
    assert_eq!(canonical_host(""), None);
}

#[test]
fn a_default_host_is_judged_unless_the_function_reaches_it_inside_the_named_container() {
    let service = policy("targets[1]: demo-postgres\n", Seat::Service);
    let from_here = || {
        vec![
            argument("container_id", TargetKind::Container, None),
            argument("pg_host", TargetKind::Host, Some("localhost")),
        ]
    };
    let from_inside = || {
        vec![
            argument("container_id", TargetKind::Container, None),
            inside("pg_host", TargetKind::Host, Some("localhost")),
        ]
    };

    let named = script(serde_json::json!({ "container_id": "demo-postgres" }));
    let empty_name = script(serde_json::json!({ "container_id": "" }));
    let empty_host = script(serde_json::json!({ "pg_host": "" }));
    let neither = script(serde_json::json!({}));

    assert_eq!(judged(&service, from_here(), &named), not_listed("pg_host"));
    assert!(cleared(&judged(&service, from_inside(), &named)));
    assert_eq!(
        judged(&service, from_inside(), &empty_name),
        not_listed("pg_host")
    );
    assert_eq!(
        judged(&service, from_inside(), &empty_host),
        not_listed("pg_host")
    );
    assert_eq!(
        judged(&service, from_inside(), &neither),
        not_listed("pg_host")
    );
    let local = policy(
        "targets[2]: demo-postgres, \"localhost:5432\"\n",
        Seat::Service,
    );
    let at_5432 = vec![
        argument("container_id", TargetKind::Container, None),
        with_port("pg_host", Some("localhost"), "pg_port", Some("5432")),
    ];
    assert!(cleared(&judged(&local, at_5432, &named)));

    // The default of a second container is judged all the same.
    let two = vec![
        argument("container_id", TargetKind::Container, None),
        inside("sidecar", TargetKind::Container, Some("other-box")),
    ];
    assert!(cleared(&judged(&service, two, &named)));
    let two = vec![
        argument("container_id", TargetKind::Container, None),
        argument("sidecar", TargetKind::Container, Some("other-box")),
    ];
    assert_eq!(judged(&service, two, &named), not_listed("sidecar"));
}

#[test]
fn on_a_service_a_namespace_must_be_listed_exactly_and_a_call_needs_one() {
    let service = policy(
        "targets[2]: \"namespace:shop\", \"namespace:kube-system\"\n",
        Seat::Service,
    );
    let namespace = || vec![argument("namespace", TargetKind::Namespace, None)];
    let kubernetes = |arguments: serde_json::Value| native("tumult-kubernetes", arguments);

    for value in ["shop", "kube-system"] {
        let step = kubernetes(serde_json::json!({ "namespace": value }));
        assert!(cleared(&judged(&service, namespace(), &step)), "{value}");
    }
    for value in ["shop-2", "kube-public", "*", "default"] {
        let step = kubernetes(serde_json::json!({ "namespace": value }));
        assert_eq!(
            judged(&service, namespace(), &step),
            not_listed("namespace"),
            "{value}"
        );
    }
    for arguments in [
        serde_json::json!({}),
        serde_json::json!({ "namespace": "" }),
    ] {
        let step = kubernetes(arguments);
        assert_eq!(
            judged(&service, namespace(), &step),
            not_listed("namespace")
        );
        assert!(cleared(&judged(&policy("", Seat::Cli), namespace(), &step)));
    }
    let node = kubernetes(serde_json::json!({ "name": "worker-1" }));
    assert_eq!(
        judged(&service, Vec::new(), &node),
        refused(Rule::ClusterWide)
    );
    assert!(cleared(&judged(&policy("", Seat::Cli), Vec::new(), &node)));
}

/// A step of `tumult-cloud` that calls `function`.
fn cloud_step(function: &str) -> Provider {
    Provider::Native {
        plugin: "tumult-cloud".into(),
        function: function.into(),
        arguments: std::collections::HashMap::new(),
    }
}

#[test]
fn a_service_calls_only_the_cloud_functions_its_policy_lists() {
    let listed = policy(
        "cloud[2]: aws/ec2_stop_instance, azure/chaos_status\n",
        Seat::Service,
    );
    for function in ["aws_ec2_stop_instance", "azure_chaos_status"] {
        assert!(cleared(&judged(&listed, Vec::new(), &cloud_step(function))));
    }
    for function in ["aws_fis_start_experiment", "gcp_compute_stop_instance"] {
        assert_eq!(
            judged(&listed, Vec::new(), &cloud_step(function)),
            refused(Rule::CloudNotListed {
                function: function.into()
            })
        );
    }
    assert!(cleared(&judged(
        &policy("", Seat::Cli),
        Vec::new(),
        &cloud_step("aws_ec2_terminate_instance")
    )));
}

#[test]
fn a_cloud_function_that_destroys_needs_an_entry_that_ends_in_a_mark() {
    let terminate = cloud_step("aws_ec2_terminate_instance");
    let plain = policy("cloud[1]: aws/ec2_terminate_instance\n", Seat::Service);
    let marked = policy("cloud[1]: \"aws/ec2_terminate_instance!\"\n", Seat::Service);

    assert_eq!(
        judged(&plain, Vec::new(), &terminate),
        refused(Rule::CloudDestroys {
            function: "aws_ec2_terminate_instance".into()
        })
    );
    assert!(cleared(&judged(&marked, Vec::new(), &terminate)));
}

#[test]
fn a_policy_file_that_still_says_cloud_true_is_refused() {
    let error = PolicyFile::from_bytes(b"targets[1]: demo\ncloud: true\n").unwrap_err();

    assert!(
        error.starts_with("line 2: `cloud: true` is gone"),
        "{error}"
    );
    assert!(
        error.contains("tumult tools allow-cloud <provider>/<function>"),
        "{error}"
    );
}

#[test]
fn a_cloud_entry_names_one_function_exactly() {
    use super::super::CloudEntry;

    assert_eq!(
        CloudEntry::parse("gcp/compute_stop_instance"),
        Ok(CloudEntry {
            function: "gcp_compute_stop_instance".into(),
            destroys: false,
            id: None,
        })
    );
    for entry in [
        "aws/*",
        "aws/ec2_stop",
        "aws_ec2_stop_instance",
        "ec2_stop_instance",
        "azure/ec2_stop_instance",
        "aws/ec2_stop_instance!",
        "",
    ] {
        assert!(CloudEntry::parse(entry).is_err(), "{entry}");
    }
    let error = PolicyFile::from_bytes(b"\ncloud[1]: aws/*\n").unwrap_err();
    assert!(error.starts_with("line 2: "), "{error}");
}

#[test]
fn a_noop_whose_text_carries_a_server_value_is_refused_on_a_service() {
    let noop = |carries: bool| {
        let mut arguments =
            std::collections::HashMap::from([("text".to_string(), serde_json::json!("ready"))]);
        if carries {
            arguments.insert(
                super::super::CARRIES_SERVER_VALUE.into(),
                serde_json::json!(true),
            );
        }
        Provider::Native {
            plugin: "tumult-hold".into(),
            function: "noop".into(),
            arguments,
        }
    };
    let service = policy("", Seat::Service);

    assert_eq!(
        judged(&service, Vec::new(), &noop(true)),
        refused(Rule::NoopServerValue)
    );
    assert!(cleared(&judged(&service, Vec::new(), &noop(false))));
    assert!(cleared(&judged(
        &policy("", Seat::Cli),
        Vec::new(),
        &noop(true)
    )));
}

#[test]
fn a_tool_run_over_ssh_is_judged_by_the_targets_of_its_function() {
    let step = |host: &str| Provider::Native {
        plugin: "tumult-ssh".into(),
        function: "run_tool".into(),
        arguments: serde_json::json!({
            "host": "lab-host",
            "user": "lab",
            "plugin": "tumult-db-redis",
            "function": "redis-ping",
            "arguments": { "redis_host": host },
        })
        .as_object()
        .unwrap()
        .clone()
        .into_iter()
        .collect(),
    };
    let redis = || vec![argument("redis_host", TargetKind::Host, Some("localhost"))];
    let service = policy(
        "targets[1]: demo-redis\nallow_remote[1]:\n  - host: lab-host\n    user: lab\n    command: run_tool\n",
        Seat::Service,
    );

    assert_eq!(
        judged(&service, redis(), &step("other")),
        not_listed("redis_host")
    );
    assert_eq!(
        judged(&policy("", Seat::Cli), redis(), &step("169.254.169.254")),
        refused(Rule::TargetMetadata {
            argument: "redis_host".into()
        })
    );
    assert!(!matches!(
        judged(&service, redis(), &step("demo-redis")),
        Verdict::Refused {
            rule: Rule::TargetNotListed { .. }
        }
    ));
}

fn not_a_port(argument: &str) -> Verdict {
    refused(Rule::TargetNotAPort {
        argument: argument.into(),
    })
}

/// A host argument whose port the argument `port` holds.
fn with_port(
    name: &str,
    default: Option<&str>,
    port: &str,
    port_default: Option<&str>,
) -> TargetArgument {
    TargetArgument {
        port: Some(super::super::PortArgument {
            name: port.into(),
            default: port_default.map(str::to_string),
        }),
        ..argument(name, TargetKind::Host, default)
    }
}

#[test]
fn in_a_host_and_port_an_ipv6_address_is_in_brackets_and_a_port_is_plain() {
    let bootstrap = || vec![argument("kafka_bootstrap", TargetKind::HostPort, None)];
    let seats = [policy("", Seat::Cli), policy(LISTED, Seat::Service)];
    for value in [
        "::ffff:a9fe:a9fe:80",
        "64:ff9b::a9fe:a9fe:80",
        "fd00:ab::1:9092",
        "[fd00:ab::1]",
        "demo-kafka:+9092",
        "demo-kafka:09092",
        "demo-kafka:0",
        "demo-kafka:65536",
        "[fd00:ab::1]:+9092",
        "demo-kafka:9092,fd00:ab::1:9092",
    ] {
        let step = script(serde_json::json!({ "kafka_bootstrap": value }));
        for seat in &seats {
            assert_eq!(
                judged(seat, bootstrap(), &step),
                not_a_host("kafka_bootstrap"),
                "{value}"
            );
        }
    }
    let service = policy(LISTED, Seat::Service);
    for value in ["[fd00:ab::1]:9092", "demo-kafka:9092", "[::1]:6379"] {
        let step = script(serde_json::json!({ "kafka_bootstrap": value }));
        assert!(cleared(&judged(&service, bootstrap(), &step)), "{value}");
    }
    for entry in [
        "demo:+80",
        "demo:080",
        "demo:0",
        "demo:65536",
        "[fd00::1]:+80",
    ] {
        assert!(TargetPattern::parse(entry).is_err(), "{entry}");
    }
}

#[test]
fn a_host_is_judged_at_the_port_its_paired_argument_names() {
    let pg = || {
        vec![with_port(
            "pg_host",
            Some("localhost"),
            "pg_port",
            Some("5432"),
        )]
    };
    let local = policy("targets[1]: \"localhost:5432\"\n", Seat::Service);

    for arguments in [
        serde_json::json!({}),
        serde_json::json!({ "pg_port": 5432 }),
        serde_json::json!({ "pg_port": "5432" }),
        serde_json::json!({ "pg_host": "LocalHost", "pg_port": "5432" }),
    ] {
        let step = script(arguments.clone());
        assert!(cleared(&judged(&local, pg(), &step)), "{arguments}");
    }
    let other_port = script(serde_json::json!({ "pg_port": 5433 }));
    assert_eq!(judged(&local, pg(), &other_port), not_listed("pg_host"));
    for port in ["+5432", "05432", "0", "65536", "port"] {
        let step = script(serde_json::json!({ "pg_port": port }));
        assert_eq!(judged(&local, pg(), &step), not_a_port("pg_port"), "{port}");
        let cli = policy("", Seat::Cli);
        assert_eq!(judged(&cli, pg(), &step), not_a_port("pg_port"), "{port}");
    }

    let every_port = policy("targets[1]: demo-postgres\n", Seat::Service);
    let one_port = policy("targets[1]: \"demo-postgres:5432\"\n", Seat::Service);
    let far = script(serde_json::json!({ "pg_host": "demo-postgres", "pg_port": 6000 }));
    assert!(cleared(&judged(&every_port, pg(), &far)));
    assert_eq!(judged(&one_port, pg(), &far), not_listed("pg_host"));
    let near = script(serde_json::json!({ "pg_host": "demo-postgres" }));
    assert!(cleared(&judged(&one_port, pg(), &near)));
}

#[test]
fn an_entry_for_this_machine_names_one_port() {
    for entry in [
        "localhost",
        "LocalHost",
        "127.0.0.1",
        "127.0.0.2",
        "::1",
        "[::1]",
        "0.0.0.0",
        "::",
        "::ffff:127.0.0.1",
        "app.localhost",
    ] {
        let error = TargetPattern::parse(entry).unwrap_err();
        assert_eq!(
            error,
            format!(
                "the targets entry `{entry}` names every port of this machine: give the one \
                 port a step reaches, such as localhost:5432"
            )
        );
    }
    for entry in ["localhost:5432", "[::1]:6379", "127.0.0.1:80", "[::]:80"] {
        assert!(TargetPattern::parse(entry).is_ok(), "{entry}");
    }
    let error = PolicyFile::from_bytes(b"targets[2]: demo, localhost\n").unwrap_err();
    assert!(error.starts_with("line 1: "), "{error}");
}

#[test]
fn a_target_left_out_that_means_every_address_needs_an_entry_of_its_function() {
    let latency = || {
        vec![TargetArgument {
            absent_all: true,
            ..argument("target_ip", TargetKind::Address, None)
        }]
    };
    let latency_step = |arguments: serde_json::Value| {
        let serde_json::Value::Object(map) = arguments else {
            panic!("arguments are an object");
        };
        Provider::Script {
            plugin: "tumult-network".into(),
            function: "add-latency".into(),
            arguments: map.into_iter().collect(),
            timeout_s: None,
        }
    };
    let left_out = latency_step(serde_json::json!({}));
    let given = latency_step(serde_json::json!({ "target_ip": "10.20.0.1" }));
    let every = refused(Rule::TargetEveryAddress {
        argument: "target_ip".into(),
        function: "tumult-network/add-latency".into(),
    });

    assert_eq!(
        judged(&policy(LISTED, Seat::Service), latency(), &left_out),
        every
    );
    assert!(cleared(&judged(
        &policy(LISTED, Seat::Service),
        latency(),
        &given
    )));
    assert!(cleared(&judged(
        &policy("", Seat::Cli),
        latency(),
        &left_out
    )));
    // The operator who lists the function with every-address accepts that
    // it acts on every address of the host: a step that leaves out its
    // target runs then. The plain entry of the function does not say that.
    let entry = policy(
        "service_functions[1]: \"tumult-network/add-latency:every-address\"\n",
        Seat::Service,
    );
    assert!(cleared(&judged(&entry, latency(), &left_out)));
    let plain = policy(
        "service_functions[1]: tumult-network/add-latency\n",
        Seat::Service,
    );
    assert_eq!(judged(&plain, latency(), &left_out), every);
    let other = policy(
        "service_functions[1]: \"tumult-network/block-dns:every-address\"\n",
        Seat::Service,
    );
    assert_eq!(judged(&other, latency(), &left_out), every);
    // The old form of that entry is no target.
    for bad in [
        "any-address:",
        "any-address:tumult-network/add-latency",
        "any-address:tumult-network/block-dns",
        "any-address:tumult-windows/network_blackhole",
    ] {
        assert!(TargetPattern::parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn a_host_reached_inside_the_named_container_keeps_the_address_rules() {
    let from_inside = || {
        vec![
            argument("container_id", TargetKind::Container, None),
            inside("pg_host", TargetKind::Host, Some("localhost")),
        ]
    };
    let service = policy("targets[1]: demo-postgres\n", Seat::Service);
    let cli = policy("", Seat::Cli);
    let step = |host: &str| {
        script(serde_json::json!({ "container_id": "demo-postgres", "pg_host": host }))
    };
    let metadata = refused(Rule::TargetMetadata {
        argument: "pg_host".into(),
    });

    for seat in [&service, &cli] {
        assert_eq!(
            judged(seat, from_inside(), &step("169.254.169.254")),
            metadata
        );
        assert_eq!(judged(seat, from_inside(), &step("fe80::1")), metadata);
        assert_eq!(
            judged(seat, from_inside(), &step("0x7f.1")),
            not_a_host("pg_host")
        );
        assert!(cleared(&judged(seat, from_inside(), &step("localhost"))));
        assert!(cleared(&judged(seat, from_inside(), &step("127.0.0.1"))));
        assert!(cleared(&judged(seat, from_inside(), &step("db.internal"))));
    }
}

/// A step of `tumult-cloud` that calls `function` with `arguments`.
fn cloud_call(function: &str, arguments: serde_json::Value) -> Provider {
    let serde_json::Value::Object(map) = arguments else {
        panic!("arguments are an object");
    };
    Provider::Native {
        plugin: "tumult-cloud".into(),
        function: function.into(),
        arguments: map.into_iter().collect(),
    }
}

#[test]
fn a_cloud_function_that_starts_a_stored_template_names_the_one_it_starts() {
    use super::super::CloudEntry;

    for entry in ["aws/fis_start_experiment", "azure/chaos_start"] {
        let error = CloudEntry::parse(entry).unwrap_err();
        assert!(error.contains("starts a stored template"), "{error}");
    }
    for entry in [
        "aws/ec2_stop_instance:i-1",
        "azure/chaos_start:exp",
        "azure/chaos_start:s/r/e/x",
        "aws/fis_start_experiment:EXT 1",
        "aws/fis_start_experiment:",
    ] {
        assert!(CloudEntry::parse(entry).is_err(), "{entry}");
    }
    assert_eq!(
        CloudEntry::parse("aws/fis_start_experiment:EXTabc")
            .unwrap()
            .id
            .as_deref(),
        Some("EXTabc")
    );

    let service = policy(
        "cloud[2]: \"aws/fis_start_experiment:EXTabc\", \"azure/chaos_start:sub-1/rg-1/exp-1\"\n",
        Seat::Service,
    );
    let fis = |template: &str| {
        cloud_call(
            "aws_fis_start_experiment",
            serde_json::json!({ "experiment_template_id": template }),
        )
    };
    let azure = |experiment: &str| {
        cloud_call(
            "azure_chaos_start",
            serde_json::json!({
                "subscription": "sub-1",
                "resource_group": "rg-1",
                "experiment_id": experiment,
            }),
        )
    };
    let not_listed = |function: &str| {
        refused(Rule::CloudNotListed {
            function: function.into(),
        })
    };

    assert!(cleared(&judged(&service, Vec::new(), &fis("EXTabc"))));
    assert!(cleared(&judged(&service, Vec::new(), &azure("exp-1"))));
    assert_eq!(
        judged(&service, Vec::new(), &fis("EXTother")),
        not_listed("aws_fis_start_experiment")
    );
    assert_eq!(
        judged(&service, Vec::new(), &azure("exp-2")),
        not_listed("azure_chaos_start")
    );
    assert_eq!(
        judged(
            &service,
            Vec::new(),
            &cloud_call("aws_fis_start_experiment", serde_json::json!({}))
        ),
        not_listed("aws_fis_start_experiment")
    );
}

#[test]
fn a_bad_entry_is_refused_with_the_line_it_is_on() {
    let targets = b"http_hosts[1]: shop\ntargets[3]:\n  - demo\n  - \"0.0.0.0/0\"\n  - other\n";
    let error = PolicyFile::from_bytes(targets).unwrap_err();
    assert!(error.starts_with("line 4: "), "{error}");
    let cloud = b"cloud[2]:\n  - aws/ec2_stop_instance\n  - aws/no_such\n";
    let error = PolicyFile::from_bytes(cloud).unwrap_err();
    assert!(error.starts_with("line 3: "), "{error}");
}

#[test]
fn an_entry_that_can_clear_nothing_on_a_service_says_so() {
    for entry in [
        "127.0.0.0/8",
        "127.0.0.0/16",
        "0.0.0.0/8",
        "fec0::/32",
        "169.254.0.0/16",
        "169.254.169.0/24",
        "fe80::/32",
    ] {
        assert!(
            TargetPattern::parse(entry)
                .unwrap()
                .clears_nothing_on_a_service(),
            "{entry}"
        );
    }
    for entry in [
        "10.0.0.0/8",
        "169.0.0.0/8",
        "170.254.0.0/16",
        "169.253.0.0/16",
        "demo",
        "localhost:5432",
        "fd00::/32",
        "namespace:shop",
    ] {
        assert!(
            !TargetPattern::parse(entry)
                .unwrap()
                .clears_nothing_on_a_service(),
            "{entry}"
        );
    }
}

#[test]
fn a_network_policy_names_no_namespace_but_the_one_of_its_step() {
    let service = policy("targets[1]: \"namespace:shop\"\n", Seat::Service);
    let namespace = || vec![argument("namespace", TargetKind::Namespace, None)];
    let apply = |inside: serde_json::Value| Provider::Native {
        plugin: "tumult-kubernetes".into(),
        function: "apply_network_policy".into(),
        arguments: serde_json::json!({
            "namespace": "shop",
            "policy": { "metadata": inside, "spec": {} },
        })
        .as_object()
        .unwrap()
        .clone()
        .into_iter()
        .collect(),
    };
    let other = refused(Rule::NetworkPolicyNamespace);

    assert!(cleared(&judged(
        &service,
        namespace(),
        &apply(serde_json::json!({ "name": "deny" }))
    )));
    assert!(cleared(&judged(
        &service,
        namespace(),
        &apply(serde_json::json!({ "name": "deny", "namespace": "shop" }))
    )));
    for inside in [
        serde_json::json!({ "name": "deny", "namespace": "kube-system" }),
        serde_json::json!({ "name": "deny", "namespace": 7 }),
    ] {
        assert_eq!(
            judged(&service, namespace(), &apply(inside.clone())),
            other,
            "{inside}"
        );
        assert_eq!(
            judged(&policy("", Seat::Cli), namespace(), &apply(inside.clone())),
            other,
            "{inside}"
        );
    }
}

#[test]
fn no_number_in_another_form_is_a_host() {
    for form in super::super::NUMERIC_HOST_FORMS {
        assert_eq!(super::super::canonical_host(form), None, "{form}");
    }
}

#[test]
fn a_target_value_reaches_the_script_in_the_plain_form_the_judge_read() {
    use super::super::plain_target;

    for (kind, value, plain) in [
        (TargetKind::Host, "Demo-Redis.Lab", "demo-redis.lab"),
        (TargetKind::Host, "[fd00::1]", "fd00::1"),
        (TargetKind::Host, "::ffff:10.0.0.2", "10.0.0.2"),
        (TargetKind::Address, "FD00:0::1", "fd00::1"),
        (
            TargetKind::AddressList,
            "10.0.0.1, 10.0.0.2",
            "10.0.0.1,10.0.0.2",
        ),
        (
            TargetKind::HostPort,
            "Kafka:9092,[FD00::1]:9093",
            "kafka:9092,[fd00::1]:9093",
        ),
        (TargetKind::HostPort, "kafka", "kafka"),
    ] {
        assert_eq!(plain_target(kind, value).as_deref(), Some(plain), "{value}");
    }
    for (kind, value) in [
        (TargetKind::Host, "0x7f.1"),
        (TargetKind::HostPort, "fd00::1:9092"),
        (TargetKind::Container, "Demo"),
        (TargetKind::Namespace, "shop"),
        (TargetKind::Url, "http://Demo/"),
    ] {
        assert_eq!(plain_target(kind, value), None, "{value}");
    }
}

#[test]
fn each_name_of_this_machine_names_one_port() {
    for name in [
        "ip6-localhost",
        "ip6-loopback",
        "localhost.localdomain",
        "host.docker.internal",
        "host.containers.internal",
        "gateway.docker.internal",
        "kubernetes.docker.internal",
    ] {
        assert!(TargetPattern::parse(name).is_err(), "{name}");
        let with_port = format!("{name}:5432");
        assert!(TargetPattern::parse(&with_port).is_ok(), "{with_port}");
    }
}

#[test]
fn an_ipv6_loopback_or_a_mapped_loopback_range_clears_nothing_on_a_service() {
    for entry in ["::1/128", "::/128", "::/127", "::/120", "::7f00:0/104"] {
        assert!(
            TargetPattern::parse(entry)
                .unwrap()
                .clears_nothing_on_a_service(),
            "{entry}"
        );
    }
    // A mapped range is the IPv4 range it maps, or refused.
    for entry in [
        "::ffff:127.0.0.0/104",
        "::ffff:7f00:0/104",
        "::ffff:0.0.0.0/104",
        "::ffff:169.254.0.0/112",
    ] {
        assert!(
            TargetPattern::parse(entry)
                .map_or(true, |pattern| pattern.clears_nothing_on_a_service()),
            "{entry}"
        );
    }
    for entry in ["::/32", "::/96", "::a00:0/104", "::ffff:10.0.0.0/104"] {
        assert!(
            TargetPattern::parse(entry)
                .map_or(true, |pattern| !pattern.clears_nothing_on_a_service()),
            "{entry}"
        );
    }
}

#[test]
fn a_bad_entry_is_refused_with_its_own_line() {
    let items = "targets[3]:\n  - \"localhost:5432\"\n  - demo\n  - localhost\n";
    let error = PolicyFile::from_bytes(items.as_bytes()).unwrap_err();
    assert!(error.starts_with("line 4: "), "{error}");

    let inline = "http_hosts[1]: \"localhost:80\"\ntargets[2]: \"localhost:5432\", localhost\n";
    let error = PolicyFile::from_bytes(inline.as_bytes()).unwrap_err();
    assert!(error.starts_with("line 2: "), "{error}");

    let after_another = "http_hosts[1]:\n  - \"localhost:80\"\ntargets[2]:\n  - \"localhost:5432\"\n  - localhost\n";
    let error = PolicyFile::from_bytes(after_another.as_bytes()).unwrap_err();
    assert!(error.starts_with("line 5: "), "{error}");

    let cloud = "cloud[2]:\n  - \"aws/ec2_stop_instance\"\n  - aws/ec2_stop\n";
    let error = PolicyFile::from_bytes(cloud.as_bytes()).unwrap_err();
    assert!(error.starts_with("line 3: "), "{error}");
}

#[test]
fn an_inline_list_has_one_item_per_comma_outside_quotes() {
    use super::super::file::inline_items;
    assert_eq!(inline_items("", ','), 0);
    assert_eq!(inline_items("  ", ','), 0);
    assert_eq!(inline_items(" a, b, c", ','), 3);
    assert_eq!(inline_items(r#" "a,b", c"#, ','), 2);
    assert_eq!(inline_items(r#" "a\",b", c"#, ','), 2);
    assert_eq!(inline_items(r#" "a\",b,c", d"#, ','), 2);
    assert_eq!(inline_items(r" a\,b, c", ','), 3);
}

#[test]
fn facts_that_know_no_function_declare_no_name() {
    struct Nothing;
    impl crate::tool_policy::StepFacts for Nothing {
        fn plugin_source(&self, _plugin: &str) -> Option<crate::tool_policy::PluginSource> {
            None
        }
        fn images(&self, _plugin: &str, _function: &str) -> Vec<crate::tool_policy::Image> {
            Vec::new()
        }
    }
    assert!(crate::tool_policy::StepFacts::argument_names(&Nothing, "p", "f").is_empty());
}

/// `list` with the items `items`, in the form `form`: `,` or `|` for an
/// inline list, `-` for a list of its own lines, after one line of another
/// list.
fn list_in_form(list: &str, items: &[&str], form: char) -> String {
    let first = if list == "images" {
        "step_path[1]: /usr/bin\n"
    } else {
        "images[1]: demo\n"
    };
    let quoted: Vec<String> = items.iter().map(|item| format!("\"{item}\"")).collect();
    let body = match form {
        ',' => format!("{list}[{}]: {}\n", items.len(), quoted.join(",")),
        '|' => format!("{list}[{}|]: {}\n", items.len(), quoted.join("|")),
        '\t' => format!("{list}[{}\t]: {}\n", items.len(), quoted.join("\t")),
        _ => {
            let mut body = format!("{list}[{}]:\n", items.len());
            for item in &quoted {
                body.push_str("  - ");
                body.push_str(item);
                body.push('\n');
            }
            body
        }
    };
    format!("{first}{body}")
}

#[test]
fn a_bad_item_of_any_list_is_refused_with_its_line_in_every_form() {
    let lists: [(&str, &str, &str); 9] = [
        ("targets", "demo", "localhost"),
        ("cloud", "aws/ec2_stop_instance", "aws/ec2_stop"),
        ("http_hosts", "api.lab.test", "a b"),
        ("step_env", "SHOP_ZONE", "LD_PRELOAD"),
        ("env_names", "SHOP_ZONE", "1X"),
        ("secret_sources", "/run/secrets", "secrets"),
        ("step_path", "/usr/bin", "bin"),
        ("load_scripts", "/srv/load", "load"),
        ("secret_sources", "/run/secrets", "/proc/self"),
    ];
    for (list, good, bad) in lists {
        for (form, line) in [(',', 2), ('|', 2), ('\t', 2), ('-', 4)] {
            let text = list_in_form(list, &[good, bad], form);
            let error = PolicyFile::from_bytes(text.as_bytes()).unwrap_err();
            assert!(
                error.starts_with(&format!("line {line}: ")),
                "{list} in the form {form}: {error}\n{text}"
            );
        }
    }
}

#[test]
fn a_bad_entry_of_a_list_of_objects_is_refused_with_its_line_in_every_form() {
    let digest = "ab".repeat(32);
    let cases = [
        format!(
            "images[1]: demo\nallow_plugins[2]{{folder,tree_sha256}}:\n  /srv/a,{digest}\n  \
             plugins/b,{digest}\n"
        ),
        format!(
            "images[1]: demo\nallow_plugins[2]:\n  - folder: /srv/a\n    tree_sha256: {digest}\n  \
             - folder: /srv/b\n    tree_sha256: ab\n"
        ),
        "images[1]: demo\nallow_steps[2]:\n  - program: sh\n  - program: \"\"\n".to_string(),
        "images[1]: demo\nallow_steps[2]:\n  - program: sh\n    arguments[2]:\n      - first-argument\n      \
         - second-argument\n  - program: \"\"\n"
            .to_string(),
        "images[1]: demo\nallow_remote[2]{host,command}:\n  db-1,uptime\n  \"\",uptime\n"
            .to_string(),
    ];
    let lines = [4, 5, 4, 7, 4];
    for (text, line) in cases.iter().zip(lines) {
        let error = PolicyFile::from_bytes(text.as_bytes()).unwrap_err();
        assert!(
            error.starts_with(&format!("line {line}: ")),
            "{error}\n{text}"
        );
    }
}

#[test]
fn an_inline_list_with_pipes_or_tabs_has_one_item_per_delimiter_outside_quotes() {
    use super::super::file::inline_items;
    assert_eq!(inline_items(" a|b|c", '|'), 3);
    assert_eq!(inline_items(r#" "a|b"|c"#, '|'), 2);
    assert_eq!(inline_items(" a,b|c", '|'), 2);
    assert_eq!(inline_items(" a\tb\tc", '\t'), 3);
}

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

    for value in ["demo-redis", "DEMO-REDIS", "10.20.3.4"] {
        let step = script(serde_json::json!({ "redis_host": value }));
        assert!(cleared(&judged(&service, host(), &step)), "{value}");
    }
    for value in ["demo-kafka", "demo-kafka-0", "other", "10.21.0.1"] {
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
    let exact = policy("targets[2]: \"127.0.0.1\", localhost\n", Seat::Service);
    for value in ["127.0.0.1", "localhost"] {
        let step = script(serde_json::json!({ "target_host": value }));
        assert!(cleared(&judged(&exact, host(), &step)), "{value}");
    }
    let step = script(serde_json::json!({ "target_host": "localhost" }));
    assert_eq!(
        judged(
            &policy("targets[1]: \"127.0.0.1\"\n", Seat::Service),
            host(),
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
    let local = policy("targets[2]: demo-postgres, localhost\n", Seat::Service);
    assert!(cleared(&judged(&local, from_here(), &named)));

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
            destroys: false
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

//! A `service_functions` entry says exactly what it allows: the database of
//! a function that drops one, the target of a function that reaches every
//! address without one, and the function is judged before its targets.

use std::collections::HashMap;

use super::*;
use crate::types::Provider;

const DROP: &str = "tumult-db-postgres/drop-database";
const LATENCY: &str = "tumult-network/add-latency";
const NATIVE: &str = "tumult-net/inject_latency";
const DRAIN: &str = "tumult-kubernetes/drain_node";

/// The executor knows every plugin as bundled. It marks four functions:
/// `drop-database` binds its entries to `pg_database` and names its host,
/// `add-latency` reaches every address when a step leaves out `target_ip`,
/// the native `inject_latency` names its host, and the native
/// `drain_node` names no namespace.
struct Facts;

impl StepFacts for Facts {
    fn plugin_source(&self, _plugin: &str) -> Option<PluginSource> {
        Some(PluginSource::Bundled)
    }

    fn images(&self, _plugin: &str, _function: &str) -> Vec<Image> {
        Vec::new()
    }

    fn listed_on_a_service(&self, plugin: &str, function: &str) -> bool {
        [DROP, LATENCY, NATIVE, DRAIN].contains(&format!("{plugin}/{function}").as_str())
    }

    fn entry_names(&self, plugin: &str, function: &str) -> Option<String> {
        (format!("{plugin}/{function}") == DROP).then(|| "pg_database".to_string())
    }

    fn targets(&self, plugin: &str, function: &str) -> Vec<TargetArgument> {
        let target = |name: &str, kind, absent_all| TargetArgument {
            name: name.into(),
            kind,
            default: None,
            inside_container: false,
            port: None,
            absent_all,
        };
        match format!("{plugin}/{function}").as_str() {
            DROP => vec![target("pg_host", TargetKind::Host, false)],
            LATENCY => vec![target("target_ip", TargetKind::Address, true)],
            NATIVE => vec![target("host", TargetKind::Host, false)],
            _ => Vec::new(),
        }
    }
}

fn script(call: &str, arguments: &serde_json::Value) -> Provider {
    let (plugin, function) = call.split_once('/').unwrap();
    Provider::Script {
        plugin: plugin.into(),
        function: function.into(),
        arguments: arguments
            .as_object()
            .unwrap()
            .iter()
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect(),
        timeout_s: None,
    }
}

fn drop_of(database: &str) -> Provider {
    script(
        DROP,
        &serde_json::json!({ "pg_host": "db.example", "pg_database": database, "confirm": "true" }),
    )
}

fn latency(target: Option<&str>) -> Provider {
    match target {
        Some(address) => script(LATENCY, &serde_json::json!({ "target_ip": address })),
        None => script(LATENCY, &serde_json::json!({})),
    }
}

fn service(text: &str) -> ToolPolicy {
    ToolPolicy {
        file: PolicyFile::from_bytes(text.as_bytes()).unwrap(),
        source: None,
        seat: Seat::Service,
        own: Vec::new(),
        function_lines: Vec::new(),
        environment: None,
    }
}

fn judged(policy: &ToolPolicy, step: &Provider) -> Verdict {
    policy.judge_on(
        step,
        &Facts,
        chrono::NaiveDate::from_ymd_opt(2026, 12, 21).unwrap(),
    )
}

fn refused_for(entry: ServiceEntry, function: &str) -> Verdict {
    Verdict::Refused {
        rule: Rule::FunctionNotListed {
            function: function.into(),
            entry,
        },
    }
}

fn cleared(verdict: &Verdict) -> bool {
    matches!(verdict, Verdict::Cleared { .. })
}

#[test]
fn an_entry_of_drop_database_names_the_one_database_it_drops() {
    let orders = service(&format!(
        "targets[1]: db.example\nservice_functions[1]: \"{DROP}:orders\"\n"
    ));
    let needs = refused_for(
        ServiceEntry::Value {
            argument: "pg_database".into(),
        },
        DROP,
    );

    assert!(cleared(&judged(&orders, &drop_of("orders"))));
    assert_eq!(judged(&orders, &drop_of("billing")), needs);
    assert_eq!(judged(&orders, &drop_of("Orders")), needs);
    let left_out = script(
        DROP,
        &serde_json::json!({ "pg_host": "db.example", "confirm": "true" }),
    );
    assert_eq!(judged(&orders, &left_out), needs);
}

#[test]
fn a_refusal_names_the_form_of_the_entry_and_never_the_database_of_the_step() {
    let bare = service("targets[1]: db.example\n");

    let Verdict::Refused { rule } = judged(&bare, &drop_of("secret_ledger")) else {
        panic!("cleared with no entry");
    };
    let said = rule.to_string();

    assert!(
        said.contains(&format!(
            "tumult tools allow-function {DROP} --for <the pg_database of the step>"
        )),
        "{said}"
    );
    assert!(!said.contains("secret_ledger"), "{said}");
}

#[test]
fn the_file_reader_refuses_a_plain_entry_of_a_function_that_names_a_value() {
    for function in [DROP, "tumult-db-postgres/restore"] {
        let refused =
            PolicyFile::from_bytes(format!("service_functions[1]: {function}\n").as_bytes())
                .unwrap_err();
        assert!(refused.contains(&format!("{function}:<")), "{refused}");
        let every = format!("service_functions[1]: \"{function}:every-address\"\n");
        assert!(PolicyFile::from_bytes(every.as_bytes()).is_err(), "{every}");
    }
    for good in [
        format!("service_functions[1]: \"{DROP}:orders\"\n"),
        format!("service_functions[1]: \"{LATENCY}:every-address\"\n"),
        format!("service_functions[1]: {LATENCY}\n"),
        "service_functions[1]: \"tumult-db-postgres/restore:_Orders_2026.q4\"\n".to_string(),
    ] {
        assert!(PolicyFile::from_bytes(good.as_bytes()).is_ok(), "{good}");
    }
    for bad in [
        format!("service_functions[1]: \"{DROP}:\"\n"),
        format!("service_functions[1]: \"{DROP}:a b\"\n"),
        format!("service_functions[1]: \"{DROP}:a;b\"\n"),
        format!("service_functions[1]: \"{DROP}:1orders\"\n"),
        format!("service_functions[1]: \"{DROP}:{}\"\n", "a".repeat(64)),
        format!("service_functions[1]: \"{LATENCY}:every:address\"\n"),
    ] {
        assert!(PolicyFile::from_bytes(bad.as_bytes()).is_err(), "{bad}");
    }
}

#[test]
fn the_file_reader_refuses_an_entry_that_can_never_match_and_names_the_form_that_works() {
    let refused = |entries: &str| {
        PolicyFile::from_bytes(format!("service_functions{entries}\n").as_bytes()).unwrap_err()
    };

    // A value on a function that binds none.
    let said = refused(&format!("[1]: \"{LATENCY}:orders\""));
    assert!(said.contains("binds no argument"), "{said}");
    assert!(
        said.contains(&format!("{LATENCY} or {LATENCY}:every-address")),
        "{said}"
    );
    let said = refused("[1]: \"tumult-db-redis/flush-all:orders\"");
    assert!(said.ends_with("as tumult-db-redis/flush-all"), "{said}");
    // every-address on a function no step of which reaches every address.
    let said = refused("[1]: \"tumult-db-redis/flush-all:every-address\"");
    assert!(said.contains("reaches every address"), "{said}");
    assert!(said.ends_with("as tumult-db-redis/flush-all"), "{said}");
    // A value outside the pattern of the bound argument.
    let said = refused(&format!("[1]: \"{DROP}:Orders\""));
    assert!(said.contains("[a-z_][a-z0-9_]{0,62}"), "{said}");
    assert!(said.contains(&format!("{DROP}:<pg_database>")), "{said}");
    assert!(refused(&format!("[1]: \"{DROP}:orders.v2\"")).contains("pg_database"));
    // The same entry twice: refused with the line of the second.
    let said = refused(&format!(
        "[3]:\n  - {LATENCY}\n  - \"{DROP}:orders\"\n  - {LATENCY}"
    ));
    assert!(said.contains("line 4"), "{said}");
    assert!(said.contains("twice"), "{said}");
}

#[test]
fn a_plain_entry_allows_add_latency_only_with_a_target() {
    let plain = service(&format!(
        "targets[1]: 10.20.0.1\nservice_functions[1]: {LATENCY}\n"
    ));
    let every = service(&format!(
        "targets[1]: 10.20.0.1\nservice_functions[1]: \"{LATENCY}:every-address\"\n"
    ));

    assert!(cleared(&judged(&plain, &latency(Some("10.20.0.1")))));
    assert_eq!(
        judged(&plain, &latency(None)),
        refused_for(
            ServiceEntry::EveryAddress {
                argument: "target_ip".into()
            },
            LATENCY
        )
    );
    assert!(cleared(&judged(&every, &latency(None))));
    // The wider entry holds the narrow use; `targets` still judges it.
    assert!(cleared(&judged(&every, &latency(Some("10.20.0.1")))));
    assert!(matches!(
        judged(&every, &latency(Some("10.99.0.1"))),
        Verdict::Refused {
            rule: Rule::TargetNotListed { .. }
        }
    ));
}

#[test]
fn every_address_names_how_to_add_it() {
    let Verdict::Refused { rule } = judged(&service(""), &latency(None)) else {
        panic!("cleared with no entry");
    };

    assert!(
        rule.to_string().contains(&format!(
            "tumult tools allow-function {LATENCY} --for every-address"
        )),
        "{rule}"
    );
}

#[test]
fn a_caller_without_the_function_entry_never_learns_whether_a_target_is_listed() {
    let listed = service("targets[1]: db.example\n");
    let unlisted = service("targets[1]: other.example\n");
    let needs = refused_for(
        ServiceEntry::Value {
            argument: "pg_database".into(),
        },
        DROP,
    );

    assert_eq!(judged(&listed, &drop_of("orders")), needs);
    assert_eq!(judged(&unlisted, &drop_of("orders")), needs);
    assert_eq!(
        judged(&unlisted, &latency(Some("10.20.0.1"))),
        refused_for(ServiceEntry::Plain, LATENCY)
    );
}

#[test]
fn through_run_tool_the_entry_is_judged_first_and_names_the_same_form() {
    let remote = |inner: serde_json::Value| Provider::Native {
        plugin: "tumult-ssh".into(),
        function: "run_tool".into(),
        arguments: HashMap::from([
            ("host".to_string(), serde_json::json!("jump.example")),
            ("user".to_string(), serde_json::json!("ops")),
            ("plugin".to_string(), serde_json::json!("tumult-network")),
            ("function".to_string(), serde_json::json!("add-latency")),
            ("arguments".to_string(), inner),
        ]),
    };
    let host = "allow_remote[1]:\n  - host: jump.example\n    user: ops\n    port: 22\n    \
                command: run_tool\n";
    let plain = service(&format!("{host}service_functions[1]: {LATENCY}\n"));
    let every = service(&format!(
        "{host}service_functions[1]: \"{LATENCY}:every-address\"\n"
    ));

    assert_eq!(
        judged(
            &service(host),
            &remote(serde_json::json!({ "target_ip": "10.99.0.1" }))
        ),
        refused_for(ServiceEntry::Plain, LATENCY)
    );
    assert_eq!(
        judged(&plain, &remote(serde_json::json!({}))),
        refused_for(
            ServiceEntry::EveryAddress {
                argument: "target_ip".into()
            },
            LATENCY
        )
    );
    assert!(cleared(&judged(&every, &remote(serde_json::json!({})))));
}

#[test]
fn a_native_step_meets_its_function_entry_before_its_targets_and_its_cluster() {
    let native = |call: &str, arguments: serde_json::Value| {
        let (plugin, function) = call.split_once('/').unwrap();
        Provider::Native {
            plugin: plugin.into(),
            function: function.into(),
            arguments: arguments
                .as_object()
                .unwrap()
                .iter()
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect(),
        }
    };
    let unlisted = service("targets[1]: other.example\n");

    assert_eq!(
        judged(
            &unlisted,
            &native(NATIVE, serde_json::json!({ "host": "db.example" }))
        ),
        refused_for(ServiceEntry::Plain, NATIVE)
    );
    assert_eq!(
        judged(
            &unlisted,
            &native(DRAIN, serde_json::json!({ "node": "n1" }))
        ),
        refused_for(ServiceEntry::Plain, DRAIN)
    );
    let listed = service(&format!(
        "targets[1]: other.example\nservice_functions[2]: {NATIVE}, {DRAIN}\n"
    ));
    assert!(matches!(
        judged(
            &listed,
            &native(NATIVE, serde_json::json!({ "host": "db.example" }))
        ),
        Verdict::Refused {
            rule: Rule::TargetNotListed { .. }
        }
    ));
    assert!(matches!(
        judged(&listed, &native(DRAIN, serde_json::json!({ "node": "n1" }))),
        Verdict::Refused {
            rule: Rule::ClusterWide
        }
    ));
}

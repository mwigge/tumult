//! A function a manifest marks as one an operator lists: on a service it
//! runs only under a `service_functions` entry; on the CLI it is cleared.

use std::collections::HashMap;

use super::*;
use crate::types::Provider;

/// The executor knows the plugin as bundled, and `marked` as the one
/// function its manifest marks.
struct Marked {
    marked: &'static str,
}

impl StepFacts for Marked {
    fn plugin_source(&self, _plugin: &str) -> Option<PluginSource> {
        Some(PluginSource::Bundled)
    }

    fn images(&self, _plugin: &str, _function: &str) -> Vec<Image> {
        Vec::new()
    }

    fn listed_on_a_service(&self, plugin: &str, function: &str) -> bool {
        format!("{plugin}/{function}") == self.marked
    }
}

fn step(function: &str) -> Provider {
    Provider::Script {
        plugin: "tumult-rehearsal".into(),
        function: function.into(),
        arguments: HashMap::from([
            ("area".to_string(), serde_json::json!("a-secret-area")),
            ("mebibytes".to_string(), serde_json::json!("512")),
        ]),
        timeout_s: None,
    }
}

fn policy_of(seat: Seat, text: &str) -> ToolPolicy {
    ToolPolicy {
        file: PolicyFile::from_bytes(text.as_bytes()).unwrap(),
        source: None,
        seat,
        own: Vec::new(),
        function_lines: Vec::new(),
        environment: None,
    }
}

fn verdict(policy: &ToolPolicy, function: &str) -> Verdict {
    policy.judge_on(
        &step(function),
        &Marked {
            marked: "tumult-rehearsal/fill",
        },
        chrono::NaiveDate::from_ymd_opt(2026, 12, 20).unwrap(),
    )
}

#[test]
fn a_marked_function_on_a_service_needs_its_entry_and_names_how_to_add_it() {
    let bare = policy_of(Seat::Service, "");
    let listed = policy_of(
        Seat::Service,
        "service_functions[1]: tumult-rehearsal/fill\n",
    );

    let refused = verdict(&bare, "fill");
    let cleared = verdict(&listed, "fill");
    let other = verdict(&bare, "write-file");

    let Verdict::Refused { rule } = &refused else {
        panic!("cleared with no entry: {refused:?}");
    };
    let said = rule.to_string();
    assert!(said.contains("tumult-rehearsal/fill"), "{said}");
    assert!(
        said.contains("tumult tools allow-function tumult-rehearsal/fill"),
        "{said}"
    );
    assert!(
        !said.contains("a-secret-area") && !said.contains("512"),
        "{said}"
    );
    assert_eq!(
        cleared,
        Verdict::Cleared {
            admin: Some(AdminEntry {
                list: "service_functions",
                added_by: None,
            })
        }
    );
    assert_eq!(other, Verdict::Cleared { admin: None });
}

#[test]
fn a_marked_function_on_the_cli_needs_no_entry() {
    let cli = policy_of(Seat::Cli, "");

    assert_eq!(verdict(&cli, "fill"), Verdict::Cleared { admin: None });
}

#[test]
fn an_entry_names_one_function_exactly() {
    let other = policy_of(
        Seat::Service,
        "service_functions[1]: tumult-rehearsal/burn-cpu\n",
    );

    assert!(matches!(verdict(&other, "fill"), Verdict::Refused { .. }));
    for bad in [
        "service_functions[1]: tumult-rehearsal/*\n",
        "service_functions[1]: \"*\"\n",
        "service_functions[1]: tumult-rehearsal\n",
        "service_functions[1]: tumult-rehearsal/fill/x\n",
        "service_functions[1]: Tumult-Rehearsal/fill\n",
    ] {
        let refused = PolicyFile::from_bytes(bad.as_bytes());
        assert!(refused.is_err(), "{bad} was taken");
    }
}

#[test]
fn a_marked_function_run_on_a_remote_host_from_a_service_needs_its_entry_too() {
    let remote = Provider::Native {
        plugin: "tumult-ssh".into(),
        function: "run_tool".into(),
        arguments: HashMap::from([
            ("host".to_string(), serde_json::json!("db.example")),
            ("user".to_string(), serde_json::json!("ops")),
            ("plugin".to_string(), serde_json::json!("tumult-rehearsal")),
            ("function".to_string(), serde_json::json!("fill")),
        ]),
    };
    let host = "allow_remote[1]:\n  - host: db.example\n    user: ops\n    port: 22\n    \
                command: run_tool\n";
    let bare = policy_of(Seat::Service, host);
    let listed = policy_of(
        Seat::Service,
        &format!("{host}service_functions[1]: tumult-rehearsal/fill\n"),
    );
    let judge = |policy: &ToolPolicy| {
        policy.judge_on(
            &remote,
            &Marked {
                marked: "tumult-rehearsal/fill",
            },
            chrono::NaiveDate::from_ymd_opt(2026, 12, 20).unwrap(),
        )
    };

    assert!(
        matches!(
            judge(&bare),
            Verdict::Refused {
                rule: Rule::FunctionNotListed { .. }
            }
        ),
        "{:?}",
        judge(&bare)
    );
    assert!(
        matches!(judge(&listed), Verdict::Cleared { .. }),
        "{:?}",
        judge(&listed)
    );
}

#[test]
fn a_marked_native_function_on_a_service_needs_its_entry_too() {
    let step = Provider::Native {
        plugin: "tumult-net".into(),
        function: "start_proxy".into(),
        arguments: HashMap::new(),
    };
    let facts = Marked {
        marked: "tumult-net/start_proxy",
    };
    let on = chrono::NaiveDate::from_ymd_opt(2026, 12, 20).unwrap();
    let judged = |policy: &ToolPolicy| policy.judge_on(&step, &facts, on);

    let refused = judged(&policy_of(Seat::Service, ""));
    let listed = judged(&policy_of(
        Seat::Service,
        "service_functions[1]: tumult-net/start_proxy\n",
    ));
    let cli = judged(&policy_of(Seat::Cli, ""));

    assert!(matches!(
        refused,
        Verdict::Refused {
            rule: Rule::FunctionNotListed { .. }
        }
    ));
    assert!(matches!(listed, Verdict::Cleared { .. }), "{listed:?}");
    assert!(matches!(cli, Verdict::Cleared { .. }), "{cli:?}");
}

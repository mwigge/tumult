//! `tumult tools allow-function` lists one bundled function its manifest
//! marks, as `plugin/function`, in `service_functions`: a run on a service
//! may then start it.
#![cfg(unix)]

mod lab;

use std::os::unix::fs::PermissionsExt as _;
use std::process::Output;

use lab::{fatal_error, Lab};

fn allow_function(lab: &Lab, function: &str) -> Output {
    lab.command(&["tools", "allow-function", function])
        .env("USER", "lab-admin")
        .output()
        .expect("run tumult")
}

fn listed(lab: &Lab) -> Vec<String> {
    let Ok(bytes) = std::fs::read(lab.path(".tumult/tools.toon")) else {
        return Vec::new();
    };
    tumult_core::tool_policy::PolicyFile::from_bytes(&bytes)
        .expect("the policy file parses")
        .service_functions
}

#[test]
fn allow_function_lists_a_marked_function_once() {
    let lab = Lab::with_state("ok");

    let first = allow_function(&lab, "tumult-db-redis/flush-all");
    let again = allow_function(&lab, "tumult-db-redis/flush-all");

    assert!(first.status.success(), "{}", fatal_error(&first.stderr));
    assert!(again.status.success(), "{}", fatal_error(&again.stderr));
    assert_eq!(listed(&lab), ["tumult-db-redis/flush-all"]);
    let mode = std::fs::metadata(lab.path(".tumult/tools.toon"))
        .expect("the policy file")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn allow_function_refuses_a_pattern_an_unknown_function_and_one_that_needs_no_entry() {
    let lab = Lab::with_state("ok");

    for (function, why) in [
        ("tumult-rehearsal/*", "plugin/function"),
        ("tumult-rehearsal", "plugin/function"),
        ("tumult-rehearsal/no-such-function", "no bundled function"),
        ("tumult-rehearsal/write-file", "needs no entry"),
        ("tumult-net/reachable", "needs no entry"),
        ("tumult-net/no-such-function", "no bundled function"),
    ] {
        let output = allow_function(&lab, function);

        assert!(!output.status.success(), "{function}");
        let said = fatal_error(&output.stderr);
        assert!(said.contains(why), "{function}: {said}");
    }
    assert!(listed(&lab).is_empty());
}

#[test]
fn allow_function_lists_a_marked_native_function() {
    let lab = Lab::with_state("ok");

    let output = allow_function(&lab, "tumult-net/inject_latency");

    assert!(output.status.success(), "{}", fatal_error(&output.stderr));
    assert_eq!(listed(&lab), ["tumult-net/inject_latency"]);
}

fn allow_function_for(lab: &Lab, function: &str, value: &str) -> Output {
    lab.command(&["tools", "allow-function", function, "--for", value])
        .env("USER", "lab-admin")
        .output()
        .expect("run tumult")
}

#[test]
fn allow_function_names_the_database_a_function_drops() {
    let lab = Lab::with_state("ok");

    let plain = allow_function(&lab, "tumult-db-postgres/drop-database");
    let orders = allow_function_for(&lab, "tumult-db-postgres/drop-database", "orders");
    let restore = allow_function_for(&lab, "tumult-db-postgres/restore", "orders");

    assert!(!plain.status.success());
    let said = fatal_error(&plain.stderr);
    assert!(
        said.contains("tumult tools allow-function tumult-db-postgres/drop-database --for"),
        "{said}"
    );
    assert!(orders.status.success(), "{}", fatal_error(&orders.stderr));
    assert!(restore.status.success(), "{}", fatal_error(&restore.stderr));
    assert_eq!(
        listed(&lab),
        [
            "tumult-db-postgres/drop-database:orders",
            "tumult-db-postgres/restore:orders"
        ]
    );
}

#[test]
fn allow_function_writes_every_address_only_for_a_function_that_reaches_it() {
    let lab = Lab::with_state("ok");

    let every = allow_function_for(&lab, "tumult-network/add-latency", "every-address");
    let native = allow_function_for(&lab, "tumult-windows/network_blackhole", "every-address");
    for (function, value) in [
        ("tumult-network/add-latency", "eth0"),
        ("tumult-db-postgres/drop-database", "every-address"),
        ("tumult-db-postgres/drop-database", "a b"),
        ("tumult-db-redis/flush-all", "every-address"),
        ("tumult-db-redis/flush-all", "orders"),
    ] {
        let output = allow_function_for(&lab, function, value);
        assert!(!output.status.success(), "{function} --for {value}");
    }

    assert!(every.status.success(), "{}", fatal_error(&every.stderr));
    assert!(native.status.success(), "{}", fatal_error(&native.stderr));
    assert_eq!(
        listed(&lab),
        [
            "tumult-network/add-latency:every-address",
            "tumult-windows/network_blackhole:every-address"
        ]
    );
}

#[test]
fn allow_function_refuses_an_entry_that_can_never_match_and_says_what_is_listed_already() {
    let lab = Lab::with_state("ok");

    for (function, value, works) in [
        (
            "tumult-db-postgres/drop-database",
            "Orders",
            "tumult tools allow-function tumult-db-postgres/drop-database --for <the pg_database",
        ),
        (
            "tumult-db-redis/flush-all",
            "orders",
            "tumult tools allow-function tumult-db-redis/flush-all",
        ),
        (
            "tumult-db-redis/flush-all",
            "every-address",
            "tumult tools allow-function tumult-db-redis/flush-all",
        ),
        (
            "tumult-network/add-latency",
            "eth0",
            "tumult-network/add-latency --for every-address",
        ),
    ] {
        let output = allow_function_for(&lab, function, value);
        assert!(!output.status.success(), "{function} --for {value}");
        let said = fatal_error(&output.stderr);
        assert!(said.contains("can never match"), "{said}");
        assert!(said.contains(works), "{function} --for {value}: {said}");
        let wider = format!("{function} --for every-address");
        assert_eq!(
            said.contains(&wider),
            function == "tumult-network/add-latency",
            "{function} --for {value}: {said}"
        );
    }
    assert!(listed(&lab).is_empty());

    let first = allow_function_for(&lab, "tumult-db-postgres/restore", "orders");
    let again = allow_function_for(&lab, "tumult-db-postgres/restore", "orders");
    assert!(first.status.success(), "{}", fatal_error(&first.stderr));
    let said = String::from_utf8_lossy(&again.stdout);
    assert!(again.status.success(), "{}", fatal_error(&again.stderr));
    assert!(said.contains("already listed"), "{said}");
    assert_eq!(listed(&lab), ["tumult-db-postgres/restore:orders"]);
}

/// The refusal for a marked function of a plugin of the operator names an
/// `allow-function` command; that command works, and a service then runs
/// the step.
#[test]
fn the_command_a_refusal_names_for_a_marked_function_of_an_admin_plugin_works() {
    use tumult_core::tool_policy::{Rule, ServiceEntry, ToolPolicy, Verdict};
    let lab = Lab::with_state("ok");
    let plugin = lab.path("admin-plugins/lab-ops");
    std::fs::create_dir_all(plugin.join("actions")).expect("a plugin folder");
    std::fs::write(
        plugin.join("plugin.toon"),
        "name: lab-ops\nversion: 0.1.0\ndescription: a plugin of the operator\nauthor: lab\n\
         actions[1]:\n  - name: flush\n    script: actions/flush.sh\n    \
         description: flush the cache of the lab\n    on_a_service: listed\nprobes[0]:\n",
    )
    .expect("a manifest");
    std::fs::write(plugin.join("actions/flush.sh"), "true\n").expect("a script");
    lab.allow_the_plugins_in("admin-plugins");
    let refusal = Rule::FunctionNotListed {
        function: "lab-ops/flush".into(),
        entry: ServiceEntry::Plain,
    }
    .to_string();
    let named = refusal
        .split("tumult tools ")
        .nth(1)
        .expect("the refusal names a command");
    let args: Vec<&str> = std::iter::once("tools")
        .chain(named.split_whitespace())
        .collect();

    let output = lab
        .command(&args)
        .env("USER", "lab-admin")
        .output()
        .expect("run tumult");

    assert!(output.status.success(), "{}", fatal_error(&output.stderr));
    assert_eq!(listed(&lab), ["lab-ops/flush"]);
    let policy = ToolPolicy::load_first(&[lab.path(".tumult/tools.toon")]).expect("the policy");
    let plugins = tumult_exec::policy::plugins_of(&policy);
    let step = tumult_core::types::Provider::Script {
        plugin: "lab-ops".into(),
        function: "flush".into(),
        arguments: std::collections::HashMap::new(),
        timeout_s: None,
    };
    assert!(
        matches!(
            tumult_exec::policy::judge(&policy, &plugins, &step),
            Verdict::Cleared { .. }
        ),
        "{:?}",
        tumult_exec::policy::judge(&policy, &plugins, &step)
    );
}

/// No plugin of an admin folder may take the name of a plugin of Tumult,
/// native or bundled: allow-function never lists a function of one, so it
/// never writes an entry the reader refuses.
#[test]
fn allow_function_writes_no_entry_for_a_plugin_that_takes_a_name_of_tumult() {
    let lab = Lab::with_state("ok");
    let bundled = tumult_plugin::discovery::bundled();
    let names: Vec<String> = tumult_exec::native_registry()
        .plugin_names()
        .into_iter()
        .map(ToString::to_string)
        .chain(
            bundled
                .plugins
                .iter()
                .map(|found| found.manifest.name.clone()),
        )
        .collect();
    for name in &names {
        let plugin = lab.path(&format!("admin-plugins/own-{name}"));
        std::fs::create_dir_all(plugin.join("actions")).expect("a plugin folder");
        std::fs::write(
            plugin.join("plugin.toon"),
            format!(
                "name: {name}\nversion: 0.1.0\ndescription: a plugin of the operator\n\
                 author: lab\nactions[1]:\n  - name: own-flush\n    script: \
                 actions/flush.sh\n    description: flush\n    on_a_service: listed\n\
                 probes[0]:\n"
            ),
        )
        .expect("a manifest");
        std::fs::write(plugin.join("actions/flush.sh"), "true\n").expect("a script");
    }
    lab.allow_the_plugins_in("admin-plugins");

    for name in &names {
        let output = allow_function(&lab, &format!("{name}/own-flush"));

        let said = fatal_error(&output.stderr);
        assert!(!output.status.success(), "{name}: {said}");
        assert!(
            said.contains(&format!(
                "the plugin '{name}' of an admin folder takes the name of a plugin of Tumult"
            )),
            "{name}: {said}"
        );
    }
    assert!(listed(&lab).is_empty());
    let file = lab.path(".tumult/tools.toon");
    tumult_exec::load_policy(&tumult_core::tool_policy::Reader::Service {
        operator: Some(file),
    })
    .expect("a run takes the file");
}

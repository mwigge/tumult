//! Each native plugin declares every argument it reads, and reads every
//! argument it declares, so the judge, which refuses a name a function
//! does not declare, and the tool read the same names.

use std::collections::BTreeSet;

/// The source of the executor of each native plugin that reads its
/// arguments by name, without its tests.
const SOURCES: [(&str, &str); 5] = [
    (
        "tumult-cloud",
        include_str!("../../tumult-cloud/src/native.rs"),
    ),
    ("tumult-ssh", include_str!("../../tumult-ssh/src/native.rs")),
    (
        "tumult-kubernetes",
        include_str!("../../tumult-kubernetes/src/native.rs"),
    ),
    ("tumult-net", include_str!("../../tumult-net/src/native.rs")),
    (
        "tumult-windows",
        include_str!("../../tumult-windows/src/native.rs"),
    ),
];

/// The names `source` reads with the readers of the arguments of a step.
fn names_read(source: &str) -> BTreeSet<String> {
    let code = source
        .split("#[cfg(test)]\nmod tests")
        .next()
        .unwrap_or_default();
    let reads = regex_lite::Regex::new(
        r#"(?:\barg_str|\barg_opt_str|\barg_float|\barg_addr|\bseconds_of|\bas_ms|\bas_usize|\bas_prob|\barg_num(?:::<\w+>)?|\barg_num_or_digits(?:::<\w+>)?|\bargs\.get)\(\s*(?:args,\s*)?"([a-z_0-9]+)""#,
    )
    .expect("a pattern");
    reads
        .captures_iter(code)
        .map(|found| found[1].to_string())
        .collect()
}

#[test]
fn every_native_plugin_reads_the_names_it_declares_and_no_other() {
    let registry = tumult_exec::native_registry();
    for (plugin, source) in SOURCES {
        let native = registry.get(plugin).expect("a registered plugin");
        let declared: BTreeSet<String> = native
            .functions()
            .iter()
            .flat_map(|function| native.arguments(function))
            .map(|argument| argument.name.to_string())
            .collect();
        let read = names_read(source);
        assert!(!read.is_empty(), "{plugin}: no read found");
        assert_eq!(read, declared, "{plugin}: the names read and declared");
        for function in native.functions() {
            assert!(
                !native.arguments(function).is_empty(),
                "{plugin}::{function} declares no argument"
            );
            for (target, _) in native.targets(function) {
                assert!(
                    native.arguments(function).iter().any(|a| a.name == *target),
                    "{plugin}::{function} does not declare its target {target}"
                );
            }
        }
    }
}

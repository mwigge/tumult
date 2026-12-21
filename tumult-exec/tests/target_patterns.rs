//! The pattern of each host argument of a bundled plugin takes no host
//! that the tool policy refuses as a number in another form, so what the
//! manifest takes and what the judge takes stay one rule.

use tumult_core::tool_policy::NUMERIC_HOST_FORMS;
use tumult_plugin::manifest::TargetKind;

#[test]
fn no_host_pattern_of_a_bundled_plugin_takes_a_number_in_another_form() {
    let mut taken = Vec::new();
    for plugin in tumult_plugin::discovery::bundled().plugins {
        let manifest = &plugin.manifest;
        let actions = manifest.actions.iter().map(|a| (&a.name, &a.arguments));
        let probes = manifest.probes.iter().map(|p| (&p.name, &p.arguments));
        for (function, declared) in actions.chain(probes) {
            for argument in declared {
                let (Some(kind), Some(pattern)) = (argument.target, &argument.pattern) else {
                    continue;
                };
                let suffix = match kind {
                    TargetKind::Host | TargetKind::Address | TargetKind::AddressList => "",
                    TargetKind::HostPort => ":80",
                    _ => continue,
                };
                let whole = regex_lite::Regex::new(&format!("^(?:{pattern})$")).unwrap();
                for form in NUMERIC_HOST_FORMS {
                    if whole.is_match(&format!("{form}{suffix}")) {
                        taken.push(format!(
                            "{}::{function} {} takes {form}",
                            manifest.name, argument.name
                        ));
                    }
                }
            }
        }
    }

    assert!(taken.is_empty(), "{taken:#?}");
}

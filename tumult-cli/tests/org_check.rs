//! What `tumult org check` says about an org file.
//!
//! The binary reads a real file in the lab with the two parsers of the
//! daemon: the org tree and the function register. It opens no lake.
#![cfg(unix)]

mod lab;

use lab::{fatal_error, Lab};

/// Three units, two assignments and two functions.
const ORG_YAML: &str = "\
nodes:
  - {name: platform, kind: domain}
  - {name: edge, parent: platform}
  - {name: data, parent: platform}
assignments:
  - {team: edge, entities: [cif-0042]}
  - {team: data, targets: [\"pg-*\"]}
legal_entities:
  - {lei: 529900T8BM49AURSDO55, name: Demo Firm, profile: simplified}
functions:
  - {id: cif-0042, tier: critical, org_unit: platform/edge}
  - {id: cif-0043, tier: important}
";

/// A lab with `text` in `org.yaml`.
fn lab_with_org(text: &str) -> Lab {
    let lab = Lab::with_state("ok");
    std::fs::write(lab.path("org.yaml"), text).expect("org file");
    lab
}

#[test]
fn a_valid_org_file_prints_its_counts_and_opens_no_lake() {
    let lab = lab_with_org(ORG_YAML);

    let output = lab.tumult(&["org", "check", "org.yaml"]);

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "org.yaml is valid: 3 units, 2 assignments, 2 functions\n"
    );
    assert!(!lab.path("lake.duckdb").exists(), "a check opens no lake");
}

#[test]
fn a_function_in_a_unit_that_is_not_in_the_tree_is_refused() {
    let lab = lab_with_org(&ORG_YAML.replace("org_unit: platform/edge", "org_unit: platform/x"));

    let output = lab.tumult(&["org", "check", "org.yaml"]);

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        fatal_error(&output.stderr),
        "org.yaml is not valid: invalid function register: function 'cif-0042': \
         org unit 'platform/x' is not in the hierarchy"
    );
    assert!(output.stdout.is_empty());
}

/// A warning does not refuse the file. Annex II lists payment services
/// for credit institutions, not for an e-money institution.
#[test]
fn a_valid_org_file_prints_each_warning_on_stderr_and_exits_zero() {
    let lab = lab_with_org(
        &ORG_YAML
            .replace(
                "profile: simplified}",
                "entity_type: electronic money institutions, profile: simplified}",
            )
            .replace(
                "{id: cif-0043, tier: important}",
                "{id: cif-0043, tier: important, licensed_activities: [payment-services]}",
            ),
    );

    let output = lab.tumult(&["org", "check", "org.yaml"]);

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "org.yaml is valid: 3 units, 2 assignments, 2 functions\n"
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "warning: function 'cif-0043': licensed activity eba_TA:x28 (Payment services) is not \
         in Annex II for electronic money institutions (eba_CT:x302), the type of legal entity \
         '529900T8BM49AURSDO55'\n"
    );
}

#[test]
fn reasons_longer_than_the_register_of_information_takes_are_refused() {
    let reasons = "r".repeat(301);
    let lab = lab_with_org(&ORG_YAML.replace(
        "{id: cif-0043, tier: important}",
        &format!("{{id: cif-0043, tier: important, reasons: {reasons}}}"),
    ));

    let output = lab.tumult(&["org", "check", "org.yaml"]);

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        fatal_error(&output.stderr),
        "org.yaml is not valid: invalid function register: function 'cif-0043': reasons has \
         301 characters; the register of information takes 300 at most"
    );
    assert!(output.stdout.is_empty());
}

#[test]
fn a_file_that_cannot_be_read_is_refused_with_the_reason() {
    let lab = Lab::with_state("ok");

    let output = lab.tumult(&["org", "check", "missing.yaml"]);

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        fatal_error(&output.stderr),
        "cannot read the org file missing.yaml: No such file or directory (os error 2)"
    );
}

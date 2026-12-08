//! What `tumult slo export --openslo` and `tumult slo import --openslo`
//! write: an SLO file as an `OpenSLO` v1 document, and back.
//!
//! The binary reads and writes real files in the lab. It opens no lake and
//! asks no daemon.
#![cfg(unix)]

mod lab;

use std::path::Path;

use lab::{fatal_error, Lab};
use tumult_core::slo::SloDefinition;

/// The SLO of the orders the tests of the core keep: every part of a file,
/// with an environment, a criticality and two alerts.
fn orders_yaml() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tumult-core/tests/fixtures/slo/orders-availability.slo.yaml");
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

fn slo(yaml: &str) -> SloDefinition {
    SloDefinition::from_yaml(yaml).unwrap_or_else(|e| panic!("{e}:\n{yaml}"))
}

fn stdout(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn ok(output: &std::process::Output) {
    assert_eq!(
        output.status.code(),
        Some(0),
        "stdout: {}\nstderr: {}",
        stdout(output),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn an_slo_file_exported_to_openslo_imports_back_as_the_same_slo() {
    let lab = Lab::with_state("ok");
    std::fs::write(lab.path("orders.slo.yaml"), orders_yaml()).expect("SLO file");

    let exported = lab.tumult(&["slo", "export", "orders.slo.yaml", "--openslo"]);

    ok(&exported);
    let document = stdout(&exported);
    assert!(
        document.starts_with("apiVersion: openslo/v1\nkind: SLO\n"),
        "{document}"
    );
    assert!(document.contains("name: orders-availability"), "{document}");
    std::fs::write(lab.path("orders.openslo.yaml"), &document).expect("OpenSLO file");

    let imported = lab.tumult(&[
        "slo",
        "import",
        "orders.openslo.yaml",
        "--openslo",
        "--out",
        "back.slo.yaml",
    ]);

    ok(&imported);
    assert_eq!(
        stdout(&imported),
        "wrote the SLO orders-availability to back.slo.yaml\n"
    );
    let back = std::fs::read_to_string(lab.path("back.slo.yaml")).expect("the imported file");
    assert_eq!(slo(&back), slo(&orders_yaml()));
}

#[test]
fn an_export_to_a_file_says_where_it_wrote_it() {
    let lab = Lab::with_state("ok");
    std::fs::write(lab.path("orders.slo.yaml"), orders_yaml()).expect("SLO file");

    let output = lab.tumult(&[
        "slo",
        "export",
        "orders.slo.yaml",
        "--openslo",
        "--out",
        "orders.openslo.yaml",
    ]);

    ok(&output);
    assert_eq!(
        stdout(&output),
        "wrote the SLO orders-availability as OpenSLO v1 to orders.openslo.yaml\n"
    );
    let document = std::fs::read_to_string(lab.path("orders.openslo.yaml")).expect("the file");
    assert_eq!(
        SloDefinition::from_openslo(&document).ok(),
        Some(slo(&orders_yaml()))
    );
}

#[test]
fn an_openslo_file_outside_what_tumult_reads_is_refused_with_the_part_it_names() {
    let lab = Lab::with_state("ok");
    std::fs::write(
        lab.path("service.yaml"),
        "apiVersion: openslo/v1\nkind: Service\nmetadata:\n  name: orders\n",
    )
    .expect("OpenSLO file");

    let output = lab.tumult(&["slo", "import", "service.yaml", "--openslo"]);

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        fatal_error(&output.stderr),
        "service.yaml is not an SLO Tumult reads: unsupported OpenSLO: kind 'Service' is not \
         supported: Tumult imports an SLO"
    );
    assert!(output.stdout.is_empty());
    assert!(!lab.path("service.slo.yaml").exists());
}

#[test]
fn an_slo_file_that_breaks_a_rule_is_not_exported() {
    let lab = Lab::with_state("ok");
    let broken = orders_yaml().replace("target: 0.999", "target: 1.5");
    std::fs::write(lab.path("orders.slo.yaml"), broken).expect("SLO file");

    let output = lab.tumult(&["slo", "export", "orders.slo.yaml", "--openslo"]);

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        fatal_error(&output.stderr),
        "orders.slo.yaml is not valid: invalid SLO: objective.target must be above 0 and \
         below 1, got 1.5"
    );
    assert!(output.stdout.is_empty());
}

//! What `tumult roi export` writes for an org file.
//!
//! The binary reads a real file in the lab with the parser of the daemon
//! and writes its function register as template `B_06.01` of the register
//! of information. It opens no lake.
#![cfg(unix)]

mod lab;

use lab::{fatal_error, Lab};

/// One legal entity with two functions the register of information takes:
/// one assessed, one never assessed.
const ORG_YAML: &str = "\
legal_entities:
  - lei: 529900T8BM49AURSDO55
    name: Demo Bank
    profile: full
functions:
  - id: cif-0042
    name: Checkout
    tier: critical
    licensed_activities: [payment-services]
    impact: high
    reasons: customer payments
    last_assessed: 2026-09-01
    rto_s: 7200
    roi_code: F1
  - id: cif-0043
    name: Ledger
    tier: other
    licensed_activities: [eba_TA:x162]
    roi_code: F2
";

const CSV: &str = "\
c0010,c0020,c0030,c0040,c0050,c0060,c0070,c0080,c0090,c0100
F1,eba_TA:x28,Checkout,529900T8BM49AURSDO55,eba_BT:x28,customer payments,2026-09-01,2,0,eba_ZZ:x793
F2,eba_TA:x162,Ledger,529900T8BM49AURSDO55,eba_BT:x21,,9999-12-31,0,0,eba_ZZ:x799
";

const NOT_ASSESSED: &str = "warning: function 'cif-0043': no last_assessed date, so B_06.01 \
                            says the assessment was not performed (eba_BT:x21, 9999-12-31)\n";

/// A lab with `text` in `org.yaml`.
fn lab_with_org(text: &str) -> Lab {
    let lab = Lab::with_state("ok");
    std::fs::write(lab.path("org.yaml"), text).expect("org file");
    lab
}

fn stdout(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn the_register_prints_as_b_06_01_with_each_warning_on_stderr() {
    let lab = lab_with_org(ORG_YAML);

    let output = lab.tumult(&["roi", "export", "org.yaml"]);

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stdout(&output), CSV);
    assert_eq!(stderr(&output), NOT_ASSESSED);
    assert!(!lab.path("lake.duckdb").exists(), "an export opens no lake");
}

#[test]
fn out_writes_the_file_and_says_where() {
    let lab = lab_with_org(ORG_YAML);

    let output = lab.tumult(&["roi", "export", "org.yaml", "--out", "b_06.01.csv"]);

    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(
        std::fs::read_to_string(lab.path("b_06.01.csv")).expect("the file"),
        CSV
    );
    assert_eq!(stdout(&output), "wrote B_06.01 to b_06.01.csv\n");
    assert_eq!(stderr(&output), NOT_ASSESSED);
}

#[test]
fn lei_exports_one_legal_entity_and_an_undeclared_one_is_refused() {
    let lab = lab_with_org(ORG_YAML);

    let output = lab.tumult(&["roi", "export", "org.yaml", "--lei", "529900T8BM49AURSDO55"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stdout(&output), CSV);

    let output = lab.tumult(&["roi", "export", "org.yaml", "--lei", "506700GE1G29325QX363"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        fatal_error(&output.stderr),
        "the function register of org.yaml is not exported as B_06.01: 1 fault to fix\n  \
         legal entity '506700GE1G29325QX363' is not declared in the org file"
    );
    assert!(output.stdout.is_empty());
}

/// The authority would reject the file, so nothing is written: the error
/// lists every fault.
#[test]
fn a_register_with_faults_writes_nothing_and_lists_what_to_fix() {
    let lab = lab_with_org(
        &ORG_YAML
            .replace("    roi_code: F1\n", "")
            .replace("impact: high", "impact: severe"),
    );

    let output = lab.tumult(&["roi", "export", "org.yaml", "--out", "b_06.01.csv"]);

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        fatal_error(&output.stderr),
        "the function register of org.yaml is not exported as B_06.01: 2 faults to fix\n  \
         function 'cif-0042': no roi_code; B_06.01 needs the code of the function in your \
         register of information, such as F1\n  \
         function 'cif-0042': unknown impact 'severe' (low|medium|high|not_assessed)"
    );
    assert!(output.stdout.is_empty());
    assert!(!lab.path("b_06.01.csv").exists(), "no half file is written");
}

#[test]
fn an_org_file_the_parser_refuses_is_not_exported() {
    let lab = lab_with_org(&ORG_YAML.replace("tier: other", "tier: minor"));

    let output = lab.tumult(&["roi", "export", "org.yaml"]);

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        fatal_error(&output.stderr),
        "org.yaml is not valid: invalid function register: function 'cif-0043': unknown tier \
         'minor' (critical|important|other)"
    );
    assert!(output.stdout.is_empty());
}

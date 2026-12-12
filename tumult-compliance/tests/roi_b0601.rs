//! The demo org file as template `B_06.01` of the register of information
//! is the file kept with the tests. When it changes on purpose, read the
//! new text and keep it: `TUMULT_BLESS=1` writes the file.

use std::path::Path;

use tumult_compliance::dora::register;
use tumult_compliance::dora::roi::b0601;
use tumult_test_utils::assert_kept;

#[test]
fn the_demo_org_file_exports_the_b_06_01_file_kept_with_the_tests() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let declared = register::load(&root.join("../demo/kronika/org.yaml")).expect("the demo org");

    let export = b0601::export(&declared, None).expect("the demo register exports");

    assert_kept(
        &root.join("tests/golden/roi-b_06.01-demo.csv"),
        &export.csv(),
    );
    // No function of Demo Firm or of the lab has an assessment date, and
    // the RTO and RPO of Lab orders are seconds, not whole hours.
    assert_eq!(export.warnings.len(), 8, "{:?}", export.warnings);
}

//! The bindings file that the operator names is read and never written. It is
//! a test binary of its own: the variable counts for the whole process.

use tumult_ingest::bindings::{
    add, is_kept_by_the_operator, load, remove, Binding, NotChanged, BINDINGS_VARIABLE,
};
use tumult_test_utils::EnvGuard;

#[test]
fn the_file_that_the_operator_names_is_read_and_never_written() {
    let dir = tempfile::tempdir().unwrap();
    let lake = dir.path().join("lake.duckdb");
    let named = dir.path().join("named.json");
    let line = r#"[{"sha256": "old", "env": "dev", "target": null}]"#;
    let new = Binding {
        sha256: "new".into(),
        env: "dev".into(),
        target: None,
        id: Some("b-1".into()),
        bound_by: Some("root".into()),
        bound_at_ns: Some(1),
        name: None,
        registry_id: None,
        version: None,
    };
    let mut env = EnvGuard::lock();
    // A blank value names no file.
    env.set(BINDINGS_VARIABLE, " ");
    assert!(!is_kept_by_the_operator());
    add(&lake, new.clone()).unwrap();
    assert_eq!(load(&lake).unwrap().len(), 1);

    env.set(BINDINGS_VARIABLE, &named);
    assert!(is_kept_by_the_operator());
    // A file that is named and not there is an error, and no empty list.
    assert!(load(&lake).is_err());
    std::fs::write(&named, line).unwrap();
    assert_eq!(load(&lake).unwrap()[0].sha256, "old");
    assert_eq!(add(&lake, new), Err(NotChanged::FileOfTheOperator));
    assert_eq!(remove(&lake, "b-1"), Err(NotChanged::FileOfTheOperator));
    assert_eq!(std::fs::read_to_string(&named).unwrap(), line);
}

//! The list of steps: numbered in order, each SQL step in its file, and
//! each shipped step pinned to its checksum.

use std::path::Path;

use super::{Action, STEPS};

#[test]
fn the_version_of_this_build_is_the_number_of_the_last_step() {
    assert_eq!(
        STEPS.last().map(|step| step.number),
        Some(crate::CURRENT_SCHEMA_VERSION)
    );
    for pair in STEPS.windows(2) {
        assert_eq!(pair[1].number, pair[0].number + 1, "{}", pair[1].name);
    }
}

/// A file under `migrations/` that no step names would never run, and a
/// SQL step must be the text of its file.
#[test]
fn each_file_under_migrations_is_the_sql_of_its_step() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    let mut files: Vec<String> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    files.sort();
    let mut named = Vec::new();
    for step in STEPS {
        let Action::Sql(sql) = step.action else {
            continue;
        };
        let file = format!("V{}__{}.sql", step.number, step.name.replace(' ', "_"));
        assert_eq!(
            std::fs::read_to_string(folder.join(&file)).unwrap(),
            sql,
            "{file}"
        );
        named.push(file);
    }
    assert_eq!(files, named);
}

/// A step never changes once it shipped: a lake that ran it keeps this
/// checksum in its ledger, and its next open fails when the SQL differs.
/// Put a change into a new step.
#[test]
fn the_checksum_of_each_step_is_pinned() {
    let checksums: Vec<(i64, String)> = STEPS
        .iter()
        .map(|step| (step.number, step.checksum()))
        .collect();
    assert_eq!(
        checksums,
        [
            (
                26,
                "81ee84082e7dc8d70aed8e4bab206438e20ef55b50609f58fda00d79aee0acf2".to_string()
            ),
            (
                27,
                "b851682ac0b88f2dfbd8857ae53312783a5b9396e0fd0b77dea084855da2b432".to_string()
            ),
        ]
    );
}

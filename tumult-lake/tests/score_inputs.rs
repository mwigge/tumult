//! The inputs of the DORA score, kept as a history (DORA gap G11): each
//! version of the function register, each set of house parameters, and
//! on each stored day the register version, the parameters hash and the
//! registry version it was scored with. An auditor can then see which
//! RTO, tier or weight gave a past day its status.

#![cfg(feature = "duckdb")]

use serde_json::Value;
use tumult_lake::lake::{export, LakeConfig};
use tumult_lake::{
    backup, input_hash, IctFunction, IctLegalEntity, IctRegister, MaturityDailyRow, Reader,
    RequirementStatusRow, ScoreInputs, Store, Writer,
};

const LEI: &str = "529900T8BM49AURSDO55";
const REGISTRY: &str = "2026.11.2";
const DAY_NS: i64 = 86_400 * 1_000_000_000;
/// A day of the stored history, as days since the Unix epoch.
const DAY: i64 = 20_000;

fn fixture() -> (tempfile::TempDir, Store) {
    let dir = tempfile::TempDir::new().unwrap();
    let store = Store::open(&dir.path().join("kronika.duckdb")).unwrap();
    (dir, store)
}

/// A register of one legal entity and one critical function with the RTO
/// `rto_s`.
fn register(rto_s: f64) -> IctRegister {
    IctRegister {
        legal_entities: vec![IctLegalEntity {
            lei: LEI.into(),
            name: "Demo Firm".into(),
            profile: "simplified".into(),
            ..IctLegalEntity::default()
        }],
        functions: vec![IctFunction {
            function_id: "cif-0042".into(),
            lei: LEI.into(),
            name: "Payments".into(),
            licensed_activity: "payment services".into(),
            tier: "critical".into(),
            rto_s: Some(rto_s),
            active: true,
            ..IctFunction::default()
        }],
        services: Vec::new(),
    }
}

/// House parameters as JSON text, with an Existing threshold of `threshold`.
fn params(threshold: f64) -> String {
    format!("{{\"existing_threshold\":{threshold}}}")
}

/// The rows of `sql`, read on a fresh reader of `store`.
fn rows(store: &Store, sql: &str) -> Vec<Value> {
    store.read_only().unwrap().query_json_rows(sql).unwrap()
}

/// Each version of the register: its number, hash, JSON and time.
fn register_versions(store: &Store) -> Vec<Value> {
    rows(
        store,
        "SELECT version, content_hash, register_json, recorded_at_ns \
         FROM ict_register_history ORDER BY version",
    )
}

/// Each set of house parameters: its hash, JSON and time.
fn params_sets(store: &Store) -> Vec<Value> {
    rows(
        store,
        "SELECT params_hash, params_json, recorded_at_ns \
         FROM house_params_history ORDER BY recorded_at_ns",
    )
}

/// The RTO of the one function of a register version, from its JSON.
fn rto_of(version: &Value) -> f64 {
    let register: Value = serde_json::from_str(version["register_json"].as_str().unwrap()).unwrap();
    register["functions"][0]["rto_s"].as_f64().unwrap()
}

fn status_row(day: i64, inputs: ScoreInputs) -> RequirementStatusRow {
    RequirementStatusRow {
        as_of_day: day,
        function_id: "cif-0042".into(),
        requirement_id: "rts1774.art40".into(),
        status: "existing".into(),
        value: Some(1.0),
        source: "snapshot".into(),
        inputs,
    }
}

fn maturity_row(day: i64, inputs: ScoreInputs) -> MaturityDailyRow {
    MaturityDailyRow {
        as_of_day: day,
        lei: LEI.into(),
        level: 2,
        index: 2.5,
        unknown_share: 0.25,
        source: "snapshot".into(),
        inputs,
    }
}

/// What a day scored with register version `version` and the parameters
/// `params` names.
fn named(version: i64, params: &str) -> ScoreInputs {
    ScoreInputs {
        register_version: Some(version),
        params_hash: Some(input_hash(params)),
        registry_version: Some(REGISTRY.into()),
    }
}

fn latest_version(reader: &Reader) -> Option<i64> {
    reader.ict_register_version().unwrap()
}

#[test]
fn two_syncs_with_a_change_make_two_versions_of_the_register() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();

    writer
        .sync_ict_register(&register(14_400.0), 1_000)
        .unwrap();
    writer.sync_ict_register(&register(7_200.0), 2_000).unwrap();
    drop(writer);

    let versions = register_versions(&store);
    assert_eq!(versions.len(), 2, "{versions:?}");
    assert_eq!(versions[0]["version"], 1);
    assert_eq!(versions[1]["version"], 2);
    assert_eq!(versions[0]["recorded_at_ns"], 1_000);
    assert_eq!(versions[1]["recorded_at_ns"], 2_000);
    assert!((rto_of(&versions[0]) - 14_400.0).abs() < f64::EPSILON);
    assert!((rto_of(&versions[1]) - 7_200.0).abs() < f64::EPSILON);
    for version in &versions {
        let json = version["register_json"].as_str().unwrap();
        assert_eq!(version["content_hash"], input_hash(json));
    }
    assert_ne!(versions[0]["content_hash"], versions[1]["content_hash"]);
    assert_eq!(latest_version(&store.read_only().unwrap()), Some(2));
}

#[test]
fn a_sync_that_changes_nothing_makes_no_version() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();

    writer
        .sync_ict_register(&register(14_400.0), 1_000)
        .unwrap();
    writer
        .sync_ict_register(&register(14_400.0), 2_000)
        .unwrap();
    writer
        .sync_ict_register(&register(14_400.0), 3_000)
        .unwrap();
    drop(writer);

    let versions = register_versions(&store);
    assert_eq!(versions.len(), 1, "{versions:?}");
    assert_eq!(versions[0]["version"], 1);
    assert_eq!(versions[0]["recorded_at_ns"], 1_000);
}

/// A register that goes back to an earlier content is a new version: the
/// history says when each content was in force.
#[test]
fn a_register_that_goes_back_is_a_new_version() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();

    writer
        .sync_ict_register(&register(14_400.0), 1_000)
        .unwrap();
    writer.sync_ict_register(&register(7_200.0), 2_000).unwrap();
    writer
        .sync_ict_register(&register(14_400.0), 3_000)
        .unwrap();
    drop(writer);

    let versions = register_versions(&store);
    let numbers: Vec<&Value> = versions.iter().map(|v| &v["version"]).collect();
    assert_eq!(numbers, [1, 2, 3]);
    assert_eq!(versions[0]["content_hash"], versions[2]["content_hash"]);
}

#[test]
fn a_stored_day_names_the_register_version_and_the_params_hash_it_used() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();
    writer
        .sync_ict_register(&register(14_400.0), 1_000)
        .unwrap();

    let inputs = writer
        .record_score_inputs(&params(0.75), REGISTRY, 2_000)
        .unwrap();
    assert_eq!(inputs, named(1, &params(0.75)));
    writer
        .upsert_requirement_status(&[status_row(DAY, inputs.clone())], 2_000)
        .unwrap();
    writer
        .upsert_maturity_daily(&[maturity_row(DAY, inputs.clone())], 2_000)
        .unwrap();
    drop(writer);

    let reader = store.read_only().unwrap();
    assert_eq!(
        reader.requirement_status_between(0, 30_000, 100).unwrap(),
        [status_row(DAY, inputs.clone())]
    );
    assert_eq!(
        reader.maturity_daily_between(LEI, 0, 30_000).unwrap(),
        [maturity_row(DAY, inputs)]
    );
    let sets = params_sets(&store);
    assert_eq!(sets.len(), 1, "{sets:?}");
    assert_eq!(sets[0]["params_hash"], input_hash(&params(0.75)));
    assert_eq!(sets[0]["params_json"], params(0.75));
    assert_eq!(sets[0]["recorded_at_ns"], 2_000);
}

/// A set of parameters is kept once, under its hash, with the time it
/// was first used. The register version follows a change of the register.
#[test]
fn each_set_of_house_parameters_is_kept_once_under_its_hash() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();
    writer
        .sync_ict_register(&register(14_400.0), 1_000)
        .unwrap();

    let first = writer
        .record_score_inputs(&params(0.75), REGISTRY, 2_000)
        .unwrap();
    let again = writer
        .record_score_inputs(&params(0.75), REGISTRY, 3_000)
        .unwrap();
    writer.sync_ict_register(&register(7_200.0), 4_000).unwrap();
    let other = writer
        .record_score_inputs(&params(0.8), REGISTRY, 5_000)
        .unwrap();
    drop(writer);

    assert_eq!(first, again);
    assert_eq!(other, named(2, &params(0.8)));
    let sets = params_sets(&store);
    let kept: Vec<(&Value, &Value)> = sets
        .iter()
        .map(|set| (&set["params_json"], &set["recorded_at_ns"]))
        .collect();
    assert_eq!(
        kept,
        [
            (&Value::from(params(0.75)), &Value::from(2_000)),
            (&Value::from(params(0.8)), &Value::from(5_000)),
        ]
    );
    assert_eq!(register_versions(&store).len(), 2);
}

/// A lake whose register was written before the history kept versions
/// gets its first version when a day is stored, so the day names it.
#[test]
fn a_stored_day_records_the_register_it_used_when_no_version_names_it() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();
    writer
        .sync_ict_register(&register(14_400.0), 1_000)
        .unwrap();
    writer
        .execute("DELETE FROM ict_register_history", [])
        .unwrap();

    let inputs = writer
        .record_score_inputs(&params(0.75), REGISTRY, 2_000)
        .unwrap();
    drop(writer);

    assert_eq!(inputs.register_version, Some(1));
    let versions = register_versions(&store);
    assert_eq!(versions.len(), 1, "{versions:?}");
    assert_eq!(versions[0]["recorded_at_ns"], 2_000);
    assert!((rto_of(&versions[0]) - 14_400.0).abs() < f64::EPSILON);
}

/// Prune keeps every version and every set that a kept day names, the
/// newest of each, and what was first used at the cut or after it. It
/// removes the others.
#[test]
fn prune_never_removes_a_version_or_a_set_that_a_kept_day_names() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();
    let at = |day: i64| day * DAY_NS;
    let cut = DAY - 1;
    // Versions 1 to 5 and sets 0 to 4 are first used before the cut.
    let mut sets = Vec::new();
    for (n, rto) in [1_000.0, 2_000.0, 3_000.0, 4_000.0, 5_000.0]
        .into_iter()
        .enumerate()
    {
        let day = DAY - 20 + i64::try_from(n).unwrap();
        writer.sync_ict_register(&register(rto), at(day)).unwrap();
        let set = params(0.5 + f64::from(u8::try_from(n).unwrap()) / 10.0);
        writer.record_score_inputs(&set, REGISTRY, at(day)).unwrap();
        sets.push(set);
    }
    // Version 6 and a set are first used at the cut, version 7 and the
    // newest set after it. No day names them.
    writer
        .sync_ict_register(&register(6_000.0), at(cut))
        .unwrap();
    let at_cut = params(0.95);
    writer
        .record_score_inputs(&at_cut, REGISTRY, at(cut))
        .unwrap();
    writer
        .sync_ict_register(&register(7_000.0), at(DAY))
        .unwrap();
    let newest = params(0.99);
    writer
        .record_score_inputs(&newest, REGISTRY, at(DAY))
        .unwrap();
    // Version 1 and set 0 are named by a kept status row, version 2 and
    // set 1 by a kept maturity row, version 3 and set 2 only by the rows
    // of a day that the prune removes. Versions 4 and 5 and sets 3 and 4
    // are named by no day.
    writer
        .upsert_requirement_status(
            &[
                status_row(DAY, named(1, &sets[0])),
                status_row(DAY - 5, named(3, &sets[2])),
            ],
            at(DAY),
        )
        .unwrap();
    writer
        .upsert_maturity_daily(
            &[
                maturity_row(DAY, named(2, &sets[1])),
                maturity_row(DAY - 5, named(3, &sets[2])),
            ],
            at(DAY),
        )
        .unwrap();

    let deleted = writer.prune_score_snapshots(cut).unwrap();
    drop(writer);

    let versions: Vec<i64> = register_versions(&store)
        .iter()
        .map(|v| v["version"].as_i64().unwrap())
        .collect();
    assert_eq!(versions, [1, 2, 6, 7]);
    let kept: Vec<String> = params_sets(&store)
        .iter()
        .map(|set| set["params_json"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(kept, [sets[0].clone(), sets[1].clone(), at_cut, newest]);
    assert_eq!(
        deleted, 8,
        "two rows of one day, three versions and three sets"
    );
    let again = store.writer().unwrap().prune_score_snapshots(cut);
    assert_eq!(again.unwrap(), 0);
}

/// The register in force and the parameters last used stay, however old
/// and whether or not a day names them: the next version is numbered
/// after the newest.
#[test]
fn prune_keeps_the_newest_version_and_the_newest_set_however_old() {
    let (_d, store) = fixture();
    let writer = store.writer().unwrap();
    writer
        .sync_ict_register(&register(14_400.0), DAY_NS)
        .unwrap();
    writer
        .record_score_inputs(&params(0.75), REGISTRY, DAY_NS)
        .unwrap();

    assert_eq!(writer.prune_score_snapshots(DAY).unwrap(), 0);
    writer
        .sync_ict_register(&register(7_200.0), DAY * DAY_NS)
        .unwrap();
    drop(writer);

    let versions: Vec<i64> = register_versions(&store)
        .iter()
        .map(|v| v["version"].as_i64().unwrap())
        .collect();
    assert_eq!(versions, [1, 2]);
    assert_eq!(params_sets(&store).len(), 1);
}

#[test]
fn a_backup_and_the_portable_export_hold_the_history() {
    let (dir, store) = fixture();
    let writer: Writer = store.writer().unwrap();
    writer
        .sync_ict_register(&register(14_400.0), 1_000)
        .unwrap();
    writer
        .record_score_inputs(&params(0.75), REGISTRY, 2_000)
        .unwrap();
    drop(writer);

    let bundle = dir.path().join("backup");
    backup::create(store.path(), &bundle).unwrap();
    let restored = dir.path().join("restored.duckdb");
    backup::restore(&bundle, &restored).unwrap();
    let restored = Store::at(&restored);
    assert_eq!(register_versions(&restored), register_versions(&store));
    assert_eq!(params_sets(&restored), params_sets(&store));

    let cfg = LakeConfig::new(dir.path().join("lake"), 0);
    let report = export(&store.read_only().unwrap(), &cfg).unwrap();
    for table in ["ict_register_history", "house_params_history"] {
        let exported = report.tables.iter().find(|t| t.name == table);
        assert_eq!(
            exported.map(|t| t.rows),
            Some(1),
            "{table} is in the portable export"
        );
    }
}

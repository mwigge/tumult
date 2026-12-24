//! The two inputs of the graph commands, through the real binary: the fault
//! catalog that `chaosgraph coverage-gaps` and `topology recommend` read, and
//! the topology file that `topology import` reads.
//!
//! Every test has a home of its own, a plugin folder in a temp dir and a
//! lake in a temp dir. No test runs a plugin script: they only list and
//! plan.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;
use tumult_core::types::{
    Activity, ActivityType, Experiment, ExperimentStatus, Provider, RegulatoryMapping,
    RegulatoryRequirement,
};
use tumult_lake::AnalyticsStore;
use tumult_plugin::manifest::{ScriptAction, ScriptPluginManifest};

/// `tumult` with `args` in `dir`: a home of its own, the bundled script
/// plugins, and the plugin folders in `plugin_path`, when one is given,
/// which the tool policy of the home allows as they are now.
fn tumult(dir: &Path, plugin_path: Option<&Path>, args: &[&str]) -> Output {
    if let Some(path) = plugin_path {
        let folders = tumult_test_utils::plugin_folders_in(path);
        let folders: Vec<&Path> = folders.iter().map(PathBuf::as_path).collect();
        tumult_test_utils::allow_plugin_folders(dir, &folders);
    }
    let mut command = Command::new(env!("CARGO_BIN_EXE_tumult"));
    command
        .args(args)
        .current_dir(dir)
        .env("HOME", dir)
        .env("TUMULT_LAKE_PATH", dir.join("default-lake.duckdb"))
        .env_remove("TUMULT_PLUGIN_PATH")
        .env_remove("TUMULT_CRITICALITY_FILE")
        .env_remove("TUMULT_DAEMON_URL")
        .env_remove("RUST_LOG")
        .env_remove("TUMULT_LOG_FORMAT")
        .env_remove("OTEL_EXPORTER_OTLP_ENDPOINT");
    command.output().expect("run tumult")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// The stdout of a `tumult` command that must succeed.
fn ok(dir: &Path, plugin_path: Option<&Path>, args: &[&str]) -> String {
    let output = tumult(dir, plugin_path, args);
    assert!(
        output.status.success(),
        "tumult {args:?} exit {:?}\nstdout: {}\nstderr: {}",
        output.status.code(),
        stdout(&output),
        stderr(&output)
    );
    stdout(&output)
}

/// The stdout of a `tumult` command that must succeed, read as JSON.
fn json(dir: &Path, plugin_path: Option<&Path>, args: &[&str]) -> Value {
    let out = ok(dir, plugin_path, args);
    serde_json::from_str(&out).unwrap_or_else(|e| panic!("JSON of {args:?} ({e}): {out}"))
}

/// A script plugin `name` with the actions `actions`, in the folder
/// `catalog`. The scripts are never written: nothing here runs them.
fn plugin(catalog: &Path, name: &str, actions: &[&str]) {
    let manifest = ScriptPluginManifest {
        name: name.to_string(),
        version: "0.0.1".to_string(),
        description: "a plugin of the test".to_string(),
        actions: actions
            .iter()
            .map(|action| ScriptAction {
                name: (*action).to_string(),
                script: format!("actions/{action}.sh").into(),
                description: format!("{action} of the test"),
                arguments: Vec::new(),
                programs: Vec::new(),
                on_a_service: tumult_plugin::manifest::OnAService::default(),
                entry_names: None,
                docker_socket: false,
            })
            .collect(),
        probes: vec![],
    };
    let root = catalog.join(name);
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("plugin.toon"),
        toon_format::encode_default(&manifest).unwrap(),
    )
    .unwrap();
}

/// An empty lake at `dir/lake.duckdb`.
fn empty_lake(dir: &Path) -> PathBuf {
    let path = dir.join("lake.duckdb");
    drop(AnalyticsStore::open(&path).expect("a new lake"));
    path
}

fn text(path: &Path) -> &str {
    path.to_str().expect("a UTF-8 path")
}

// ── The fault catalog ─────────────────────────────────────────

#[test]
fn coverage_gaps_without_an_admin_plugin_list_the_native_and_bundled_faults_and_give_no_hint() {
    let dir = tempfile::tempdir().unwrap();
    let lake = empty_lake(dir.path());

    let gaps = ok(
        dir.path(),
        None,
        &["chaosgraph", "coverage-gaps", "--store", text(&lake)],
    );
    let recommend = ok(
        dir.path(),
        None,
        &["topology", "recommend", "--store", text(&lake)],
    );

    assert!(
        gaps.contains("gap:tumult-net::inject_latency"),
        "a native fault is in the catalog: {gaps}"
    );
    assert!(gaps.contains("gap:tumult-kubernetes::delete_pod"), "{gaps}");
    assert!(
        gaps.contains("gap:tumult-process::kill-process"),
        "a bundled fault is in the catalog: {gaps}"
    );
    for out in [&gaps, &recommend] {
        assert!(!out.contains("hint: "), "{out}");
    }
}

#[test]
fn coverage_gaps_with_script_plugins_give_no_hint() {
    let dir = tempfile::tempdir().unwrap();
    let catalog = dir.path().join("catalog");
    plugin(&catalog, "tumult-example", &["break-thing"]);
    let lake = empty_lake(dir.path());

    let gaps = ok(
        dir.path(),
        Some(&catalog),
        &["chaosgraph", "coverage-gaps", "--store", text(&lake)],
    );

    assert!(gaps.contains("gap:tumult-example::break-thing"), "{gaps}");
    assert!(!gaps.contains("hint: "), "{gaps}");
}

/// The `plugin::action` lines under `Actions:` in `tumult discover`, up to
/// the blank line before `Probes:`.
fn discovered_actions(listing: &str) -> BTreeSet<String> {
    listing
        .lines()
        .skip_while(|line| !line.starts_with("Actions: "))
        .skip(1)
        .take_while(|line| !line.trim().is_empty())
        .map(|line| line.trim().to_string())
        .filter(|line| line.contains("::"))
        .collect()
}

#[test]
fn the_gaps_of_an_empty_lake_are_every_action_that_discover_lists() {
    let dir = tempfile::tempdir().unwrap();
    let catalog = dir.path().join("catalog");
    plugin(&catalog, "tumult-example", &["break-thing", "mend-thing"]);
    let lake = empty_lake(dir.path());

    let listing = ok(dir.path(), Some(&catalog), &["discover"]);
    let gaps = json(
        dir.path(),
        Some(&catalog),
        &[
            "chaosgraph",
            "coverage-gaps",
            "--store",
            text(&lake),
            "--format",
            "json",
        ],
    );

    let discovered = discovered_actions(&listing);
    assert!(
        discovered.contains("tumult-example::mend-thing"),
        "{listing}"
    );
    let gapped: BTreeSet<String> = gaps["gaps"]
        .as_array()
        .expect("a gap list")
        .iter()
        .map(|gap| {
            format!(
                "{}::{}",
                gap["plugin"].as_str().unwrap(),
                gap["action"].as_str().unwrap()
            )
        })
        .collect();
    assert_eq!(gapped, discovered);
}

// ── Recommendations ───────────────────────────────────────────

/// The declared topology of the recommendation tests: `checkout` calls
/// `ledger`; `orders-postgres` says its kind in its name; `vault` is in the
/// data tier; `island` has nothing the graph could match.
const TOPOLOGY: &str = r#"[[service]]
name = "checkout"
depends_on = ["ledger"]

[[service]]
name = "ledger"

[[service]]
name = "orders-postgres"

[[service]]
name = "vault"
tier = "data"

[[service]]
name = "island"
"#;

/// A deviated run of a DORA-mapped drill that used
/// `tumult-containers::kill-container` on `ledger`.
fn store_a_drill_on_the_ledger(lake: &Path) {
    let store = AnalyticsStore::open(lake).expect("the lake");
    let drill = Experiment {
        title: "Ledger drill".into(),
        method: vec![Activity {
            name: "kill-ledger".into(),
            activity_type: ActivityType::Action,
            provider: Provider::Script {
                plugin: "tumult-containers".into(),
                function: "kill-container".into(),
                arguments: std::collections::HashMap::from([(
                    "host".into(),
                    Value::String("ledger".into()),
                )]),
                timeout_s: None,
            },
            ..Default::default()
        }],
        regulatory: Some(RegulatoryMapping {
            frameworks: vec!["DORA".into()],
            requirements: vec![RegulatoryRequirement {
                id: "Art. 25".into(),
                description: "Testing of ICT tools and systems".into(),
                evidence: "scenario-based fault injection".into(),
            }],
            tester: None,
            scenarios: Vec::new(),
        }),
        ..Default::default()
    };
    let mut journal =
        tumult_lake::duckdb_store::sample_journal("run-ledger-1", ExperimentStatus::Deviated);
    journal.experiment_title = "Ledger drill".into();
    store
        .ingest_journal_with_experiment(&journal, Some(&drill))
        .expect("a stored run");
}

/// A lake with [`TOPOLOGY`] imported through the CLI and one stored drill,
/// and a catalog folder with two script plugins.
fn recommendation_lake(dir: &Path) -> (PathBuf, PathBuf) {
    let catalog = dir.join("catalog");
    plugin(
        &catalog,
        "tumult-containers",
        &["kill-container", "pause-container"],
    );
    plugin(
        &catalog,
        "tumult-db-postgres",
        &["kill-connections", "backup"],
    );
    let lake = empty_lake(dir);
    store_a_drill_on_the_ledger(&lake);
    std::fs::write(dir.join("topology.toml"), TOPOLOGY).unwrap();
    ok(
        dir,
        Some(&catalog),
        &[
            "topology",
            "import",
            "topology.toml",
            "--store",
            text(&lake),
        ],
    );
    (lake, catalog)
}

/// Every recommendation of `report` on `service`.
fn picks_on<'a>(report: &'a Value, service: &str) -> Vec<&'a Value> {
    report["recommendations"]
        .as_array()
        .expect("a recommendation list")
        .iter()
        .filter(|rec| rec["service_id"] == service)
        .collect()
}

/// The one fault every recommendation on `service` names, and the reason
/// that says why it fits.
fn fault_and_fit(report: &Value, service: &str) -> (String, String) {
    let picks = picks_on(report, service);
    assert!(!picks.is_empty(), "no pick on {service}: {report:#}");
    let faults: BTreeSet<String> = picks
        .iter()
        .map(|rec| {
            format!(
                "{}::{}",
                rec["plugin"].as_str().unwrap(),
                rec["action"].as_str().unwrap()
            )
        })
        .collect();
    assert_eq!(faults.len(), 1, "one fault per service: {faults:?}");
    let fit = picks[0]["reasons"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .find(|reason| reason.starts_with("fits: "))
        .unwrap_or_else(|| panic!("a fits reason on {service}: {:#}", picks[0]))
        .to_string();
    (faults.into_iter().next().unwrap(), fit)
}

#[test]
fn a_recommendation_picks_a_fault_that_fits_its_service_and_says_why() {
    let dir = tempfile::tempdir().unwrap();
    let (lake, catalog) = recommendation_lake(dir.path());

    let report = json(
        dir.path(),
        Some(&catalog),
        &[
            "topology",
            "recommend",
            "--framework",
            "dora",
            "--limit",
            "500",
            "--store",
            text(&lake),
            "--format",
            "json",
        ],
    );

    // A run used tumult-containers on ledger: a fault of it that no run
    // used. The bundled plugin of that name runs, not the one of the test.
    let (fault, fit) = fault_and_fit(&report, "svc:ledger");
    assert_eq!(fault, "tumult-containers::stop-container");
    assert_eq!(
        fit,
        "fits: a stored run used tumult-containers on svc:ledger"
    );
    // The name says postgres, and so does the plugin: its first action.
    let (fault, fit) = fault_and_fit(&report, "svc:orders-postgres");
    assert_eq!(fault, "tumult-db-postgres::kill-connections");
    assert_eq!(
        fit,
        "fits: the name of svc:orders-postgres says postgres, and so does tumult-db-postgres"
    );
    // The first database plugin by name: the bundled tumult-db-mysql.
    let (fault, fit) = fault_and_fit(&report, "svc:vault");
    assert_eq!(fault, "tumult-db-mysql::kill-connections");
    assert_eq!(
        fit,
        "fits: svc:vault is in the data tier, and tumult-db-mysql is a database plugin"
    );
    // checkout calls ledger: a network fault on that call.
    let (fault, fit) = fault_and_fit(&report, "svc:checkout");
    assert!(fault.starts_with("tumult-net::"), "{fault}");
    assert_eq!(
        fit,
        "fits: svc:checkout has 1 depends_on link, and tumult-net is a network plugin"
    );
}

#[test]
fn a_service_that_nothing_fits_gets_no_pick_and_the_answer_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let (lake, catalog) = recommendation_lake(dir.path());
    let args = [
        "topology",
        "recommend",
        "--framework",
        "dora",
        "--limit",
        "500",
        "--store",
        text(&lake),
    ];

    let report = json(
        dir.path(),
        Some(&catalog),
        &[&args[..], &["--format", "json"][..]].concat(),
    );
    let printed = ok(dir.path(), Some(&catalog), &args);

    assert!(picks_on(&report, "svc:island").is_empty(), "{report:#}");
    assert_eq!(
        report["no_fit"],
        serde_json::json!([{
            "service_id": "svc:island",
            "reason": "no stored run used a plugin on it, its name and tier match no plugin, and it has no depends_on link",
        }])
    );
    assert!(
        printed.contains("\nno fault in the catalog fits 1 service:\n   - svc:island: no stored run used a plugin on it"),
        "{printed}"
    );
    assert!(!printed.contains(" on svc:island "), "{printed}");
}

// ── The topology file ─────────────────────────────────────────

const GOOD_TOPOLOGY: &str = r#"[[service]]
name = "checkout"
depends_on = ["ledger"]

[[service]]
name = "ledger"
tier = "data"
"#;

/// The services and the `depends_on` edges the map of `lake` shows.
fn declared(dir: &Path, lake: &Path) -> (Vec<String>, usize) {
    let map = json(
        dir,
        None,
        &[
            "topology",
            "map",
            "--no-recommend",
            "--format",
            "json",
            "--store",
            text(lake),
        ],
    );
    let services = map["map"]["services"]
        .as_array()
        .expect("a service list")
        .iter()
        .map(|s| format!("{} {}", s["id"].as_str().unwrap(), s["tier"]))
        .collect();
    let edges = map["map"]["depends_on"]
        .as_array()
        .expect("an edge list")
        .len();
    (services, edges)
}

#[test]
fn an_unknown_key_in_the_topology_file_is_an_error_that_names_the_key_its_line_and_the_keys_allowed(
) {
    let dir = tempfile::tempdir().unwrap();
    let lake = empty_lake(dir.path());
    std::fs::write(dir.path().join("good.toml"), GOOD_TOPOLOGY).unwrap();
    ok(
        dir.path(),
        None,
        &["topology", "import", "good.toml", "--store", text(&lake)],
    );
    let before = declared(dir.path(), &lake);
    let typo = "[[service]]\nname = \"checkout\"\ndepend_on = [\"ledger\"]\n\n[[service]]\nname = \"ledger\"\n";
    std::fs::write(dir.path().join("typo.toml"), typo).unwrap();

    let output = tumult(
        dir.path(),
        None,
        &["topology", "import", "typo.toml", "--store", text(&lake)],
    );

    assert_eq!(output.status.code(), Some(1), "stdout: {}", stdout(&output));
    let error = stderr(&output);
    assert!(error.contains("unknown field `depend_on`"), "{error}");
    assert!(error.contains("line 3"), "{error}");
    assert!(
        error.contains("expected one of `name`, `depends_on`, `owner`, `tier`"),
        "{error}"
    );
    assert_eq!(
        declared(dir.path(), &lake),
        before,
        "the import changed nothing"
    );
}

#[test]
fn a_misspelt_service_table_is_an_error_that_names_the_table_allowed() {
    let dir = tempfile::tempdir().unwrap();
    let lake = empty_lake(dir.path());
    let typo = "[[service]]\nname = \"checkout\"\n\n[[services]]\nname = \"lost\"\n";
    std::fs::write(dir.path().join("typo.toml"), typo).unwrap();

    let output = tumult(
        dir.path(),
        None,
        &["topology", "import", "typo.toml", "--store", text(&lake)],
    );

    assert_eq!(output.status.code(), Some(1), "stdout: {}", stdout(&output));
    let error = stderr(&output);
    assert!(error.contains("unknown field `services`"), "{error}");
    assert!(error.contains("line 4"), "{error}");
    assert!(error.contains("expected `service`"), "{error}");
}

/// The fenced `toml` blocks of `markdown` that declare a service.
fn topology_blocks(markdown: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut current: Option<String> = None;
    for line in markdown.lines() {
        match (&mut current, line.trim_start()) {
            (None, "```toml") => current = Some(String::new()),
            (Some(block), "```") => {
                if block.contains("[[service]]") {
                    blocks.push(block.clone());
                }
                current = None;
            }
            (Some(block), _) => {
                block.push_str(line);
                block.push('\n');
            }
            (None, _) => {}
        }
    }
    blocks
}

/// A guard: it passed before the topology file refused unknown keys too.
#[test]
fn every_shipped_topology_file_and_doc_example_still_imports() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files =
        vec![std::fs::read_to_string(repo.join("demo/topology/topology.toml")).unwrap()];
    for doc in [
        "docs/guides/chaosgraph.md",
        "docs/blog/24-topology-compliance-lineage.md",
    ] {
        let blocks = topology_blocks(&std::fs::read_to_string(repo.join(doc)).unwrap());
        assert!(!blocks.is_empty(), "{doc} declares a topology");
        files.extend(blocks);
    }
    let dir = tempfile::tempdir().unwrap();
    let lake = empty_lake(dir.path());

    for (n, file) in files.iter().enumerate() {
        let name = format!("shipped-{n}.toml");
        std::fs::write(dir.path().join(&name), file).unwrap();
        let output = tumult(
            dir.path(),
            None,
            &["topology", "import", &name, "--store", text(&lake)],
        );
        let error = stderr(&output);
        // A doc snippet may leave out a service it depends on; no file may
        // hold a key the import does not know.
        assert!(
            output.status.success() || error.contains("which is not declared"),
            "{file}\n{error}"
        );
        assert!(!error.contains("unknown field"), "{file}\n{error}");
    }
}

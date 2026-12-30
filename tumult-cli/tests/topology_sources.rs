//! `tumult topology import --source`, `list` and `remove` as the real
//! binary, over a lake in a temp dir: who declared what, and what stays
//! when one source goes.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{json, Value};

/// The file of the platform team.
const PLATFORM: &str = "[[service]]\nname = \"checkout\"\ndepends_on = [\"ledger\"]\n\
     owner = \"team-core\"\ntier = \"service\"\n\n\
     [[service]]\nname = \"ledger\"\ntier = \"data\"\n";

/// The file of the shop team, with another owner of `checkout`.
const SHOP: &str = "[[service]]\nname = \"checkout\"\ndepends_on = [\"ledger\"]\n\
     owner = \"team-shop\"\n\n[[service]]\nname = \"ledger\"\n";

/// `tumult` with `args` in `dir`, with a home and a lake of its own.
fn tumult(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_tumult"))
        .args(args)
        .current_dir(dir)
        .env("HOME", dir)
        .env("TUMULT_LAKE_PATH", lake(dir))
        .env_remove("TUMULT_DAEMON_URL")
        .env_remove("RUST_LOG")
        .env_remove("TUMULT_LOG_FORMAT")
        .env_remove("OTEL_EXPORTER_OTLP_ENDPOINT")
        .output()
        .expect("run tumult")
}

fn lake(dir: &Path) -> PathBuf {
    dir.join("lake.duckdb")
}

/// The stdout of a `tumult` command that must succeed.
fn ok(dir: &Path, args: &[&str]) -> String {
    let output = tumult(dir, args);
    assert!(
        output.status.success(),
        "tumult {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// The stderr of a `tumult` command that must fail.
fn refused(dir: &Path, args: &[&str]) -> String {
    let output = tumult(dir, args);
    assert!(!output.status.success(), "tumult {args:?} must fail");
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// A dir whose lake has the platform file as the source `file`, and the
/// shop file as `team-shop`.
fn two_sources() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("a temp dir");
    std::fs::write(dir.path().join("platform.toml"), PLATFORM).expect("a file");
    std::fs::write(dir.path().join("shop.toml"), SHOP).expect("a file");
    let first = ok(dir.path(), &["topology", "import", "platform.toml"]);
    assert_eq!(
        first,
        "imported 2 services, 1 dependencies from source file\n"
    );
    let second = ok(
        dir.path(),
        &["topology", "import", "shop.toml", "--source", "team-shop"],
    );
    assert_eq!(
        second,
        "imported 2 services, 1 dependencies from source team-shop\n"
    );
    dir
}

/// `text` with each time of an import as `<time>`.
fn without_times(text: &str) -> String {
    text.lines()
        .map(|line| match line.rsplit_once("  ") {
            Some((rest, last)) if last.starts_with("20") && last.ends_with('Z') => {
                format!("{rest}  <time>")
            }
            _ => line.to_string(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn list_shows_who_declared_what_and_where_the_sources_differ() {
    let dir = two_sources();

    let listed = ok(dir.path(), &["topology", "list"]);

    assert_eq!(
        without_times(&listed),
        "\
source     services  dependencies  imported
---------  --------  ------------  --------------------
file       2         1             <time>
team-shop  2         1             <time>

service   declared by  owner      tier
--------  -----------  ---------  -------
checkout  file         team-core  service
checkout  team-shop    team-shop  -
ledger    file         -          data
ledger    team-shop    -          -

The sources differ on checkout. The first one listed counts: file, then the others by name."
    );
    let json: Value =
        serde_json::from_str(&ok(dir.path(), &["topology", "list", "--format", "json"]))
            .expect("JSON");
    assert_eq!(json["services"][0]["service"], "checkout", "{json}");
    assert_eq!(json["services"][0]["sources_differ"], true, "{json}");
}

#[test]
fn a_service_stays_until_the_last_source_that_declares_it_goes() {
    let dir = two_sources();
    let map = || -> Value {
        let args = ["topology", "map", "--format", "json", "--no-recommend"];
        serde_json::from_str(&ok(dir.path(), &args)).expect("JSON")
    };

    let removed = ok(dir.path(), &["topology", "remove", "file"]);

    assert_eq!(removed, "removed source file: 2 services, 1 dependencies\n");
    let left = map();
    let checkout = &left["map"]["services"][0];
    assert_eq!(checkout["id"], "svc:checkout", "{left}");
    assert_eq!(checkout["owner"], "team-shop", "{left}");
    assert_eq!(checkout["tier"], Value::Null, "{left}");
    assert_eq!(checkout["declared_by"][0]["source"], "team-shop", "{left}");
    ok(dir.path(), &["topology", "remove", "team-shop"]);
    assert_eq!(map()["map"]["services"], json!([]));
    assert_eq!(
        ok(dir.path(), &["topology", "list"]),
        "no source declares a service yet: see `tumult topology import`\n"
    );
}

#[test]
fn a_source_that_is_not_there_and_a_name_that_is_none_are_refused() {
    let dir = two_sources();

    let nobody = refused(dir.path(), &["topology", "remove", "nobody"]);
    let bad = refused(
        dir.path(),
        &["topology", "import", "shop.toml", "--source", "Team Shop"],
    );

    assert!(
        nobody
            .contains("no source named nobody declares anything. The sources are: file, team-shop"),
        "{nobody}"
    );
    assert!(bad.contains("lower-case letters"), "{bad}");
    let none = tempfile::tempdir().expect("a temp dir");
    let missing = refused(none.path(), &["topology", "remove", "file"]);
    assert!(missing.contains("store not found"), "{missing}");
    assert!(!lake(none.path()).exists(), "a remove makes no lake");
}

#[test]
fn the_suggestion_of_a_source_names_that_source() {
    let dir = two_sources();

    let written = ok(
        dir.path(),
        &[
            "topology",
            "suggest",
            "--source",
            "team-shop",
            "--output",
            "next.toml",
        ],
    );

    assert!(
        written.contains("`tumult topology import next.toml --source team-shop`"),
        "{written}"
    );
    let file = std::fs::read_to_string(dir.path().join("next.toml")).expect("the file");
    assert!(file.contains("owner = \"team-shop\""), "{file}");
    assert!(!file.contains("team-core"), "{file}");
    let of_file = ok(
        dir.path(),
        &["topology", "suggest", "--output", "file.toml"],
    );
    assert!(
        of_file.contains("`tumult topology import file.toml`"),
        "{of_file}"
    );
}

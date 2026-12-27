//! `topology` subcommand: declared service topology and compliance lineage
//! over the analytics store, mirroring the MCP `tumult_topology_*` /
//! `tumult_compliance_lineage` / `tumult_recommend_injection` tools.
//!
//! `import` loads a reviewed topology TOML (services + `depends_on` edges)
//! into the store, in place of what the same source declared; `list` says
//! who declared what, and `remove` takes one source away; `map`, `lineage`, and `recommend` are read-only views
//! over the same store the MCP server exposes, so operator and agent always
//! see the same picture. `discover-k8s` drafts a *proposed* topology TOML
//! from a live cluster's Services — it never writes the store or graph;
//! its output is input to human review and then `import`. `suggest` drafts
//! a topology TOML from the calls between services: what one source declares
//! with each call that no source declares. It reads through the daemon, or a stopped lake,
//! and never writes either.

use std::path::Path;

use anyhow::{anyhow, bail, Result};
use chrono::{DateTime, SecondsFormat};
use tumult_graph::topology::{
    DeclaredBy, DeclaredService, DeclaredTopology, SourceSummary, TopologySource,
};

use super::chaosgraph::{emit, resolve_store};
use super::manual::Daemon;
use super::trend::table_lines;

/// Env var naming the daemon base URL.
const DAEMON_URL_ENV: &str = "TUMULT_DAEMON_URL";
/// The route of the daemon that answers `topology suggest`.
const SUGGEST_ROUTE: &str = "/api/topology/suggest";
/// What a suggestion beside the process that holds the lake can do instead.
const LAKE_IN_USE_WAYS_OUT: &str = "no topology was suggested: set TUMULT_DAEMON_URL to ask the \
     daemon that holds the lake (GET /api/topology/suggest), or stop that process first";

/// The window of calls `topology suggest` reads: the ranges the API takes.
#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum SuggestRange {
    #[value(name = "15m")]
    QuarterHour,
    #[value(name = "1h")]
    Hour,
    #[value(name = "6h")]
    SixHours,
    #[value(name = "24h")]
    Day,
    #[value(name = "7d")]
    Week,
    #[value(name = "14d")]
    TwoWeeks,
    #[value(name = "30d")]
    Month,
}

impl SuggestRange {
    /// The range as the daemon takes it and the file names it.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::QuarterHour => "15m",
            Self::Hour => "1h",
            Self::SixHours => "6h",
            Self::Day => "24h",
            Self::Week => "7d",
            Self::TwoWeeks => "14d",
            Self::Month => "30d",
        }
    }

    /// The length of the window in seconds.
    #[must_use]
    pub fn seconds(self) -> i64 {
        match self {
            Self::QuarterHour => 900,
            Self::Hour => 3_600,
            Self::SixHours => 21_600,
            Self::Day => 86_400,
            Self::Week => 604_800,
            Self::TwoWeeks => 1_209_600,
            Self::Month => 2_592_000,
        }
    }
}

/// `topology import`: parse and persist a declared topology TOML file,
/// replacing what `source` declared before (idempotent).
///
/// # Errors
///
/// Returns an error if the file cannot be read, the TOML is invalid, or the
/// store is missing or cannot be written.
pub fn cmd_topology_import(
    store: Option<&Path>,
    path: &Path,
    source: &TopologySource,
    json: bool,
) -> Result<()> {
    let store = resolve_store(store)?;
    let report = tumult_mcp::tools::topology_import(
        &store.to_string_lossy(),
        None,
        Some(&path.to_string_lossy()),
        Some(source.as_str()),
    )
    .map_err(|e| anyhow!(e.to_string()))?;
    emit(&report, json)
}

/// `topology remove`: take away what `source` declared.
///
/// # Errors
///
/// Returns an error if the source declares nothing, or the store is missing
/// or cannot be written.
pub fn cmd_topology_remove(store: Option<&Path>, source: &TopologySource) -> Result<()> {
    let store = resolve_store(store)?;
    let report = tumult_mcp::tools::topology_remove(&store.to_string_lossy(), source.as_str())
        .map_err(|e| anyhow!(e.to_string()))?;
    emit(&report, false)
}

/// `topology list`: who declared what, as text or JSON.
///
/// # Errors
///
/// Returns an error if the store is missing or cannot be read, or an
/// unsupported format is given.
pub fn cmd_topology_list(store: Option<&Path>, format: &str) -> Result<()> {
    let json = text_or_json(format)?;
    let store = resolve_store(store)?;
    let declared = tumult_mcp::tools::topology_sources(&store.to_string_lossy())
        .map_err(|e| anyhow!(e.to_string()))?;
    if json {
        crate::outln!("{}", serde_json::to_string_pretty(&declared)?);
        return Ok(());
    }
    crate::out!("{}", list_text(&declared));
    Ok(())
}

/// The sources, then a line for each source of each service, then the
/// services on which the sources differ.
fn list_text(declared: &DeclaredTopology) -> String {
    if declared.sources.is_empty() {
        return "no source declares a service yet: see `tumult topology import`\n".to_string();
    }
    let sources: Vec<Vec<String>> = declared.sources.iter().map(source_row).collect();
    let services: Vec<Vec<String>> = declared
        .services
        .iter()
        .flat_map(|service| {
            service
                .declared_by
                .iter()
                .map(|by| service_row(service, by))
        })
        .collect();
    let mut lines = table_lines(
        &["source", "services", "dependencies", "imported"],
        &sources,
    );
    lines.push(String::new());
    lines.extend(table_lines(
        &["service", "declared by", "owner", "tier"],
        &services,
    ));
    let differ: Vec<String> = declared
        .services
        .iter()
        .filter(|service| service.sources_differ)
        .map(|service| shown(&service.service))
        .collect();
    if !differ.is_empty() {
        lines.push(String::new());
        lines.push(format!(
            "The sources differ on {}. The first one listed counts: file, then the others by name.",
            differ.join(", ")
        ));
    }
    lines.join("\n") + "\n"
}

/// The row of one source.
fn source_row(source: &SourceSummary) -> Vec<String> {
    let imported = source.imported_at_ns.map_or_else(
        || "before 3.1.3".to_string(),
        |ns| DateTime::from_timestamp_nanos(ns).to_rfc3339_opts(SecondsFormat::Secs, true),
    );
    vec![
        source.source.clone(),
        source.services.to_string(),
        source.dependencies.to_string(),
        imported,
    ]
}

/// The row of one source of `service`.
fn service_row(service: &DeclaredService, by: &DeclaredBy) -> Vec<String> {
    let said = |text: &Option<String>| text.as_deref().map_or_else(|| "-".to_string(), shown);
    vec![
        shown(&service.service),
        by.source.clone(),
        said(&by.owner),
        said(&by.tier),
    ]
}

/// `text` for a terminal: a release up to 3.1.1 took a name with a hidden
/// character, which would act on the terminal here.
fn shown(text: &str) -> String {
    text.replace(tumult_graph::hidden::is_hidden, "\u{fffd}")
}

/// `topology discover-k8s`: list Services from the live cluster and render a
/// PROPOSED topology TOML for human review — to stdout or `--output`.
///
/// Never touches the store or the graph: Tumult topology is declared, not
/// guessed, so discovery only drafts the file a human reviews, fills
/// `depends_on` into (Kubernetes does not know dependencies), and then feeds
/// to `topology import`.
///
/// Not runnable in the docker demo — it needs reachable cluster credentials.
/// The discovery and rendering logic is unit-tested in `tumult-kubernetes`
/// against constructed objects and a fake apiserver instead.
///
/// # Errors
///
/// Returns an error if no kubernetes credentials are found, the cluster is
/// unreachable, or the `--output` file cannot be written.
pub async fn cmd_topology_discover_k8s(namespaces: &[String], output: Option<&Path>) -> Result<()> {
    let client = tumult_kubernetes::discovery::default_client()
        .await
        .map_err(|e| {
            anyhow!(
                "no kubernetes credentials found — this command needs a reachable cluster ({e})"
            )
        })?;
    let services = tumult_kubernetes::discovery::discover_services(client, namespaces)
        .await
        .map_err(|e| anyhow!("kubernetes service discovery failed: {e}"))?;
    let toml = tumult_kubernetes::discovery::proposed_topology_toml(&services);
    emit_proposed(&toml, services.len(), output)
}

/// Write the proposed TOML to `output`, or print it to stdout. Split from
/// [`cmd_topology_discover_k8s`] so the output path is testable without a
/// cluster.
fn emit_proposed(toml: &str, service_count: usize, output: Option<&Path>) -> Result<()> {
    match output {
        Some(path) => {
            std::fs::write(path, toml).map_err(|e| {
                anyhow!("cannot write proposed topology to {}: {e}", path.display())
            })?;
            crate::outln!(
                "proposed topology with {service_count} service(s) written to {} — review, fill in depends_on, then `tumult topology import`",
                path.display()
            );
        }
        None => crate::out!("{toml}"),
    }
    Ok(())
}

/// `topology suggest`: what `source` declares with each call between
/// services of `range` that no source declares, as a topology TOML for a
/// person to review before `topology import`, to stdout or `output`.
///
/// It asks the daemon at `daemon_url`, else at `TUMULT_DAEMON_URL`, with
/// the token of `TUMULT_DAEMON_TOKEN`. Without a daemon it reads the lake
/// at `store` read-only, which must be stopped: a lake that another
/// process holds is refused with the way through the daemon. A suggestion
/// is never evidence; nothing is written to the lake.
///
/// # Errors
///
/// Returns an error if the daemon refuses or cannot be reached, if the
/// lake is missing, held or cannot be read, or if `output` cannot be
/// written.
pub async fn cmd_topology_suggest(
    range: SuggestRange,
    source: &TopologySource,
    output: Option<&Path>,
    daemon_url: Option<&str>,
    store: Option<&Path>,
) -> Result<()> {
    let toml = match daemon_base(daemon_url, std::env::var(DAEMON_URL_ENV).ok()) {
        Some(base) => {
            let query = [
                ("range", range.as_str().to_string()),
                ("source", source.to_string()),
            ];
            Daemon::connect(Some(&base))?
                .get_text(SUGGEST_ROUTE, &query)
                .await?
        }
        None => suggest_from_lake(store, range, source)?,
    };
    emit_suggestion(&toml, source, output)
}

/// The daemon to ask: `flag`, else `env`, when either names one.
fn daemon_base(flag: Option<&str>, env: Option<String>) -> Option<String> {
    flag.map(str::to_owned)
        .or(env)
        .filter(|base| !base.trim().is_empty())
}

/// The suggestion of the stopped lake at `store`, read as the daemon
/// reads it, over every environment.
fn suggest_from_lake(
    store: Option<&Path>,
    range: SuggestRange,
    source: &TopologySource,
) -> Result<String> {
    let lake = resolve_store(store)?;
    if !lake.exists() {
        bail!("store not found: {}", lake.display());
    }
    refuse_a_lake_in_use(&lake)?;
    let reader = tumult_lake::Store::at(&lake)
        .read_only()
        .map_err(|e| match e {
            tumult_lake::StoreError::StoreLocked { .. } => {
                anyhow::Error::new(e).context(LAKE_IN_USE_WAYS_OUT)
            }
            other => anyhow!("cannot read the lake at {}: {other}", lake.display()),
        })?;
    let to_ns = tumult_lake::lake::now_ns();
    let from_ns = to_ns - range.seconds() * 1_000_000_000;
    reader
        .suggest_topology(source, range.as_str(), from_ns, to_ns, &[])
        .map_err(|e| {
            anyhow!(
                "cannot read the suggestion from the lake at {}: {e}",
                lake.display()
            )
        })
}

/// Fail when another process holds the writer lock of `lake`: most often
/// a running tumultd, which may hold changes the file does not show yet.
/// The lock is let go at once. A lock file that cannot be opened, as in a
/// folder this user may only read, tells nothing, and the read goes on.
fn refuse_a_lake_in_use(lake: &Path) -> Result<()> {
    match tumult_lake::LakeLock::acquire(lake) {
        Err(tumult_lake::LockError::InUse(in_use)) => {
            Err(anyhow::Error::new(in_use).context(LAKE_IN_USE_WAYS_OUT))
        }
        Ok(_) | Err(tumult_lake::LockError::Io { .. }) => Ok(()),
    }
}

/// Write the suggestion to `output` and say where, or print it as it is.
fn emit_suggestion(toml: &str, source: &TopologySource, output: Option<&Path>) -> Result<()> {
    let Some(path) = output else {
        crate::out!("{toml}");
        return Ok(());
    };
    std::fs::write(path, toml).map_err(|e| {
        anyhow!(
            "cannot write the suggested topology to {}: {e}",
            path.display()
        )
    })?;
    let mut import = format!("tumult topology import {}", path.display());
    if *source != TopologySource::default() {
        import = format!("{import} --source {source}");
    }
    crate::outln!(
        "suggested topology written to {}: review it, then run `{import}`",
        path.display(),
    );
    Ok(())
}

/// `topology map`: the compliance-aware service map as text, Mermaid, or
/// JSON, optionally scoped to a framework/control, with ranked injection
/// recommendations unless `--no-recommend`.
///
/// # Errors
///
/// Returns an error if the store is missing, cannot be read, or an unknown
/// framework/format is given.
pub fn cmd_topology_map(
    store: Option<&Path>,
    framework: Option<&str>,
    control: Option<&str>,
    format: &str,
    recommend: bool,
    limit: u32,
) -> Result<()> {
    let store = resolve_store(store)?;
    let report = tumult_mcp::tools::topology_map(
        &store.to_string_lossy(),
        framework,
        control,
        Some(format),
        Some(recommend),
        Some(limit),
    )
    .map_err(|e| anyhow!(e.to_string()))?;
    // For --format json the report text is only a summary note; print the
    // full view from the structured content instead.
    emit(&report, format == "json")
}

/// `topology lineage`: the (article × service) compliance lineage matrix,
/// optionally scoped by framework, control, and service.
///
/// # Errors
///
/// Returns an error if the store is missing, cannot be read, or an unknown
/// framework or unsupported format is given.
pub fn cmd_topology_lineage(
    store: Option<&Path>,
    framework: Option<&str>,
    control: Option<&str>,
    service: Option<&str>,
    format: &str,
) -> Result<()> {
    let json = text_or_json(format)?;
    let store = resolve_store(store)?;
    let report = tumult_mcp::tools::compliance_lineage(
        &store.to_string_lossy(),
        framework,
        control,
        service,
    )
    .map_err(|e| anyhow!(e.to_string()))?;
    emit(&report, json)
}

/// `topology recommend`: ranked, explained injection recommendations.
///
/// # Errors
///
/// Returns an error if the store is missing, cannot be read, or an unknown
/// framework or unsupported format is given.
pub fn cmd_topology_recommend(
    store: Option<&Path>,
    framework: Option<&str>,
    limit: u32,
    format: &str,
) -> Result<()> {
    let json = text_or_json(format)?;
    let store = resolve_store(store)?;
    let report =
        tumult_mcp::tools::recommend_injection(&store.to_string_lossy(), framework, Some(limit))
            .map_err(|e| anyhow!(e.to_string()))?;
    emit(&report, json)
}

/// `lineage` and `recommend` render only text or JSON — `map` is the sole
/// view with a Mermaid rendering, so reject anything else with a pointer.
fn text_or_json(format: &str) -> Result<bool> {
    match format {
        "text" => Ok(false),
        "json" => Ok(true),
        other => bail!("--format {other} is only supported by `topology map`; use text or json"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::output::testing::capture;

    const TOPOLOGY_TOML: &str = "[[service]]\nname = \"api\"\ndepends_on = [\"db\"]\n\n[[service]]\nname = \"db\"\ntier = \"data\"\n";

    fn seeded_store(dir: &Path) -> std::path::PathBuf {
        let db = dir.join("analytics.duckdb");
        drop(tumult_lake::AnalyticsStore::open(&db).unwrap());
        db
    }

    /// A store with [`TOPOLOGY_TOML`] imported, and what the import printed.
    fn imported_store(dir: &Path) -> (std::path::PathBuf, String) {
        let db = seeded_store(dir);
        let toml_path = dir.join("topology.toml");
        std::fs::write(&toml_path, TOPOLOGY_TOML).unwrap();
        let (result, printed) = capture(|| {
            cmd_topology_import(Some(&db), &toml_path, &TopologySource::default(), false)
        });
        result.unwrap();
        (db, printed.stdout)
    }

    #[test]
    fn import_reports_the_services_and_dependencies_it_stored() {
        let dir = tempfile::TempDir::new().unwrap();

        let (db, printed) = imported_store(dir.path());

        assert_eq!(
            printed,
            "imported 2 services, 1 dependencies from source file\n"
        );
        let graph =
            tumult_mcp::tools::chaosgraph_query(&db.to_string_lossy(), "service", None).unwrap();
        assert_eq!(graph.structured["count"], 2, "{:?}", graph.structured);
    }

    #[test]
    fn map_renders_the_imported_topology_in_each_format() {
        let dir = tempfile::TempDir::new().unwrap();
        let (db, _) = imported_store(dir.path());

        let (result, printed) =
            capture(|| cmd_topology_map(Some(&db), None, None, "text", true, 3));
        result.unwrap();
        let text = printed.stdout;
        // Both declared services, the tier of one, and the edge between them.
        assert_eq!(text.matches("[UNTESTED] svc:").count(), 2, "{text}");
        assert!(text.contains("[UNTESTED] svc:db (data)\n"), "{text}");
        assert!(text.contains("\n[UNTESTED] svc:api\n"), "{text}");
        assert!(text.contains("  <- api depends on this\n"), "{text}");
        assert!(
            text.contains("  compliance:DORA/Art.11 untested\n"),
            "{text}"
        );

        let (result, printed) =
            capture(|| cmd_topology_map(Some(&db), Some("dora"), None, "mermaid", false, 3));
        result.unwrap();
        let mermaid = printed.stdout;
        assert!(mermaid.contains("-->"), "{mermaid}");
        assert_ne!(mermaid, text);

        // JSON prints the full view, not the one-line note of the report.
        let (result, printed) =
            capture(|| cmd_topology_map(Some(&db), None, None, "json", true, 3));
        result.unwrap();
        let report: serde_json::Value = serde_json::from_str(&printed.stdout).unwrap();
        assert_eq!(report["format"], "json");
        assert_eq!(
            report["map"]["services"].as_array().map(Vec::len),
            Some(2),
            "{report}"
        );
        assert_eq!(
            report["map"]["depends_on"].as_array().map(Vec::len),
            Some(1),
            "{report}"
        );
    }

    #[test]
    fn lineage_and_recommend_print_json_or_text_as_asked() {
        let dir = tempfile::TempDir::new().unwrap();
        let (db, _) = imported_store(dir.path());

        let (result, printed) =
            capture(|| cmd_topology_lineage(Some(&db), Some("nis2"), None, None, "json"));
        result.unwrap();
        let report: serde_json::Value = serde_json::from_str(&printed.stdout).unwrap();
        let cells = report["cells"].as_array().expect("cells");
        assert!(!cells.is_empty(), "{report}");
        // Nothing has run against the declared services yet.
        assert_eq!(report["counts"]["untested"], cells.len(), "{report}");
        assert_eq!(report["counts"]["evidenced"], 0, "{report}");

        let (result, printed) =
            capture(|| cmd_topology_lineage(Some(&db), Some("nis2"), None, Some("db"), "text"));
        result.unwrap();
        let out = printed.stdout;
        assert!(out.starts_with("lineage: "), "{out}");
        assert!(out.contains(" on svc:db\n"), "{out}");
        assert!(!out.contains(" on svc:api\n"), "{out}");

        // The catalog holds the native faults and the bundled plugins: the
        // name of svc:db says db, and so does a bundled database plugin.
        let mut env = tumult_test_utils::EnvGuard::lock();
        env.set("HOME", dir.path().join("home"));
        let (result, printed) =
            capture(|| cmd_topology_recommend(Some(&db), Some("dora"), 3, "text"));
        result.unwrap();
        let out = printed.stdout;
        assert!(
            out.starts_with("3 recommendation(s)\n1. tumult-db-mysql::"),
            "{out}"
        );
        assert!(!out.contains("\nhint: "), "{out}");

        let (result, printed) =
            capture(|| cmd_topology_recommend(Some(&db), Some("dora"), 3, "json"));
        result.unwrap();
        let report: serde_json::Value = serde_json::from_str(&printed.stdout).unwrap();
        let recs = report["recommendations"].as_array().expect("a list");
        assert_eq!(recs.len(), 3, "{report}");
        assert!(
            recs.iter().all(|rec| rec["plugin"] == "tumult-db-mysql"),
            "{report}"
        );
        assert_eq!(report["no_fit"], serde_json::json!([]), "{report}");
        assert!(
            report.get("hint").is_none_or(serde_json::Value::is_null),
            "{report}"
        );
    }

    #[test]
    fn mermaid_is_rejected_outside_map_with_a_pointer() {
        let err = cmd_topology_lineage(None, None, None, None, "mermaid").unwrap_err();
        assert!(
            err.to_string().contains("only supported by `topology map`"),
            "{err}"
        );
        let err = cmd_topology_recommend(None, None, 3, "mermaid").unwrap_err();
        assert!(
            err.to_string().contains("only supported by `topology map`"),
            "{err}"
        );
    }

    #[test]
    fn import_missing_file_is_a_clean_error() {
        let dir = tempfile::TempDir::new().unwrap();
        let db = seeded_store(dir.path());
        let err = cmd_topology_import(
            Some(&db),
            Path::new("/nonexistent/topology.toml"),
            &TopologySource::default(),
            false,
        )
        .unwrap_err();
        assert!(
            err.to_string().contains("cannot read topology file"),
            "{err}"
        );
    }

    #[test]
    fn emit_proposed_writes_output_file_verbatim() {
        let dir = tempfile::TempDir::new().unwrap();
        let out = dir.path().join("proposed-topology.toml");
        let toml = "# proposed by tumult topology discover-k8s — REVIEW before import\n\n[[service]]\nname = \"api\"\ndepends_on = []\n";

        emit_proposed(toml, 1, Some(&out)).unwrap();
        assert_eq!(std::fs::read_to_string(&out).unwrap(), toml);
    }

    #[test]
    fn emit_proposed_unwritable_output_is_a_clean_error() {
        let err = emit_proposed(
            "# x\n",
            0,
            Some(Path::new("/nonexistent/dir/topology.toml")),
        )
        .unwrap_err();
        assert!(
            err.to_string().contains("cannot write proposed topology"),
            "{err}"
        );
    }

    #[test]
    fn missing_store_is_a_clean_error() {
        let missing = Path::new("/nonexistent/tumult-topology.duckdb");
        let err = cmd_topology_map(Some(missing), None, None, "text", true, 3).unwrap_err();
        assert!(err.to_string().contains("store not found"), "{err}");
    }
}

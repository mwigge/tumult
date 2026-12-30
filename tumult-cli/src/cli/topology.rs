//! `topology` subcommand: format enum and action arguments.

use std::path::PathBuf;

use tumult_cli::commands::SuggestRange;
use tumult_graph::topology::{TopologySource, DEFAULT_SOURCE};

/// Rendering for `topology` command output.
///
/// One enum for the whole `topology` family so every view accepts the same
/// format tokens. Only `map` renders Mermaid; `lineage` and `recommend`
/// reject it at dispatch time with a pointer to `map`.
#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TopologyFormat {
    /// Readable text rendering (default)
    Text,
    /// Mermaid `graph TD` diagram (`topology map` only)
    Mermaid,
    /// The structured result as pretty JSON
    Json,
}

impl TopologyFormat {
    /// The format token the shared tool implementation expects.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Mermaid => "mermaid",
            Self::Json => "json",
        }
    }
}

#[derive(clap::Subcommand, Debug)]
pub(crate) enum TopologyAction {
    /// Import a declared topology TOML (services + `depends_on`) into the store
    ///
    /// It replaces what its source declared before. What other sources
    /// declare stays.
    Import {
        /// Path to the topology TOML file (e.g. ~/.tumult/topology.toml)
        path: PathBuf,
        /// Who declares it, such as `team-shop`
        #[arg(long, default_value = DEFAULT_SOURCE)]
        source: TopologySource,
        /// Analytics store path (default: ~/.tumult/lake.duckdb, override with
        /// `TUMULT_LAKE_PATH`)
        #[arg(long)]
        store: Option<PathBuf>,
    },
    /// Show who declared what: each source, and the sources of each service
    List {
        /// Output format (text or json; Mermaid is `topology map` only)
        #[arg(long, value_enum, default_value_t = TopologyFormat::Text)]
        format: TopologyFormat,
        /// Analytics store path (default: ~/.tumult/lake.duckdb, override with
        /// `TUMULT_LAKE_PATH`)
        #[arg(long)]
        store: Option<PathBuf>,
    },
    /// Take away what one source declared
    ///
    /// A service that another source declares stays, and so does one that a
    /// run links to.
    Remove {
        /// The source, as `topology list` names it
        source: TopologySource,
        /// Analytics store path (default: ~/.tumult/lake.duckdb, override with
        /// `TUMULT_LAKE_PATH`)
        #[arg(long)]
        store: Option<PathBuf>,
    },
    /// Propose a topology TOML from a live cluster's Services, for human
    /// review before `topology import` (never writes the store or graph)
    #[command(name = "discover-k8s")]
    DiscoverK8s {
        /// Namespace to scan; repeatable (default: all namespaces except
        /// kube-system — pass `--namespace kube-system` to include it)
        #[arg(long = "namespace")]
        namespace: Vec<String>,
        /// Write the proposed TOML to this file instead of stdout
        #[arg(long)]
        output: Option<PathBuf>,
    },
    /// Propose a topology TOML from the calls between services, for human
    /// review before `topology import` (never writes the store)
    ///
    /// The file is what one source declares, kept as it is, plus each call
    /// between services that no source declares, as a `depends_on` entry
    /// with a comment that counts the calls. A suggestion is never
    /// evidence: an edge is declared only once a person imports the file.
    /// It asks the daemon at `--daemon-url` or `TUMULT_DAEMON_URL`. With no
    /// daemon it reads a stopped lake read-only, and refuses a lake that a
    /// running tumultd holds.
    Suggest {
        /// Window of calls to read, as the API takes it
        #[arg(long, value_enum, default_value_t = SuggestRange::Week)]
        range: SuggestRange,
        /// The source the file is for
        #[arg(long, default_value = DEFAULT_SOURCE)]
        source: TopologySource,
        /// Write the proposed TOML to this file instead of stdout
        #[arg(long)]
        output: Option<PathBuf>,
        /// Daemon base URL (default: `TUMULT_DAEMON_URL`)
        #[arg(long)]
        daemon_url: Option<String>,
        /// Analytics store path, read when no daemon is set (default:
        /// ~/.tumult/lake.duckdb, override with `TUMULT_LAKE_PATH`)
        #[arg(long)]
        store: Option<PathBuf>,
    },
    /// Render the compliance-aware service map (text, Mermaid, or JSON)
    Map {
        /// Scope to one framework (dora, nis2, pci-dss, …)
        #[arg(long)]
        framework: Option<String>,
        /// Scope to one control id (e.g. `Art.25`)
        #[arg(long)]
        control: Option<String>,
        /// Output format
        #[arg(long, value_enum, default_value_t = TopologyFormat::Text)]
        format: TopologyFormat,
        /// Skip injection recommendations
        #[arg(long)]
        no_recommend: bool,
        /// Maximum number of recommendations
        #[arg(long, default_value_t = 3)]
        limit: u32,
        /// Analytics store path (default: ~/.tumult/lake.duckdb, override with
        /// `TUMULT_LAKE_PATH`)
        #[arg(long)]
        store: Option<PathBuf>,
    },
    /// Show the (article × service) compliance lineage matrix
    Lineage {
        /// Scope to one framework (dora, nis2, pci-dss, …)
        #[arg(long)]
        framework: Option<String>,
        /// Scope to one control id (e.g. `Art.25`)
        #[arg(long)]
        control: Option<String>,
        /// Filter to one service (bare name or `svc:` id)
        #[arg(long)]
        service: Option<String>,
        /// Output format (text or json; Mermaid is `topology map` only)
        #[arg(long, value_enum, default_value_t = TopologyFormat::Text)]
        format: TopologyFormat,
        /// Analytics store path (default: ~/.tumult/lake.duckdb, override with
        /// `TUMULT_LAKE_PATH`)
        #[arg(long)]
        store: Option<PathBuf>,
    },
    /// Rank the next most valuable fault injections, with reasons
    Recommend {
        /// Scope to one framework (dora, nis2, pci-dss, …)
        #[arg(long)]
        framework: Option<String>,
        /// Maximum number of recommendations
        #[arg(long, default_value_t = 3)]
        limit: u32,
        /// Output format (text or json; Mermaid is `topology map` only)
        #[arg(long, value_enum, default_value_t = TopologyFormat::Text)]
        format: TopologyFormat,
        /// Analytics store path (default: ~/.tumult/lake.duckdb, override with
        /// `TUMULT_LAKE_PATH`)
        #[arg(long)]
        store: Option<PathBuf>,
    },
}

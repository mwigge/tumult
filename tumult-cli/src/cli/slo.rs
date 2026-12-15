//! `slo` subcommand: check an SLO against the events of a run, propose
//! SLIs from the telemetry the daemon holds, or export and import `OpenSLO`.

use std::path::PathBuf;

use tumult_cli::commands::SuggestRange;

#[derive(clap::Subcommand, Debug)]
pub(crate) enum SloAction {
    /// Judge the target of an SLO on the probe samples of one run, with the
    /// test advice of those events; opens no lake and needs no daemon.
    /// Exits 1 when the run misses the target and 4 when it has no sample
    /// to judge
    Check {
        /// Path to the SLO file, such as slo.yaml
        slo: PathBuf,
        /// The journal of the run
        #[arg(long)]
        journal: PathBuf,
        /// A probe whose samples are read (may be repeated); without it,
        /// the probes the objectives of the run that name the SLO measure,
        /// else the probes the operations of the SLO name, else every probe
        #[arg(long = "probe")]
        probes: Vec<String>,
        /// Print the check as one JSON object, with the test advice
        #[arg(long)]
        json: bool,
    },
    /// Propose SLIs for each service from the telemetry the daemon holds,
    /// each as an SLO for a person to review (stores nothing)
    ///
    /// It reads the entry spans of each service, or its request histogram,
    /// leaves out health checks, and proposes an availability SLI and a
    /// latency SLI for the busiest operations, with a target the service
    /// meets today. It asks the daemon at `--daemon-url` or
    /// `TUMULT_DAEMON_URL` (`GET /api/slo/suggest`).
    Suggest {
        /// Only this service, by its `service.name`
        #[arg(long)]
        service: Option<String>,
        /// Window of telemetry to read
        #[arg(long, value_enum, default_value_t = SuggestRange::Week)]
        range: SuggestRange,
        /// Print the answer of the daemon as JSON
        #[arg(long)]
        json: bool,
        /// Daemon base URL (default: `TUMULT_DAEMON_URL`)
        #[arg(long)]
        daemon_url: Option<String>,
    },
    // `OpenSLO` is the name of a file format rendered verbatim in `--help`;
    // backticks would leak into the help text.
    #[allow(clippy::doc_markdown)]
    /// Write an SLO file as an OpenSLO v1 document; opens no lake and needs
    /// no daemon
    Export {
        /// Path to the SLO file, such as slo.yaml
        slo: PathBuf,
        /// Write OpenSLO v1, the format of the export
        #[arg(long, required = true)]
        openslo: bool,
        /// Write the document to this file instead of stdout
        #[arg(long)]
        out: Option<PathBuf>,
    },
    #[allow(clippy::doc_markdown)]
    /// Read an OpenSLO v1 document as an SLO file; opens no lake and needs
    /// no daemon. A part Tumult does not read is refused, by name
    Import {
        /// Path to the OpenSLO file
        file: PathBuf,
        /// Read OpenSLO v1, the format of the import
        #[arg(long, required = true)]
        openslo: bool,
        /// Write the SLO file to this file instead of stdout
        #[arg(long)]
        out: Option<PathBuf>,
    },
}

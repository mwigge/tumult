//! `gameday` subcommand arguments.

use std::path::PathBuf;

use super::{ComplianceFramework, LoadToolArg};

// GameDay is a product name rendered verbatim in `--help`; backticks would
// leak into the help text, so silence the doc-markdown lint for this enum.
#[allow(clippy::doc_markdown)]
#[derive(clap::Subcommand, Debug)]
pub(crate) enum GameDayAction {
    /// Create a `.gameday.toon` file from experiment paths
    Create {
        /// Name for the GameDay
        name: String,
        /// Experiment `.toon` files (comma-separated)
        #[arg(long, value_delimiter = ',')]
        experiments: Vec<PathBuf>,
        /// Load tool to run during the GameDay
        #[arg(long, value_enum)]
        load: Option<LoadToolArg>,
        /// Path to load test script (k6 `.js`), or the URL to hit for oha
        #[arg(long)]
        load_script: Option<PathBuf>,
        /// Number of virtual users
        #[arg(long)]
        load_vus: Option<u32>,
        /// Compliance framework to map
        #[arg(long)]
        framework: Option<ComplianceFramework>,
    },
    /// Run all experiments in a GameDay under shared load
    Run {
        /// Path to `.gameday.toon` file
        gameday: PathBuf,
        /// Overwrite the journal file if it already exists
        #[arg(long)]
        force: bool,
        /// Store no run of the GameDay, in the lake or in the daemon
        #[arg(long)]
        no_ingest: bool,
        /// An SLO file whose SLO an objective of an experiment names by
        /// its id; the journal of each run says what it cost the SLO (may
        /// be repeated)
        #[arg(long = "slo", value_name = "FILE", action = clap::ArgAction::Append)]
        slos: Vec<PathBuf>,
    },
    /// Show aggregate analysis of a completed GameDay
    Analyze {
        /// The `.gameday.toon` file (its journal is read from the same folder),
        /// or its `.gameday.journal.toon`
        gameday: PathBuf,
    },
}

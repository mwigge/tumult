//! `dora` subcommand: the DORA exports.

use std::path::PathBuf;

use super::roi::RoiExportArgs;

#[derive(clap::Subcommand, Debug)]
pub(crate) enum DoraAction {
    /// Write a DORA export: the catalogue, the OSCAL catalog or a profile,
    /// the OSCAL results of a legal entity, or the register of information
    Export {
        #[command(subcommand)]
        export: DoraExport,
    },
}

#[derive(clap::Subcommand, Debug)]
pub(crate) enum DoraExport {
    /// Write the DORA catalogue of Tumult as Tumult JSON; opens no lake
    Catalog {
        /// Write the file here instead of to stdout
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Write the DORA catalogue as an OSCAL 1.2.1 catalog, or one of its
    /// profiles; opens no lake
    Oscal {
        /// Write this profile of the catalog instead of the catalog
        #[arg(long, value_enum)]
        profile: Option<OscalProfileArg>,
        /// Write the file here instead of to stdout
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Ask the daemon for the DORA view of a legal entity as OSCAL
    /// assessment results (`GET /api/dora/export/results`)
    Results {
        /// The legal entity, by its LEI (default: the first one registered)
        #[arg(long)]
        lei: Option<String>,
        /// Score under this entity profile instead of the registered one
        #[arg(long)]
        profile: Option<String>,
        /// Only the evidence of this environment
        #[arg(long)]
        env: Option<String>,
        /// Only the evidence of this calendar year (UTC), such as 2025
        #[arg(long)]
        year: Option<String>,
        /// Daemon base URL (default: `TUMULT_DAEMON_URL`)
        #[arg(long)]
        daemon_url: Option<String>,
        /// Write the file here instead of to stdout
        #[arg(long)]
        out: Option<PathBuf>,
    },
    // `B_06.01` is the name of an EBA template rendered verbatim in
    // `--help`; backticks would leak into the help text.
    #[allow(clippy::doc_markdown)]
    /// Write the functions of an org file as template B_06.01 of the
    /// register of information; the same command as `tumult roi export`
    Roi(RoiExportArgs),
}

/// A profile of the OSCAL catalog.
#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OscalProfileArg {
    /// The rows of weight 3 or more of the full framework
    Core,
    /// Every row of the full framework with no flags set
    Full,
}

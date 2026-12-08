//! `roi` subcommand: the register of information of an org file.

use std::path::PathBuf;

#[derive(clap::Subcommand, Debug)]
pub(crate) enum RoiAction {
    // `B_06.01` is the name of an EBA template rendered verbatim in
    // `--help`; backticks would leak into the help text.
    #[allow(clippy::doc_markdown)]
    /// Write the functions of an org file as template B_06.01 of the DORA
    /// register of information, a CSV file in the EBA format; opens no lake
    Export(RoiExportArgs),
    // `B_06.01` and the others are names of EBA templates rendered
    // verbatim in `--help`.
    #[allow(clippy::doc_markdown)]
    /// Import the register of information an entity files into the lake of
    /// the daemon: an EBA report package as a zip or as its folder, or one
    /// table file (b_06.01.csv, b_05.01.csv, b_02.02.csv or b_07.01.csv).
    /// Prints the rows of each template, the warnings, whether the file was
    /// imported before, and which import is the register in force
    Import {
        /// The zip, the folder or the table file
        path: PathBuf,
        /// The LEI of the legal entity, for a table file; a package names
        /// its own and must match it
        #[arg(long)]
        lei: Option<String>,
        /// Print the answer of the daemon as JSON
        #[arg(long)]
        json: bool,
        /// Daemon base URL (default: `TUMULT_DAEMON_URL`)
        #[arg(long)]
        daemon_url: Option<String>,
    },
    /// Remove an import of the register of information from the lake of
    /// the daemon, with each of its rows. Prints which import is the
    /// register in force after it
    Remove {
        /// The id of the import, as `roi import` printed it
        import_id: String,
        /// Print the answer of the daemon as JSON
        #[arg(long)]
        json: bool,
        /// Daemon base URL (default: `TUMULT_DAEMON_URL`)
        #[arg(long)]
        daemon_url: Option<String>,
    },
    /// Print how the daemon sets the register of information in force of
    /// each legal entity against the external peers its functions reach:
    /// each peer with its provider, as your own, or not in the register
    /// with the id of its risk
    Reconcile {
        /// Only this legal entity, by its LEI
        #[arg(long)]
        lei: Option<String>,
        /// Print the answer of the daemon as JSON
        #[arg(long)]
        json: bool,
        /// Daemon base URL (default: `TUMULT_DAEMON_URL`)
        #[arg(long)]
        daemon_url: Option<String>,
    },
}

// The arguments of `roi export`, and of `dora export roi`, which is the
// same command. A doc comment here would become the help of both.
#[derive(clap::Args, Debug)]
pub(crate) struct RoiExportArgs {
    /// Path to the org file, such as org.yaml
    pub(crate) file: PathBuf,
    /// Only the functions of this legal entity, by its LEI
    #[arg(long)]
    pub(crate) lei: Option<String>,
    /// Write the file here instead of to stdout
    #[arg(long)]
    pub(crate) out: Option<PathBuf>,
}

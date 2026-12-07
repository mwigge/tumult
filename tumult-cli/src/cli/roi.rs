//! `roi` subcommand: the register of information of an org file.

use std::path::PathBuf;

#[derive(clap::Subcommand, Debug)]
pub(crate) enum RoiAction {
    // `B_06.01` is the name of an EBA template rendered verbatim in
    // `--help`; backticks would leak into the help text.
    #[allow(clippy::doc_markdown)]
    /// Write the functions of an org file as template B_06.01 of the DORA
    /// register of information, a CSV file in the EBA format; opens no lake
    Export {
        /// Path to the org file, such as org.yaml
        file: PathBuf,
        /// Only the functions of this legal entity, by its LEI
        #[arg(long)]
        lei: Option<String>,
        /// Write the file here instead of to stdout
        #[arg(long)]
        out: Option<PathBuf>,
    },
}

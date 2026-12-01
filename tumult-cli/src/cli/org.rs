//! `org` subcommand: check an org file before the daemon reads it.

use std::path::PathBuf;

#[derive(clap::Subcommand, Debug)]
pub(crate) enum OrgAction {
    /// Check an org file with the parsers of the daemon and print how many
    /// units, assignments and functions it declares; opens no lake
    Check {
        /// Path to the org file, such as org.yaml
        file: PathBuf,
    },
}

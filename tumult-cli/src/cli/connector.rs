//! `connector` subcommand: the tools Tumult connects to.

use std::path::PathBuf;

#[derive(clap::Subcommand, Debug)]
pub(crate) enum ConnectorAction {
    /// List the tools of the connectors file
    ///
    /// Shows the name, the kind, the address, the environment, what Tumult
    /// reads and whether it may write back. It sends nothing.
    List {
        #[command(flatten)]
        file: ConnectorsFile,
    },
    /// Reach a tool, sign in, and say what the key may read
    ///
    /// It asks a small question for each thing the connector reads, and
    /// changes nothing in the tool. It ends with an error when the tool can
    /// not be used as the file says.
    Check {
        /// The name of the connector in the file
        name: String,
        #[command(flatten)]
        file: ConnectorsFile,
    },
}

/// Where the connectors file is.
#[derive(clap::Args, Debug)]
pub(crate) struct ConnectorsFile {
    /// The connectors file; by default the one `TUMULT_CONNECTORS_FILE`
    /// names, else ~/.tumult/connectors.toml
    #[arg(long = "file", value_name = "FILE")]
    pub(crate) path: Option<PathBuf>,
}

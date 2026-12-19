//! `tools` subcommand arguments.

use std::path::PathBuf;

// Each variant is a subcommand that the admin reads as `allow-...`.
#[allow(clippy::enum_variant_names)]
#[derive(clap::Subcommand, Debug)]
pub(crate) enum ToolsAction {
    /// Allow one exact process step of an experiment in the tool policy
    ///
    /// Writes an `allow_steps` entry with the program, the arguments and the
    /// environment of the step, as the run fills them in. Run it as the
    /// admin who owns the policy file.
    AllowStep {
        /// Path to experiment .toon file
        experiment: PathBuf,
        /// The name of the step (an activity, a guard or a control)
        activity: String,
        /// The value the run gives a template variable: KEY=VALUE (may be repeated)
        #[arg(long = "var", value_name = "KEY=VALUE", action = clap::ArgAction::Append)]
        vars: Vec<String>,
        /// Why the step is allowed; the entry keeps it
        #[arg(long)]
        reason: Option<String>,
        /// The policy file to write; by default the one the CLI reads, else
        /// ~/.tumult/tools.toon
        #[arg(long)]
        policy: Option<PathBuf>,
        /// Keep in the policy file, in clear, these values the step takes
        /// from the environment or from --var: each named as its placeholder,
        /// `config.<key>` for a configuration value of type env, or the name of
        /// a var (comma-separated, may be repeated)
        #[arg(
            long,
            value_name = "KEY",
            value_delimiter = ',',
            num_args = 1,
            action = clap::ArgAction::Append
        )]
        store_values_in_clear: Vec<String>,
    },
    /// Allow the script plugin in a folder in the tool policy
    ///
    /// Writes an `allow_plugins` entry with the folder and the digest of
    /// its tree. A run takes the plugin only from that folder and only
    /// while its tree has that digest. Run it as the admin who owns the
    /// policy file.
    AllowPlugin {
        /// The folder of the plugin, which holds its plugin.toon
        folder: PathBuf,
        /// Why the plugin is allowed; the entry keeps it
        #[arg(long)]
        reason: Option<String>,
        /// The policy file to write; by default the one the CLI reads, else
        /// ~/.tumult/tools.toon
        #[arg(long)]
        policy: Option<PathBuf>,
    },
    /// List a folder of load scripts in the tool policy
    ///
    /// Adds the folder to `load_scripts`. A run on a service starts a load
    /// script only from a folder of that list, or a bundled one. Run it as
    /// the admin who owns the policy file.
    AllowLoadFolder {
        /// The folder of the load scripts
        folder: PathBuf,
        /// The policy file to write; by default the one the CLI reads, else
        /// ~/.tumult/tools.toon
        #[arg(long)]
        policy: Option<PathBuf>,
    },
}

//! `tools` subcommand arguments.

use std::path::PathBuf;

// Each command of `tumult tools` allows one thing: the names say which.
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
    /// Let the runs of a service read one variable of its host
    ///
    /// Writes the exact name under `env_names`. A run of the daemon or of
    /// MCP may then fill a configuration value or a secret of type env from
    /// it, as the value of a step argument or of a step env entry. A
    /// variable of a service of Tumult is never read. Run it as the admin
    /// who owns the policy file.
    AllowEnv {
        /// The exact name of the variable
        name: String,
        /// The policy file to write; by default the one the CLI reads, else
        /// ~/.tumult/tools.toon
        #[arg(long)]
        policy: Option<PathBuf>,
    },
    /// Let the runs of a service read the secret files in one folder
    ///
    /// Writes the folder under `secret_sources`. A run of the daemon or of
    /// MCP may then read a secret of type file whose real path is a regular
    /// file in that folder, owned by root or the user of the service, that
    /// no other user may write, of at most 64 KiB. Run it as the admin who
    /// owns the policy file.
    AllowSecretFolder {
        /// The folder of the secret files
        folder: PathBuf,
        /// The policy file to write; by default the one the CLI reads, else
        /// ~/.tumult/tools.toon
        #[arg(long)]
        policy: Option<PathBuf>,
    },
    /// Pass one variable of the environment of Tumult to every step
    ///
    /// Writes the exact name under `step_env`. A step starts with a small
    /// environment; it gets this variable too, with the value Tumult has.
    /// PATH, a variable of the loader and a variable of a service of Tumult
    /// are never passed. Run it as the admin who owns the policy file.
    AllowStepEnv {
        /// The exact name of the variable
        name: String,
        /// The policy file to write; by default the one the CLI reads, else
        /// ~/.tumult/tools.toon
        #[arg(long)]
        policy: Option<PathBuf>,
    },
}

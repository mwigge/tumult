//! `tools` subcommand arguments.

use std::path::PathBuf;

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
        /// config.<key> for a configuration value of type env, or the name of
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
    /// Allow HTTP steps to reach one host in the tool policy
    ///
    /// Writes an `http_hosts` entry: a step that carries a secret or a
    /// configuration value of type env may call the host, and any step may
    /// reach it at a loopback, link-local or metadata address. Run it as the
    /// admin who owns the policy file.
    AllowHost {
        /// The host: a name, `*.` and a suffix, an IPv4 address or an IPv6
        /// address in brackets, each with `:port` or without (every port)
        host: String,
        /// The policy file to write; by default the one the CLI reads, else
        /// ~/.tumult/tools.toon
        #[arg(long)]
        policy: Option<PathBuf>,
    },
}

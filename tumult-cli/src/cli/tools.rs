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
    /// Allow HTTP steps to reach one host in the tool policy
    ///
    /// Writes an `http_hosts` entry. On the daemon and MCP every HTTP step
    /// needs its host there; on the CLI a step that carries a secret or a
    /// configuration value of type env does. An exact host may be reached
    /// at any address; a name under a wildcard may not reach a loopback or
    /// metadata address. Run it as the admin who owns the policy file.
    AllowHost {
        /// The host: a name, `*.` and a suffix of two labels or more, an
        /// IPv4 address or an IPv6 address in brackets, each with `:port`
        /// or without (every port)
        host: String,
        /// The policy file to write; by default the one the CLI reads, else
        /// ~/.tumult/tools.toon
        #[arg(long)]
        policy: Option<PathBuf>,
    },
    /// Say whether the tool policy lists a host for HTTP steps
    ///
    /// Reads the policy the CLI reads, or the file `--policy` names, and
    /// writes nothing. It ends with an error, which names the command that
    /// adds the host, when an HTTP step that carries a secret may not call
    /// the host.
    CheckHost {
        /// The host, with `:port` or without, as `allow-host` takes it
        host: String,
        /// The policy file to check, such as the file of a daemon (default:
        /// the file the CLI reads)
        #[arg(long)]
        policy: Option<PathBuf>,
        /// Judge with the rules of the CLI or of a service (the daemon or
        /// MCP), which takes fewer forms of a host
        #[arg(long, value_enum, default_value_t = SeatArg::Cli)]
        seat: SeatArg,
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
    /// Let a run on a service start one function its manifest marks
    ///
    /// Adds `plugin/function` to `service_functions`. A bundled function
    /// that drops data on purpose or loads the host that runs it, such as
    /// `tumult-db-redis/flush-all`, starts on a service only when that list
    /// names it. An entry of `tumult-db-postgres/drop-database` or
    /// `restore` names the one database it allows, with --for. A function
    /// that reaches every address when a step leaves out its target needs
    /// --for every-address for such a step. The CLI starts it with no
    /// entry. Run it as the admin who owns the policy file.
    AllowFunction {
        /// The function, as plugin/function
        function: String,
        /// The value the entry allows: the database of a function that
        /// drops or restores one, or every-address
        #[arg(long = "for")]
        value: Option<String>,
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
    /// Let a step of a service name one target in the tool policy
    ///
    /// Writes a `targets` entry. On the daemon and MCP an argument of a
    /// step that names a host, an address or a container must match an
    /// entry. Run it as the admin who owns the policy file.
    AllowTarget {
        /// The target: a name or an address with `:port` or without (every
        /// port), an IPv6 address in brackets with a port, a range such as
        /// `10.0.0.0/8`, or the start of container names and `*`
        target: String,
        /// The policy file to write; by default the one the CLI reads, else
        /// ~/.tumult/tools.toon
        #[arg(long)]
        policy: Option<PathBuf>,
    },
    /// Let a step of a service call one function of tumult-cloud
    ///
    /// Writes a `cloud` entry. On the daemon and MCP a step of tumult-cloud
    /// runs with the cloud account of the service, and only a listed
    /// function runs. Run it as the admin who owns the policy file.
    AllowCloud {
        /// The function as `<provider>/<function>`, such as
        /// `aws/ec2_stop_instance`; a function that destroys needs a `!` at
        /// the end
        function: String,
        /// The policy file to write; by default the one the CLI reads, else
        /// ~/.tumult/tools.toon
        #[arg(long)]
        policy: Option<PathBuf>,
    },
    /// Install the packages that hold the programs one tool needs
    ///
    /// Shows the packages and the exact command, asks, and starts the
    /// package manager of the system: apt, apk, dnf, pacman or brew. It
    /// installs only what is missing, from the sources the system already
    /// trusts. It needs root (brew: the user who owns Homebrew), never
    /// starts sudo and never asks for a password.
    Install {
        /// A bundled plugin such as `tumult-stress`, one of its functions
        /// such as `tumult-stress/cpu-stress`, `k6` or `oha`
        tool: String,
        /// Do not ask before the package manager starts
        #[arg(long)]
        yes: bool,
        /// Show the packages and the command, and install nothing
        #[arg(long)]
        dry_run: bool,
    },
}

/// Who runs the steps a policy is judged for.
#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SeatArg {
    /// The CLI, as the user who starts it.
    Cli,
    /// A service: the daemon or the MCP server.
    Service,
}

impl From<SeatArg> for tumult_core::tool_policy::Seat {
    fn from(seat: SeatArg) -> Self {
        match seat {
            SeatArg::Cli => Self::Cli,
            SeatArg::Service => Self::Service,
        }
    }
}

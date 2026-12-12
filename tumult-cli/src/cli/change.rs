//! `change` subcommand arguments.

#[derive(clap::Subcommand, Debug)]
pub(crate) enum ChangeAction {
    /// Record a change of a service, such as a new version deployed
    Record {
        /// The service.name that changed
        #[arg(long)]
        service: String,
        /// The service.version it runs since the change
        #[arg(long)]
        service_version: String,
        /// The service.version it ran before
        #[arg(long)]
        previous_version: Option<String>,
        /// The environment it changed in
        #[arg(long)]
        env: Option<String>,
        /// When it went live: a date (YYYY-MM-DD, UTC) or an RFC 3339 time
        /// (default: now)
        #[arg(long)]
        at: Option<String>,
        /// Who or what records it
        #[arg(long, value_parser = ["ci", "deploy", "manual", "webhook"], default_value = "manual")]
        source: String,
        /// A commit, a pull request or a ticket
        #[arg(long)]
        reference: Option<String>,
        /// Declare the change substantive or not (default: the house rule
        /// decides)
        #[arg(long)]
        substantive: Option<bool>,
        /// Who records it, while the daemon runs without auth
        #[arg(long)]
        by: Option<String>,
        /// Print the stored change as JSON
        #[arg(long)]
        json: bool,
    },
    /// List the recorded changes, newest first
    List {
        /// Only changes of this service.name
        #[arg(long)]
        service: Option<String>,
        /// Only changes in this environment
        #[arg(long)]
        env: Option<String>,
        /// Only changes on or after this date (YYYY-MM-DD, UTC) or RFC 3339
        /// time
        #[arg(long)]
        from: Option<String>,
        /// Only changes up to this time; a date counts its whole day
        #[arg(long)]
        to: Option<String>,
        /// The most changes to list (daemon default 100, at most 1000)
        #[arg(long)]
        limit: Option<u32>,
        /// Print the daemon's JSON answer
        #[arg(long)]
        json: bool,
    },
}

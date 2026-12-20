//! `rollback` subcommand arguments.

#[derive(clap::Subcommand, Debug)]
pub(crate) enum RollbackAction {
    /// Run the stored rollback of a run whose rollback is pending once more, after
    /// fixing what kept it from running (an admin of the daemon only)
    Retry {
        /// The id of the run
        run_id: String,
        /// Print the JSON answer of the daemon
        #[arg(long)]
        json: bool,
    },
}

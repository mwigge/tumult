//! `rollback` subcommand arguments.

#[derive(clap::Subcommand, Debug)]
pub(crate) enum RollbackAction {
    /// Run the stored rollback of a run whose rollback is pending once more, after
    /// fixing what kept it from running (an admin of the daemon only)
    Retry {
        /// The id of the run
        run_id: String,
        /// End the run as it is when its rollback can still not run to its
        /// end: the run then says who closed it and what may still be active
        #[arg(long)]
        close: bool,
        /// Print the JSON answer of the daemon
        #[arg(long)]
        json: bool,
    },
}

//! `slo` subcommand: propose SLIs from the telemetry the daemon holds.

use tumult_cli::commands::SuggestRange;

#[derive(clap::Subcommand, Debug)]
pub(crate) enum SloAction {
    /// Propose SLIs for each service from the telemetry the daemon holds,
    /// each as an SLO for a person to review (stores nothing)
    ///
    /// It reads the entry spans of each service, or its request histogram,
    /// leaves out health checks, and proposes an availability SLI and a
    /// latency SLI for the busiest operations, with a target the service
    /// meets today. It asks the daemon at `--daemon-url` or
    /// `TUMULT_DAEMON_URL` (`GET /api/slo/suggest`).
    Suggest {
        /// Only this service, by its `service.name`
        #[arg(long)]
        service: Option<String>,
        /// Window of telemetry to read
        #[arg(long, value_enum, default_value_t = SuggestRange::Week)]
        range: SuggestRange,
        /// Print the answer of the daemon as JSON
        #[arg(long)]
        json: bool,
        /// Daemon base URL (default: `TUMULT_DAEMON_URL`)
        #[arg(long)]
        daemon_url: Option<String>,
    },
}

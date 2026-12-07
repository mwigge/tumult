//! `slo` subcommand: check an SLO against the events of a run.

use std::path::PathBuf;

#[derive(clap::Subcommand, Debug)]
pub(crate) enum SloAction {
    /// Judge the target of an SLO on the probe samples of one run; opens no
    /// lake and needs no daemon. Exits 1 when the run misses the target and
    /// 4 when it has no sample to judge
    Check {
        /// Path to the SLO file, such as slo.yaml
        slo: PathBuf,
        /// The journal of the run
        #[arg(long)]
        journal: PathBuf,
        /// A probe whose samples are read (may be repeated); without it,
        /// the probes the operations of the SLO name, or every probe
        #[arg(long = "probe")]
        probes: Vec<String>,
    },
}

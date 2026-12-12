//! `incident` subcommand arguments.

use std::path::PathBuf;

/// The format of a file of incident reports.
#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IncidentFileFormat {
    /// A file of tumult.incidents/v1
    #[value(name = "tumult")]
    Tumult,
    /// A report to Finansinspektionen (Sweden), DORA schema version 2
    #[value(name = "fi-se-v2")]
    FiSeV2,
    /// A DICTIR report to the CSSF (Luxembourg), version 1.0.0
    #[value(name = "cssf-dictir-v1")]
    CssfDictirV1,
}

impl IncidentFileFormat {
    /// The name of the format in the API.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Tumult => "tumult",
            Self::FiSeV2 => "fi-se-v2",
            Self::CssfDictirV1 => "cssf-dictir-v1",
        }
    }
}

#[derive(clap::Subcommand, Debug)]
pub(crate) enum IncidentAction {
    /// Import a file of incident reports into the lake of the daemon: a
    /// file of tumult.incidents/v1, or a report the entity sent to its
    /// authority. Prints per incident whether it was created, updated or
    /// a duplicate
    Import {
        /// The file
        file: PathBuf,
        /// The format of the file
        #[arg(long, value_enum)]
        format: IncidentFileFormat,
        /// The LEI of the affected entity, for a report to an authority.
        /// Give it once for each entity of a report that names several:
        /// the report is imported for each
        #[arg(long)]
        lei: Vec<String>,
        /// When the report was sent (RFC 3339), for a report to an
        /// authority; it takes the place of the day or the time the report
        /// gives
        #[arg(long)]
        submitted_at: Option<String>,
        /// The reference of the incident (field 2.1), for a CSSF report of
        /// only later sections
        #[arg(long)]
        reference: Option<String>,
        /// Link each incident of the file to a function, service, workload
        /// or test, as function=cif-0001 or test=db-failover; a test is
        /// named by the title of its experiment; may be given more than
        /// once
        #[arg(long, value_name = "KIND=TARGET")]
        link: Vec<String>,
        /// Print the JSON the daemon answered
        #[arg(long)]
        json: bool,
    },
    /// Link a kept incident to a function, service, workload or test.
    /// Warns when no run or manual record names a linked test yet
    Link {
        /// The LEI of the legal entity
        lei: String,
        /// The reference of the incident (field 2.1)
        reference: String,
        /// The link, as function=cif-0001, or test= and the title of the
        /// experiment
        #[arg(value_name = "KIND=TARGET")]
        link: String,
        /// Print the JSON the daemon answered
        #[arg(long)]
        json: bool,
    },
    /// Remove a link of a kept incident
    Unlink {
        /// The LEI of the legal entity
        lei: String,
        /// The reference of the incident (field 2.1)
        reference: String,
        /// The link, as it was added
        #[arg(value_name = "KIND=TARGET")]
        link: String,
        /// Print the JSON the daemon answered
        #[arg(long)]
        json: bool,
    },
    /// List the incidents of a legal entity, each as its newest reports
    /// give it
    List {
        /// The LEI of the legal entity (default: the first of the register)
        #[arg(long)]
        lei: Option<String>,
        /// Print the JSON the daemon answered
        #[arg(long)]
        json: bool,
    },
    /// Show one incident with each report of it. The text is for the
    /// operator role and up
    Show {
        /// The LEI of the legal entity
        lei: String,
        /// The reference of the incident (field 2.1)
        reference: String,
        /// Print the JSON the daemon answered
        #[arg(long)]
        json: bool,
    },
}

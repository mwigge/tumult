//! The experiment generator: which tool functions fit a target, which of
//! them to suggest and why, and a draft experiment for each suggestion. A
//! service whose telemetry shows a busy minute gets a load too (`load`).
//!
//! An alert of another tool is one more reason for a fault (`alerts`). A cause
//! of an incident that a person confirmed leads to a test too (`causes`).
//!
//! No model takes part. The same targets, catalog and lake give the same
//! candidates and the same drafts, byte for byte.

mod alerts;
mod causes;
mod draft;
mod fit;
mod generate;
mod knowledge;
mod load;
mod ownership;
mod refusal;
mod registered;
mod rules;
mod secret;
mod summary;
mod target;

pub use alerts::{
    AlertSuggestion, AlertSuggestions, Alerted, FromAlerts, IncidentNamed, NoTest, PutAway,
    Symptom, SymptomTest,
};
pub use causes::{Causes, Proposal, TestOfCause, TestState};
pub use draft::{SetArgument, Step, FAULT_TIMEOUT_S, PROBE_TIMEOUT_S};
pub use fit::{
    ArgumentSource, Ending, FitEntry, FitTable, FunctionKind, MaySet, NeverOffered, Property,
    TableError, TargetClass, UndoValue,
};
pub use generate::{
    draft_of, from_alerts, generate, Candidate, Generated, NotDrafted, NotOffered, Proves, TierOf,
    DEFAULT_LIMIT, MAX_LIMIT, NOT_OFFERED_MAX,
};
pub use knowledge::{FaultRun, Knowledge, Loaded, Peak, SloOn};
pub use refusal::Refusal;
pub use registered::{
    registered_targets, suggest, target_of_definition, Lake, Readers, Registered,
};
pub use rules::{
    Fired, ALERTED_WITHOUT_TEST, DEPENDENCY_WITHOUT_FALLBACK, FINDING_WITHOUT_RETEST, NEVER_TESTED,
    PEAK_WITHOUT_LOAD_TEST, RULES, SLO_WITHOUT_EXPERIMENT, TESTED_LONG_AGO,
};
pub use summary::Summary;
pub use target::{Known, Target};

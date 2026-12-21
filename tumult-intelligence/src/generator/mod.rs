//! The experiment generator: which tool functions fit a target, which of
//! them to suggest and why, and a draft experiment for each suggestion.
//!
//! No model takes part. The same targets, catalog and lake give the same
//! candidates and the same drafts, byte for byte.

mod fit;
mod target;

pub use fit::{
    ArgumentSource, FitEntry, FitTable, FunctionKind, NeverOffered, Property, TableError,
    TargetClass,
};
pub use target::{Known, Target};

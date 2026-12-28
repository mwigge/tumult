//! The one way of Tumult out to the tools a team already uses, such as
//! `SigNoz`.
//!
//! An operator writes each tool in one file ([`Connectors`]). A tool is a
//! [`Source`]: it is checked, read, and written to when the file says so.
//! Every request goes through one guarded client:
//!
//! - It reaches only the host in the file, and never a metadata address.
//! - It follows no redirect and uses no proxy.
//! - It bounds the time and the size of an answer.
//! - It reads the key from its file at each request. The key is in no error
//!   and in no answer that it returns.
//!
//! What a tool answers is data of others. Nothing here shows it but
//! [`OutsideText`], which is short and has no character a reader can not
//! see.

mod client;
mod dynatrace;
mod file;
mod grafana;
mod incident_io;
mod incident_tool;
mod key;
mod otlp;
mod outside;
mod pagerduty;
mod people;
mod problem;
mod signoz;
mod source;

pub use client::Limits;
pub use file::{
    home_file, named_file, Connector, Connectors, FileError, Kind, WriteBack, CONNECTORS_VARIABLE,
};
pub use outside::{OutsidePage, OutsideText};
pub use problem::{Certificate, Problem};
pub use source::{
    open, open_with, Access, Answer, Checked, EveryIncident, Facts, Feed, HourOfSeries,
    IncidentState, Numbers, OpenAlert, PostMortem, RunMark, SeenCall, SeenIncident, SeenService,
    Source, Window,
};

#[cfg(all(test, unix))]
mod tests;

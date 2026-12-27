//! Shared test helpers for the tumult workspace.
//!
//! This crate is a **test-only** utility used exclusively as a
//! `[dev-dependency]`. One definition per helper; see
//! `CONTRIBUTING.md` for the rules the helpers support.
//!
//! | Helper | Feature | Purpose |
//! |---|---|---|
//! | [`EnvGuard`] | always | change environment variables under a process-wide lock, restored on drop |
//! | [`assert_kept`] | always | compare a text with the file kept in the repository; `TUMULT_BLESS=1` keeps the new text |
//! | [`HttpStub`], [`Reply`] | always | an HTTP server on `127.0.0.1` and a port of the system, that keeps each request it got |
//! | [`StandIn`] | always | a stand-in for a tool of another vendor, that a test teaches good and bad answers |
//! | [`fake_bin`], [`write_executable`] | always, Unix | an executable file that can be spawned at once, without the "Text file busy" race |
//! | [`PackageSystem`] | always, Unix | a system with a stand-in package manager, so no test starts a real one |
//! | [`take_interrupts`] | always, Unix | a stand-in script can trap `SIGINT`, also when the tests run as a background job |
//! | [`cpu_time_of`] | always, Unix | bound what some code costs, whatever else the machine does |
//! | [`in_a_mount_space`], [`bind`] | always, Linux | a test that mounts something, in a user and mount space of its own |
//! | [`until`] | always | wait for a file or the end of a process, with one generous limit |
//! | [`unused_addr`] | always | a loopback address for a program that must be told its port |
//! | [`RefusingPort`] | always | a port of `127.0.0.1` that refuses each connection while it is held |
//! | [`end_reads_of`] | always, Unix | end every read of a named pipe, also where one end reaches one reader only |
//! | [`capture_spans`], [`capture_spans_async`] | `otel` | the spans a piece of code finished, isolated per test |
//! | [`MetricCapture`] | `otel` | a private meter provider whose counters, gauges and histograms can be read back |
//! | [`action`], [`background_action`], [`minimal_experiment`] | `builders` (default) | experiment fixtures for runner tests |
//! | [`write_tool_policy`], [`tool_policy_allowing`], [`tool_policy_for`], [`tool_policy_for_folder`], [`allow_steps_named_by`], [`allow_steps_in_folder`] | `builders` (default) | a real tool policy file with an exact entry for each `process` step |
//! | [`recorded::load`] | `recorded` | the telemetry and journals of real runs, put into a store the way the daemon does |
//! | [`TestCa`] | `tls` | a private CA and a server certificate it signed, made in the test |
//! | [`sql_corpus::assert_corpus`], [`sql_statements!`](crate::sql_statements!), [`sql_fragment!`](crate::sql_fragment!) | `sql-corpus` | every SQL statement of a crate, prepared on a fresh lake and kept in a file for the linter |
//!
//! `builders` depends on `tumult-core`. Crates below `tumult-core` in the
//! dependency graph take this crate with `default-features = false`.

#[cfg(feature = "builders")]
mod builders;
#[cfg(unix)]
mod cpu;
mod door;
mod env;
#[cfg(unix)]
mod exec;
mod golden;
mod http_stub;
#[cfg(unix)]
mod interrupt;
mod leak;
mod loopback;
#[cfg(target_os = "linux")]
mod mount_space;
#[cfg(feature = "otel")]
mod otel;
#[cfg(unix)]
mod package_system;
#[cfg(unix)]
mod pipe;
#[cfg(feature = "recorded")]
pub mod recorded;
#[cfg(feature = "sql-corpus")]
pub mod sql_corpus;
mod stand_in;
#[cfg(feature = "tls")]
mod tls;
#[cfg(feature = "builders")]
mod tool_policy;
mod until;

#[cfg(feature = "builders")]
pub use builders::{action, background_action, minimal_experiment};
#[cfg(unix)]
pub use cpu::cpu_time_of;
pub use door::Door;
pub use env::EnvGuard;
#[cfg(unix)]
pub use exec::{fake_bin, write_executable};
pub use golden::{assert_kept, BLESS};
pub use http_stub::{HttpStub, Reply};
#[cfg(unix)]
pub use interrupt::take_interrupts;
pub use leak::{overlap_guesses, overlap_guesses_as_config, parts_beyond};
pub use loopback::{unused_addr, RefusingPort};
#[cfg(target_os = "linux")]
pub use mount_space::{bind, in_a_mount_space};
#[cfg(feature = "otel")]
pub use otel::{
    attribute, capture_spans, capture_spans_async, install_recording_tracer, span_attribute,
    HistogramPoint, MetricCapture, MetricPoint,
};
#[cfg(unix)]
pub use package_system::PackageSystem;
#[cfg(unix)]
pub use pipe::end_reads_of;
pub use stand_in::StandIn;
#[cfg(feature = "tls")]
pub use tls::{TestCa, TestCaFiles};
#[cfg(feature = "builders")]
pub use tool_policy::{
    allow_plugin_folders, allow_steps_in_folder, allow_steps_named_by, plugin_folders_in,
    providers_of, tool_policy_allowing, tool_policy_allowing_plugins, tool_policy_expiring,
    tool_policy_for, tool_policy_for_folder, tool_policy_listing, write_remote_policy,
    write_tool_policy, UNLISTED,
};
pub use until::until;

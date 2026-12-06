//! `tumult-tui` — a keyboard-driven, tabbed analytics TUI over the embedded
//! `DuckDB` analytics store.
//!
//! The store is always opened **read-only** ([`tumult_lake::AnalyticsStore::open_read_only`]),
//! so the TUI coexists with a running MCP server or a concurrent `tumult run`
//! ingest without contending for the exclusive write lock. In live mode it
//! re-takes a fresh read-only snapshot every refresh interval, so
//! newly-completed experiments appear in near-real time.
//!
//! The public entry point is [`run`], wired into the CLI as `tumult tui`.
//!
//! # Layout
//!
//! * [`model`] — typed rows mapped from stringly-typed query results.
//! * [`logic`] — pure, unit-tested sort/filter/format/trend/micro-bar helpers.
//! * [`data`] — read-only store access returning typed rows.
//! * [`app`] — the tab/selection/filter/live state machine and key handling.
//! * [`ui`] — ratatui rendering (a projection over `app` + `logic`).

// A terminal UI does a great deal of `usize`/`u64`/`f64` layout and ratio
// arithmetic where the lossy-cast pedantic lints add noise without catching
// real bugs; the values are all small, bounded row/column counts and durations.
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::module_name_repetitions,
    clippy::struct_excessive_bools,
    clippy::too_many_lines,
    clippy::must_use_candidate
)]

use std::path::PathBuf;
use std::time::Duration;

use crossterm::event::{self, Event, KeyEventKind};

pub mod app;
pub mod data;
pub mod error;
pub mod logic;
pub mod model;
pub mod theme;
pub mod ui;

pub use error::TuiError;

use app::App;

/// How long to block for input before checking whether a live refresh is due.
const POLL_INTERVAL: Duration = Duration::from_millis(250);

/// Launch the analytics TUI.
///
/// `store_path` overrides the default `~/.tumult/analytics.duckdb`; `refresh_secs`
/// is the live-mode poll interval (clamped to at least 1 second).
///
/// # Errors
///
/// Returns an error if the store does not exist, cannot be opened read-only,
/// or the terminal cannot be driven.
pub fn run(store_path: Option<PathBuf>, refresh_secs: u64) -> Result<(), TuiError> {
    let path = match store_path {
        Some(path) => path,
        None => tumult_lake::AnalyticsStore::default_path().map_err(TuiError::DefaultStorePath)?,
    };
    if !path.exists() {
        return Err(TuiError::StoreMissing(path));
    }

    let mut app = App::new(path, refresh_secs)?;

    // `ratatui::try_init` enters the alternate screen, enables raw mode, and
    // installs a panic hook that restores the terminal before unwinding. A
    // terminal it cannot open is an error, not a panic, and what it set up
    // so far is undone.
    let mut terminal = match ratatui::try_init() {
        Ok(terminal) => terminal,
        Err(error) => {
            ratatui::restore();
            return Err(error.into());
        }
    };
    let result = event_loop(&mut terminal, &mut app);
    ratatui::restore();
    result
}

/// The draw/input/refresh loop. Returns `Ok(())` on a clean quit.
fn event_loop(terminal: &mut ratatui::DefaultTerminal, app: &mut App) -> Result<(), TuiError> {
    loop {
        terminal.draw(|f| ui::render(app, f))?;

        if event::poll(POLL_INTERVAL)? {
            if let Event::Key(key) = event::read()? {
                // Ignore key-release/repeat events on platforms that report them.
                if key.kind == KeyEventKind::Press && app.on_key(key) {
                    return Ok(());
                }
            }
        }
        app.tick();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_store_is_named_before_the_terminal_is_touched() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("nosuch.duckdb");

        let refused = run(Some(missing.clone()), 1).unwrap_err();

        assert!(
            matches!(&refused, TuiError::StoreMissing(at) if at == &missing),
            "{refused}"
        );
    }
}

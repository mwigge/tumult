//! The folder of Tumult in the home of the user, and the lake in it: one
//! place the store, the daemon and the tool policy find them, so each
//! finds them the same way, with or without a `HOME` variable.

use std::path::PathBuf;

/// The folder `.tumult` in the home folder of the user, as the system
/// gives the home: from `HOME`, else from the user database. `None` when
/// neither gives one.
#[must_use]
pub fn default_folder() -> Option<PathBuf> {
    dirs_next::home_dir().map(|home| home.join(".tumult"))
}

/// The lake when no setting names one: `lake.duckdb` in
/// [`default_folder`].
#[must_use]
pub fn default_lake_path() -> Option<PathBuf> {
    default_folder().map(|folder| folder.join("lake.duckdb"))
}

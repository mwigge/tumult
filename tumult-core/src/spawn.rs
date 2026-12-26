//! One spawn of a child process at a time.
//!
//! The lock lives in `tumult-spawn`, so the crates that do not depend on
//! this one take the same lock. See [`alone`].

#[cfg(unix)]
pub use tumult_spawn::open_folder;
pub use tumult_spawn::{alone, environment, folder, proc};

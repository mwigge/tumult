//! A file of the user that cannot be read, in words that say what to do.

use std::io::{Error, ErrorKind};
use std::path::Path;

/// Why the file `path` cannot be read. `next` says what to do when it is
/// not there.
pub(crate) fn cannot_read(path: &Path, error: &Error, next: &str) -> String {
    let path = path.display();
    match error.kind() {
        ErrorKind::NotFound => format!("there is no file '{path}'. {next}"),
        ErrorKind::IsADirectory => {
            format!("'{path}' is a folder. Give the name of one file in it")
        }
        ErrorKind::PermissionDenied => format!(
            "you may not read '{path}'. Ask its owner for the right to read it, or run the \
             command as its owner"
        ),
        ErrorKind::InvalidData => format!("'{path}' is not a text file"),
        _ => format!("'{path}' cannot be read: {error}"),
    }
}

/// What to do when an experiment file is not there.
pub(crate) const NO_EXPERIMENT: &str = "Check the name and the folder you are in. For a first \
     experiment of your own: tumult init";

/// What to do when a `GameDay` file is not there.
pub(crate) const NO_GAMEDAY: &str = "Check the name and the folder you are in. To write one: \
     tumult gameday create --help";

/// What to do when a journal is not there.
pub(crate) const NO_JOURNAL: &str = "A run writes its result to a journal, journal.toon if you \
     give no name: tumult run <experiment file>";

/// Whether the file at `path` is an experiment. Experiments and journals
/// share the `.toon` extension, so a folder of journals may hold some: they
/// are no broken journals, and nothing is said of them.
pub(crate) fn is_an_experiment(path: &Path) -> bool {
    std::fs::read_to_string(path)
        .is_ok_and(|text| tumult_core::engine::parse_experiment(&text).is_ok())
}

/// The journal at `path`, or why it cannot be read.
///
/// # Errors
///
/// Returns the reason in words for the user.
pub(crate) fn read_journal(path: &Path) -> anyhow::Result<tumult_core::types::Journal> {
    use tumult_core::journal::JournalError;
    tumult_core::journal::read_journal(path).map_err(|error| match error {
        JournalError::ReadError(error) => anyhow::anyhow!(cannot_read(path, &error, NO_JOURNAL)),
        error => anyhow::anyhow!("'{}' is not a journal of a run: {error}", path.display()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_an_experiment_only_when_it_reads_as_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.toon");
        assert!(!is_an_experiment(&path));
        std::fs::write(&path, "just text").unwrap();
        assert!(!is_an_experiment(&path));
        std::fs::write(&path, "title: t\nmethod[0]:\n").unwrap();
        assert!(is_an_experiment(&path));
    }

    #[test]
    fn each_cause_has_words_of_its_own() {
        let said = |kind| cannot_read(Path::new("a.toon"), &Error::from(kind), "Make it.");
        assert_eq!(
            said(ErrorKind::NotFound),
            "there is no file 'a.toon'. Make it."
        );
        assert!(said(ErrorKind::IsADirectory).starts_with("'a.toon' is a folder. "));
        assert!(said(ErrorKind::PermissionDenied).starts_with("you may not read 'a.toon'. "));
        assert_eq!(said(ErrorKind::InvalidData), "'a.toon' is not a text file");
        assert!(said(ErrorKind::TimedOut).starts_with("'a.toon' cannot be read: "));
    }
}

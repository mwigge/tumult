//! The execution bindings: which plan may run in which environment and on
//! which target, and the file that keeps them. Krönika calls them allowed
//! tests.
//!
//! A line without a name in `bound_by` is one the operator wrote on the
//! host: it is a word of the operator. A line with one was made over the API
//! by an admin. It lets the plan run there, and it proves nothing of the
//! place (see [`crate::own_run`]).
//!
//! The daemon writes the file next to the database, and only that one. The
//! file that `TUMULTD_EXECUTION_BINDINGS` names is the operator's: the
//! daemon reads it and never writes it.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};

/// The variable that names the bindings file of the operator.
pub const BINDINGS_VARIABLE: &str = "TUMULTD_EXECUTION_BINDINGS";

/// One binding, as the file keeps it. Only the first three are needed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    /// The private fingerprint of the plan. It goes into no log and no list.
    pub sha256: String,
    pub env: String,
    pub target: Option<String>,
    /// What a caller names it by; a line of the operator has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// The admin who made it over the API.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bound_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bound_at_ns: Option<i64>,
    /// The name of the test.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registry_id: Option<String>,
    /// The content hash of the definition: which version of the test it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The tools of the plan with their digests when it was made. A line of
    /// the operator has none, so it does not see that a tool changed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<crate::runs::Tools>,
    /// It was made with an API token, and not by a person who signed in.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub with_token: bool,
    /// The values that fill the test, so a person can tell two lines of one
    /// test apart. The fingerprint holds them; these are for the list only.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub vars: std::collections::BTreeMap<String, String>,
}

impl Binding {
    /// Whether it lets the plan `hash` run in `env` on `target`.
    #[must_use]
    pub fn is_for(&self, hash: &str, env: &str, target: Option<&str>) -> bool {
        self.sha256 == hash && self.env == env && self.target.as_deref() == target
    }

    /// Whether the operator wrote it on the host.
    #[must_use]
    pub fn is_of_the_operator(&self) -> bool {
        self.bound_by.is_none()
    }
}

/// Why the bindings did not change.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotChanged {
    #[error(
        "The list of allowed tests is a file of the operator of this server, so nobody can \
         change it here. Ask the operator to change the file that {BINDINGS_VARIABLE} names."
    )]
    FileOfTheOperator,
    #[error(
        "The operator of this server wrote this line in the bindings file, so nobody can remove \
         it here. Ask the operator to take it out of the file."
    )]
    LineOfTheOperator,
    #[error("This test is not in the list any more. Load the page again to see the list.")]
    Unknown,
    #[error("{0}")]
    Unreadable(String),
    #[error("The list of allowed tests was not saved, so nothing changed: {0}")]
    NotWritten(String),
}

/// The bindings file the operator named, when there is one.
fn named_by_the_operator() -> Option<PathBuf> {
    let path = std::env::var_os(BINDINGS_VARIABLE)?;
    let is_blank = path.to_str().is_some_and(|path| path.trim().is_empty());
    (!is_blank).then(|| PathBuf::from(path))
}

/// Whether the operator keeps the list in a file of their own.
#[must_use]
pub fn is_kept_by_the_operator() -> bool {
    named_by_the_operator().is_some()
}

/// The bindings: of the file the operator named (missing or invalid fails
/// closed), else of the file next to the database (missing means none).
///
/// # Errors
/// Returns an error when the file can not be read or does not parse.
pub fn load(db_path: &Path) -> Result<Vec<Binding>, String> {
    if let Some(path) = named_by_the_operator() {
        let raw = std::fs::read_to_string(path).map_err(|e| cannot_read(&e.to_string()))?;
        return parse(&raw);
    }
    load_own(&own_file(db_path))
}

fn own_file(db_path: &Path) -> PathBuf {
    db_path.with_extension("execution-bindings.json")
}

fn load_own(path: &Path) -> Result<Vec<Binding>, String> {
    match std::fs::read_to_string(path) {
        Ok(raw) => parse(&raw),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(cannot_read(&e.to_string())),
    }
}

fn parse(raw: &str) -> Result<Vec<Binding>, String> {
    // The text of the parser can quote a value, and a fingerprint is no text
    // for a log: only the place in the file is told.
    serde_json::from_str(raw).map_err(|e| {
        cannot_read(&format!(
            "it is no valid list (line {}, column {})",
            e.line(),
            e.column()
        ))
    })
}

fn cannot_read(why: &str) -> String {
    format!(
        "The execution bindings file of this server can not be read, so no run starts: {why}. \
         Ask the operator of the server to mend the file."
    )
}

/// One change at a time: each reads the file, changes it and writes it.
static CHANGE: Mutex<()> = Mutex::new(());

/// Add `new` to the file next to the database `db_path`. The binding that
/// holds, and whether the file changed: `new`, or the one that already lets
/// the same plan run there. One whose tools changed since is replaced.
///
/// # Errors
/// Returns why nothing changed.
pub fn add(db_path: &Path, new: Binding) -> Result<(Binding, bool), NotChanged> {
    change(db_path, |bindings| {
        let same_run = |one: &Binding| one.is_for(&new.sha256, &new.env, new.target.as_deref());
        let holds =
            |one: &&Binding| same_run(one) && (one.is_of_the_operator() || one.tools == new.tools);
        if let Some(there) = bindings.iter().find(holds) {
            return Ok((there.clone(), false));
        }
        bindings.retain(|one| !same_run(one));
        bindings.push(new.clone());
        Ok((new, true))
    })
}

/// Take the binding `id` out of the file next to the database `db_path`.
///
/// # Errors
/// Returns why nothing changed.
pub fn remove(db_path: &Path, id: &str) -> Result<Binding, NotChanged> {
    change(db_path, |bindings| {
        let at = bindings
            .iter()
            .position(|one| one.id.as_deref() == Some(id))
            .ok_or(NotChanged::Unknown)?;
        if bindings[at].is_of_the_operator() {
            return Err(NotChanged::LineOfTheOperator);
        }
        Ok((bindings.remove(at), true))
    })
    .map(|(removed, _)| removed)
}

/// Read the file next to `db_path`, let `edit` change its bindings, and
/// write it when `edit` says that they changed.
fn change(
    db_path: &Path,
    edit: impl FnOnce(&mut Vec<Binding>) -> Result<(Binding, bool), NotChanged>,
) -> Result<(Binding, bool), NotChanged> {
    if is_kept_by_the_operator() {
        return Err(NotChanged::FileOfTheOperator);
    }
    let _one_at_a_time = CHANGE.lock().unwrap_or_else(PoisonError::into_inner);
    let path = own_file(db_path);
    let mut bindings = load_own(&path).map_err(NotChanged::Unreadable)?;
    let (binding, changed) = edit(&mut bindings)?;
    if changed {
        write(&path, &bindings).map_err(|e| NotChanged::NotWritten(e.to_string()))?;
    }
    Ok((binding, changed))
}

/// Put `bindings` in the place of the file at `path` in one step. A reader
/// sees the old file or the new one, and only the owner may read it.
fn write(path: &Path, bindings: &[Binding]) -> std::io::Result<()> {
    use std::io::Write as _;
    // A link of the operator stays, and the file it names is replaced.
    let path = match std::fs::canonicalize(path) {
        Ok(path) => path,
        // It is not there yet: a file that can not be read ended before this.
        Err(_) => std::path::absolute(path)?,
    };
    let folder = path.parent().unwrap_or(Path::new("/"));
    // Made with the mode 0600.
    let mut fresh = tempfile::NamedTempFile::new_in(folder)?;
    serde_json::to_writer_pretty(&mut fresh, bindings)?;
    fresh.write_all(b"\n")?;
    fresh.as_file().sync_all()?;
    fresh.persist(&path).map_err(|error| error.error)?;
    // The new file is there: that it may be lost in a crash of the host is no
    // reason to say that nothing changed.
    #[cfg(unix)]
    if let Err(error) = std::fs::File::open(folder).and_then(|folder| folder.sync_all()) {
        tracing::warn!(
            name: "binding.folder.not_synced",
            { error.message = %error },
            "the bindings file changed, and its folder could not be written to disk"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clicked(id: &str, sha256: &str) -> Binding {
        Binding {
            sha256: sha256.into(),
            env: "dev".into(),
            target: None,
            id: Some(id.into()),
            bound_by: Some("root".into()),
            bound_at_ns: Some(7),
            name: Some("a test".into()),
            registry_id: Some("r-1".into()),
            version: Some("v".into()),
            ..Binding::default()
        }
    }

    fn lake() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let lake = dir.path().join("lake.duckdb");
        (dir, lake)
    }

    const OLD: &str = r#"[{"sha256": "old", "env": "dev", "target": null}]"#;

    #[test]
    fn a_change_keeps_the_lines_that_the_operator_wrote() {
        let (_dir, lake) = lake();
        std::fs::write(own_file(&lake), OLD).unwrap();

        let made = add(&lake, clicked("b-1", "new")).unwrap();
        assert_eq!(made, (clicked("b-1", "new"), true));
        let both = load(&lake).unwrap();
        assert_eq!(both.len(), 2);
        assert!(both[0].is_of_the_operator());
        assert_eq!(both[1], clicked("b-1", "new"));

        assert_eq!(remove(&lake, "b-1"), Ok(clicked("b-1", "new")));
        assert_eq!(load(&lake).unwrap(), both[..1]);
        assert_eq!(remove(&lake, "b-1"), Err(NotChanged::Unknown));
    }

    #[cfg(unix)]
    #[test]
    fn the_file_is_for_its_owner_only_and_no_copy_stays() {
        use std::os::unix::fs::PermissionsExt as _;
        let (dir, lake) = lake();
        std::fs::write(own_file(&lake), OLD).unwrap();
        add(&lake, clicked("b-1", "new")).unwrap();
        let mode = std::fs::metadata(own_file(&lake)).unwrap().permissions();
        assert_eq!(mode.mode() & 0o777, 0o600);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_stays_a_link_and_the_file_it_names_changes() {
        let (dir, lake) = lake();
        let kept = dir.path().join("kept.json");
        std::fs::write(&kept, OLD).unwrap();
        std::os::unix::fs::symlink(&kept, own_file(&lake)).unwrap();
        add(&lake, clicked("b-1", "new")).unwrap();
        assert!(own_file(&lake).is_symlink());
        assert!(std::fs::read_to_string(&kept).unwrap().contains("b-1"));
    }

    #[test]
    fn a_plan_that_is_bound_there_is_not_bound_twice() {
        let (_dir, lake) = lake();
        std::fs::write(own_file(&lake), OLD).unwrap();
        let (there, changed) = add(&lake, clicked("b-1", "old")).unwrap();
        assert!(!changed);
        assert!(there.is_of_the_operator(), "{there:?}");
        assert_eq!(std::fs::read_to_string(own_file(&lake)).unwrap(), OLD);
    }

    /// A tool of the plan changed, and an admin allows the test once more.
    #[test]
    fn a_binding_whose_tools_changed_is_replaced_and_the_same_one_is_kept() {
        let (_dir, lake) = lake();
        let with = |id: &str, digest: &str| Binding {
            tools: Some([("acme".to_string(), digest.to_string())].into()),
            ..clicked(id, "new")
        };
        add(&lake, clicked("b-0", "other")).unwrap();
        add(&lake, with("b-1", "1")).unwrap();
        let again = add(&lake, with("b-2", "1")).unwrap();
        assert_eq!(again, (with("b-1", "1"), false));
        let new = add(&lake, with("b-3", "2")).unwrap();
        assert_eq!(new, (with("b-3", "2"), true));
        let kept = load(&lake).unwrap();
        assert_eq!(kept, [clicked("b-0", "other"), with("b-3", "2")]);
    }

    #[test]
    fn a_line_of_the_operator_is_not_removed() {
        let (_dir, lake) = lake();
        let line = r#"[{"sha256": "old", "env": "dev", "target": null, "id": "mine"}]"#;
        std::fs::write(own_file(&lake), line).unwrap();
        assert_eq!(remove(&lake, "mine"), Err(NotChanged::LineOfTheOperator));
        assert_eq!(std::fs::read_to_string(own_file(&lake)).unwrap(), line);
    }

    #[test]
    fn a_file_that_can_not_be_read_is_not_replaced_and_its_text_is_not_told() {
        let (_dir, lake) = lake();
        std::fs::write(own_file(&lake), r#"[{"secret-print": 1}]"#).unwrap();
        let Err(NotChanged::Unreadable(why)) = add(&lake, clicked("b-1", "new")) else {
            panic!("it changed");
        };
        assert!(why.contains("line 1"), "{why}");
        assert!(!why.contains("secret-print"), "{why}");
        assert!(load(&lake).is_err());
    }

    #[test]
    fn a_file_that_is_there_and_can_not_be_opened_is_not_taken_for_an_empty_list() {
        let (_dir, lake) = lake();
        std::fs::create_dir(own_file(&lake)).unwrap();
        let why = load(&lake).unwrap_err();
        assert!(why.contains("so no run starts"), "{why}");
        let Err(NotChanged::Unreadable(_)) = add(&lake, clicked("b-1", "new")) else {
            panic!("it changed");
        };
    }

    #[test]
    fn a_binding_is_for_one_plan_in_one_environment_on_one_target() {
        let mut one = clicked("b-1", "hash");
        assert!(one.is_for("hash", "dev", None));
        for (hash, env, target) in [
            ("other", "dev", None),
            ("hash", "staging", None),
            ("hash", "dev", Some("db")),
        ] {
            assert!(!one.is_for(hash, env, target), "{hash} {env} {target:?}");
        }
        one.target = Some("db".into());
        assert!(one.is_for("hash", "dev", Some("db")));
        assert!(!one.is_for("hash", "dev", None));
    }

    #[test]
    fn many_changes_at_once_all_count() {
        let (_dir, lake) = lake();
        std::thread::scope(|scope| {
            for n in 0..16 {
                let lake = &lake;
                scope.spawn(move || add(lake, clicked(&format!("b-{n}"), &format!("h-{n}"))));
            }
        });
        assert_eq!(load(&lake).unwrap().len(), 16);
    }
}

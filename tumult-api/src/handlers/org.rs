//! `POST /api/org`: load an org file into the daemon.
//!
//! The body is the YAML of an org file. It is checked with the two
//! parsers the daemon reads the file with, the org tree and the function
//! register, as `tumult org check` checks it. A valid file takes the
//! place of the daemon's org file in one step (a copy in the same
//! directory, then a rename), and the score runtime reads the file again
//! at once: the next request sees the new units and owners. The functions
//! reach the lake at the next register reload of the daemon.
//!
//! Nothing changes when the body is refused (400 with the parser's
//! message), or when the org file cannot be written (409 with the
//! reason): a read-only file, as the demo mounts it, or no file at the
//! path the daemon reads. It needs the Admin role and no environment
//! scopes, since the units and functions belong to every environment.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::State;
use axum::{Extension, Json};
use serde_json::{json, Value};
use tumult_compliance::dora::register::check_org_file;

use crate::auth::Principal;
use crate::error::{bad_request, conflict, ApiError};
use crate::sql_util::{internal, now_ns};
use crate::ApiState;

const NOT_UTF8: &str = "the org file is not UTF-8";
const NO_ORG_FILE: &str = "the daemon reads no org file; nothing changed";
const ABSENT: &str = "there is no org file at the path the daemon reads \
     (KRONIKA_ORG_FILE, or org.yaml next to the lake); nothing was created";

/// Tells the copies of two requests apart.
static COPY_SEQ: AtomicU64 = AtomicU64::new(0);

/// Check the org file in the body and put it in force: see the module
/// docs. Answers the counts of units, assignments and functions, and the
/// warnings of the check.
pub(crate) async fn load(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    let text = std::str::from_utf8(&body).map_err(|_| bad_request(NOT_UTF8))?;
    let counts = check_org_file(text).map_err(|e| bad_request(e.to_string()))?;
    let runtime = Arc::clone(state.score_runtime());
    let placed = tokio::task::spawn_blocking(move || {
        let path = runtime.org_file().ok_or_else(|| NO_ORG_FILE.to_string())?;
        replace(path, &body)?;
        // The reload of the daemon, now: the new tree is in force for the
        // next request. The score job writes the register to the lake at
        // its next reload.
        runtime.check(now_ns());
        Ok::<(), String>(())
    })
    .await
    .map_err(|e| internal(format!("org file task failed: {e}")))?;
    if let Err(reason) = placed {
        tracing::warn!(
            name: "org.file.not_replaced",
            {
                user.name = %principal.username,
                error.type = "org_file_not_replaced",
                error.message = %reason,
            },
            "org file not replaced"
        );
        return Err(conflict(reason));
    }
    tracing::info!(
        name: "org.file.replaced",
        {
            user.name = %principal.username,
            resilience.org.units = counts.units,
            resilience.org.assignments = counts.assignments,
            resilience.org.functions = counts.functions,
        },
        "org file replaced"
    );
    Ok(Json(json!({
        "units": counts.units,
        "assignments": counts.assignments,
        "functions": counts.functions,
        "warnings": counts.warnings,
    })))
}

/// Put `content` in place of the org file at `path` in one step. A link
/// is followed, so the file it names is replaced and the link is kept.
fn replace(path: &Path, content: &[u8]) -> Result<(), String> {
    let target = writable(path)?;
    put_in_place(&target, &copy_path(&target), content)
        .map_err(|e| format!("cannot replace the org file: {e}; nothing changed"))
}

/// The org file, after links, when it is there and can be written.
fn writable(path: &Path) -> Result<PathBuf, String> {
    let cannot_write =
        |e: std::io::Error| format!("the org file cannot be written: {e}; nothing changed");
    if let Err(e) = std::fs::OpenOptions::new().write(true).open(path) {
        if e.kind() == std::io::ErrorKind::NotFound {
            return Err(ABSENT.to_string());
        }
        return Err(cannot_write(e));
    }
    std::fs::canonicalize(path).map_err(cannot_write)
}

/// A name next to `target` for the copy: hidden, and new per request.
fn copy_path(target: &Path) -> PathBuf {
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let seq = COPY_SEQ.fetch_add(1, Ordering::Relaxed);
    target.with_file_name(format!(".{name}.{}.{seq}.new", std::process::id()))
}

/// Write `content` to `copy` and rename it over `target`. A copy that
/// cannot be put in place is removed.
fn put_in_place(target: &Path, copy: &Path, content: &[u8]) -> std::io::Result<()> {
    let placed = write_copy(target, copy, content).and_then(|()| std::fs::rename(copy, target));
    if placed.is_err() {
        remove_copy(copy);
    }
    placed
}

/// Write `content` to a new file at `copy`, with the permissions of
/// `target`, and flush it to disk.
fn write_copy(target: &Path, copy: &Path, content: &[u8]) -> std::io::Result<()> {
    let permissions = std::fs::metadata(target)?.permissions();
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(copy)?;
    file.write_all(content)?;
    file.set_permissions(permissions)?;
    file.sync_all()
}

/// Remove a copy left behind. One that cannot be removed is logged.
fn remove_copy(copy: &Path) {
    if !copy.exists() {
        return;
    }
    if let Err(e) = std::fs::remove_file(copy) {
        tracing::warn!(
            name: "org.file.copy_left",
            {
                error.type = "org_file_copy_left",
                error.message = %e,
                file.path = %copy.display(),
            },
            "a copy of the org file was left behind"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A copy that cannot be renamed over its target is not left behind,
    /// and the target is not touched.
    #[test]
    fn a_copy_that_cannot_be_put_in_place_is_removed() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("org.yaml");
        std::fs::create_dir(&target).unwrap();
        std::fs::write(target.join("kept"), "x").unwrap();
        let copy = dir.path().join(".org.yaml.new");

        let placed = put_in_place(&target, &copy, b"nodes: []\n");

        assert!(placed.is_err(), "a file cannot replace a directory");
        assert!(!copy.exists(), "the copy is removed");
        assert_eq!(std::fs::read_to_string(target.join("kept")).unwrap(), "x");
    }

    /// The replaced file keeps the permissions of the file it replaces.
    #[cfg(unix)]
    #[test]
    fn a_replaced_org_file_keeps_its_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("org.yaml");
        std::fs::write(&target, "nodes: []\n").unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o640)).unwrap();

        replace(&target, b"nodes: [{name: a}]\n").unwrap();

        assert_eq!(
            std::fs::read_to_string(&target).unwrap(),
            "nodes: [{name: a}]\n"
        );
        let mode = std::fs::metadata(&target).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o640);
    }

    /// A link to the org file is kept, and the file it names is replaced.
    #[cfg(unix)]
    #[test]
    fn a_link_to_the_org_file_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real.yaml");
        std::fs::write(&real, "nodes: []\n").unwrap();
        let link = dir.path().join("org.yaml");
        std::os::unix::fs::symlink(&real, &link).unwrap();

        replace(&link, b"nodes: [{name: a}]\n").unwrap();

        assert!(std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(
            std::fs::read_to_string(&real).unwrap(),
            "nodes: [{name: a}]\n"
        );
    }
}

//! The register of information of DORA Art. 28(3).
//!
//! * `GET /api/roi/b_06.01.csv?lei=`: the functions of the org file as
//!   template `B_06.01`, the table file a tool for the register puts in an
//!   EBA report package (data point model 4.0).
//!
//!   It reads the org file the daemon reads, as the file is now: the file
//!   holds the `roi_code` of each function, and the lake does not. A
//!   register the authority would reject is refused with 409 and the list
//!   of what to fix in `faults`, and no part of the file is sent. So are a
//!   daemon with no org file, an org file the parser refuses, and a `lei`
//!   the file does not declare. Viewer.
//! * `POST /api/roi/imports?name=&lei=` (Operator): the register an entity
//!   files, into the lake. The body is an EBA report package as a zip, or
//!   one table file such as `b_06.01.csv`, at most [`IMPORT_MAX_BYTES`].
//!   `name` is the name of the file; `lei` names the legal entity of a
//!   table file, and must match the `entityID` of a package. The reader
//!   refuses a file it cannot read safely with 400 and keeps nothing; see
//!   `tumult_compliance::dora::roi::import`. The write runs on the single
//!   writer: the legal entity must be in the org file in force, or in the
//!   register the lake keeps. The same file for the same entity again is a
//!   `duplicate`: no row is kept twice, and the lake keeps when it was sent
//!   again. The answer names the register in force after the import
//!   (`in_force`): of the imports of the entity, the one that holds
//!   `B_05.01`, then the one of the latest reference date, then the one
//!   sent last (`tumult_compliance::dora::roi::reconcile::in_force`).
//! * `GET /api/roi/imports?lei=` (Viewer): each time a file was sent,
//!   oldest first, with its import id, dates and counts. A file sent again
//!   is listed again under the id of its first import. Not the rows, not
//!   the warnings, and not who imported them.
//! * `DELETE /api/roi/imports/{id}` (Operator): remove the import `id`
//!   with each of its rows, and answer the register in force after it. An
//!   id the lake does not keep is a 404.
//! * `GET /api/roi/reconciliation?lei=` (Viewer): the register in force of
//!   each legal entity set against the external peers its functions
//!   reached in the window of the risk list, with the cover of each peer
//!   and the id of the risk of a peer the register does not cover
//!   (`super::reconcile`).
//!
//! None takes environment scopes: the register belongs to every
//! environment.

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use axum::body::Bytes;
use axum::extract::{Path as PathParam, Query, State};
use axum::http::{header, HeaderName, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tumult_compliance::dora::register::{self, Register};
use tumult_compliance::dora::roi::b0601;
use tumult_compliance::dora::roi::import::{self, Imported, Limits};
use tumult_compliance::dora::roi::reconcile::in_force;
use tumult_ingest::Batch;
use tumult_lake::{RoiImport, RoiImportOutcome, RoiPackage, StoreError, StoredRoiImport, Writer};

use super::reconcile;
use super::risks::PEER_WINDOW_NS;
use super::starmap::Window;
use crate::auth::Principal;
use crate::error::{bad_request, not_found, store_error, unavailable, ApiError};
use crate::sql_util::{internal, now_ns, with_reader};
use crate::ApiState;

/// The largest body `POST /api/roi/imports` reads: the largest file the
/// reader takes, 64 MiB. A larger body is refused with 413 before it is
/// read.
pub const IMPORT_MAX_BYTES: usize = 64 * 1024 * 1024;

const NO_NAME: &str = "name is missing: give the name of the file, such as b_06.01.csv or the \
                       name of the report package";

const NO_ORG_FILE: &str =
    "the daemon reads no org file, so there is no function register to export";
const ABSENT: &str = "there is no org file at the path the daemon reads (KRONIKA_ORG_FILE, or \
                      org.yaml next to the lake)";
/// Names the EBA module the file is made for. It is not a column: the
/// EBA refuses a column it does not know.
const MODULE_HEADER: HeaderName = HeaderName::from_static("x-roi-module");

#[derive(Deserialize)]
pub(crate) struct ExportQuery {
    /// One legal entity, by its LEI; every one when it is left out.
    lei: Option<String>,
}

/// The register as `B_06.01`: see the module docs.
pub(crate) async fn b_06_01(
    State(state): State<ApiState>,
    Query(query): Query<ExportQuery>,
) -> Result<Response, ApiError> {
    let declared = read(state.score_runtime().org_file())
        .await
        .map_err(|fault| refused(vec![fault]))?;
    let export = b0601::export(&declared, query.lei.as_deref()).map_err(refused)?;
    let disposition =
        HeaderValue::from_str(&format!("attachment; filename=\"{}\"", b0601::FILE_NAME))
            .map_err(|e| internal(e.to_string()))?;
    Ok((
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/csv; charset=utf-8"),
            ),
            (header::CONTENT_DISPOSITION, disposition),
            (MODULE_HEADER, HeaderValue::from_static(b0601::MODULE)),
            (
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            ),
        ],
        export.csv(),
    )
        .into_response())
}

/// The register of the org file at `path`, or why there is none to export.
async fn read(path: Option<&Path>) -> Result<Register, String> {
    let path = path.ok_or_else(|| NO_ORG_FILE.to_string())?;
    let text = match tokio::fs::read_to_string(path).await {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(ABSENT.to_string()),
        Err(e) => return Err(format!("cannot read the org file: {e}")),
    };
    register::parse(&text).map_err(|e| e.to_string())
}

/// 409 with each fault to fix.
fn refused(faults: Vec<String>) -> ApiError {
    let error = format!(
        "the function register is not exported as B_06.01: {}",
        b0601::to_fix(faults.len())
    );
    (
        StatusCode::CONFLICT,
        Json(json!({ "error": error, "faults": faults })),
    )
        .into_response()
        .into()
}

#[derive(Deserialize)]
pub(crate) struct ImportQuery {
    /// The name of the file.
    name: Option<String>,
    /// The legal entity of a table file, by its LEI.
    lei: Option<String>,
}

/// The SHA-256 of `bytes`, in lower-case hex.
fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Why the writer kept no import.
enum NotKept {
    /// The register does not name the legal entity of the file.
    Unregistered(String),
    Store(StoreError),
}

/// Keep `package` as `import`, once the org file in force (`declared`) or
/// the register the lake keeps names its legal entity.
fn keep(
    writer: &Writer,
    import: &RoiImport,
    package: &RoiPackage,
    declared: bool,
) -> Result<RoiImportOutcome, NotKept> {
    let register = writer.ict_register().map_err(NotKept::Store)?;
    let named = declared || register.legal_entities.iter().any(|e| e.lei == package.lei);
    if !named {
        return Err(NotKept::Unregistered(package.lei.clone()));
    }
    writer
        .record_roi_import(import, package)
        .map_err(NotKept::Store)
}

/// The register in force of the legal entity `lei` now, as the
/// reconciliation and the row of Art. 28(3) read it, or `null`.
async fn in_force_now(state: &ApiState, lei: String) -> Result<Value, ApiError> {
    let found = with_reader(&state.db_path, move |reader| {
        let imports = reader.roi_imports(Some(&lei)).map_err(|e| e.to_string())?;
        Ok(in_force(imports, now_ns()))
    })
    .await?;
    Ok(found.map_or(Value::Null, |kept| {
        json!({
            "import_id": kept.import.import_id,
            "file_name": kept.import.file_name,
            "ref_date": kept.ref_date.map(|day| day.to_string()),
        })
    }))
}

/// Run `job` on the single writer of the daemon and give back what it
/// returns.
async fn on_writer<T: Send + 'static>(
    state: &ApiState,
    job: impl FnOnce(&Writer) -> T + Send + 'static,
) -> Result<T, ApiError> {
    let Some(ingest) = state.ingest_handle() else {
        return Err(unavailable(
            "register imports are not wired (no ingest handle)",
        ));
    };
    // The `Batch::Exec` closure always succeeds, so the channel ack stays
    // clean; what the job returns travels in the slot.
    let slot = Arc::new(Mutex::new(None));
    let filled = Arc::clone(&slot);
    ingest
        .write(Batch::Exec(Box::new(move |writer: &Writer| {
            *filled.lock().unwrap_or_else(PoisonError::into_inner) = Some(job(writer));
            Ok(())
        })))
        .await
        .map_err(|e| internal(e.to_string()))?;
    let done = slot.lock().unwrap_or_else(PoisonError::into_inner).take();
    done.ok_or_else(|| internal("the register import did not run".into()))
}

/// How many rows of each template a package holds, by template.
fn rows(package: &RoiPackage) -> Value {
    json!({
        "b_06.01": package.functions.len(),
        "b_05.01": package.providers.len(),
        "b_02.02": package.service_links.len(),
        "b_07.01": package.assessments.len(),
    })
}

/// How many rows of a package lost personal data.
fn redacted_rows(package: &RoiPackage) -> usize {
    let flags = package
        .functions
        .iter()
        .map(|row| row.redacted)
        .chain(package.providers.iter().map(|row| row.redacted))
        .chain(package.service_links.iter().map(|row| row.redacted))
        .chain(package.assessments.iter().map(|row| row.redacted));
    flags.filter(|redacted| *redacted).count()
}

fn import_answer(import: &RoiImport, outcome: &RoiImportOutcome, imported: &Imported) -> Value {
    let package = &imported.package;
    let (outcome, import_id) = match outcome {
        RoiImportOutcome::Created => ("created", import.import_id.as_str()),
        RoiImportOutcome::Duplicate { import_id } => ("duplicate", import_id.as_str()),
    };
    json!({
        "import_id": import_id,
        "outcome": outcome,
        "lei": package.lei,
        "scope": package.scope,
        "ref_date": package.ref_date.map(|day| day.to_string()),
        "module": package.module,
        "file_name": import.file_name,
        "file_sha256": import.file_sha256,
        "rows": rows(package),
        "redacted_rows": redacted_rows(package),
        "skipped": imported.skipped,
        "warnings": package.warnings,
    })
}

/// `POST /api/roi/imports`: see the module docs.
pub(crate) async fn import(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Query(query): Query<ImportQuery>,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    let name = query.name.ok_or_else(|| bad_request(NO_NAME))?;
    let file_sha256 = sha256_hex(&body);
    let file_name = name.clone();
    let lei = query.lei;
    // Unpacking and reading the tables is work for a blocking thread.
    let imported = tokio::task::spawn_blocking(move || {
        import::read(&file_name, &body, lei.as_deref(), &Limits::DEFAULT)
    })
    .await
    .map_err(|e| internal(format!("the register read failed: {e}")))?
    .map_err(|refusal| bad_request(refusal.to_string()))?;
    let roi_import = RoiImport {
        import_id: uuid::Uuid::new_v4().to_string(),
        file_name: name,
        file_sha256,
        imported_by: principal.username.clone(),
        imported_at_ns: now_ns(),
    };
    let kept = roi_import.clone();
    let package = imported.package.clone();
    let declared = state
        .score_runtime()
        .declares_legal_entity(&imported.package.lei);
    let outcome = on_writer(&state, move |writer| {
        keep(writer, &kept, &package, declared)
    })
    .await?
    .map_err(|not_kept| match not_kept {
        NotKept::Unregistered(lei) => bad_request(format!(
            "legal entity {lei} is not in the register; add it to legal_entities in the \
             org file first"
        )),
        NotKept::Store(e) => store_error(e),
    })?;
    tracing::info!(
        name: "roi.imported",
        {
            user.name = %principal.username,
            resilience.roi.lei = %imported.package.lei,
            resilience.roi.duplicate = matches!(outcome, RoiImportOutcome::Duplicate { .. }),
        },
        "register of information imported"
    );
    let mut answer = import_answer(&roi_import, &outcome, &imported);
    answer["in_force"] = in_force_now(&state, imported.package.lei.clone()).await?;
    Ok(Json(answer))
}

/// `DELETE /api/roi/imports/{id}`: see the module docs.
pub(crate) async fn remove(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    PathParam(import_id): PathParam<String>,
) -> Result<Json<Value>, ApiError> {
    let id = import_id.clone();
    let removed = on_writer(&state, move |writer| writer.remove_roi_import(&id))
        .await?
        .map_err(store_error)?;
    let Some(lei) = removed else {
        return Err(not_found(format!(
            "no register of information was imported as {import_id}"
        )));
    };
    tracing::info!(
        name: "roi.removed",
        {
            user.name = %principal.username,
            resilience.roi.lei = %lei,
            resilience.roi.import_id = %import_id,
        },
        "register of information import removed"
    );
    let in_force = in_force_now(&state, lei.clone()).await?;
    Ok(Json(json!({
        "import_id": import_id,
        "lei": lei,
        "in_force": in_force,
    })))
}

#[derive(Deserialize)]
pub(crate) struct ListQuery {
    /// One legal entity, by its LEI; every one when it is left out.
    lei: Option<String>,
}

fn listed(kept: &StoredRoiImport) -> Value {
    json!({
        "import_id": kept.import.import_id,
        "lei": kept.lei,
        "scope": kept.scope,
        "ref_date": kept.ref_date.map(|day| day.to_string()),
        "module": kept.module,
        "file_name": kept.import.file_name,
        "file_sha256": kept.import.file_sha256,
        "imported_at_ns": kept.import.imported_at_ns,
        "rows": {
            "b_06.01": kept.counts.functions,
            "b_05.01": kept.counts.providers,
            "b_02.02": kept.counts.service_links,
            "b_07.01": kept.counts.assessments,
        },
        "warnings": kept.warnings.len(),
    })
}

/// `GET /api/roi/imports`: see the module docs.
pub(crate) async fn imports(
    State(state): State<ApiState>,
    Query(query): Query<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    let kept = with_reader(&state.db_path, move |reader| {
        reader
            .roi_imports(query.lei.as_deref())
            .map_err(|e| e.to_string())
    })
    .await?;
    let imports: Vec<Value> = kept.iter().map(listed).collect();
    Ok(Json(json!({ "imports": imports })))
}

/// `GET /api/roi/reconciliation`: see the module docs. It reads every
/// environment, as the register does.
pub(crate) async fn reconciliation(
    State(state): State<ApiState>,
    Query(query): Query<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    let binding = state.score_runtime().binding();
    let as_of_ns = now_ns();
    let window = Window {
        from_ns: as_of_ns - PEER_WINDOW_NS,
        to_ns: as_of_ns,
        envs: Vec::new(),
    };
    let from_ns = window.from_ns;
    let reconciled = with_reader(&state.db_path, move |reader| {
        reconcile::reconciliations(reader, &window, &binding, query.lei.as_deref())
    })
    .await?;
    let reconciliations: Vec<Value> = reconciled.iter().map(reconcile::to_json).collect();
    Ok(Json(json!({
        "as_of_ns": as_of_ns,
        "from_ns": from_ns,
        "reconciliations": reconciliations,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A body the route takes is never a file the reader refuses as too
    /// large, and the other way round.
    #[test]
    fn the_body_limit_is_the_largest_file_the_reader_takes() {
        assert_eq!(
            u64::try_from(IMPORT_MAX_BYTES).unwrap(),
            Limits::DEFAULT.file_bytes
        );
    }
}

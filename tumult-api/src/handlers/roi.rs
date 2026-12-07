//! `GET /api/roi/b_06.01.csv?lei=`: the functions of the org file as
//! template `B_06.01` of the register of information, the table file a
//! tool for the register puts in an EBA report package (data point model
//! 4.0).
//!
//! It reads the org file the daemon reads, as the file is now: the file
//! holds the `roi_code` of each function, and the lake does not. A register
//! the authority would reject is refused with 409 and the list of what to
//! fix in `faults`, and no part of the file is sent. So are a daemon with
//! no org file, an org file the parser refuses, and a `lei` the file does
//! not declare. It needs the Viewer role and no environment scopes: the
//! register belongs to every environment, and a part of it is a file the
//! authority rejects.

use std::path::Path;

use axum::extract::{Query, State};
use axum::http::{header, HeaderName, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::json;
use tumult_compliance::dora::register::{self, Register};
use tumult_compliance::dora::roi::b0601;

use crate::error::ApiError;
use crate::sql_util::internal;
use crate::ApiState;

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

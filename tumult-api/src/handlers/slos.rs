//! The SLOs a team keeps in the lake, and how each one stands.
//!
//! * `GET /api/slos` (Viewer): the newest version of each SLO, with the
//!   attainment, the error budget left and the burn rate of its window, and
//!   `test_advice`: the band of the window (room, care, protect or freeze)
//!   with its reason, by the policy of the SLO. It reads the budget left of
//!   the window and the burn rate of its last day. The band is `null` when
//!   the window holds no event, and when the SLO is retired; the reason
//!   says which.
//! * `GET /api/slos/{id}` (Viewer): one SLO with its file, the days of its
//!   window, its alerts and every version, newest first. Each alert says
//!   whether it fires on the days, `null` when they cannot settle it, and
//!   the burn rate of its long window. When the SLO names
//!   operations and no event of its window has one of them,
//!   `unmatched_operations` says so, with the valid events of the service
//!   with any operation.
//! * `POST /api/slo/check` (Viewer): the file of the SLO in the body, or
//!   the first rule it breaks. Nothing is stored.
//! * `POST /api/slos` (Operator): save the SLO in the body as a draft.
//! * `POST /api/slos/{id}/activate` and `/retire` (Approver): decide on an
//!   SLO.
//!
//! The runs that named an SLO, its tests, are in `slo_runs.rs`.
//!
//! The activation rule lives in the lake (`Writer::save_slo_draft`,
//! `Writer::activate_slo` and `Writer::retire_slo`): a save is a draft, an
//! approver activates it, and while sign-in is on the person who saved a
//! draft may not activate it. A step that changes nothing adds no version.
//!
//! The window of an SLO is the `window_days` days that end with the last
//! complete UTC day. When a request adds a version, the days of its window
//! are counted at once from the telemetry the lake holds, so its numbers
//! show without waiting for the next pass of the day job.
//!
//! A caller with environment scopes sees and changes only the SLOs of its
//! environments. An SLO that names no environment reads every one, so only
//! a caller without scopes sees it. To such a caller an SLO outside its
//! scopes does not exist.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::{Extension, Json};
use serde_json::{json, Value};
use tumult_core::slo::{
    advice_json, evaluate, no_advice_json, window_advice, Burn, CountSeries, SloDefinition,
    SloEvaluation, SloSpec, RETIRED_NO_ADVICE,
};
use tumult_graph::starmap::SloStanding;
use tumult_ingest::Batch;
use tumult_lake::{
    last_complete_day, Approval, SloDay, SloDayKey, SloSaved, SloStatus, StoreError, StoredSlo,
    Writer,
};

use crate::auth::Principal;
use crate::error::{bad_request, forbidden, not_found, store_error, unavailable, ApiError};
use crate::manual::check_environment;
use crate::sql_util::{internal, now_ns, with_reader};
use crate::ApiState;

const DAY_NS: i64 = 86_400 * 1_000_000_000;
const DAY: Duration = Duration::from_secs(86_400);

/// Whether `principal` may see an SLO of `environment`.
pub(super) fn visible(principal: &Principal, environment: Option<&str>) -> bool {
    environment.map_or(principal.env_scopes.is_empty(), |env| {
        principal.env_allowed(env)
    })
}

/// The SLO of a request body, checked against every rule, or a 400 that
/// names the first rule it breaks.
fn definition_of(body: Value) -> Result<SloDefinition, ApiError> {
    let spec: SloSpec = serde_json::from_value(body)
        .map_err(|e| bad_request(format!("cannot read the SLO: {e}")))?;
    SloDefinition::try_from(spec).map_err(|e| bad_request(e.to_string()))
}

/// The first and the last day of the window of `slo` at `now_ns`, as days
/// since the Unix epoch.
fn window_of(slo: &SloDefinition, now_ns: i64) -> (i64, i64) {
    let last = last_complete_day(now_ns);
    (last - i64::from(slo.window_days()) + 1, last)
}

/// A day as its UTC date, such as `2026-12-07`.
fn date(day: i64) -> String {
    chrono::DateTime::from_timestamp(day.saturating_mul(86_400), 0)
        .map_or_else(|| day.to_string(), |time| time.date_naive().to_string())
}

fn rate(burn: Burn) -> Option<f64> {
    match burn {
        Burn::Rate(rate) => Some(rate),
        Burn::NoEvents | Burn::TooShort => None,
    }
}

/// How an SLO stands at the end of its window.
struct Standing {
    /// The first and the last day of the window.
    window: (i64, i64),
    found: SloEvaluation,
}

/// How `slo` stands on `days`, the days of its window `(first, last)`.
fn standing(slo: &SloDefinition, days: &[SloDay], window: (i64, i64)) -> Standing {
    let series = CountSeries::daily(days.iter().map(|day| (day.day, day.counts)));
    let end_ns = (window.1 + 1).saturating_mul(DAY_NS);
    Standing {
        window,
        found: evaluate(slo, &series, end_ns),
    }
}

/// The numbers of `standing`, as the API answers them.
fn evaluation(standing: &Standing) -> Value {
    let found = &standing.found;
    json!({
        "from_day": date(standing.window.0),
        "to_day": date(standing.window.1),
        "covered_days": found.covered.as_secs() / DAY.as_secs(),
        "good": found.counts.good(),
        "valid": found.counts.valid(),
        "attainment": found.attainment,
        "budget_left": found.budget_left,
        "met": found.met,
        "burn_rate": rate(found.burn),
        "burn_rate_last_day": rate(found.last_day_burn),
    })
}

/// How the newest version `stored` of an SLO stands over its window at
/// `now_ns`, as its page says: what its node on the Star Map carries.
pub(crate) fn standing_on_map(
    reader: &tumult_lake::Reader,
    stored: &StoredSlo,
    now_ns: i64,
) -> Result<SloStanding, String> {
    let (window, days) = days_of(reader, stored, now_ns)?;
    let found = standing(&stored.definition, &days, window).found;
    Ok(SloStanding {
        status: stored.status.as_str().to_string(),
        target: stored.definition.target(),
        window_days: stored.definition.window_days(),
        attainment: found.attainment,
        budget_left: found.budget_left,
    })
}

/// The test advice of the newest version `stored` of an SLO, as JSON: none
/// for a retired SLO, which is no longer in use.
fn advice_of(stored: &StoredSlo, standing: &Standing) -> Value {
    if stored.status == SloStatus::Retired {
        return no_advice_json(RETIRED_NO_ADVICE);
    }
    let advice = window_advice(&standing.found, &stored.definition.policy());
    advice_json(advice.as_ref())
}

/// The newest version `stored` of an SLO, with how it stands over its
/// window and the test advice of that window.
fn summary(stored: &StoredSlo, standing: &Standing) -> Value {
    let slo = &stored.definition;
    json!({
        "id": slo.id(),
        "name": slo.name(),
        "service": slo.service(),
        "environment": slo.environment(),
        "function": slo.function(),
        "journey": slo.journey(),
        "kind": slo.sli().kind(),
        "target": slo.target(),
        "window_days": slo.window_days(),
        "criticality": slo.criticality(),
        "status": stored.status,
        "version": stored.version,
        "saved_by": stored.created_by,
        "saved_at_ns": stored.created_at_ns,
        "evaluation": evaluation(standing),
        "test_advice": advice_of(stored, standing),
    })
}

/// The days of the window of the newest version `stored` at `now_ns`.
fn days_of(
    reader: &tumult_lake::Reader,
    stored: &StoredSlo,
    now_ns: i64,
) -> Result<((i64, i64), Vec<SloDay>), String> {
    let window = window_of(&stored.definition, now_ns);
    let days = reader
        .slo_days(&SloDayKey::of(stored), window.0, window.1)
        .map_err(|e| e.to_string())?;
    Ok((window, days))
}

/// `GET /api/slos`: see the module docs.
pub(crate) async fn list(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
) -> Result<Json<Value>, ApiError> {
    let now = now_ns();
    let slos = with_reader(&state.db_path, move |reader| {
        let mut out = Vec::new();
        for stored in reader.current_slos().map_err(|e| e.to_string())? {
            if !visible(&principal, stored.definition.environment()) {
                continue;
            }
            let (window, days) = days_of(reader, &stored, now)?;
            let standing = standing(&stored.definition, &days, window);
            out.push(summary(&stored, &standing));
        }
        Ok(out)
    })
    .await?;
    Ok(Json(json!({ "slos": slos })))
}

/// The alerts of `slo` as `standing` reads them, each with the windows of
/// its file and the burn rate of its long window.
fn alerts(slo: &SloDefinition, standing: &Standing) -> Vec<Value> {
    let spec = SloSpec::from(slo);
    spec.alerting
        .iter()
        .zip(&standing.found.alerts)
        .map(|(written, read)| {
            json!({
                "name": written.name,
                "long": written.long,
                "short": written.short,
                "burn_rate": written.burn_rate,
                "firing": read.firing,
                "long_burn_rate": rate(read.long),
            })
        })
        .collect()
}

/// The valid events of `slo` from the telemetry of the days `(first, last)`.
fn valid_events(
    reader: &tumult_lake::Reader,
    slo: &SloDefinition,
    (first, last): (i64, i64),
) -> Result<u64, String> {
    let days = reader
        .count_slo_days(slo, first, last)
        .map_err(|e| e.to_string())?;
    Ok(days
        .iter()
        .fold(0, |sum: u64, day| sum.saturating_add(day.counts.valid())))
}

/// `slo` with no operations: every entry operation of its service.
fn every_operation(slo: &SloDefinition) -> Result<SloDefinition, String> {
    let mut spec = SloSpec::from(slo);
    spec.sli.operations.clear();
    SloDefinition::try_from(spec).map_err(|e| e.to_string())
}

/// When `slo` names operations and no event of `window` has one of them:
/// the operations, and the valid events of its service with any operation.
/// Null otherwise. A stored day with events answers at once; with none,
/// the telemetry is counted, as it may have come after the days were.
fn unmatched_operations(
    reader: &tumult_lake::Reader,
    slo: &SloDefinition,
    days: &[SloDay],
    window: (i64, i64),
) -> Result<Value, String> {
    let operations = slo.sli().operations();
    if operations.is_empty() || days.iter().any(|day| day.counts.valid() > 0) {
        return Ok(Value::Null);
    }
    if valid_events(reader, slo, window)? > 0 {
        return Ok(Value::Null);
    }
    let service_valid = valid_events(reader, &every_operation(slo)?, window)?;
    Ok(json!({ "operations": operations, "service_valid": service_valid }))
}

/// `GET /api/slos/{id}`: see the module docs.
pub(crate) async fn detail(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let now = now_ns();
    let wanted = id.clone();
    let found = with_reader(&state.db_path, move |reader| {
        let versions = reader.slo_versions(&wanted).map_err(|e| e.to_string())?;
        let Some(newest) = versions.last() else {
            return Ok(None);
        };
        if !visible(&principal, newest.definition.environment()) {
            return Ok(None);
        }
        let (window, days) = days_of(reader, newest, now)?;
        let slo = &newest.definition;
        let standing = standing(slo, &days, window);
        let yaml = slo.to_yaml().map_err(|e| e.to_string())?;
        let unmatched = unmatched_operations(reader, slo, &days, window)?;
        Ok(Some(json!({
            "slo": summary(newest, &standing),
            "spec": SloSpec::from(slo),
            "yaml": yaml,
            "days": days
                .iter()
                .map(|day| json!({
                    "day": date(day.day),
                    "good": day.counts.good(),
                    "valid": day.counts.valid(),
                }))
                .collect::<Vec<_>>(),
            "alerts": alerts(slo, &standing),
            "versions": versions
                .iter()
                .rev()
                .map(|version| json!({
                    "version": version.version,
                    "status": version.status,
                    "saved_by": version.created_by,
                    "saved_at_ns": version.created_at_ns,
                }))
                .collect::<Vec<_>>(),
            "unmatched_operations": unmatched,
        })))
    })
    .await?;
    found
        .map(Json)
        .ok_or_else(|| not_found(format!("no SLO {id}")))
}

/// `POST /api/slo/check`: see the module docs.
pub(crate) async fn check(Json(body): Json<Value>) -> Result<Json<Value>, ApiError> {
    let slo = definition_of(body)?;
    let yaml = slo.to_yaml().map_err(|e| internal(e.to_string()))?;
    Ok(Json(json!({ "yaml": yaml })))
}

/// Why a write of an SLO was not made.
enum NotDone {
    /// The lake keeps no SLO of this id that the caller may see.
    Missing(String),
    /// The SLO of this id belongs to an environment the caller may not see.
    OutOfScope(String),
    Store(StoreError),
}

impl From<StoreError> for NotDone {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
    }
}

impl NotDone {
    fn answer(self) -> ApiError {
        match self {
            Self::Missing(id) => not_found(format!("no SLO {id}")),
            Self::OutOfScope(id) => forbidden(format!(
                "You can not change the SLO {id}: it is for an environment that you may not act in. \
                 Ask an admin for access to it."
            )),
            Self::Store(error) => store_error(error),
        }
    }
}

/// Run `job` on the single writer of the daemon and give back what it
/// returns.
async fn on_writer<T: Send + 'static>(
    state: &ApiState,
    job: impl FnOnce(&Writer) -> T + Send + 'static,
) -> Result<T, ApiError> {
    let Some(ingest) = state.ingest_handle() else {
        return Err(unavailable("SLO writes are not wired (no ingest handle)"));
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
    done.ok_or_else(|| internal("the SLO write did not run".into()))
}

/// What a write of an SLO answers.
fn answer(id: &str, saved: SloSaved) -> Value {
    json!({
        "id": id,
        "version": saved.version,
        "status": saved.status,
        "added": saved.added,
    })
}

/// Count the days of the window of version `version` of `slo` from the
/// telemetry the lake holds, and keep them. A read or a write that fails
/// has logged its error already; the reason says which step it was.
async fn count_days(state: &ApiState, slo: SloDefinition, version: i64) -> Result<(), String> {
    let now = now_ns();
    let (first, last) = window_of(&slo, now);
    let key = SloDayKey {
        slo_id: slo.id().to_string(),
        version,
        environment: slo.environment().map(str::to_string),
    };
    let days = with_reader(&state.db_path, move |reader| {
        reader
            .count_slo_days(&slo, first, last)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|_| "the telemetry could not be read".to_string())?;
    on_writer(state, move |writer| writer.store_slo_days(&key, &days, now))
        .await
        .map_err(|_| "the writer did not run".to_string())?
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// After a write that added a version: count its days, and drop the
/// answers built before it. Days not counted now are counted by the next
/// pass of the day job.
async fn after_write(state: &ApiState, slo: SloDefinition, saved: SloSaved) {
    if !saved.added {
        return;
    }
    if let Err(reason) = count_days(state, slo, saved.version).await {
        tracing::warn!(
            name: "slo.days.not_counted",
            { error.message = %reason },
            "the days of the new SLO version are left to the next pass of the day job"
        );
    }
    // An SLO is a node of the Star Map, and an active one counts for DORA.
    state.starmap_cache.clear();
    state.score_runtime().invalidate();
}

/// `POST /api/slos`: see the module docs.
pub(crate) async fn save(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Json(body): Json<Value>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let slo = definition_of(body)?;
    check_environment(&principal, slo.environment())?;
    let kept = slo.clone();
    let saved = on_writer(&state, move |writer| -> Result<SloSaved, NotDone> {
        let newest = writer.newest_slo(kept.id())?;
        if let Some(newest) = newest {
            if !visible(&principal, newest.definition.environment()) {
                return Err(NotDone::OutOfScope(kept.id().to_string()));
            }
        }
        Ok(writer.save_slo_draft(&kept, &principal.username, now_ns())?)
    })
    .await?
    .map_err(NotDone::answer)?;
    let status = if saved.added {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    let body = answer(slo.id(), saved);
    after_write(&state, slo, saved).await;
    Ok((status, Json(body)))
}

/// What an approver decides on an SLO.
#[derive(Clone, Copy)]
enum Decision {
    Activate,
    Retire,
}

async fn decide(
    state: &ApiState,
    principal: Principal,
    id: String,
    decision: Decision,
) -> Result<Json<Value>, ApiError> {
    let wanted = id.clone();
    let (saved, slo) = on_writer(state, move |writer| -> Result<_, NotDone> {
        let newest = writer
            .newest_slo(&wanted)?
            .filter(|newest| visible(&principal, newest.definition.environment()))
            .ok_or_else(|| NotDone::Missing(wanted.clone()))?;
        let by = &principal.username;
        let now = now_ns();
        let saved = match decision {
            Decision::Activate => {
                let approval = if principal.synthetic {
                    Approval::Open
                } else {
                    Approval::SecondPerson
                };
                writer.activate_slo(&wanted, by, approval, now)?
            }
            Decision::Retire => writer.retire_slo(&wanted, by, now)?,
        };
        Ok((saved, newest.definition))
    })
    .await?
    .map_err(NotDone::answer)?;
    let body = answer(&id, saved);
    after_write(state, slo, saved).await;
    Ok(Json(body))
}

/// `POST /api/slos/{id}/activate`: see the module docs.
pub(crate) async fn activate(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    decide(&state, principal, id, Decision::Activate).await
}

/// `POST /api/slos/{id}/retire`: see the module docs.
pub(crate) async fn retire(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    decide(&state, principal, id, Decision::Retire).await
}

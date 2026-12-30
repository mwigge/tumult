//! The major ICT-related incidents of a financial entity (DORA gap G8):
//! the reports it sent to its competent authority, imported into the lake,
//! and what each incident links to in Tumult.
//!
//! * `POST /api/incidents/import?format=&lei=&reference=&submitted_at=&link=`
//!   (Operator): one file in the body, at most [`IMPORT_MAX_BYTES`].
//!   `format` is `tumult` (`tumult.incidents/v1`), `fi-se-v2` (a report to
//!   Finansinspektionen, Sweden) or `cssf-dictir-v1` (a report to the
//!   CSSF, Luxembourg). A report sent after now, by a time its file or
//!   the request gives, refuses the file. For a report to an authority,
//!   `lei` names the affected entity and may be given once for each
//!   entity the report names: the report is imported once for each.
//!   `reference` (field 2.1) and `submitted_at` (RFC 3339) state what the
//!   report does not. Each `link=<kind>=<target>` links each incident of
//!   the file to a function, service, workload or test. The write runs on
//!   the single writer: the legal entity of each file, and each function a
//!   link names, must be in the register the lake keeps, and nothing is
//!   stored when one is not. The answer says, per incident, whether the
//!   import `created` it, `updated` it with a version or a link, or found
//!   it all kept already (`duplicate`). Its `warnings` name each test link
//!   that no run or manual record names yet: a test link names an
//!   experiment by its title.
//! * `GET /api/incidents?lei=`: the incidents of one legal entity, each as
//!   its newest versions give it, with its links. Without `lei`, of the
//!   first legal entity of the register. The answer has the incident
//!   `feed` of the DORA score with the newest import, and each incident
//!   its `state`: whether it is closed, whether a linked test ran before
//!   it, how late each late report is (`late`), and each report sent after
//!   its deadline by a time its file does not give (`time_not_given`), as
//!   the score reads them now. An incident the score does not read has no
//!   state, and `not_scored` says why.
//! * `GET /api/incidents/{lei}/{ref}`: one incident with its `state` and
//!   its `history`, each version in the order it was sent, with whether
//!   its file gives the time it was sent (`time_given`).
//! * `POST /api/incidents/{lei}/{ref}/links {"kind", "target"}` and
//!   `DELETE /api/incidents/{lei}/{ref}/links?kind=&target=` (Operator):
//!   add or remove a link of a kept incident. An added target is checked
//!   as an import checks it, with the same `warnings`; a removal is not
//!   checked, so any stored link can go.
//!
//! The causes that a person confirms are in `causes.rs`.
//!
//! The incidents that a connector reads from an incident tool, such as
//! `PagerDuty`, are in the list apart, in `from_tools`: a legal entity
//! reported none of them. Each has the `test` it leads to, as an alert has.
//! In a path `tool:` and the name of the connector stand in the place of the
//! LEI, and the answer has `tool_incident` in the place of `incident`. Their
//! links are changed by the same two routes.
//!
//! The text of an incident is confidential. Operator and up read every
//! field and record (`"view": "full"`). A Viewer reads the ids, stages,
//! dates and links (`"view": "outline"`). An incident belongs to a legal
//! entity, not to an environment, so the auth layer refuses a user with
//! environment scopes, as for the other global resources. The `state` and
//! the `feed` hold no text, so every role reads them.

pub(crate) mod causes;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::{Extension, Json};
use chrono::DateTime;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use tumult_auth::Role;
use tumult_compliance::dora::incident as derived;
use tumult_compliance::dora::loader::{self, LoadError, Loaded, Request};
use tumult_compliance::dora::model::{Incident, Obligation, Workload};
use tumult_compliance::dora::HouseParams;
use tumult_core::compliance::incidents::adapters::{self, Adapted, Options};
use tumult_core::compliance::incidents::{
    self, records_to_json, FieldKind, FieldValue, Fields, IncidentFile, IncidentFileError,
    LinkKind, Links, Record, SourceFormat, FIELDS,
};
use tumult_ingest::Batch;
use tumult_lake::{
    IctRegister, ImportedIncident, IncidentImport, IncidentLink, IncidentOutcome, IncidentVersion,
    LatestIncident, LinkChange, Reader, StoreError, StoredImport, Writer,
};

use crate::auth::Principal;
use crate::error::{bad_request, not_found, store_error, unavailable, ApiError};
use crate::sql_util::{internal, now_ns, with_reader};
use crate::ApiState;

mod tools;

/// The largest file an import reads, in bytes: 4 MiB. A larger body is
/// refused with 413 before it is read.
pub const IMPORT_MAX_BYTES: usize = 4 * 1024 * 1024;

/// The formats a request names.
const FORMATS: &str = "tumult, fi-se-v2, cssf-dictir-v1";

const NOT_UTF8: &str = "the file is not UTF-8";

/// Why options of a report to an authority do not go with a file of
/// `tumult.incidents/v1`.
const STATED_BY_THE_FILE: &str = "lei, reference and submitted_at are for a file of an \
     authority; a file of tumult.incidents/v1 states them itself";

/// An import as its query asks for it.
#[derive(Debug)]
struct ImportRequest {
    format: SourceFormat,
    /// The affected entities to import a report of an authority for, one
    /// import each. Empty: the one entity the report names.
    leis: Vec<String>,
    /// What the request states that a report of an authority may not.
    options: Options,
    /// The links each incident of the file gets.
    links: Vec<(LinkKind, String)>,
}

impl ImportRequest {
    /// The request of the query `pairs`. A field it does not know, or a
    /// field of one value given twice, refuses it.
    fn parse(pairs: Vec<(String, String)>) -> Result<Self, String> {
        let mut format = None;
        let mut leis: Vec<String> = Vec::new();
        let mut options = Options::default();
        let mut links = Vec::new();
        for (key, value) in pairs {
            match key.as_str() {
                "format" => once(&mut format, &key, source_format(&value)?)?,
                "reference" => once(&mut options.reference, &key, value)?,
                "submitted_at" => once(&mut options.submitted_at_ns, &key, time_ns(&value)?)?,
                "lei" if leis.contains(&value) => {
                    return Err(format!("lei {value} is given twice"));
                }
                "lei" => leis.push(value),
                "link" => links.push(query_link(&value)?),
                _ => {
                    return Err(format!(
                        "'{key}' is not a field of an import; it takes format, lei, \
                         reference, submitted_at and link"
                    ))
                }
            }
        }
        let format = format.ok_or_else(|| format!("format is missing: give one of {FORMATS}"))?;
        let states = !leis.is_empty() || options != Options::default();
        if format == SourceFormat::TumultV1 && states {
            return Err(STATED_BY_THE_FILE.to_string());
        }
        Ok(Self {
            format,
            leis,
            options,
            links,
        })
    }
}

/// Put `value` in `slot`, unless the field `key` was given before.
fn once<T>(slot: &mut Option<T>, key: &str, value: T) -> Result<(), String> {
    if slot.is_some() {
        return Err(format!("{key} is given twice"));
    }
    *slot = Some(value);
    Ok(())
}

fn source_format(name: &str) -> Result<SourceFormat, String> {
    match name {
        "tumult" => Ok(SourceFormat::TumultV1),
        "fi-se-v2" => Ok(SourceFormat::FiSeV2),
        "cssf-dictir-v1" => Ok(SourceFormat::CssfDictirV1),
        _ => Err(format!("format '{name}' is not one of {FORMATS}")),
    }
}

/// The time `text` states, in nanoseconds since the Unix epoch.
fn time_ns(text: &str) -> Result<i64, String> {
    DateTime::parse_from_rfc3339(text)
        .ok()
        .and_then(|time| time.timestamp_nanos_opt())
        .ok_or_else(|| format!("submitted_at '{text}' is not a time like 2026-03-02T12:30:00Z"))
}

/// What a request says when it names a kind of link that does not exist.
fn kinds() -> String {
    let names: Vec<&str> = LinkKind::ALL.iter().map(|kind| kind.as_str()).collect();
    format!("the kind is one of {}", names.join(", "))
}

/// A link of the query: `<kind>=<target>`, with the target checked as a
/// file has it checked.
fn query_link(text: &str) -> Result<(LinkKind, String), String> {
    let Some((kind, target)) = text.split_once('=') else {
        return Err(format!("link '{text}' is not kind=target"));
    };
    let kind = LinkKind::parse(kind).ok_or_else(|| format!("link '{text}': {}", kinds()))?;
    if target.trim().is_empty() {
        return Err(format!("link '{text}' names no target"));
    }
    kind.check_target(target)
        .map_err(|reason| format!("link '{text}': {reason}"))?;
    Ok((kind, target.to_string()))
}

/// Why `target` is no function of the legal entity `lei` in `register`,
/// with what to fix, or `None` when it is one of its functions.
fn unknown_function(register: &IctRegister, lei: &str, target: &str) -> Option<String> {
    let own: Vec<&str> = register
        .functions
        .iter()
        .filter(|function| function.lei == lei)
        .map(|function| function.function_id.as_str())
        .collect();
    if own.contains(&target) {
        return None;
    }
    let fix = if own.is_empty() {
        "it has no function there: add one to functions in the org file first".to_string()
    } else {
        format!(
            "link one of its functions ({}), or add it to functions in the org file first",
            own.join(", ")
        )
    };
    Some(format!(
        "function '{target}' is not in the register of the legal entity {lei}: {fix}"
    ))
}

/// The first function link of `files` that the register does not hold,
/// named with its incident.
fn unknown_function_of(register: &IctRegister, files: &[IncidentFile]) -> Option<String> {
    files.iter().find_map(|file| {
        file.incidents.iter().find_map(|incident| {
            incident.links.functions.iter().find_map(|target| {
                unknown_function(register, &file.lei, target)
                    .map(|why| format!("incident {}: {why}", incident.reference))
            })
        })
    })
}

/// The files of `text`, as `request` reads it: one, or one for each LEI
/// the request gives.
fn files(request: &ImportRequest, text: &str) -> Result<Vec<IncidentFile>, IncidentFileError> {
    type Adapter = fn(&[u8], &Options) -> Result<Adapted, IncidentFileError>;
    let adapter: Adapter = match request.format {
        SourceFormat::TumultV1 => return Ok(vec![incidents::parse(text)?]),
        SourceFormat::FiSeV2 => adapters::fi_se_v2,
        SourceFormat::CssfDictirV1 => adapters::cssf_dictir_v1,
    };
    let leis: Vec<Option<String>> = if request.leis.is_empty() {
        vec![None]
    } else {
        request.leis.iter().cloned().map(Some).collect()
    };
    leis.into_iter()
        .map(|lei| {
            let options = Options {
                lei,
                ..request.options.clone()
            };
            adapter(text.as_bytes(), &options).map(|adapted| adapted.file)
        })
        .collect()
}

/// Put each of `links` onto each incident of `files`.
fn link_each(files: &mut [IncidentFile], links: &[(LinkKind, String)]) {
    for incident in files.iter_mut().flat_map(|file| file.incidents.iter_mut()) {
        for (kind, target) in links {
            targets(&mut incident.links, *kind).push(target.clone());
        }
    }
}

fn targets(links: &mut Links, kind: LinkKind) -> &mut Vec<String> {
    match kind {
        LinkKind::Function => &mut links.functions,
        LinkKind::Service => &mut links.services,
        LinkKind::Workload => &mut links.workloads,
        LinkKind::Test => &mut links.tests,
    }
}

/// Why the writer kept no import, or no link.
enum NotKept {
    /// The register does not name this legal entity of a file.
    Unregistered(String),
    /// A link names a function the register does not hold: why, and what
    /// to fix.
    UnknownFunction(String),
    Store(StoreError),
}

impl NotKept {
    fn into_api(self) -> ApiError {
        match self {
            Self::Unregistered(lei) => bad_request(format!(
                "legal entity {lei} is not in the register; add it to legal_entities in the \
                 org file first"
            )),
            Self::UnknownFunction(why) => bad_request(why),
            Self::Store(e) => store_error(e),
        }
    }
}

/// One file as the writer kept it.
struct Kept {
    import: IncidentImport,
    file: IncidentFile,
    incidents: Vec<ImportedIncident>,
}

/// Keep each of `files` as an import like `like`, each with an id of its
/// own, once the register names the legal entity of every file and each
/// function a link names.
fn keep(
    writer: &Writer,
    like: &IncidentImport,
    files: Vec<IncidentFile>,
) -> Result<Vec<Kept>, NotKept> {
    let register = writer.ict_register().map_err(NotKept::Store)?;
    let registered = |lei: &str| register.legal_entities.iter().any(|e| e.lei == lei);
    if let Some(file) = files.iter().find(|file| !registered(&file.lei)) {
        return Err(NotKept::Unregistered(file.lei.clone()));
    }
    if let Some(why) = unknown_function_of(&register, &files) {
        return Err(NotKept::UnknownFunction(why));
    }
    files
        .into_iter()
        .map(|file| {
            let import = IncidentImport {
                import_id: uuid::Uuid::new_v4().to_string(),
                ..like.clone()
            };
            let incidents = writer
                .record_incident_import(&import, &file)
                .map_err(NotKept::Store)?;
            Ok(Kept {
                import,
                file,
                incidents,
            })
        })
        .collect()
}

/// Run `job` on the single writer of the daemon and give back what it
/// returns.
async fn on_writer<T: Send + 'static>(
    state: &ApiState,
    job: impl FnOnce(&Writer) -> T + Send + 'static,
) -> Result<T, ApiError> {
    let Some(ingest) = state.ingest_handle() else {
        return Err(unavailable(
            "incident writes are not wired (no ingest handle)",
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
    done.ok_or_else(|| internal("the incident write did not run".into()))
}

fn outcome_name(outcome: IncidentOutcome) -> &'static str {
    match outcome {
        IncidentOutcome::Created => "created",
        IncidentOutcome::Updated => "updated",
        IncidentOutcome::Duplicate => "duplicate",
    }
}

/// What an import or a link says of a test link that no run or manual
/// record names yet: kept, but it closes nothing until such a test comes.
fn unmatched_test(test: &str) -> String {
    format!(
        "test '{test}' matches no run or manual record yet: a test link names an experiment \
         by its title, and the incident closes once a run of that title passes"
    )
}

/// A warning for each of `tests` that no run or manual record of the
/// legal entity `lei` names, as the score reads them now.
fn test_warnings(
    reader: &Reader,
    scoring: &Scoring,
    lei: &str,
    tests: &[String],
) -> Result<Vec<String>, String> {
    if tests.is_empty() {
        return Ok(Vec::new());
    }
    let Some(loaded) = scoring.load(reader, lei)? else {
        return Ok(Vec::new());
    };
    Ok(tests
        .iter()
        .filter(|test| !derived::test_known(&loaded.inputs.evidence, test))
        .map(|test| unmatched_test(test))
        .collect())
}

/// The test links of the incidents of each kept file, once each, by the
/// legal entity of the file.
fn kept_tests(kept: &[Kept]) -> Vec<(String, Vec<String>)> {
    kept.iter()
        .map(|kept| {
            let mut tests: Vec<String> = Vec::new();
            let linked = kept.file.incidents.iter().flat_map(|i| &i.links.tests);
            for test in linked {
                if !tests.contains(test) {
                    tests.push(test.clone());
                }
            }
            (kept.file.lei.clone(), tests)
        })
        .collect()
}

fn import_answer(
    format: SourceFormat,
    file_sha256: &str,
    kept: &[Kept],
    warnings: Vec<String>,
) -> Value {
    let imports: Vec<Value> = kept
        .iter()
        .map(|kept| {
            let incidents: Vec<Value> = kept
                .incidents
                .iter()
                .map(|incident| {
                    json!({
                        "reference": incident.reference,
                        "outcome": outcome_name(incident.outcome),
                    })
                })
                .collect();
            json!({
                "import_id": kept.import.import_id,
                "lei": kept.file.lei,
                "period": {
                    "from": kept.file.period.from.to_string(),
                    "to": kept.file.period.to.to_string(),
                },
                "dropped": kept.file.dropped,
                "incidents": incidents,
            })
        })
        .collect();
    json!({
        "source_format": format.as_str(),
        "file_sha256": file_sha256,
        "imports": imports,
        "warnings": warnings,
    })
}

/// `POST /api/incidents/import`: see the module docs.
pub(crate) async fn import(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Query(pairs): Query<Vec<(String, String)>>,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    let request = ImportRequest::parse(pairs).map_err(bad_request)?;
    let text = std::str::from_utf8(&body).map_err(|_| bad_request(NOT_UTF8))?;
    let mut files = files(&request, text).map_err(|e| bad_request(e.to_string()))?;
    let imported_at_ns = now_ns();
    for file in &files {
        file.check_sent_before(imported_at_ns)
            .map_err(|e| bad_request(e.to_string()))?;
    }
    link_each(&mut files, &request.links);
    let file_sha256 = tumult_auth::sha256_hex(text);
    let like = IncidentImport {
        import_id: String::new(),
        source_format: request.format,
        file_sha256: file_sha256.clone(),
        imported_by: principal.username.clone(),
        imported_at_ns,
    };
    let kept = on_writer(&state, move |writer| keep(writer, &like, files))
        .await?
        .map_err(NotKept::into_api)?;
    tracing::info!(
        name: "incidents.imported",
        {
            user.name = %principal.username,
            resilience.incident.source_format = request.format.as_str(),
            resilience.incident.imports = kept.len(),
        },
        "incident file imported"
    );
    let scoring = Scoring::of(&state)?;
    let tests = kept_tests(&kept);
    let warnings = with_reader(&state.db_path, move |reader| {
        let mut warnings = Vec::new();
        for (lei, tests) in &tests {
            warnings.extend(test_warnings(reader, &scoring, lei, tests)?);
        }
        Ok(warnings)
    })
    .await?;
    Ok(Json(import_answer(
        request.format,
        &file_sha256,
        &kept,
        warnings,
    )))
}

/// How much of an incident the caller reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum View {
    /// Every field and record: Operator and up.
    Full,
    /// The ids, stages, dates and links: a Viewer.
    Outline,
}

impl View {
    fn of(principal: &Principal) -> Self {
        if principal.role >= Role::Operator {
            return Self::Full;
        }
        Self::Outline
    }

    fn name(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Outline => "outline",
        }
    }

    /// Add `fields` and `records` to `entry` when the view shows text.
    fn add_text(self, entry: &mut Value, fields: &Fields, records: &[Record]) {
        if self == Self::Outline {
            return;
        }
        entry["fields"] = fields.to_json();
        entry["records"] = records_to_json(records);
    }
}

/// A time as the file format writes it: UTC, to the second, with `Z`.
fn time(ns: i64) -> Value {
    FieldValue::Time(ns).to_json()
}

/// The fields of `fields` that hold a date and time, by number.
fn dates(fields: &Fields) -> Value {
    let dates: Map<String, Value> = FIELDS
        .iter()
        .filter(|spec| spec.kind == FieldKind::Time)
        .filter_map(|spec| {
            fields
                .get(spec.id)
                .map(|value| (spec.id.to_string(), value.to_json()))
        })
        .collect();
    Value::Object(dates)
}

fn link_json(link: &IncidentLink) -> Value {
    json!({
        "kind": link.kind.as_str(),
        "target": link.target,
        "added_by": link.added_by,
        "added_at": time(link.added_at_ns),
        "import_id": link.import_id,
    })
}

/// An incident as its newest versions give it, with its links among
/// `links` and the state the score derives of it.
fn summary(
    incident: &LatestIncident,
    links: &[IncidentLink],
    view: View,
    scored: &Derived,
) -> Value {
    let state = scored.state(&incident.reference);
    let links: Vec<Value> = links
        .iter()
        .filter(|link| link.reference == incident.reference)
        .map(link_json)
        .collect();
    let mut summary = json!({
        "reference": incident.reference,
        "authority_reference": incident.fields.authority_reference(),
        "stage": incident.stage.as_str(),
        "major": incident.major,
        "submitted_at": time(incident.submitted_at_ns),
        "versions": incident.versions,
        "dates": dates(&incident.fields),
        "links": links,
        "state": state,
        "not_scored": scored.not_scored(&incident.reference),
    });
    view.add_text(&mut summary, &incident.fields, &incident.records);
    summary
}

/// The name of the incident feed among the feeds of the DORA score.
const INCIDENT_FEED: &str = "incident";

/// What the DORA score reads now, taken from the score runtime as the
/// DORA routes take it: the house parameters, the workloads of the
/// manifests and whether proof days count.
struct Scoring {
    params: Arc<HouseParams>,
    workloads: Arc<Vec<Workload>>,
    proof_days: bool,
    now_ns: i64,
}

impl Scoring {
    fn of(state: &ApiState) -> Result<Self, ApiError> {
        let runtime = state.score_runtime();
        Ok(Self {
            params: runtime.view().params,
            workloads: runtime.workloads().map_err(internal)?,
            proof_days: runtime.proof_days(),
            now_ns: now_ns(),
        })
    }

    /// The legal entity `lei` as the score reads it now, or `None` when
    /// the register does not hold it.
    fn load(&self, reader: &Reader, lei: &str) -> Result<Option<Loaded>, String> {
        let request = Request {
            envs: &[],
            lei: Some(lei),
            profile: None,
            as_of_ns: self.now_ns,
            workloads: &self.workloads,
            proof_days: self.proof_days,
        };
        match loader::load(reader, request, &self.params) {
            Ok(loaded) => Ok(Some(loaded)),
            Err(LoadError::Store(e)) => Err(e),
            Err(LoadError::UnknownLei(_) | LoadError::Profile(_)) => Ok(None),
        }
    }
}

/// Why the score reads no incident of a legal entity it does not hold.
const NOT_REGISTERED: &str = "the legal entity is not in the register";

/// What the score derives of the incidents of one legal entity: its
/// incident feed, the state of each incident by reference, and why an
/// incident has no state. The feed and the states are null for a legal
/// entity the register does not hold.
#[derive(Default)]
struct Derived {
    feed: Value,
    states: BTreeMap<String, Value>,
    /// Why an incident of a legal entity the score reads has no state, by
    /// reference.
    not_scored: BTreeMap<String, String>,
    /// Why no incident has a state, when the score does not read the
    /// legal entity.
    entity_not_scored: Option<&'static str>,
}

impl Derived {
    fn of(
        reader: &Reader,
        lei: &str,
        links: &[IncidentLink],
        scoring: &Scoring,
    ) -> Result<Self, String> {
        let Some(loaded) = scoring.load(reader, lei)? else {
            return Ok(Self {
                entity_not_scored: Some(NOT_REGISTERED),
                ..Self::default()
            });
        };
        let versions = reader.incident_versions(lei).map_err(|e| e.to_string())?;
        let imports = reader.incident_imports(lei).map_err(|e| e.to_string())?;
        let states = states(&versions, links, &loaded, scoring.now_ns);
        Ok(Self {
            feed: feed_json(&loaded, &imports),
            not_scored: not_sent_yet(&versions, &states),
            states,
            entity_not_scored: None,
        })
    }

    fn state(&self, reference: &str) -> Value {
        self.states.get(reference).cloned().unwrap_or_default()
    }

    /// Why the incident `reference` has no state, or null when it has one.
    fn not_scored(&self, reference: &str) -> Value {
        if self.states.contains_key(reference) {
            return Value::Null;
        }
        self.not_scored
            .get(reference)
            .map(String::as_str)
            .or(self.entity_not_scored)
            .map_or(Value::Null, Value::from)
    }
}

/// Why each incident of `versions` that has no state in `states` is not
/// scored: none of its reports counts as sent by now.
fn not_sent_yet(
    versions: &[IncidentVersion],
    states: &BTreeMap<String, Value>,
) -> BTreeMap<String, String> {
    let mut first: BTreeMap<&str, i64> = BTreeMap::new();
    for version in versions
        .iter()
        .filter(|v| !states.contains_key(&v.reference))
    {
        let at = first
            .entry(&version.reference)
            .or_insert(version.report.submitted_at_ns);
        *at = (*at).min(version.report.submitted_at_ns);
    }
    first
        .into_iter()
        .map(|(reference, at)| {
            let when = DateTime::from_timestamp_nanos(at).format("%Y-%m-%d %H:%M UTC");
            let why = format!("its first report counts as sent at {when}, after now");
            (reference.to_string(), why)
        })
        .collect()
}

/// The incident feed as the score reads it, with the newest import of the
/// legal entity.
fn feed_json(loaded: &Loaded, imports: &[StoredImport]) -> Value {
    let feed = loaded.feeds.iter().find(|feed| feed.name == INCIDENT_FEED);
    let last = imports
        .iter()
        .max_by_key(|stored| stored.import.imported_at_ns)
        .map(|stored| {
            json!({
                "import_id": stored.import.import_id,
                "imported_at": time(stored.import.imported_at_ns),
                "imported_by": stored.import.imported_by,
                "source_format": stored.import.source_format.as_str(),
                "period": {
                    "from": stored.period.from.to_string(),
                    "to": stored.period.to.to_string(),
                },
                "incidents": stored.incident_count,
            })
        });
    json!({
        "connected": feed.is_some_and(|feed| feed.connected),
        "reason": feed.and_then(|feed| feed.reason),
        "last_import": last,
    })
}

/// The state of each incident of the lake rows at `now_ns`, by reference:
/// whether every linked test passed after it, whether a linked test ran
/// before it, how late each late report is, and each report sent after
/// its deadline by a time the files do not give, as the score reads them.
fn states(
    versions: &[IncidentVersion],
    links: &[IncidentLink],
    loaded: &Loaded,
    now_ns: i64,
) -> BTreeMap<String, Value> {
    let evidence = &loaded.inputs.evidence;
    derived::from_lake(versions, links, now_ns)
        .iter()
        .map(|incident| {
            let said = |say: fn(&Incident, &Obligation, i64) -> Option<String>| -> Vec<String> {
                incident
                    .obligations
                    .iter()
                    .filter_map(|obligation| say(incident, obligation, now_ns))
                    .collect()
            };
            let state = json!({
                "closed": derived::closed(incident, evidence, now_ns),
                "tested_before": derived::previously_tested(incident, evidence),
                "late": said(derived::late),
                "time_not_given": said(derived::time_not_given),
            });
            (incident.id.clone(), state)
        })
        .collect()
}

fn version_json(version: &IncidentVersion, view: View) -> Value {
    let mut entry = json!({
        "stage": version.report.stage.as_str(),
        "submitted_at": time(version.report.submitted_at_ns),
        "recorded_at": time(version.recorded_at_ns),
        "authority_reference": version.authority_reference,
        "import_id": version.import_id,
        "source": version.source,
        "content_sha256": version.content_sha256,
        "time_given": version.report.time_given,
    });
    view.add_text(&mut entry, &version.report.fields, &version.report.records);
    entry
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ListQuery {
    lei: Option<String>,
}

/// The LEI of the first legal entity of the register, if it has one.
fn first_entity(reader: &Reader) -> Result<Option<String>, StoreError> {
    let register = reader.ict_register()?;
    Ok(register.legal_entities.into_iter().next().map(|e| e.lei))
}

fn list_of(
    reader: &Reader,
    lei: Option<String>,
    view: View,
    scoring: &Scoring,
) -> Result<Value, String> {
    let lei = match lei {
        Some(lei) => Some(lei),
        None => first_entity(reader).map_err(|e| e.to_string())?,
    };
    let Some(lei) = lei else {
        return Ok(json!({"lei": null, "view": view.name(), "incidents": []}));
    };
    let links = reader.incident_links(&lei).map_err(|e| e.to_string())?;
    let scored = Derived::of(reader, &lei, &links, scoring)?;
    let incidents: Vec<Value> = reader
        .latest_incidents(&lei)
        .map_err(|e| e.to_string())?
        .iter()
        .map(|incident| summary(incident, &links, view, &scored))
        .collect();
    Ok(json!({
        "lei": lei,
        "view": view.name(),
        "feed": scored.feed,
        "incidents": incidents,
    }))
}

/// `GET /api/incidents`: see the module docs.
pub(crate) async fn list(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Query(query): Query<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    let view = View::of(&principal);
    let scoring = Scoring::of(&state)?;
    let mut answer = with_reader(&state.db_path, move |reader| {
        list_of(reader, query.lei, view, &scoring)
    })
    .await?;
    answer["from_tools"] = tools::list(&state, view).await?;
    Ok(Json(answer))
}

/// One incident with its history, or `None` when the lake keeps no
/// version of it.
fn detail_of(
    reader: &Reader,
    lei: &str,
    reference: &str,
    view: View,
    scoring: &Scoring,
) -> Result<Option<Value>, String> {
    let latest = reader.latest_incidents(lei).map_err(|e| e.to_string())?;
    let Some(incident) = latest.iter().find(|i| i.reference == reference) else {
        return Ok(None);
    };
    let links = reader.incident_links(lei).map_err(|e| e.to_string())?;
    let scored = Derived::of(reader, lei, &links, scoring)?;
    let mut detail = summary(incident, &links, view, &scored);
    let history: Vec<Value> = reader
        .incident_versions(lei)
        .map_err(|e| e.to_string())?
        .iter()
        .filter(|version| version.reference == reference)
        .map(|version| version_json(version, view))
        .collect();
    detail["history"] = Value::from(history);
    Ok(Some(detail))
}

fn no_incident(lei: &str, reference: &str) -> ApiError {
    not_found(match tumult_lake::connector_of(lei) {
        Some(connector) => format!("no incident '{reference}' of the connector {connector}"),
        None => format!("no incident '{reference}' of the legal entity {lei}"),
    })
}

/// `GET /api/incidents/{lei}/{ref}`: see the module docs.
pub(crate) async fn detail(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Path((lei, reference)): Path<(String, String)>,
) -> Result<Json<Value>, ApiError> {
    let view = View::of(&principal);
    if tools::is_a_tool(&lei) {
        return Ok(Json(tools::detail(&state, lei, reference, view).await?));
    }
    let scoring = Scoring::of(&state)?;
    let (at, of) = (lei.clone(), reference.clone());
    let found = with_reader(&state.db_path, move |reader| {
        detail_of(reader, &at, &of, view, &scoring)
    })
    .await?;
    let Some(incident) = found else {
        return Err(no_incident(&lei, &reference));
    };
    Ok(Json(
        json!({"lei": lei, "view": view.name(), "incident": incident}),
    ))
}

/// A link to add, or to remove: the body of the add, the query of the
/// removal.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LinkRequest {
    kind: String,
    target: String,
}

impl LinkRequest {
    fn checked(self) -> Result<(LinkKind, String), ApiError> {
        let Some(kind) = LinkKind::parse(&self.kind) else {
            return Err(bad_request(format!("kind '{}': {}", self.kind, kinds())));
        };
        if self.target.trim().is_empty() {
            return Err(bad_request("the target is empty"));
        }
        Ok((kind, self.target))
    }
}

/// Whether a change of a link of the incident `reference` of `lei`
/// changed a row; a 404 when the lake keeps no such incident.
fn changed(change: LinkChange, lei: &str, reference: &str) -> Result<bool, ApiError> {
    match change {
        LinkChange::NoIncident => Err(no_incident(lei, reference)),
        LinkChange::Changed => Ok(true),
        LinkChange::Unchanged => Ok(false),
    }
}

/// Add `link` to the kept incident of `lei` it names, once the register
/// holds the function a function link names.
fn add_checked(writer: &Writer, lei: &str, link: &IncidentLink) -> Result<LinkChange, NotKept> {
    if link.kind == LinkKind::Function {
        let register = writer.ict_register().map_err(NotKept::Store)?;
        if let Some(why) = unknown_function(&register, lei, &link.target) {
            return Err(NotKept::UnknownFunction(why));
        }
    }
    writer.add_incident_link(lei, link).map_err(NotKept::Store)
}

/// `POST /api/incidents/{lei}/{ref}/links`: see the module docs.
pub(crate) async fn add_link(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Path((lei, reference)): Path<(String, String)>,
    Json(request): Json<LinkRequest>,
) -> Result<Json<Value>, ApiError> {
    let (kind, target) = request.checked()?;
    kind.check_target(&target).map_err(bad_request)?;
    let scoring = Scoring::of(&state)?;
    let tests: Vec<String> = (kind == LinkKind::Test)
        .then(|| target.clone())
        .into_iter()
        .collect();
    let link = IncidentLink {
        reference: reference.clone(),
        kind,
        target,
        added_by: principal.username.clone(),
        added_at_ns: now_ns(),
        import_id: None,
    };
    let at = lei.clone();
    let change = on_writer(&state, move |writer| add_checked(writer, &at, &link))
        .await?
        .map_err(NotKept::into_api)?;
    let added = changed(change, &lei, &reference)?;
    tracing::info!(
        name: "incidents.link.added",
        {
            user.name = %principal.username,
            resilience.incident.reference = %reference,
            resilience.incident.link_added = added,
        },
        "incident link added"
    );
    let at = lei.clone();
    let warnings = with_reader(&state.db_path, move |reader| {
        test_warnings(reader, &scoring, &at, &tests)
    })
    .await?;
    Ok(Json(json!({ "added": added, "warnings": warnings })))
}

/// `DELETE /api/incidents/{lei}/{ref}/links`: see the module docs.
pub(crate) async fn remove_link(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Path((lei, reference)): Path<(String, String)>,
    Query(request): Query<LinkRequest>,
) -> Result<Json<Value>, ApiError> {
    let (kind, target) = request.checked()?;
    let (at, of) = (lei.clone(), reference.clone());
    let change = on_writer(&state, move |writer| {
        writer.remove_incident_link(&at, &of, kind, &target)
    })
    .await?
    .map_err(store_error)?;
    let removed = changed(change, &lei, &reference)?;
    tracing::info!(
        name: "incidents.link.removed",
        {
            user.name = %principal.username,
            resilience.incident.reference = %reference,
            resilience.incident.link_removed = removed,
        },
        "incident link removed"
    );
    Ok(Json(json!({ "removed": removed })))
}

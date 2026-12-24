//! The evidence behind the DORA view of one legal entity as OSCAL 1.2.1
//! assessment results, for an auditor and the tools that read OSCAL.
//!
//! Tumult gives no verdict on a row, so the document holds no `findings`:
//! an OSCAL finding must state a verdict. It holds what the view holds.
//! The shape, from the outside in:
//!
//! - **The result.** One result for the view. Its props name the legal
//!   entity, its profile, the registry version and the hash of the house
//!   parameters. It starts at the start of the year asked for, or else at
//!   the start of the longest window of the rows, and ends at the time the
//!   view is scored.
//! - **The reviewed controls.** The rows of the registry that apply to the
//!   entity: controls of the Tumult DORA catalog
//!   ([`super::oscal_catalog`]).
//! - **The subjects.** Each function of the view is a component of type
//!   `service`. Each service that supports one is a component of type
//!   `software`. Tumult itself is the tool of the assessment.
//! - **Activities and tasks.** One activity per row says how its evidence
//!   is chosen and links its control. One task per row that binds a
//!   function carries the activity out on those functions.
//! - **Observations.** One per cell of the view: a row and a function. Its
//!   props hold the evidence status of the cell, the expected status and
//!   the value. Its subjects are the function and its services. Its origin
//!   is the task of the row, which is how it links its control. A cell
//!   that is unknown or has no events is kept, with the reason.
//! - **Relevant evidence.** The run or manual record that sets the value of
//!   the cell, and the article view of Tumult, which lists every piece of
//!   evidence behind the cell. A row of incidents, of SLOs or of the
//!   register of information reads no run: it cites each incident, SLO or
//!   import of the register it reads, with what that gives the cell. In
//!   a row of Art. 24 or Art. 25, each active SLO the run named follows
//!   the run, with the band of its test advice when the run started and
//!   the share of its error budget the run burned: why the test ran then
//!   and what it cost. It gives the cell no value. The link to the article
//!   view repeats the view the request asked for: its legal entity,
//!   profile, environment and year.
//! - **Risks.** Each failed test of a function is a risk: open until a
//!   later run of the same test passes, then closed. It points to the
//!   observation of the function on remediation and re-tests (Art. 24(5)).
//! - **The back matter.** Each run and record the document cites, with
//!   links to the API: the journal of a run, a manual record and the check
//!   of its audit chain, an incident, an SLO, and the imports of the
//!   register with the reconciliation of the one in force. And the basis
//!   of the assessment.
//!
//! OSCAL wants the assessment plan that results follow in `import-ap`.
//! Tumult writes no plan: a plan imports a system security plan, which
//! imports a profile, and that chain means nothing in Tumult. So
//! `import-ap` points to the basis in the back matter. The basis says so,
//! and links the catalog and, when one holds exactly the reviewed rows,
//! the profile. It is the closest form the schema allows. The links are
//! the file names the profiles use to import the catalog.
//!
//! The ids follow the rule of the catalog. A thing with a name outside the
//! document has the UUID v5 of that name in
//! [`super::oscal_catalog::namespace`]: `activity/<row>`,
//! `function/<lei>/<id>`, `service/<lei>/<name>`, `evidence/<source>/<id>`,
//! `evidence/incident/<lei>/<reference>`, `tool/tumult` and
//! `platform/tumult`. A statement of the view (a task, an
//! observation, a risk, the basis, the result, the document) has the UUID
//! v5 of its own compact JSON with the nil UUID in its place. So the same
//! view gives the same document, byte for byte.
//!
//! No person is named: no party, no role holder, nobody who entered or
//! checked a record. A link to evidence is relative to the daemon
//! (`/api/...`), so the document names no host.
//!
//! The props in [`crate::oscal::TUMULT_NS`]:
//!
//! | Object | Props |
//! |---|---|
//! | result | `lei`, `profile`, `profile-flag`, `registry-version`, `params-hash`, `year`, `scoped` |
//! | function | `function-id`, `tier`, `registered`, `register-code` |
//! | service | `supports`, `observed` |
//! | activity | `requirement-id` |
//! | observation | `requirement-id`, `function-id`, `state`, `evidence-status`, `expected-status`, `value`, `streak-days` |
//! | relevant evidence | `value`, `age-days`; for an SLO a run named: `slo-id`, `band-at-start`, `budget-burned` |
//! | run or record | `evidence-id`, `source`, `kind`, `exercise-type`, `outcome`, `at` |
//! | incident, SLO or import | `evidence-id`, `source`, `at` |
//! | risk | `function-id`, `evidence-id`, `failed-at`, `re-tests`, `closed-at` |

use std::collections::BTreeMap;

use tumult_core::compliance::{
    Requirement, Selector, EVIDENCE_DISCLAIMER, REQUIREMENTS, REQUIREMENTS_VERSION,
};
use uuid::Uuid;

use super::coverage::{CellState, Matrix, MatrixCell, MatrixRow, Scored};
use super::loader::Loaded;
use super::model::{
    day_of, format_day, Evidence, FeedRecord, FeedSource, Function, Service, SloCost, Source,
    DAY_NS,
};
use super::oscal_catalog::{self, document_uuid, namespace, ExportError, ProfileKind};
use super::report::{cell_state, SCOPE_NOTE};
use super::slo::{self, percent};
use super::status;
use super::year::{function_year, Finding, Year};
use crate::oscal::{
    Activity, AssessmentAssets, AssessmentPlatform, AssessmentResult, AssessmentResults,
    AssessmentResultsDocument, AssessmentSubject, AssociatedActivity, BackMatter, Component,
    ComponentStatus, ControlSelection, ImportAp, Link, Metadata, Observation, Origin, OriginActor,
    Property, RelatedObservation, RelatedTask, RelevantEvidence, Resource, ResultDefinitions,
    ReviewedControls, Risk, Rlink, SelectControl, SelectSubject, SharedDefinitions,
    SubjectReference, Task, UsesComponent, OSCAL_VERSION, RMF_NS,
};

/// Said in the remarks of every document.
const NO_VERDICT: &str = "Tumult gives no verdict on a row, so these results hold no \
     findings. Each observation holds the evidence status of one row for one function, the \
     status the house expects and the evidence behind it. A failed test is a risk until a \
     later run of the same test passes.";
/// What the result holds.
const RESULT: &str = "The evidence of each row of the registry that applies to the legal \
     entity, for each function the row binds, as Tumult holds it at the end of this result.";
/// What the reviewed controls are.
const REVIEWED: &str =
    "The rows of the Tumult DORA catalog that apply to the legal entity under its profile.";
/// Why `import-ap` points into the back matter.
const IMPORT_AP: &str = "Tumult writes no assessment plan. This link goes to the basis of the \
     assessment in the back matter: the catalog of the controls and, when one holds exactly \
     the reviewed rows, the profile.";
/// What the basis of the assessment is.
const BASIS: &str = "Tumult writes no assessment plan and no system security plan. The \
     controls are rows of the Tumult DORA catalog. A profile is linked when it holds exactly \
     the reviewed rows.";
/// The media type of every link to the API and to the catalog files.
const JSON: &str = "application/json";
/// The type of every subject: a component of the result.
const COMPONENT: &str = "component";

/// The assessment results of a DORA view: the view of one legal entity as
/// [`super::report::dora`] serves it, from `loaded` and its `matrix`.
/// `year` is the year the view keeps its evidence to, when it is one.
/// `env` is the environment the request narrowed the view to, when it
/// named one: each link to the article view repeats it.
///
/// # Errors
///
/// [`ExportError`] when the document cannot be written as JSON.
pub fn assessment_results(
    loaded: &Loaded,
    matrix: &Matrix<'_>,
    year: Option<Year>,
    env: Option<&str>,
) -> Result<AssessmentResultsDocument, ExportError> {
    let view = View {
        loaded,
        matrix,
        year,
        env,
    };
    let mut cited = Cited::default();
    let mut tasks = Vec::new();
    let mut observations = Vec::new();
    let mut remediation: BTreeMap<usize, Vec<Uuid>> = BTreeMap::new();
    for row in matrix.rows.iter().filter(|row| !row.cells.is_empty()) {
        let task = view.task(row)?;
        for cell in &row.cells {
            let observation = view.observation(row, cell, task.uuid, &mut cited)?;
            if row.req.selector == Selector::Remediation {
                remediation
                    .entry(cell.function)
                    .or_default()
                    .push(observation.uuid);
            }
            observations.push(observation);
        }
        tasks.push(task);
    }
    let risks = view.risks(&remediation, &mut cited)?;
    let result = view.result(tasks, observations, risks)?;
    let basis = view.basis()?;
    let mut doc = AssessmentResultsDocument {
        assessment_results: AssessmentResults {
            uuid: Uuid::nil(),
            metadata: view.metadata(),
            import_ap: ImportAp {
                href: format!("#{}", basis.uuid),
                remarks: Some(IMPORT_AP.to_owned()),
            },
            local_definitions: Some(SharedDefinitions {
                activities: matrix.rows.iter().map(activity).collect(),
            }),
            results: vec![result],
            back_matter: Some(BackMatter {
                resources: std::iter::once(basis)
                    .chain(cited.resources(view.lei()))
                    .collect(),
            }),
        },
    };
    doc.assessment_results.uuid = document_uuid(&doc)?;
    Ok(doc)
}

/// The UUID v5 of a name in the namespace of the exports.
fn named(name: &str) -> Uuid {
    Uuid::new_v5(&namespace(), name.as_bytes())
}

/// Props with a value: OSCAL refuses an empty one.
fn kept(props: Vec<Property>) -> Vec<Property> {
    props
        .into_iter()
        .filter(|p| !p.value.trim().is_empty())
        .collect()
}

/// `YYYY-MM-DD` of a time.
fn day(ns: i64) -> String {
    format_day(day_of(ns))
}

/// A time as OSCAL writes it, to the second, in UTC.
fn date_time(ns: i64) -> String {
    let seconds = ns.rem_euclid(DAY_NS) / 1_000_000_000;
    format!(
        "{}T{:02}:{:02}:{:02}Z",
        day(ns),
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

/// A value or a share to four decimal places, as the API rounds it.
fn share(value: f64) -> String {
    ((value * 10_000.0).round() / 10_000.0).to_string()
}

/// `text` as one segment of a path or one value of a query: every byte
/// but a letter, a digit and `-._~` is written as `%XX`.
fn encoded(text: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(char::from(byte));
            continue;
        }
        out.push('%');
        out.push(char::from(HEX[usize::from(byte >> 4)]));
        out.push(char::from(HEX[usize::from(byte & 0x0F)]));
    }
    out
}

fn operational() -> ComponentStatus {
    ComponentStatus {
        state: "operational".to_owned(),
    }
}

/// Tumult, the tool that made every observation.
fn tool() -> Component {
    Component {
        uuid: named("tool/tumult"),
        kind: "software".to_owned(),
        title: "Tumult".to_owned(),
        description: "The tool that stored the evidence and scored the evidence status of \
             each row."
            .to_owned(),
        props: Vec::new(),
        status: operational(),
    }
}

fn assessment_assets() -> AssessmentAssets {
    let tool = tool();
    AssessmentAssets {
        assessment_platforms: vec![AssessmentPlatform {
            uuid: named("platform/tumult"),
            title: "Tumult".to_owned(),
            uses_components: vec![UsesComponent {
                component_uuid: tool.uuid,
            }],
        }],
        components: vec![tool],
    }
}

/// How the evidence of a row is chosen, with the control it is for.
fn activity(row: &MatrixRow<'_>) -> Activity {
    let req = row.req;
    Activity {
        uuid: named(&format!("activity/{}", req.id)),
        title: format!("Evidence of {}", req.cite),
        description: oscal_catalog::method_prose(&req.selector),
        props: vec![
            Property::in_ns(RMF_NS, "method", oscal_catalog::method(&req.selector)),
            Property::tumult("requirement-id", req.id),
        ],
        related_controls: ReviewedControls {
            description: None,
            control_selections: vec![ControlSelection {
                include_controls: vec![SelectControl {
                    control_id: req.id.to_owned(),
                }],
            }],
        },
    }
}

/// The runs, records, incidents, SLOs and imports of the register the
/// document cites, by source and id.
#[derive(Default)]
struct Cited<'a> {
    tests: BTreeMap<(&'static str, &'a str), &'a Evidence>,
    records: BTreeMap<(&'static str, &'a str), FeedRecord<'a>>,
}

impl<'a> Cited<'a> {
    /// Cite a run or a record; the UUID of its resource.
    fn cite(&mut self, evidence: &'a Evidence) -> Uuid {
        self.tests
            .insert((evidence.source.as_str(), evidence.id.as_str()), evidence);
        evidence_uuid(evidence)
    }

    /// Cite an incident, an SLO or an import of the register of the legal
    /// entity `lei`; the UUID of its resource.
    fn cite_record(&mut self, record: FeedRecord<'a>, lei: &str) -> Uuid {
        self.records
            .insert((record.source.as_str(), record.id), record);
        record_uuid(&record, lei)
    }

    fn resources<'s>(&'s self, lei: &'s str) -> impl Iterator<Item = Resource> + 's {
        let tests = self
            .tests
            .values()
            .map(|evidence| evidence_resource(evidence));
        let records = self
            .records
            .values()
            .map(move |record| record_resource(record, lei));
        tests.chain(records)
    }
}

fn evidence_uuid(evidence: &Evidence) -> Uuid {
    named(&format!(
        "evidence/{}/{}",
        evidence.source.as_str(),
        evidence.id
    ))
}

fn noun(source: Source) -> &'static str {
    match source {
        Source::Run => "run",
        Source::Manual => "manual record",
    }
}

fn rlink(href: String) -> Rlink {
    Rlink {
        href,
        media_type: Some(JSON.to_owned()),
    }
}

/// A run or a record in the back matter, with its links to the API: the
/// journal of a run, or a manual record and the check of its audit chain.
fn evidence_resource(evidence: &Evidence) -> Resource {
    let id = encoded(&evidence.id);
    let (noun, description, rlinks) = match evidence.source {
        Source::Run => (
            "Run",
            "The run with its journal: its steps, spans and logs.",
            vec![rlink(format!("/api/experiments/{id}"))],
        ),
        Source::Manual => (
            "Manual record",
            "The verified manual record, and the check of its audit chain.",
            vec![
                rlink(format!("/api/manual/experiments/{id}")),
                rlink(format!("/api/manual/experiments/{id}/audit/verify")),
            ],
        ),
    };
    let mut props = vec![
        Property::tumult("evidence-id", &evidence.id),
        Property::tumult("source", evidence.source.as_str()),
    ];
    props.extend(
        evidence
            .kind
            .iter()
            .map(|kind| Property::tumult("kind", kind)),
    );
    props.extend(
        evidence
            .exercise_type
            .iter()
            .map(|kind| Property::tumult("exercise-type", kind)),
    );
    props.push(Property::tumult("outcome", evidence.outcome.as_str()));
    props.push(Property::tumult("at", date_time(evidence.at_ns)));
    Resource {
        uuid: evidence_uuid(evidence),
        title: format!(
            "{noun} of {} on {}",
            evidence.experiment,
            day(evidence.at_ns)
        ),
        description: Some(description.to_owned()),
        props: kept(props),
        document_ids: Vec::new(),
        rlinks,
    }
}

/// The UUID of an incident, an SLO or an import of the register. An
/// incident is named by its legal entity and its reference.
fn record_uuid(record: &FeedRecord<'_>, lei: &str) -> Uuid {
    let source = record.source.as_str();
    match record.source {
        FeedSource::Incident => named(&format!("evidence/{source}/{lei}/{}", record.id)),
        FeedSource::Slo | FeedSource::Register => {
            named(&format!("evidence/{source}/{}", record.id))
        }
    }
}

/// The routes that show an incident, an SLO or an import of the register
/// of the legal entity `lei`.
fn record_links(record: &FeedRecord<'_>, lei: &str) -> Vec<Rlink> {
    let id = encoded(record.id);
    let lei = encoded(lei);
    match record.source {
        FeedSource::Incident => vec![rlink(format!("/api/incidents/{lei}/{id}"))],
        FeedSource::Slo => vec![rlink(format!("/api/slos/{id}"))],
        FeedSource::Register => vec![
            rlink(format!("/api/roi/imports?lei={lei}")),
            rlink(format!("/api/roi/reconciliation?lei={lei}")),
        ],
    }
}

/// An incident, an SLO or an import of the register in the back matter,
/// with its links to the API.
fn record_resource(record: &FeedRecord<'_>, lei: &str) -> Resource {
    let on = day(record.at_ns);
    let (title, description) = match record.source {
        FeedSource::Incident => (
            format!("Incident {} of {on}", record.id),
            "The incident as its imported reports give it, with each version and its links.",
        ),
        FeedSource::Slo => (
            format!("SLO {}", record.id),
            "The SLO with its days, its alerts and its versions.",
        ),
        FeedSource::Register => (
            format!(
                "Import {} of the register of information on {on}",
                record.id
            ),
            "The imports of the register of information of the legal entity, and the \
             reconciliation of the register in force with the peers Tumult sees.",
        ),
    };
    let props = vec![
        Property::tumult("evidence-id", record.id),
        Property::tumult("source", record.source.as_str()),
        Property::tumult("at", date_time(record.at_ns)),
    ];
    Resource {
        uuid: record_uuid(record, lei),
        title,
        description: Some(description.to_owned()),
        props: kept(props),
        document_ids: Vec::new(),
        rlinks: record_links(record, lei),
    }
}

/// The DORA view the results are built from.
struct View<'v, 'a> {
    loaded: &'v Loaded,
    matrix: &'v Matrix<'a>,
    year: Option<Year>,
    env: Option<&'v str>,
}

impl<'v, 'a> View<'v, 'a> {
    fn as_of(&self) -> i64 {
        self.loaded.inputs.as_of_ns
    }

    fn lei(&self) -> &str {
        &self.loaded.entity.lei
    }

    fn function_uuid(&self, function: &Function) -> Uuid {
        named(&format!("function/{}/{}", self.lei(), function.id))
    }

    fn service_uuid(&self, service: &Service) -> Uuid {
        named(&format!("service/{}/{}", self.lei(), service.name))
    }

    /// The services that support a function, by name.
    fn services_of(&self, function: &Function) -> Vec<&'v Service> {
        let mut services: Vec<&Service> = self
            .loaded
            .inputs
            .services
            .iter()
            .filter(|s| s.functions.contains(&function.id))
            .collect();
        services.sort_by(|a, b| a.name.cmp(&b.name));
        services
    }

    /// The task of a row: its activity, carried out on the functions the
    /// row binds.
    fn task(&self, row: &MatrixRow<'_>) -> Result<Task, ExportError> {
        let functions = &self.loaded.inputs.functions;
        let include_subjects = row
            .cells
            .iter()
            .map(|cell| SelectSubject {
                subject_uuid: self.function_uuid(&functions[cell.function]),
                kind: COMPONENT.to_owned(),
            })
            .collect();
        let mut task = Task {
            uuid: Uuid::nil(),
            kind: "action".to_owned(),
            title: format!(
                "Gather the evidence of {} for each function it binds",
                row.req.cite
            ),
            associated_activities: vec![AssociatedActivity {
                activity_uuid: named(&format!("activity/{}", row.req.id)),
                subjects: vec![AssessmentSubject {
                    kind: COMPONENT.to_owned(),
                    include_subjects,
                }],
            }],
        };
        task.uuid = document_uuid(&task)?;
        Ok(task)
    }

    /// The observation of one cell: a row and a function.
    fn observation(
        &self,
        row: &MatrixRow<'a>,
        cell: &MatrixCell<'a>,
        task: Uuid,
        cited: &mut Cited<'a>,
    ) -> Result<Observation, ExportError> {
        let req = row.req;
        let function = &self.loaded.inputs.functions[cell.function];
        let status = status::cell_status(cell, self.matrix.ctx.params);
        let expected = status::expected_rank(req, self.matrix);
        let mut props = vec![
            Property::tumult("requirement-id", req.id),
            Property::tumult("function-id", &function.id),
            Property::tumult("state", cell_state(cell.cell.state)),
            Property::tumult("evidence-status", status.as_str()),
            Property::tumult("expected-status", status::rank_name(expected)),
        ];
        if cell.cell.state == CellState::Scored {
            props.push(Property::tumult("value", share(cell.cell.v)));
        }
        props.push(Property::tumult(
            "streak-days",
            cell.streak_days.to_string(),
        ));
        let mut evidence = Vec::new();
        if let Some(best) = cell.cell.best.as_ref() {
            evidence.push(best_evidence(best, cited));
        }
        if slo::cites_costs(req) {
            // Each run of the cell that named an active SLO, as the
            // article view lists it, not only the run that sets the value.
            for run in self.matrix.ctx.evidence_rows(req, function, self.as_of()) {
                for cost in &run.evidence.slos {
                    evidence.push(self.slo_cost(run.evidence, cost, cited));
                }
            }
        }
        let records = self.matrix.ctx.feed_records(req, function, self.as_of());
        evidence.extend(
            records
                .into_iter()
                .map(|record| record_evidence(record, self.lei(), cited)),
        );
        evidence.push(self.article_view(req, function));
        let mut subjects = vec![SubjectReference {
            subject_uuid: self.function_uuid(function),
            kind: COMPONENT.to_owned(),
            title: Some(function.name.clone()),
        }];
        subjects.extend(
            self.services_of(function)
                .into_iter()
                .map(|service| SubjectReference {
                    subject_uuid: self.service_uuid(service),
                    kind: COMPONENT.to_owned(),
                    title: Some(service.name.clone()),
                }),
        );
        let words = status.words(status::holds_evidence(cell));
        let mut observation = Observation {
            uuid: Uuid::nil(),
            title: format!("{} for {}", req.cite, function.name),
            description: format!(
                "Evidence status of {} ({}) for the function {} ({}): {words}.",
                req.cite, req.title, function.name, function.id
            ),
            props: kept(props),
            methods: vec![oscal_catalog::method(&req.selector).to_owned()],
            types: vec!["control-objective".to_owned()],
            origins: vec![Origin {
                actors: vec![OriginActor {
                    kind: "tool".to_owned(),
                    actor_uuid: tool().uuid,
                }],
                related_tasks: vec![RelatedTask { task_uuid: task }],
            }],
            subjects,
            relevant_evidence: evidence,
            collected: date_time(self.as_of()),
            remarks: cell.cell.reason.clone(),
        };
        observation.uuid = document_uuid(&observation)?;
        Ok(observation)
    }

    /// An SLO that `run` named, with the band of its test advice when the
    /// run started and the share of its error budget the run burned. It
    /// says why the test ran then and what it cost, and gives the cell no
    /// value. The SLO in the back matter is the one an SLO row cites.
    fn slo_cost(
        &self,
        run: &Evidence,
        cost: &'a SloCost,
        cited: &mut Cited<'a>,
    ) -> RelevantEvidence {
        let record = FeedRecord {
            source: FeedSource::Slo,
            id: &cost.slo_id,
            at_ns: self.as_of(),
            age_days: 0,
            outcome: "named",
            v: 0.0,
        };
        let uuid = cited.cite_record(record, self.lei());
        let band = cost.band_at_start.as_deref().map_or_else(
            || "Its test advice when the run started was not kept".to_owned(),
            |band| format!("Its test advice was in the {band} band when the run started"),
        );
        let burned = cost.budget_burned.map_or_else(
            || "the share of its error budget the run burned was not read".to_owned(),
            |burned| format!("the run burned {} of its error budget", percent(burned)),
        );
        let mut props = vec![Property::tumult("slo-id", &cost.slo_id)];
        props.extend(
            cost.band_at_start
                .iter()
                .map(|band| Property::tumult("band-at-start", band)),
        );
        props.extend(
            cost.budget_burned
                .map(|burned| Property::tumult("budget-burned", share(burned))),
        );
        RelevantEvidence {
            href: Some(format!("#{uuid}")),
            description: format!(
                "The SLO {} that the run {} named. {band}, and {burned}.",
                cost.slo_id, run.id
            ),
            props: kept(props),
        }
    }

    /// The article view of Tumult for one function: every piece of
    /// evidence behind a cell, with the same entity, profile, environment
    /// and year.
    fn article_view(&self, req: &Requirement, function: &Function) -> RelevantEvidence {
        let mut query = vec![
            ("lei", self.lei().to_owned()),
            ("entity", function.id.clone()),
        ];
        if self.loaded.profile_overridden {
            let profile = self.loaded.inputs.entity.profile.as_str();
            query.push(("profile", profile.to_owned()));
        }
        if let Some(env) = self.env {
            query.push(("env", env.to_owned()));
        }
        if let Some(year) = self.year {
            query.push(("year", year.number().to_string()));
        }
        let query: Vec<String> = query
            .iter()
            .filter(|(_, value)| !value.is_empty())
            .map(|(key, value)| format!("{key}={}", encoded(value)))
            .collect();
        RelevantEvidence {
            href: Some(format!(
                "/api/dora/{}?{}",
                encoded(req.article),
                query.join("&")
            )),
            description: "Every piece of evidence behind this cell, in the article view of \
                 Tumult."
                .to_owned(),
            props: Vec::new(),
        }
    }

    /// A risk for each failed test of each function.
    fn risks(
        &self,
        remediation: &BTreeMap<usize, Vec<Uuid>>,
        cited: &mut Cited<'a>,
    ) -> Result<Vec<Risk>, ExportError> {
        let mut risks = Vec::new();
        for (index, function) in self.loaded.inputs.functions.iter().enumerate() {
            let observations = remediation.get(&index).map_or(&[][..], Vec::as_slice);
            for finding in function_year(self.matrix, index).findings {
                risks.push(risk(function, &finding, observations, cited)?);
            }
        }
        Ok(risks)
    }

    fn result(
        &self,
        tasks: Vec<Task>,
        observations: Vec<Observation>,
        risks: Vec<Risk>,
    ) -> Result<AssessmentResult, ExportError> {
        let inputs = &self.loaded.inputs;
        let mut components: Vec<Component> = inputs
            .functions
            .iter()
            .map(|function| self.function_component(function))
            .collect();
        let mut services: Vec<&Service> = inputs
            .services
            .iter()
            .filter(|s| s.functions.iter().any(|id| inputs.function(id).is_some()))
            .collect();
        services.sort_by(|a, b| a.name.cmp(&b.name));
        components.extend(services.into_iter().map(|s| self.service_component(s)));
        let mut result = AssessmentResult {
            uuid: Uuid::nil(),
            title: format!("DORA evidence of {}", self.loaded.entity.name),
            description: RESULT.to_owned(),
            start: date_time(self.start_ns()),
            end: Some(date_time(self.as_of())),
            props: self.result_props()?,
            local_definitions: Some(ResultDefinitions {
                components,
                assessment_assets: Some(assessment_assets()),
                tasks,
            }),
            reviewed_controls: ReviewedControls {
                description: Some(REVIEWED.to_owned()),
                control_selections: vec![ControlSelection {
                    include_controls: self
                        .matrix
                        .rows
                        .iter()
                        .map(|row| SelectControl {
                            control_id: row.req.id.to_owned(),
                        })
                        .collect(),
                }],
            },
            observations,
            risks,
            remarks: self.loaded.scoped.then(|| SCOPE_NOTE.to_owned()),
        };
        result.uuid = document_uuid(&result)?;
        Ok(result)
    }

    /// The start of the year, or the start of the longest window of the
    /// reviewed rows.
    fn start_ns(&self) -> i64 {
        if let Some(year) = self.year {
            return year.from_ns();
        }
        let entity = &self.loaded.inputs.entity;
        let longest = self
            .matrix
            .rows
            .iter()
            .filter_map(|row| row.req.window_for(entity))
            .max()
            .unwrap_or(0);
        self.as_of() - i64::from(longest) * DAY_NS
    }

    fn result_props(&self) -> Result<Vec<Property>, ExportError> {
        let entity = &self.loaded.inputs.entity;
        let params = self.matrix.ctx.params.canonical_json()?;
        let mut props = vec![
            Property::tumult("lei", self.lei()),
            Property::tumult("profile", entity.profile.as_str()),
        ];
        props.extend(
            entity
                .flag_names()
                .into_iter()
                .map(|flag| Property::tumult("profile-flag", flag)),
        );
        props.push(Property::tumult("registry-version", REQUIREMENTS_VERSION));
        props.push(Property::tumult(
            "params-hash",
            tumult_lake::input_hash(&params),
        ));
        props.extend(
            self.year
                .map(|year| Property::tumult("year", year.number().to_string())),
        );
        if self.loaded.scoped {
            props.push(Property::tumult("scoped", "true"));
        }
        Ok(kept(props))
    }

    fn function_component(&self, function: &Function) -> Component {
        let mut props = vec![
            Property::tumult("function-id", &function.id),
            Property::tumult("tier", function.tier.as_str()),
            Property::tumult("registered", function.registered.to_string()),
        ];
        props.extend(
            function
                .register_codes
                .iter()
                .map(|code| Property::tumult("register-code", code)),
        );
        Component {
            uuid: self.function_uuid(function),
            kind: "service".to_owned(),
            title: function.name.clone(),
            description: format!(
                "The function {} of the legal entity, of {} tier.",
                function.id,
                function.tier.as_str()
            ),
            props: kept(props),
            status: operational(),
        }
    }

    fn service_component(&self, service: &Service) -> Component {
        let mut props: Vec<Property> = service
            .functions
            .iter()
            .map(|id| Property::tumult("supports", id))
            .collect();
        props.push(Property::tumult("observed", service.observed.to_string()));
        Component {
            uuid: self.service_uuid(service),
            kind: "software".to_owned(),
            title: service.name.clone(),
            description: "A service that supports a function of the legal entity.".to_owned(),
            props: kept(props),
            status: operational(),
        }
    }

    /// The catalog of the controls and, when one holds exactly the
    /// reviewed rows, the profile: where `import-ap` points.
    fn basis(&self) -> Result<Resource, ExportError> {
        let mut rlinks = vec![rlink(oscal_catalog::catalog_file_name())];
        rlinks.extend(self.profile().map(|kind| rlink(kind.file_name())));
        let mut basis = Resource {
            uuid: Uuid::nil(),
            title: "Basis of the assessment".to_owned(),
            description: Some(BASIS.to_owned()),
            props: Vec::new(),
            document_ids: Vec::new(),
            rlinks,
        };
        basis.uuid = document_uuid(&basis)?;
        Ok(basis)
    }

    /// The profile that holds exactly the reviewed rows, if one does.
    fn profile(&self) -> Option<ProfileKind> {
        let reviewed = || self.matrix.rows.iter().map(|row| row.req.id);
        ProfileKind::ALL.into_iter().find(|kind| {
            REQUIREMENTS
                .iter()
                .filter(|row| kind.includes(row))
                .map(|row| row.id)
                .eq(reviewed())
        })
    }

    fn metadata(&self) -> Metadata {
        Metadata {
            title: format!(
                "DORA evidence of {} on {}",
                self.loaded.entity.name,
                day(self.as_of())
            ),
            last_modified: date_time(self.as_of()),
            version: REQUIREMENTS_VERSION.to_owned(),
            oscal_version: OSCAL_VERSION.to_owned(),
            links: Vec::new(),
            remarks: Some(format!("{NO_VERDICT}\n\n{EVIDENCE_DISCLAIMER}")),
        }
    }
}

/// The run or record that sets the value of a cell.
fn best_evidence<'a>(best: &Scored<'a>, cited: &mut Cited<'a>) -> RelevantEvidence {
    let evidence = best.evidence;
    let uuid = cited.cite(evidence);
    RelevantEvidence {
        href: Some(format!("#{uuid}")),
        description: format!(
            "The {} that sets the value of this cell: {} on {}, {}.{}",
            noun(evidence.source),
            evidence.experiment,
            day(evidence.at_ns),
            evidence.outcome.as_str(),
            if evidence.approved_by_requester {
                format!(
                    " It was {}.",
                    tumult_core::types::RunPeople::APPROVED_BY_REQUESTER
                )
            } else {
                String::new()
            }
        ),
        props: vec![
            Property::tumult("value", share(best.v)),
            Property::tumult("age-days", best.age_days.to_string()),
        ],
    }
}

/// An incident, an SLO or an import of the register a feed row reads for
/// a cell, and what it gives the cell.
fn record_evidence<'a>(
    record: FeedRecord<'a>,
    lei: &str,
    cited: &mut Cited<'a>,
) -> RelevantEvidence {
    let uuid = cited.cite_record(record, lei);
    let on = day(record.at_ns);
    let what = match record.source {
        FeedSource::Incident => format!("An incident this cell reads: {} of {on}", record.id),
        FeedSource::Slo => format!("An SLO this cell reads: {}", record.id),
        FeedSource::Register => format!(
            "The import of the register of information this cell reads: {} of {on}",
            record.id
        ),
    };
    RelevantEvidence {
        href: Some(format!("#{uuid}")),
        description: format!("{what}, {}.", record.outcome),
        props: vec![
            Property::tumult("value", share(record.v)),
            Property::tumult("age-days", record.age_days.to_string()),
        ],
    }
}

/// The risk of one failed test: open until a later run of the same test
/// passed. It points to the observations of the function on remediation.
fn risk<'a>(
    function: &Function,
    finding: &Finding<'a>,
    observations: &[Uuid],
    cited: &mut Cited<'a>,
) -> Result<Risk, ExportError> {
    let failed = finding.evidence;
    let mut props = vec![
        Property::tumult("function-id", &function.id),
        Property::tumult("evidence-id", &failed.id),
        Property::tumult("failed-at", date_time(failed.at_ns)),
        Property::tumult("re-tests", finding.retests.to_string()),
    ];
    let (status, statement) = match finding.closed_at_ns {
        Some(at) => {
            props.push(Property::tumult("closed-at", date_time(at)));
            (
                "closed",
                format!(
                    "A later run of {} passed on {}, so the weakness this test found is closed.",
                    failed.experiment,
                    day(at)
                ),
            )
        }
        None => (
            "open",
            format!(
                "No later run of {} has passed, so the weakness this test found is open.",
                failed.experiment
            ),
        ),
    };
    let mut risk = Risk {
        uuid: Uuid::nil(),
        title: format!("Failed test of {}: {}", function.name, failed.experiment),
        description: format!(
            "The test {} failed on {} against the function {} ({}).",
            failed.experiment,
            day(failed.at_ns),
            function.name,
            function.id
        ),
        statement,
        props: kept(props),
        links: vec![Link {
            href: format!("#{}", cited.cite(failed)),
            rel: Some("evidence".to_owned()),
            media_type: None,
            text: Some("The failed test".to_owned()),
        }],
        status: status.to_owned(),
        related_observations: observations
            .iter()
            .map(|uuid| RelatedObservation {
                observation_uuid: *uuid,
            })
            .collect(),
    };
    risk.uuid = document_uuid(&risk)?;
    Ok(risk)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_letter_a_digit_and_four_marks_stay_and_every_other_byte_is_escaped() {
        assert_eq!(encoded("cif-0001_a.b~C9"), "cif-0001_a.b~C9");
        assert_eq!(encoded("a b/c?d&e#f=g"), "a%20b%2Fc%3Fd%26e%23f%3Dg");
        assert_eq!(encoded("ö"), "%C3%B6");
        assert_eq!(encoded(""), "");
    }

    #[test]
    fn a_time_is_written_to_the_second_in_utc() {
        let ns = 1_764_592_496_000_000_000 + 999_999_999;
        assert_eq!(date_time(ns), "2025-12-01T12:34:56Z");
        assert_eq!(date_time(0), "1970-01-01T00:00:00Z");
        assert_eq!(date_time(-1), "1969-12-31T23:59:59Z");
    }

    #[test]
    fn a_value_is_rounded_to_four_places() {
        assert_eq!(share(1.0), "1");
        assert_eq!(share(0.123_46), "0.1235");
        assert_eq!(share(0.5), "0.5");
        assert_eq!(share(0.0), "0");
    }
}

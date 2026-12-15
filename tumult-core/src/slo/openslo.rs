//! The `OpenSLO` v1 form of an SLO, for export and import.
//!
//! Tumult writes one `kind: SLO` document with an inline `ratioMetric`
//! indicator. Its `good` and `total` sources have the type `Tumult`: the
//! `good` spec is the `sli` block of the SLO file, and the `total` spec is
//! the same events without the rule. The window is one rolling window in
//! days, the budgeting is `Occurrences` and there is one objective. The
//! parts `OpenSLO` has no field for (environment, function, journey,
//! criticality, alerting and the test advice policy) are annotations under
//! `tumult.rs/`.
//!
//! An import reads that subset and nothing more. Any other part is refused
//! with a message that names it, so nothing in a file is dropped without a
//! word.

use std::collections::BTreeMap;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_yaml::Value;

use super::{
    AlertSpec, ObjectiveSpec, SliSource, SliSpec, SloDefinition, SloError, SloSpec, TestPolicy,
};
use crate::types::NfrCriticality;

const API_VERSION: &str = "openslo/v1";
const KIND: &str = "SLO";
const SOURCE_TYPE: &str = "Tumult";
const BUDGETING: &str = "Occurrences";

const ALERTING: &str = "tumult.rs/alerting";
const CRITICALITY: &str = "tumult.rs/criticality";
const ENVIRONMENT: &str = "tumult.rs/environment";
const FUNCTION: &str = "tumult.rs/function";
const JOURNEY: &str = "tumult.rs/journey";
const POLICY: &str = "tumult.rs/policy";
const ANNOTATIONS: [&str; 6] = [
    ALERTING,
    CRITICALITY,
    ENVIRONMENT,
    FUNCTION,
    JOURNEY,
    POLICY,
];

/// What an import reads, added to every message about a part it cannot read.
const SUBSET: &str = "Tumult reads one openslo/v1 SLO with an inline ratioMetric indicator \
                      of type Tumult, one rolling timeWindow in days or weeks, Occurrences \
                      budgeting, one objective, and annotations under tumult.rs/";

/// The first two keys, read alone so a document of another version or
/// kind is named before its shape is read.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Header {
    api_version: String,
    kind: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Document {
    api_version: String,
    kind: String,
    metadata: Metadata,
    spec: Spec,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Metadata {
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    display_name: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    annotations: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Spec {
    service: String,
    indicator: Indicator,
    time_window: Vec<TimeWindow>,
    budgeting_method: String,
    objectives: Vec<Objective>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Indicator {
    metadata: IndicatorMetadata,
    spec: IndicatorSpec,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct IndicatorMetadata {
    name: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct IndicatorSpec {
    ratio_metric: RatioMetric,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RatioMetric {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    counter: Option<bool>,
    good: MetricRef,
    total: MetricRef,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct MetricRef {
    metric_source: MetricSource,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MetricSource {
    #[serde(rename = "type")]
    source_type: String,
    spec: Value,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct TimeWindow {
    duration: String,
    is_rolling: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Objective {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    target: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    target_percent: Option<f64>,
}

/// The events an SLI reads, without its rule: the `total` of the ratio.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    source: SliSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    metric: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    operations: Vec<String>,
}

impl Selection {
    fn of(sli: &SliSpec) -> Self {
        Self {
            source: sli.source,
            metric: sli.metric.clone(),
            operations: sli.operations.clone(),
        }
    }
}

impl SloDefinition {
    /// The SLO as an `OpenSLO` v1 document that
    /// [`SloDefinition::from_openslo`] reads back.
    ///
    /// # Errors
    /// `Yaml` when the YAML or JSON writer fails.
    pub fn to_openslo(&self) -> Result<String, SloError> {
        let doc = document(SloSpec::from(self))?;
        serde_yaml::to_string(&doc).map_err(|e| SloError::Yaml(e.to_string()))
    }

    /// Read and check one `OpenSLO` v1 SLO in the subset Tumult supports.
    ///
    /// # Errors
    /// `Yaml` when the text does not parse into that subset, `Unsupported`
    /// for a version, kind, window, budgeting, source or annotation Tumult
    /// does not read, and `Invalid` for a value that breaks a rule.
    pub fn from_openslo(text: &str) -> Result<Self, SloError> {
        check_header(&read::<Header>(text)?)?;
        Self::try_from(spec_of(read::<Document>(text)?)?)
    }
}

fn read<T: DeserializeOwned>(text: &str) -> Result<T, SloError> {
    serde_yaml::from_str(text).map_err(|e| SloError::Yaml(format!("{e}. {SUBSET}")))
}

fn unsupported<T>(message: String) -> Result<T, SloError> {
    Err(SloError::Unsupported(message))
}

fn check_header(header: &Header) -> Result<(), SloError> {
    if header.api_version != API_VERSION {
        return unsupported(format!(
            "apiVersion '{}' is not supported: Tumult reads {API_VERSION}",
            header.api_version
        ));
    }
    if header.kind != KIND {
        return unsupported(format!(
            "kind '{}' is not supported: Tumult imports an {KIND}",
            header.kind
        ));
    }
    Ok(())
}

fn spec_of(doc: Document) -> Result<SloSpec, SloError> {
    let spec = doc.spec;
    if spec.budgeting_method != BUDGETING {
        return unsupported(format!(
            "budgetingMethod '{}' is not supported: Tumult counts events ({BUDGETING})",
            spec.budgeting_method
        ));
    }
    let objective = ObjectiveSpec {
        target: target(&spec.objectives)?,
        window_days: window_days(&spec.time_window)?,
    };
    let metadata = doc.metadata;
    let mut out = SloSpec {
        name: metadata
            .display_name
            .unwrap_or_else(|| metadata.name.clone()),
        id: metadata.name,
        service: spec.service,
        environment: None,
        function: None,
        journey: None,
        sli: sli(spec.indicator.spec.ratio_metric)?,
        objective,
        criticality: NfrCriticality::default(),
        alerting: Vec::new(),
        policy: None,
    };
    read_annotations(&mut out, metadata.annotations)?;
    Ok(out)
}

fn target(objectives: &[Objective]) -> Result<f64, SloError> {
    let [objective] = objectives else {
        return unsupported(format!(
            "objectives must hold one objective, not {}",
            objectives.len()
        ));
    };
    match (objective.target, objective.target_percent) {
        (Some(target), None) => Ok(target),
        (None, Some(percent)) => Ok(percent / 100.0),
        _ => unsupported("objectives[0] must give one of target and targetPercent".to_string()),
    }
}

fn window_days(windows: &[TimeWindow]) -> Result<u32, SloError> {
    let [window] = windows else {
        return unsupported(format!(
            "timeWindow must hold one window, not {}",
            windows.len()
        ));
    };
    if !window.is_rolling {
        return unsupported(
            "timeWindow must be rolling (isRolling: true): a calendar window is not supported"
                .to_string(),
        );
    }
    days(&window.duration).ok_or_else(|| {
        SloError::Unsupported(format!(
            "timeWindow duration '{}' is not supported: give whole days (28d) or weeks (4w)",
            window.duration
        ))
    })
}

/// The days of an `OpenSLO` duration in days (`28d`) or weeks (`4w`).
fn days(duration: &str) -> Option<u32> {
    let (number, days_per) = match duration.strip_suffix('d') {
        Some(number) => (number, 1),
        None => (duration.strip_suffix('w')?, 7),
    };
    u32::try_from(super::rules::digits(number)?)
        .ok()?
        .checked_mul(days_per)
}

fn sli(ratio: RatioMetric) -> Result<SliSpec, SloError> {
    if ratio.counter == Some(false) {
        return unsupported(
            "ratioMetric counter must be true: a Tumult source counts events".to_string(),
        );
    }
    let good: SliSpec = source_spec(ratio.good, "good")?;
    let total: Selection = source_spec(ratio.total, "total")?;
    if total != Selection::of(&good) {
        return unsupported(
            "ratioMetric good and total must read the same events: the same source, \
             metric and operations"
                .to_string(),
        );
    }
    Ok(good)
}

fn source_spec<T: DeserializeOwned>(metric: MetricRef, part: &str) -> Result<T, SloError> {
    let source = metric.metric_source;
    if source.source_type != SOURCE_TYPE {
        return unsupported(format!(
            "ratioMetric {part} metricSource type '{}' is not supported: Tumult computes \
             an SLI from its own lake (type {SOURCE_TYPE})",
            source.source_type
        ));
    }
    serde_yaml::from_value(source.spec)
        .map_err(|e| SloError::Yaml(format!("ratioMetric {part} spec: {e}. {SUBSET}")))
}

fn read_annotations(
    spec: &mut SloSpec,
    annotations: BTreeMap<String, String>,
) -> Result<(), SloError> {
    for (key, value) in annotations {
        match key.as_str() {
            ALERTING => spec.alerting = alerting(&value)?,
            CRITICALITY => spec.criticality = criticality(&value)?,
            ENVIRONMENT => spec.environment = Some(value),
            FUNCTION => spec.function = Some(value),
            JOURNEY => spec.journey = Some(value),
            POLICY => spec.policy = Some(policy(&value)?),
            _ => {
                return unsupported(format!(
                    "annotation '{key}' is not supported: Tumult reads {}",
                    ANNOTATIONS.join(", ")
                ))
            }
        }
    }
    Ok(())
}

fn alerting(value: &str) -> Result<Vec<AlertSpec>, SloError> {
    serde_json::from_str(value).map_err(|e| {
        SloError::Invalid(format!(
            "annotation {ALERTING} must be a JSON list of alerts: {e}"
        ))
    })
}

fn policy(value: &str) -> Result<TestPolicy, SloError> {
    serde_json::from_str(value).map_err(|e| {
        SloError::Invalid(format!(
            "annotation {POLICY} must be a JSON object of the policy thresholds: {e}"
        ))
    })
}

fn criticality(value: &str) -> Result<NfrCriticality, SloError> {
    match value {
        "blocking" => Ok(NfrCriticality::Blocking),
        "major" => Ok(NfrCriticality::Major),
        "minor" => Ok(NfrCriticality::Minor),
        _ => Err(SloError::Invalid(format!(
            "annotation {CRITICALITY} must be blocking, major or minor, not '{value}'"
        ))),
    }
}

fn criticality_text(criticality: NfrCriticality) -> &'static str {
    match criticality {
        NfrCriticality::Blocking => "blocking",
        NfrCriticality::Major => "major",
        NfrCriticality::Minor => "minor",
    }
}

fn annotations(spec: &SloSpec) -> Result<BTreeMap<String, String>, SloError> {
    let mut out = BTreeMap::new();
    let optional = [
        (ENVIRONMENT, &spec.environment),
        (FUNCTION, &spec.function),
        (JOURNEY, &spec.journey),
    ];
    for (key, value) in optional {
        if let Some(value) = value {
            out.insert(key.to_string(), value.clone());
        }
    }
    out.insert(
        CRITICALITY.to_string(),
        criticality_text(spec.criticality).to_string(),
    );
    if !spec.alerting.is_empty() {
        let json =
            serde_json::to_string(&spec.alerting).map_err(|e| SloError::Yaml(e.to_string()))?;
        out.insert(ALERTING.to_string(), json);
    }
    if let Some(policy) = &spec.policy {
        let json = serde_json::to_string(policy).map_err(|e| SloError::Yaml(e.to_string()))?;
        out.insert(POLICY.to_string(), json);
    }
    Ok(out)
}

fn metric_ref<T: Serialize>(spec: &T) -> Result<MetricRef, SloError> {
    let spec = serde_yaml::to_value(spec).map_err(|e| SloError::Yaml(e.to_string()))?;
    Ok(MetricRef {
        metric_source: MetricSource {
            source_type: SOURCE_TYPE.to_string(),
            spec,
        },
    })
}

fn document(spec: SloSpec) -> Result<Document, SloError> {
    let annotations = annotations(&spec)?;
    let ratio_metric = RatioMetric {
        counter: Some(true),
        good: metric_ref(&spec.sli)?,
        total: metric_ref(&Selection::of(&spec.sli))?,
    };
    Ok(Document {
        api_version: API_VERSION.to_string(),
        kind: KIND.to_string(),
        metadata: Metadata {
            name: spec.id.clone(),
            display_name: Some(spec.name),
            annotations,
        },
        spec: Spec {
            service: spec.service,
            indicator: Indicator {
                metadata: IndicatorMetadata { name: spec.id },
                spec: IndicatorSpec { ratio_metric },
            },
            time_window: vec![TimeWindow {
                duration: format!("{}d", spec.objective.window_days),
                is_rolling: true,
            }],
            budgeting_method: BUDGETING.to_string(),
            objectives: vec![Objective {
                target: Some(spec.objective.target),
                target_percent: None,
            }],
        },
    })
}

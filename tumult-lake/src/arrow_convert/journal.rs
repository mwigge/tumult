//! Journal → experiment / activity `RecordBatch` conversion.

use std::sync::Arc;

use arrow::array::{ArrayRef, BooleanArray, Float64Array, Int64Array, StringArray, UInt64Array};
use arrow::datatypes::{DataType, Field, Schema};
use arrow::record_batch::RecordBatch;

use tumult_core::types::{ActivityResult, Journal};

use crate::error::AnalyticsError;

#[must_use]
pub fn experiments_schema() -> Schema {
    Schema::new(vec![
        Field::new("experiment_id", DataType::Utf8, false),
        Field::new("title", DataType::Utf8, false),
        Field::new("status", DataType::Utf8, false),
        Field::new("started_at_ns", DataType::Int64, false),
        Field::new("ended_at_ns", DataType::Int64, false),
        Field::new("duration_ms", DataType::UInt64, false),
        Field::new("method_step_count", DataType::Int64, false),
        Field::new("rollback_count", DataType::Int64, false),
        Field::new("hypothesis_before_met", DataType::Boolean, true),
        Field::new("hypothesis_after_met", DataType::Boolean, true),
        Field::new("estimate_accuracy", DataType::Float64, true),
        Field::new("resilience_score", DataType::Float64, true),
        // v16: discipline and recovery targets/measurements.
        Field::new("test_kind", DataType::Utf8, true),
        Field::new("rto_target_s", DataType::Float64, true),
        Field::new("rpo_target_s", DataType::Float64, true),
        Field::new("rto_measured_s", DataType::Float64, true),
        Field::new("rpo_measured_s", DataType::Float64, true),
        // The version the run recorded for its target, and where from.
        Field::new("target_version", DataType::Utf8, true),
        Field::new("version_source", DataType::Utf8, true),
        // What the telemetry said when it named more than one version:
        // a JSON array of `{version, requests}`, most served first.
        Field::new("version_shares", DataType::Utf8, true),
        // v24: what the probes saw of the outage, from `post_result`.
        Field::new("impact_observed", DataType::Boolean, true),
        Field::new("outage_started_at_ns", DataType::Int64, true),
        Field::new("recovered_at_ns", DataType::Int64, true),
        Field::new("mttr_s", DataType::Float64, true),
        // v26: the plan scenarios the regulatory block names, a JSON list.
        Field::new("dora_scenarios", DataType::Utf8, true),
        // v36: who asked for the run and who let it start.
        Field::new("requested_by", DataType::Utf8, true),
        Field::new("approved_by", DataType::Utf8, true),
        Field::new("break_glass_by", DataType::Utf8, true),
        // v43: what the guards measured of a planned outage, a JSON list.
        Field::new("planned_outages", DataType::Utf8, true),
        // v44: where each check looked from, a JSON list.
        Field::new("looks", DataType::Utf8, true),
    ])
}

#[must_use]
pub fn activity_results_schema() -> Schema {
    Schema::new(vec![
        Field::new("experiment_id", DataType::Utf8, false),
        Field::new("name", DataType::Utf8, false),
        Field::new("activity_type", DataType::Utf8, false),
        Field::new("status", DataType::Utf8, false),
        Field::new("started_at_ns", DataType::Int64, false),
        Field::new("duration_ms", DataType::UInt64, false),
        Field::new("output", DataType::Utf8, true),
        Field::new("error", DataType::Utf8, true),
        Field::new("phase", DataType::Utf8, false),
    ])
}

/// # Errors
///
/// Returns an error if the Arrow `RecordBatch` construction fails.
pub fn journal_to_experiment_batch(journal: &Journal) -> Result<RecordBatch, AnalyticsError> {
    let schema = Arc::new(experiments_schema());
    let hyp_before = journal.steady_state_before.as_ref().map(|h| h.met);
    let hyp_after = journal.steady_state_after.as_ref().map(|h| h.met);
    let accuracy = journal.analysis.as_ref().and_then(|a| a.estimate_accuracy);
    let resilience = journal.analysis.as_ref().and_then(|a| a.resilience_score);
    let objectives = journal.objectives.as_ref();
    let post = journal.post_result.as_ref();
    let recorded = journal.target_version.as_ref();
    let people = journal.people.clone().unwrap_or_default();
    let shares = recorded
        .filter(|v| !v.shares.is_empty())
        .map(|v| serde_json::to_string(&v.shares))
        .transpose()
        .map_err(|e| AnalyticsError::Internal(format!("version shares: {e}")))?;

    Ok(RecordBatch::try_new(
        schema,
        vec![
            Arc::new(StringArray::from(vec![journal.experiment_id.as_str()])) as ArrayRef,
            Arc::new(StringArray::from(vec![journal.experiment_title.as_str()])),
            Arc::new(StringArray::from(vec![journal.status.to_string()])),
            Arc::new(Int64Array::from(vec![journal.started_at_ns])),
            Arc::new(Int64Array::from(vec![journal.ended_at_ns])),
            Arc::new(UInt64Array::from(vec![journal.duration_ms])),
            // usize → i64: result counts in chaos experiments are always << i64::MAX.
            #[allow(clippy::cast_possible_wrap)]
            Arc::new(Int64Array::from(vec![journal.method_results.len() as i64])),
            // usize → i64: result counts in chaos experiments are always << i64::MAX.
            #[allow(clippy::cast_possible_wrap)]
            Arc::new(Int64Array::from(
                vec![journal.rollback_results.len() as i64],
            )),
            Arc::new(BooleanArray::from(vec![hyp_before])),
            Arc::new(BooleanArray::from(vec![hyp_after])),
            Arc::new(Float64Array::from(vec![accuracy])),
            Arc::new(Float64Array::from(vec![resilience])),
            Arc::new(StringArray::from(vec![Some(journal.kind.to_string())])),
            Arc::new(Float64Array::from(vec![
                objectives.and_then(|o| o.rto_target_s)
            ])),
            Arc::new(Float64Array::from(vec![
                objectives.and_then(|o| o.rpo_target_s)
            ])),
            Arc::new(Float64Array::from(vec![
                objectives.and_then(|o| o.rto_measured_s)
            ])),
            Arc::new(Float64Array::from(vec![
                objectives.and_then(|o| o.rpo_measured_s)
            ])),
            Arc::new(StringArray::from(
                vec![recorded.map(|v| v.version.as_str())],
            )),
            Arc::new(StringArray::from(vec![
                recorded.map(|v| v.version_source.to_string())
            ])),
            Arc::new(StringArray::from(vec![shares])),
            Arc::new(BooleanArray::from(vec![
                post.and_then(|p| p.impact_observed)
            ])),
            Arc::new(Int64Array::from(vec![
                post.and_then(|p| p.outage_started_at_ns)
            ])),
            Arc::new(Int64Array::from(vec![post.and_then(|p| p.recovered_at_ns)])),
            Arc::new(Float64Array::from(vec![post.and_then(|p| p.mttr_s)])),
            Arc::new(StringArray::from(vec![scenarios_json(journal)?])),
            Arc::new(StringArray::from(vec![people.requested_by])),
            Arc::new(StringArray::from(vec![people.approved_by])),
            Arc::new(StringArray::from(vec![people.break_glass_by])),
            Arc::new(StringArray::from(vec![planned_outages_json(journal)?])),
            Arc::new(StringArray::from(vec![looks_json(journal)?])),
        ],
    )?)
}

/// The plan scenarios the regulatory block of `journal` names, as a JSON
/// list: `None` when it names none.
///
/// # Errors
///
/// Returns an error if the list cannot be written as JSON.
fn scenarios_json(journal: &Journal) -> Result<Option<String>, AnalyticsError> {
    journal
        .regulatory
        .as_ref()
        .map(|mapping| mapping.scenarios.as_slice())
        .filter(|scenarios| !scenarios.is_empty())
        .map(serde_json::to_string)
        .transpose()
        .map_err(|e| AnalyticsError::Internal(format!("plan scenarios: {e}")))
}

/// What the guards of `journal` measured of a planned outage, as a JSON list:
/// `None` when they saw none.
///
/// # Errors
///
/// Returns an error if the list cannot be written as JSON.
fn planned_outages_json(journal: &Journal) -> Result<Option<String>, AnalyticsError> {
    Some(&journal.planned_outages)
        .filter(|outages| !outages.is_empty())
        .map(serde_json::to_string)
        .transpose()
        .map_err(|e| AnalyticsError::Internal(format!("planned outages: {e}")))
}

/// Where the checks of `journal` looked from, as a JSON list: `None` for a
/// run that does not say it, and an empty list for one whose checks did not
/// run.
///
/// # Errors
///
/// Returns an error if the list cannot be written as JSON.
fn looks_json(journal: &Journal) -> Result<Option<String>, AnalyticsError> {
    journal
        .looks
        .as_ref()
        .map(serde_json::to_string)
        .transpose()
        .map_err(|e| AnalyticsError::Internal(format!("looks: {e}")))
}

/// # Errors
///
/// Returns an error if the Arrow `RecordBatch` construction fails.
pub fn journal_to_activity_batch(journal: &Journal) -> Result<RecordBatch, AnalyticsError> {
    let schema = Arc::new(activity_results_schema());

    // Pre-calculate total row count to avoid repeated allocations.
    let hyp_before_len = journal
        .steady_state_before
        .as_ref()
        .map_or(0, |h| h.probe_results.len());
    let hyp_after_len = journal
        .steady_state_after
        .as_ref()
        .map_or(0, |h| h.probe_results.len());
    let total = hyp_before_len
        + journal.method_results.len()
        + hyp_after_len
        + journal.rollback_results.len();

    let mut exp_ids: Vec<String> = Vec::with_capacity(total);
    let mut names: Vec<String> = Vec::with_capacity(total);
    let mut types: Vec<String> = Vec::with_capacity(total);
    let mut statuses: Vec<String> = Vec::with_capacity(total);
    let mut started_ns: Vec<i64> = Vec::with_capacity(total);
    let mut durations: Vec<u64> = Vec::with_capacity(total);
    let mut outputs: Vec<Option<String>> = Vec::with_capacity(total);
    let mut errors: Vec<Option<String>> = Vec::with_capacity(total);
    let mut phases: Vec<String> = Vec::with_capacity(total);

    let mut push = |results: &[ActivityResult], phase: &str| {
        for r in results {
            exp_ids.push(journal.experiment_id.clone());
            names.push(r.name.clone());
            types.push(r.activity_type.to_string());
            statuses.push(r.status.to_string());
            started_ns.push(r.started_at_ns);
            durations.push(r.duration_ms);
            outputs.push(r.output.clone());
            errors.push(r.error.clone());
            phases.push(phase.to_string());
        }
    };

    if let Some(ref hyp) = journal.steady_state_before {
        push(&hyp.probe_results, "hypothesis_before");
    }
    push(&journal.method_results, "method");
    if let Some(ref hyp) = journal.steady_state_after {
        push(&hyp.probe_results, "hypothesis_after");
    }
    push(&journal.rollback_results, "rollback");

    Ok(RecordBatch::try_new(
        schema,
        vec![
            Arc::new(StringArray::from(exp_ids)) as ArrayRef,
            Arc::new(StringArray::from(names)),
            Arc::new(StringArray::from(types)),
            Arc::new(StringArray::from(statuses)),
            Arc::new(Int64Array::from(started_ns)),
            Arc::new(UInt64Array::from(durations)),
            Arc::new(StringArray::from(outputs)),
            Arc::new(StringArray::from(errors)),
            Arc::new(StringArray::from(phases)),
        ],
    )?)
}

/// # Errors
///
/// Returns an error if any batch construction or concatenation fails.
pub fn journal_to_record_batch(
    journals: &[Journal],
) -> Result<(RecordBatch, RecordBatch), AnalyticsError> {
    if journals.is_empty() {
        return Ok((
            RecordBatch::new_empty(Arc::new(experiments_schema())),
            RecordBatch::new_empty(Arc::new(activity_results_schema())),
        ));
    }
    let mut exp_batches = Vec::with_capacity(journals.len());
    let mut act_batches = Vec::with_capacity(journals.len());
    for journal in journals {
        exp_batches.push(journal_to_experiment_batch(journal)?);
        let act = journal_to_activity_batch(journal)?;
        if act.num_rows() > 0 {
            act_batches.push(act);
        }
    }
    let exp = arrow::compute::concat_batches(&Arc::new(experiments_schema()), &exp_batches)?;
    let act = if act_batches.is_empty() {
        RecordBatch::new_empty(Arc::new(activity_results_schema()))
    } else {
        arrow::compute::concat_batches(&Arc::new(activity_results_schema()), &act_batches)?
    };
    Ok((exp, act))
}

#[cfg(test)]
mod tests {
    use super::*;
    use arrow::array::Array;
    use tumult_core::types::*;

    fn sample_journal() -> Journal {
        Journal {
            target_version: None,
            target: None,
            experiment_title: "DB failover test".into(),
            experiment_id: "test-001".into(),
            status: ExperimentStatus::Completed,
            started_at_ns: 1_774_980_000_000_000_000,
            ended_at_ns: 1_774_980_300_000_000_000,
            duration_ms: 300_000,
            steady_state_before: None,
            steady_state_after: None,
            method_results: vec![ActivityResult {
                name: "kill-connections".into(),
                activity_type: ActivityType::Action,
                status: ActivityStatus::Succeeded,
                started_at_ns: 1_774_980_135_000_000_000,
                duration_ms: 342,
                output: Some("done".into()),
                error: None,
                trace_id: "t1".into(),
                span_id: "s1".into(),
            }],
            rollback_results: vec![],
            rollback_failures: 0,
            kind: tumult_core::types::TestKind::default(),
            objectives: None,
            probe_samples: vec![],
            halt: None,
            blast_radius: None,
            estimate: None,
            baseline_result: None,
            during_result: None,
            post_result: None,
            load_result: None,
            analysis: Some(AnalysisResult {
                estimate_accuracy: Some(0.85),
                estimate_recovery_delta_s: None,
                estimate_data_loss_correct: None,
                trend: None,
                resilience_score: Some(0.92),
            }),
            regulatory: None,
            slo_impacts: vec![],
            tool_policy: None,
            people: None,
            planned_outages: vec![],
            looks: None,
        }
    }

    #[test]
    fn experiment_batch_schema() {
        let batch = journal_to_experiment_batch(&sample_journal()).unwrap();
        assert_eq!(batch.num_rows(), 1);
        assert_eq!(batch.num_columns(), 30);
    }
    #[test]
    fn experiment_batch_values() {
        let batch = journal_to_experiment_batch(&sample_journal()).unwrap();
        let ids = batch
            .column(0)
            .as_any()
            .downcast_ref::<StringArray>()
            .unwrap();
        assert_eq!(ids.value(0), "test-001");
    }
    #[test]
    fn activity_batch_method() {
        let batch = journal_to_activity_batch(&sample_journal()).unwrap();
        assert_eq!(batch.num_rows(), 1);
    }
    #[test]
    fn multiple_journals() {
        let (exp, act) = journal_to_record_batch(&[sample_journal(), sample_journal()]).unwrap();
        assert_eq!(exp.num_rows(), 2);
        assert_eq!(act.num_rows(), 2);
    }
    #[test]
    fn empty_journals() {
        let (exp, act) = journal_to_record_batch(&[]).unwrap();
        assert_eq!(exp.num_rows(), 0);
        assert_eq!(act.num_rows(), 0);
    }
    #[test]
    fn nullable_none() {
        let mut j = sample_journal();
        j.analysis = None;
        let batch = journal_to_experiment_batch(&j).unwrap();
        let acc = batch
            .column(10)
            .as_any()
            .downcast_ref::<Float64Array>()
            .unwrap();
        assert!(acc.is_null(0));
    }
}

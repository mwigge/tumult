//! Autopilot decision read queries: status listings, per-fault-class
//! autonomy history, and the budget/cooldown/change-event lookups the gate
//! consumes. The tables are INSERT-ONLY; the write side (decision/event
//! persistence) stays on [`tumult_lake::AnalyticsStore`].

use duckdb::{params, OptionalExt};
use tumult_lake::{
    AnalyticsError, AnalyticsStore, ChangeEventRecord, ClassHistory, DecisionRecord, DecisionStatus,
};

/// The decisions with their latest event, before a `WHERE` part of the
/// caller.
const DECISIONS_WITH_LATEST_EVENT: &str =
    "SELECT d.id, d.decided_at_ns, d.trigger, d.service_id, d.tier, d.plugin,
                d.action, d.article_id, d.score, CAST(d.reasons AS VARCHAR),
                d.confidence, d.playbook, CAST(d.validator AS VARCHAR), d.verdict,
                CAST(d.gate_rules AS VARCHAR), CAST(d.gate_detail AS VARCHAR),
                d.policy_hash, d.autonomy_score,
                e.kind, CAST(e.detail AS VARCHAR)
         FROM autopilot_decisions d
         LEFT JOIN (
             SELECT decision_id, kind, detail,
                    row_number() OVER (PARTITION BY decision_id ORDER BY at_ns DESC) rn
             FROM autopilot_events) e
           ON e.decision_id = d.id AND e.rn = 1";

/// Decisions newest first with their latest event, optionally filtered
/// to one verdict (e.g. `propose` for the approval queue).
///
/// # Errors
///
/// Returns an error if the query fails.
#[must_use = "callers must use the returned decision statuses"]
pub fn autopilot_decisions(
    store: &AnalyticsStore,
    verdict: Option<&str>,
    limit: u64,
) -> Result<Vec<DecisionStatus>, AnalyticsError> {
    let sql = format!(
        "{DECISIONS_WITH_LATEST_EVENT}
         {} ORDER BY d.decided_at_ns DESC LIMIT ?",
        if verdict.is_some() {
            "WHERE d.verdict = ?"
        } else {
            ""
        }
    );
    let mut stmt = store.__connection().prepare(&sql)?;
    let rows = if let Some(v) = verdict {
        stmt.query_map(params![v, limit], decision_status)?
            .collect::<Result<Vec<_>, _>>()?
    } else {
        stmt.query_map(params![limit], decision_status)?
            .collect::<Result<Vec<_>, _>>()?
    };
    Ok(rows)
}

/// A row of [`DECISIONS_WITH_LATEST_EVENT`] as a decision status.
fn decision_status(row: &duckdb::Row<'_>) -> duckdb::Result<DecisionStatus> {
    let json = |i: usize| -> duckdb::Result<serde_json::Value> {
        let text: String = row.get(i)?;
        Ok(serde_json::from_str(&text).unwrap_or(serde_json::Value::Null))
    };
    Ok(DecisionStatus {
        record: DecisionRecord {
            id: row.get(0)?,
            decided_at_ns: row.get(1)?,
            trigger: row.get(2)?,
            service_id: row.get(3)?,
            tier: row.get(4)?,
            plugin: row.get(5)?,
            action: row.get(6)?,
            article_id: row.get(7)?,
            score: row.get(8)?,
            reasons: json(9)?,
            confidence: row.get(10)?,
            playbook: row.get(11)?,
            validator: json(12)?,
            verdict: row.get(13)?,
            gate_rules: json(14)?,
            gate_detail: json(15)?,
            policy_hash: row.get(16)?,
            autonomy_score: row.get(17)?,
        },
        last_event: row.get(18)?,
        last_event_detail: row.get(19)?,
    })
}

/// One decision by id, with latest event. It finds any decision, however
/// old.
///
/// # Errors
///
/// Returns an error if the query fails.
#[must_use = "callers must use the returned decision status"]
pub fn autopilot_decision(
    store: &AnalyticsStore,
    id: &str,
) -> Result<Option<DecisionStatus>, AnalyticsError> {
    let sql = format!("{DECISIONS_WITH_LATEST_EVENT} WHERE d.id = ?");
    let status = store
        .__connection()
        .query_row(&sql, params![id], decision_status)
        .optional()?;
    Ok(status)
}

/// The ids of the decisions whose id starts with a text, newest first.
/// `starts_with` reads the text as it is, so `%` and `_` match only
/// themselves.
const DECISION_IDS_WITH_PREFIX: &str = "SELECT id FROM autopilot_decisions
     WHERE starts_with(id, ?)
     ORDER BY decided_at_ns DESC, id";

/// The ids of the decisions whose id starts with `prefix`, newest first:
/// what a person may type for a decision, such as the first 8 characters
/// that the status shows.
///
/// # Errors
///
/// Returns an error if the query fails.
#[must_use = "callers must use the returned decision ids"]
pub fn autopilot_decision_ids_with_prefix(
    store: &AnalyticsStore,
    prefix: &str,
) -> Result<Vec<String>, AnalyticsError> {
    let mut stmt = store.__connection().prepare(DECISION_IDS_WITH_PREFIX)?;
    let ids = stmt
        .query_map(params![prefix], |row| row.get(0))?
        .collect::<Result<Vec<String>, _>>()?;
    Ok(ids)
}

/// The samples of the ladder per fault class, and how many are clean. The
/// binds: the latest event of a clean sample, the verdict of a sample, and
/// the event that shows its run started.
const CLASS_HISTORY: &str =
    "SELECT d.plugin || '::' || d.action || '@' || COALESCE(d.tier, '-') AS class_key,
                COUNT(*) AS total,
                SUM(CASE WHEN e.kind = ? THEN 1 ELSE 0 END) AS clean
         FROM autopilot_decisions d
         LEFT JOIN (
             SELECT decision_id, kind,
                    row_number() OVER (PARTITION BY decision_id ORDER BY at_ns DESC) rn
             FROM autopilot_events) e
           ON e.decision_id = d.id AND e.rn = 1
         WHERE d.verdict = ?
           AND EXISTS (
               SELECT 1 FROM autopilot_events s
               WHERE s.decision_id = d.id AND s.kind = ?)
         GROUP BY 1 ORDER BY 1";

/// Per-fault-class enactment history for the earned-autonomy ladder. A
/// sample is an `enact` decision whose run started: a decision of a pass
/// without `--execute` ran nothing and is no sample. A sample is clean when
/// its latest event is `run_completed`.
///
/// # Errors
///
/// Returns an error if the query fails.
#[must_use = "callers must use the returned class history"]
pub fn autopilot_class_history(
    store: &AnalyticsStore,
) -> Result<Vec<ClassHistory>, AnalyticsError> {
    let mut stmt = store.__connection().prepare(CLASS_HISTORY)?;
    let rows = stmt
        .query_map(params!["run_completed", "enact", "run_started"], |row| {
            let enacted_total = u32::try_from(row.get::<_, i64>(1)?).map_err(|error| {
                duckdb::Error::FromSqlConversionFailure(
                    1,
                    duckdb::types::Type::BigInt,
                    Box::new(error),
                )
            })?;
            let enacted_clean = u32::try_from(row.get::<_, i64>(2)?).map_err(|error| {
                duckdb::Error::FromSqlConversionFailure(
                    2,
                    duckdb::types::Type::BigInt,
                    Box::new(error),
                )
            })?;
            Ok(ClassHistory {
                class_key: row.get(0)?,
                enacted_total,
                enacted_clean,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// The runs the autopilot started since a time. A run started when its
/// decision got a `run_started` event: the autopilot writes it just before
/// it hands the playbook to the runner, for an enact verdict run with
/// `--execute` and for an approved decision alike. A decision that was only
/// recorded started no run.
const RUNS_STARTED_SINCE: &str =
    "SELECT COUNT(*) FROM autopilot_events WHERE kind = 'run_started' AND at_ns >= ?";

/// When the autopilot last started a run on a service.
const LAST_RUN_STARTED_ON: &str = "SELECT MAX(e.at_ns)
     FROM autopilot_events e
     JOIN autopilot_decisions d ON d.id = e.decision_id
     WHERE e.kind = 'run_started' AND d.service_id = ?";

/// Count of the runs the autopilot started since `since_ns` (the daily
/// budget input). Only a run that started counts.
///
/// # Errors
///
/// Returns an error if the query fails, or the count does not fit a `u32`.
#[must_use = "callers must use the returned run count"]
pub fn autopilot_runs_started_since(
    store: &AnalyticsStore,
    since_ns: i64,
) -> Result<u32, AnalyticsError> {
    let n: i64 = store
        .__connection()
        .query_row(RUNS_STARTED_SINCE, params![since_ns], |r| r.get(0))?;
    u32::try_from(n).map_err(|error| {
        AnalyticsError::Internal(format!("autopilot run count is outside u32: {error}"))
    })
}

/// When the autopilot last started a run on a service, for cooldowns. Only
/// a run that started counts.
///
/// # Errors
///
/// Returns an error if the query fails.
#[must_use = "callers must use the returned timestamp"]
pub fn autopilot_last_run_started_on(
    store: &AnalyticsStore,
    service_id: &str,
) -> Result<Option<i64>, AnalyticsError> {
    let ts = store
        .__connection()
        .query_row(LAST_RUN_STARTED_ON, params![service_id], |r| {
            r.get::<_, Option<i64>>(0)
        })?;
    Ok(ts)
}

/// The changes since the time in both parameters, newest first per
/// service: the change events of the autopilot, and the changes a person
/// or a CI job recorded in `service_changes` that are not declared small.
/// A recorded change has no detail of its own: the version, environment
/// and reference make it.
const CHANGES_SINCE: &str = "SELECT service_id, at_ns, source, detail,
            NULL AS service_version, NULL AS environment, NULL AS reference
     FROM autopilot_change_events
     WHERE at_ns >= ?
     UNION ALL
     SELECT service_name, changed_at_ns, source, NULL,
            service_version, environment, reference
     FROM service_changes
     WHERE changed_at_ns >= ? AND substantive IS DISTINCT FROM FALSE
     ORDER BY service_id, at_ns DESC";

/// The detail of a recorded change, such as `1.5.0 in prod (abc123)`.
fn recorded_detail(version: &str, environment: Option<&str>, reference: Option<&str>) -> String {
    let mut detail = version.to_owned();
    if let Some(environment) = environment {
        detail.push_str(" in ");
        detail.push_str(environment);
    }
    if let Some(reference) = reference {
        detail.push_str(" (");
        detail.push_str(reference);
        detail.push(')');
    }
    detail
}

/// Change events newer than `since_ns`, newest first per service: those
/// of the autopilot, and the changes recorded with `tumult change record`
/// or `POST /api/changes`, but a change recorded as not substantive.
///
/// # Errors
///
/// Returns an error if the query fails.
#[must_use = "callers must use the returned change events"]
pub fn change_events_since(
    store: &AnalyticsStore,
    since_ns: i64,
) -> Result<Vec<ChangeEventRecord>, AnalyticsError> {
    let mut stmt = store.__connection().prepare(CHANGES_SINCE)?;
    let rows = stmt
        .query_map(params![since_ns, since_ns], |row| {
            let detail: Option<String> = row.get(3)?;
            let version: Option<String> = row.get(4)?;
            let environment: Option<String> = row.get(5)?;
            let reference: Option<String> = row.get(6)?;
            Ok(ChangeEventRecord {
                service_id: row.get(0)?,
                at_ns: row.get(1)?,
                source: row.get(2)?,
                detail: detail.or_else(|| {
                    let version = version?;
                    Some(recorded_detail(
                        &version,
                        environment.as_deref(),
                        reference.as_deref(),
                    ))
                }),
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use tumult_lake::{AnalyticsStore, DecisionRecord};

    use super::*;

    fn decision(id: &str, verdict: &str, service: &str) -> DecisionRecord {
        DecisionRecord {
            id: id.into(),
            decided_at_ns: 1_000,
            trigger: "staleness".into(),
            service_id: service.into(),
            tier: Some("data".into()),
            plugin: "tumult-postgres".into(),
            action: "kill-connections".into(),
            article_id: "compliance:NIS2/Art.21(2)(c)".into(),
            score: 1.5,
            reasons: serde_json::json!(["r1"]),
            confidence: "high".into(),
            playbook: Some("demo/experiments/demo-topo-recommended.toon".into()),
            validator: serde_json::json!({"hollow": [], "enactable": true}),
            verdict: verdict.into(),
            gate_rules: serde_json::json!([["enabled", true]]),
            gate_detail: serde_json::json!({}),
            policy_hash: "abc123".into(),
            autonomy_score: Some(1.0),
        }
    }

    #[test]
    fn decision_lifecycle_is_append_only_events() {
        let s = AnalyticsStore::in_memory().unwrap();
        s.insert_autopilot_decision(&decision("d1", "enact", "svc:db"))
            .unwrap();
        s.append_autopilot_event("d1", 1_100, "run_started", &serde_json::json!({}))
            .unwrap();
        s.append_autopilot_event(
            "d1",
            1_200,
            "run_completed",
            &serde_json::json!({"experiment_id": "x"}),
        )
        .unwrap();

        let rows = autopilot_decisions(&s, None, 10).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].last_event.as_deref(), Some("run_completed"));

        let history = autopilot_class_history(&s).unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].enacted_total, 1);
        assert_eq!(history[0].enacted_clean, 1);
        assert_eq!(
            history[0].class_key,
            "tumult-postgres::kill-connections@data"
        );
    }

    #[test]
    fn an_enact_decision_that_started_no_run_is_no_sample_of_the_ladder() {
        let s = AnalyticsStore::in_memory().unwrap();
        s.insert_autopilot_decision(&decision("recorded", "enact", "svc:db"))
            .unwrap();
        assert!(autopilot_class_history(&s).unwrap().is_empty());

        s.insert_autopilot_decision(&decision("clean", "enact", "svc:db"))
            .unwrap();
        s.append_autopilot_event("clean", 1_100, "run_started", &serde_json::json!({}))
            .unwrap();
        s.append_autopilot_event("clean", 1_200, "run_completed", &serde_json::json!({}))
            .unwrap();
        s.insert_autopilot_decision(&decision("cut-short", "enact", "svc:db"))
            .unwrap();
        s.append_autopilot_event("cut-short", 1_300, "run_started", &serde_json::json!({}))
            .unwrap();

        let history = autopilot_class_history(&s).unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].enacted_total, 2);
        assert_eq!(history[0].enacted_clean, 1);
    }

    #[test]
    fn queue_filter_and_decision_lookup() {
        let s = AnalyticsStore::in_memory().unwrap();
        s.insert_autopilot_decision(&decision("d1", "propose", "svc:db"))
            .unwrap();
        s.insert_autopilot_decision(&decision("d2", "enact", "svc:db"))
            .unwrap();

        assert_eq!(
            autopilot_decisions(&s, Some("propose"), 10).unwrap().len(),
            1
        );
        assert!(autopilot_decision(&s, "d1").unwrap().is_some());
        assert!(autopilot_decision(&s, "nope").unwrap().is_none());
    }

    #[test]
    fn only_a_run_that_started_counts_for_the_budget_and_the_cooldown() {
        let s = AnalyticsStore::in_memory().unwrap();
        // An enact verdict of a pass without --execute: no run started.
        s.insert_autopilot_decision(&decision("recorded", "enact", "svc:db"))
            .unwrap();
        assert_eq!(autopilot_runs_started_since(&s, 0).unwrap(), 0);
        assert_eq!(autopilot_last_run_started_on(&s, "svc:db").unwrap(), None);

        // A run of an enact verdict, and a run a person approved.
        s.insert_autopilot_decision(&decision("enacted", "enact", "svc:db"))
            .unwrap();
        s.append_autopilot_event("enacted", 1_100, "run_started", &serde_json::json!({}))
            .unwrap();
        s.append_autopilot_event("enacted", 1_150, "run_completed", &serde_json::json!({}))
            .unwrap();
        s.insert_autopilot_decision(&decision("approved", "propose", "svc:db"))
            .unwrap();
        s.append_autopilot_event("approved", 1_200, "human_approved", &serde_json::json!({}))
            .unwrap();
        s.append_autopilot_event("approved", 1_300, "run_started", &serde_json::json!({}))
            .unwrap();

        assert_eq!(autopilot_runs_started_since(&s, 0).unwrap(), 2);
        assert_eq!(autopilot_runs_started_since(&s, 1_300).unwrap(), 1);
        assert_eq!(autopilot_runs_started_since(&s, 1_301).unwrap(), 0);
        assert_eq!(
            autopilot_last_run_started_on(&s, "svc:db").unwrap(),
            Some(1_300)
        );
        assert_eq!(autopilot_last_run_started_on(&s, "svc:none").unwrap(), None);
    }

    #[test]
    fn decision_ids_that_start_with_a_prefix_come_newest_first() {
        let s = AnalyticsStore::in_memory().unwrap();
        for (id, decided_at_ns) in [("ab-old", 1_000), ("ab-new", 2_000), ("abc", 1_500)] {
            let mut record = decision(id, "propose", "svc:db");
            record.decided_at_ns = decided_at_ns;
            s.insert_autopilot_decision(&record).unwrap();
        }
        s.insert_autopilot_decision(&decision("xab", "propose", "svc:db"))
            .unwrap();

        assert_eq!(
            autopilot_decision_ids_with_prefix(&s, "ab").unwrap(),
            ["ab-new", "abc", "ab-old"]
        );
        assert_eq!(
            autopilot_decision_ids_with_prefix(&s, "abc").unwrap(),
            ["abc"]
        );
        // The prefix is text, not a pattern.
        assert!(autopilot_decision_ids_with_prefix(&s, "a%")
            .unwrap()
            .is_empty());
        assert!(autopilot_decision_ids_with_prefix(&s, "_b")
            .unwrap()
            .is_empty());
        assert!(autopilot_decision_ids_with_prefix(&s, "zz")
            .unwrap()
            .is_empty());
    }

    #[test]
    fn change_events_since_filters_and_orders() {
        let s = AnalyticsStore::in_memory().unwrap();
        s.record_change_event("svc:db", 100, "deploy", Some("v1.2.3"))
            .unwrap();
        s.record_change_event("svc:db", 200, "config", None)
            .unwrap();
        s.record_change_event("svc:api", 150, "deploy", Some("v9"))
            .unwrap();
        // Older than the cutoff: excluded.
        s.record_change_event("svc:db", 10, "deploy", None).unwrap();

        let rows = change_events_since(&s, 50).unwrap();
        assert_eq!(rows.len(), 3);
        // Ordered by service_id, then newest first within a service.
        assert_eq!(rows[0].service_id, "svc:api");
        assert_eq!(rows[0].at_ns, 150);
        assert_eq!(rows[1].service_id, "svc:db");
        assert_eq!(rows[1].at_ns, 200);
        assert_eq!(rows[1].source, "config");
        assert_eq!(rows[1].detail, None);
        assert_eq!(rows[2].service_id, "svc:db");
        assert_eq!(rows[2].at_ns, 100);
        assert_eq!(rows[2].detail.as_deref(), Some("v1.2.3"));

        // A cutoff beyond every event yields nothing.
        assert!(change_events_since(&s, 1_000).unwrap().is_empty());
    }

    /// A change of payments-api to `version` at `at_ns` that CI recorded.
    fn recorded(id: &str, version: &str, at_ns: i64) -> tumult_lake::ServiceChange {
        tumult_lake::ServiceChange {
            id: id.into(),
            service: "payments-api".into(),
            environment: None,
            version: version.into(),
            previous_version: None,
            changed_at_ns: at_ns,
            source: tumult_lake::ChangeSource::Ci,
            reference: None,
            substantive: None,
            recorded_by: "ci-bot".into(),
            recorded_at_ns: at_ns + 5,
        }
    }

    #[test]
    fn change_events_since_reads_the_recorded_changes_of_a_service_beside_its_own() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("lake.duckdb");
        let lake = tumult_lake::Store::open(&path).unwrap();
        let writer = lake.writer().unwrap();
        for change in [
            tumult_lake::ServiceChange {
                environment: Some("prod".into()),
                reference: Some("abc123".into()),
                ..recorded("c-1", "1.5.0", 150)
            },
            recorded("c-2", "1.6.0", 300),
            tumult_lake::ServiceChange {
                substantive: Some(false),
                ..recorded("c-small", "1.6.1", 250)
            },
            recorded("c-old", "1.4.0", 10),
        ] {
            writer.record_service_change(&change).unwrap();
        }
        drop(writer);
        drop(lake);
        let s = AnalyticsStore::open(&path).unwrap();
        s.record_change_event("svc:db", 200, "deploy", Some("v2"))
            .unwrap();

        let rows: Vec<(String, i64, String, Option<String>)> = change_events_since(&s, 50)
            .unwrap()
            .into_iter()
            .map(|r| (r.service_id, r.at_ns, r.source, r.detail))
            .collect();

        assert_eq!(
            rows,
            [
                (
                    "payments-api".into(),
                    300,
                    "ci".into(),
                    Some("1.6.0".into())
                ),
                (
                    "payments-api".into(),
                    150,
                    "ci".into(),
                    Some("1.5.0 in prod (abc123)".into())
                ),
                ("svc:db".into(), 200, "deploy".into(), Some("v2".into())),
            ],
            "a change recorded as not substantive asks for nothing"
        );
    }
}

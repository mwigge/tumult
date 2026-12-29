//! The evidence of one run on its page: `GET /api/experiments/{id}`.
//!
//! The store is filled the way a run fills it: a journal goes through the
//! writer of the server. What the page says is then compared with what the
//! journal says, part by part.

use std::path::PathBuf;

use serde_json::{json, Value};
use tumult_core::slo::{read_rts, Outage, SloImpact, TestAdvice, TestBand, TIME_TO_ACT_S};
use tumult_core::types::{
    ActivityResult, ExperimentStatus, Journal, LoadResult, LoadSample, NfrState, NfrVerdict,
    PlannedOutage, PostResult, ProbeSample, SamplePhase,
};
use tumult_lake::{MetricGaugeRow, MetricSumRow};

use crate::common::*;

/// The journal of a recorded run: a steady state, a method, a load with
/// its windows, two objectives and the samples of a probe.
fn recorded_run() -> Journal {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../examples/recorded/api-saturation.journal.toon");
    tumult_core::journal::read_journal(&path).expect("recorded journal")
}

async fn store(srv: &TestServer, journal: &Journal) {
    let journal = journal.clone();
    exec_write(srv, move |w| {
        w.ingest_journal(&journal, None)
            .map(|_| ())
            .map_err(|e| e.to_string())
    })
    .await;
}

/// The page of the run `id`.
async fn page_of(srv: &TestServer, id: &str) -> Value {
    let (status, page) = get(&srv.base, &format!("/api/experiments/{id}")).await;
    assert_eq!(status, 200, "{page}");
    page
}

fn step(phase: &str, result: &ActivityResult) -> Value {
    json!({
        "phase": phase,
        "name": result.name,
        "activity_type": result.activity_type,
        "status": result.status,
        "started_at_ns": result.started_at_ns,
        "duration_ms": result.duration_ms,
        "output": result.output,
        "error": result.error,
    })
}

/// The steps of a run in the order it took them.
fn steps(journal: &Journal) -> Vec<Value> {
    let probes = |hypothesis: &Option<tumult_core::types::HypothesisResult>| {
        hypothesis
            .as_ref()
            .map_or(Vec::new(), |h| h.probe_results.clone())
    };
    let phases = [
        ("hypothesis_before", probes(&journal.steady_state_before)),
        ("method", journal.method_results.clone()),
        ("hypothesis_after", probes(&journal.steady_state_after)),
        ("rollback", journal.rollback_results.clone()),
    ];
    phases
        .iter()
        .flat_map(|(phase, results)| results.iter().map(move |result| step(phase, result)))
        .collect()
}

/// One window of a load. A window says what became of its requests, and
/// which timeout they were held to, only when the tool told.
fn window(sample: &LoadSample) -> Value {
    let mut window = json!({
        "ts_ns": sample.ts_ns,
        "window_s": sample.duration_s,
        "throughput_rps": sample.throughput_rps,
        "latency_p50_ms": sample.latency_p50_ms,
        "latency_p95_ms": sample.latency_p95_ms,
        "latency_p99_ms": sample.latency_p99_ms,
        "error_rate": sample.error_rate,
    });
    if let Some(counts) = sample.counts {
        window["requests_sent"] = json!(counts.sent as f64);
        window["requests_ok"] = json!(counts.ok as f64);
        window["requests_timed_out"] = json!(counts.timed_out as f64);
    }
    if let Some(timeout_ms) = sample.request_timeout_ms {
        window["request_timeout_ms"] = json!(timeout_ms);
    }
    window
}

fn load(load: &LoadResult) -> Value {
    json!({
        "tool": load.tool,
        "started_at_ns": load.started_at_ns,
        "ended_at_ns": load.ended_at_ns,
        "duration_s": load.duration_s,
        "vus": load.vus,
        "throughput_rps": load.throughput_rps,
        "latency_p50_ms": load.latency_p50_ms,
        "latency_p95_ms": load.latency_p95_ms,
        "latency_p99_ms": load.latency_p99_ms,
        "error_rate": load.error_rate,
        "total_requests": load.total_requests,
        "thresholds_met": load.thresholds_met,
        "windows": load.samples.iter().map(window).collect::<Vec<Value>>(),
    })
}

fn sample(sample: &ProbeSample) -> Value {
    json!({
        "probe": sample.probe,
        "phase": sample.phase,
        "ts_ns": sample.ts_ns,
        "duration_ms": sample.duration_ms as f64,
        "ok": sample.ok,
    })
}

/// The objectives of a run as the page lists them: a verdict without an
/// observed value says so with a `null`, and so does one that has no word
/// on whether the run recovered, no reason or no SLO.
fn objectives(journal: &Journal) -> Vec<Value> {
    let verdicts = journal.objectives.iter().flat_map(|o| &o.verdicts);
    verdicts
        .map(|verdict| {
            let slo = journal
                .slo_impacts
                .iter()
                .find(|impact| impact.objectives.contains(&verdict.nfr_id))
                .map(|impact| impact.slo_id.clone());
            json!({
                "nfr_id": verdict.nfr_id,
                "kind": verdict.kind,
                "metric": verdict.metric,
                "operator": verdict.operator,
                "threshold": verdict.threshold,
                "observed": verdict.observed,
                "state": verdict.state,
                "margin": verdict.margin,
                "criticality": verdict.criticality,
                "recovered": verdict.recovered,
                "reason": verdict.reason,
                "slo_id": slo,
            })
        })
        .collect()
}

/// What the run cost each SLO, as the page lists it: the RTS 2024/1772
/// reading is `null` for a run that saw no outage, and the band at the
/// start is `null` for a run that kept none.
fn slos(journal: &Journal) -> Vec<Value> {
    journal
        .slo_impacts
        .iter()
        .map(|impact| {
            json!({
                "slo_id": impact.slo_id,
                "bad_events": impact.bad_events,
                "budget_burned": impact.budget_burned,
                "downtime_seen_s": impact.downtime_seen_s,
                "projected_downtime_s": impact.rts.as_ref().and_then(|r| r.projected_downtime_s),
                "rts": impact.rts,
                "band_at_start": impact.advice_at_start.as_ref().map(|a| a.band.as_str()),
            })
        })
        .collect()
}

/// What the page of a run has to say about it, read from its journal.
fn evidence(journal: &Journal) -> Value {
    let outcome = journal.objectives.as_ref();
    let post = journal.post_result.as_ref();
    let mut samples: Vec<&ProbeSample> = journal.probe_samples.iter().collect();
    samples.sort_by_key(|sample| sample.ts_ns);
    json!({
        "kind": journal.kind,
        "started_at_ns": journal.started_at_ns,
        "ended_at_ns": journal.ended_at_ns,
        "hypothesis": {
            "before_met": journal.steady_state_before.as_ref().map(|h| h.met),
            "after_met": journal.steady_state_after.as_ref().map(|h| h.met),
        },
        "recovery": {
            "rto_target_s": outcome.and_then(|o| o.rto_target_s),
            // A recovery of 0 s measured nothing: the recorded journals of
            // 3.0.3 wrote it for a run that saw no outage.
            "rto_measured_s": outcome.and_then(|o| o.rto_measured_s).filter(|s| *s > 0.0),
            "rpo_target_s": outcome.and_then(|o| o.rpo_target_s),
            "rpo_measured_s": outcome.and_then(|o| o.rpo_measured_s),
            "impact_observed": post.and_then(|p| p.impact_observed),
            "outage_started_at_ns": post.and_then(|p| p.outage_started_at_ns),
            "recovered_at_ns": post.and_then(|p| p.recovered_at_ns),
            "planned_outages": (!journal.planned_outages.is_empty())
                .then_some(&journal.planned_outages),
        },
        "steps": steps(journal),
        "objectives": objectives(journal),
        "slos": slos(journal),
        "load": journal.load_result.as_ref().map(load),
        "probe_samples": samples.into_iter().map(sample).collect::<Vec<Value>>(),
        "probe_samples_total": journal.probe_samples.len(),
    })
}

/// Compare the evidence of a page with the journal of its run, one part
/// after the other, so that a difference names its part.
fn assert_evidence(page: &Value, journal: &Journal) {
    let expected = evidence(journal);
    let parts = expected.as_object().expect("an object");
    for (part, value) in parts {
        assert_eq!(&page["evidence"][part], value, "{part}");
    }
    assert_eq!(page["evidence"], expected);
}

#[tokio::test]
async fn the_page_of_a_run_shows_what_its_journal_says() {
    let journal = recorded_run();
    // The recorded run has every part of the evidence, more than once
    // where the order of the rows matters.
    let recorded_load = journal.load_result.as_ref().expect("a load");
    assert!(recorded_load.samples.len() > 1, "one window or none");
    assert!(steps(&journal).len() > 3, "too few steps");
    assert!(objectives(&journal).len() > 1, "one objective or none");
    assert!(journal.probe_samples.len() > 100, "too few samples");
    let srv = spawn_server().await;
    store(&srv, &journal).await;

    let page = page_of(&srv, &journal.experiment_id).await;

    assert_eq!(page["experiment"]["name"], journal.experiment_title);
    assert_evidence(&page, &journal);
}

#[tokio::test]
async fn a_run_without_a_steady_state_a_load_or_an_objective_says_so() {
    let journal = tumult_lake::duckdb_store::sample_journal("plain", ExperimentStatus::Completed);
    let srv = spawn_server().await;
    store(&srv, &journal).await;

    let page = page_of(&srv, "plain").await;

    assert_evidence(&page, &journal);
    let evidence = &page["evidence"];
    assert_eq!(evidence["kind"], "chaos");
    assert_eq!(
        evidence["hypothesis"],
        json!({"before_met": null, "after_met": null})
    );
    assert_eq!(evidence["load"], Value::Null);
    assert_eq!(evidence["objectives"], json!([]));
    assert_eq!(evidence["slos"], json!([]));
    assert_eq!(evidence["probe_samples"], json!([]));
    assert_eq!(evidence["steps"].as_array().map(Vec::len), Some(1));
}

/// What a run did to an SLO that `objective` names: 3 bad events, and an
/// outage of `downtime_s` that the page alert detects after a minute when
/// `outage` is set.
fn impact(slo: &str, objective: &str, downtime_s: f64, outage: bool) -> SloImpact {
    SloImpact {
        slo_id: slo.into(),
        objectives: vec![objective.into()],
        target: 0.99,
        window_days: 28,
        probes: vec!["health".into()],
        valid_events: 120,
        bad_events: 3,
        burn_rate: Some(2.5),
        budget_burned: Some(0.0006),
        downtime_seen_s: Some(downtime_s),
        recovered: outage.then_some(true),
        rts: outage.then(|| {
            read_rts(&Outage {
                critical_service: Some(true),
                detected: Some((60.0, "page".into())),
                time_to_act_s: TIME_TO_ACT_S,
                time_to_recover_s: downtime_s,
            })
        }),
        advice_at_start: None,
    }
}

#[tokio::test]
async fn the_evidence_of_a_run_says_what_it_cost_each_slo_its_objectives_name() {
    let mut journal = recorded_run();
    journal.slo_impacts = vec![
        impact("health-availability", "health-survives", 3.0, true),
        impact("health-recovery", "recovers", 0.0, false),
    ];
    let srv = spawn_server().await;
    store(&srv, &journal).await;

    let page = page_of(&srv, &journal.experiment_id).await;

    assert_evidence(&page, &journal);
    let evidence = &page["evidence"];
    assert_eq!(evidence["objectives"][0]["slo_id"], "health-availability");
    assert_eq!(evidence["objectives"][1]["slo_id"], "health-recovery");
    assert_eq!(evidence["slos"][0]["projected_downtime_s"], json!(963.0));
    assert_eq!(evidence["slos"][0]["rts"]["detected_by"], "page");
    assert_eq!(evidence["slos"][0]["rts"]["criterion_met"], false);
    assert_eq!(evidence["slos"][1]["rts"], Value::Null);
}

#[tokio::test]
async fn the_evidence_of_a_run_gives_the_band_each_slo_had_at_its_start() {
    let mut journal = recorded_run();
    let mut held = impact("health-availability", "health-survives", 0.0, false);
    held.advice_at_start = Some(TestAdvice {
        band: TestBand::Protect,
        reason: "10 % of the error budget is left, under 20 %".into(),
        budget_left: 0.1,
        burn_rate: 0.9,
    });
    journal.slo_impacts = vec![held, impact("health-recovery", "recovers", 0.0, false)];
    let srv = spawn_server().await;
    store(&srv, &journal).await;

    let page = page_of(&srv, &journal.experiment_id).await;

    assert_evidence(&page, &journal);
    let slos = &page["evidence"]["slos"];
    assert_eq!(slos[0]["band_at_start"], "protect", "{slos}");
    assert_eq!(slos[1]["band_at_start"], Value::Null, "{slos}");
}

#[tokio::test]
async fn a_run_that_left_no_journal_has_no_evidence() {
    let srv = spawn_server().await;

    let page = page_of(&srv, "exp-pass").await;

    assert_eq!(page.get("evidence"), Some(&Value::Null), "{page}");
}

/// A sample of `probe` taken `at_s` seconds into the run of `journal`.
fn sample_at(journal: &Journal, probe: &str, phase: SamplePhase, at_s: i64) -> ProbeSample {
    ProbeSample {
        probe: probe.into(),
        phase,
        ts_ns: journal.started_at_ns + at_s * NS,
        duration_ms: 7,
        ok: at_s % 2 == 0,
        reading: None,
    }
}

#[tokio::test]
async fn the_evidence_of_a_run_is_not_the_evidence_of_another() {
    let mut first = tumult_lake::duckdb_store::sample_journal("first", ExperimentStatus::Completed);
    first.probe_samples = vec![sample_at(&first, "health", SamplePhase::During, 1)];
    let mut second = recorded_run();
    second.experiment_id = "second".into();
    // A second load, whose windows are at other times with other values.
    let mut third = recorded_run();
    third.experiment_id = "third".into();
    for window in &mut third.load_result.as_mut().expect("a load").samples {
        window.ts_ns += NS;
        window.throughput_rps += 1.0;
    }
    let srv = spawn_server().await;
    store(&srv, &first).await;
    store(&srv, &second).await;
    store(&srv, &third).await;

    assert_evidence(&page_of(&srv, "first").await, &first);
    assert_evidence(&page_of(&srv, "second").await, &second);
    assert_evidence(&page_of(&srv, "third").await, &third);
}

#[tokio::test]
async fn a_run_that_lost_its_steady_state_says_which_check_it_failed() {
    let mut journal = recorded_run();
    journal.status = ExperimentStatus::Deviated;
    journal
        .steady_state_after
        .as_mut()
        .expect("a steady state after")
        .met = false;
    let srv = spawn_server().await;
    store(&srv, &journal).await;

    let page = page_of(&srv, &journal.experiment_id).await;

    assert_evidence(&page, &journal);
    assert_eq!(
        page["evidence"]["hypothesis"],
        json!({"before_met": true, "after_met": false})
    );
}

#[tokio::test]
async fn the_recovery_of_a_run_is_each_measure_next_to_its_own_target() {
    let mut journal = recorded_run();
    let outcome = journal.objectives.as_mut().expect("objectives");
    outcome.rto_target_s = Some(30.0);
    outcome.rto_measured_s = Some(12.5);
    outcome.rpo_target_s = Some(60.0);
    outcome.rpo_measured_s = Some(4.25);
    let srv = spawn_server().await;
    store(&srv, &journal).await;

    let page = page_of(&srv, &journal.experiment_id).await;

    assert_evidence(&page, &journal);
    assert_eq!(
        page["evidence"]["recovery"],
        json!({
            "rto_target_s": 30.0,
            "rto_measured_s": 12.5,
            "rpo_target_s": 60.0,
            "rpo_measured_s": 4.25,
            "impact_observed": null,
            "outage_started_at_ns": null,
            "recovered_at_ns": null,
            "planned_outages": null,
        })
    );
}

/// The recorded run with an RTO of 30 s, whose probes saw the outage start
/// at `outage_at_s` and the target back at `back_at_s`, in seconds from its
/// start, and whose verdict on the RTO is `rto`.
fn with_outage(
    id: &str,
    outage_at_s: Option<i64>,
    back_at_s: Option<i64>,
    rto: NfrVerdict,
) -> Journal {
    let mut journal = recorded_run();
    journal.experiment_id = id.into();
    let start = journal.started_at_ns;
    let post: &mut PostResult = journal.post_result.as_mut().expect("a post phase");
    post.impact_observed = Some(outage_at_s.is_some());
    post.outage_started_at_ns = outage_at_s.map(|s| start + s * NS);
    post.recovered_at_ns = back_at_s.map(|s| start + s * NS);
    let outcome = journal.objectives.as_mut().expect("objectives");
    outcome.rto_target_s = Some(30.0);
    outcome.rto_measured_s = rto.recovered.filter(|back| *back).and(rto.observed);
    outcome.verdicts.push(rto);
    journal
}

/// The verdict on an RTO of 30 s.
fn rto_verdict(observed: Option<f64>, state: NfrState, recovered: Option<bool>) -> NfrVerdict {
    NfrVerdict {
        nfr_id: "rto".into(),
        kind: tumult_core::types::NfrKind::Rto,
        metric: "recovery.mttr_s".into(),
        operator: tumult_core::types::NfrOperator::Lte,
        threshold: 30.0,
        observed,
        state,
        margin: None,
        criticality: tumult_core::types::NfrCriticality::Blocking,
        recovered,
        reason: None,
    }
}

#[tokio::test]
async fn the_evidence_of_a_run_says_whether_it_recovered_and_why() {
    let mut back = with_outage(
        "back",
        Some(10),
        Some(14),
        rto_verdict(Some(4.0), NfrState::Met, Some(true)),
    );
    back.planned_outages = vec![PlannedOutage {
        guard: "db-guard".into(),
        allowed_s: 10.0,
        down_after_s: 0.4,
        back_after_s: Some(4.6),
    }];
    let never = with_outage(
        "never",
        Some(10),
        None,
        rto_verdict(Some(41.5), NfrState::Breached, Some(false)),
    );
    let unaffected = with_outage(
        "unaffected",
        None,
        None,
        NfrVerdict {
            reason: Some(NfrVerdict::NO_OUTAGE_OBSERVED.into()),
            ..rto_verdict(None, NfrState::Inconclusive, None)
        },
    );
    let srv = spawn_server().await;
    for journal in [&back, &never, &unaffected] {
        store(&srv, journal).await;
    }

    let rto_of = |page: &Value| {
        page["evidence"]["objectives"]
            .as_array()
            .expect("objectives")
            .iter()
            .find(|objective| objective["nfr_id"] == "rto")
            .cloned()
            .expect("the verdict on the rto")
    };
    let start = back.started_at_ns;
    let page = page_of(&srv, "back").await;
    assert_evidence(&page, &back);
    assert_eq!(page["evidence"]["recovery"]["impact_observed"], true);
    assert_eq!(
        page["evidence"]["recovery"]["outage_started_at_ns"],
        json!(start + 10 * NS)
    );
    assert_eq!(
        page["evidence"]["recovery"]["recovered_at_ns"],
        json!(start + 14 * NS)
    );
    assert_eq!(rto_of(&page)["recovered"], true);
    // What the guard measured, against the time it gave.
    assert_eq!(
        page["evidence"]["recovery"]["planned_outages"],
        json!([{
            "guard": "db-guard", "allowed_s": 10.0, "down_after_s": 0.4, "back_after_s": 4.6,
        }])
    );

    let page = page_of(&srv, "never").await;
    assert_evidence(&page, &never);
    assert_eq!(page["evidence"]["recovery"]["recovered_at_ns"], Value::Null);
    assert_eq!(rto_of(&page)["recovered"], false);
    assert_eq!(rto_of(&page)["observed"], 41.5);

    let page = page_of(&srv, "unaffected").await;
    assert_evidence(&page, &unaffected);
    assert_eq!(page["evidence"]["recovery"]["impact_observed"], false);
    assert_eq!(rto_of(&page)["reason"], "no outage observed");
    assert_eq!(rto_of(&page)["recovered"], Value::Null);
}

#[tokio::test]
async fn the_samples_of_a_run_are_in_the_order_of_their_time() {
    let mut journal =
        tumult_lake::duckdb_store::sample_journal("order", ExperimentStatus::Completed);
    // Stored latest first, and a probe whose name starts like a load
    // series stays a probe.
    journal.probe_samples = vec![
        sample_at(&journal, "health", SamplePhase::Post, 9),
        sample_at(&journal, "load.balancer", SamplePhase::During, 4),
        sample_at(&journal, "health", SamplePhase::During, 2),
    ];
    let srv = spawn_server().await;
    store(&srv, &journal).await;

    let page = page_of(&srv, "order").await;

    assert_evidence(&page, &journal);
    let seconds: Vec<i64> = page["evidence"]["probe_samples"]
        .as_array()
        .expect("samples")
        .iter()
        .map(|sample| (sample["ts_ns"].as_i64().expect("ts_ns") - journal.started_at_ns) / NS)
        .collect();
    assert_eq!(seconds, [2, 4, 9]);
}

/// The most samples a page carries.
const MOST_SAMPLES: usize = 5000;

#[tokio::test]
async fn a_run_with_more_samples_than_a_page_carries_says_how_many_it_has() {
    let mut journal =
        tumult_lake::duckdb_store::sample_journal("long", ExperimentStatus::Completed);
    let count = i64::try_from(MOST_SAMPLES).expect("fits") + 3;
    // Stored latest first: the page has to carry the earliest ones.
    journal.probe_samples = (0..count)
        .rev()
        .map(|at_s| sample_at(&journal, "health", SamplePhase::During, at_s))
        .collect();
    let srv = spawn_server().await;
    store(&srv, &journal).await;

    let page = page_of(&srv, "long").await;

    let samples = page["evidence"]["probe_samples"]
        .as_array()
        .expect("samples");
    assert_eq!(samples.len(), MOST_SAMPLES);
    assert_eq!(page["evidence"]["probe_samples_total"], json!(count));
    let last_s =
        (samples[MOST_SAMPLES - 1]["ts_ns"].as_i64().expect("ts_ns") - journal.started_at_ns) / NS;
    assert_eq!(samples[0]["ts_ns"], json!(journal.started_at_ns));
    assert_eq!(last_s, count - 4);
}

/// The time the metrics of a run may take to arrive after its end: one
/// export interval of the metrics reader.
const EXPORT_GRACE_NS: i64 = 60 * NS;

fn sum(name: &str, ts_ns: i64) -> MetricSumRow {
    MetricSumRow {
        ts_ns,
        metric_name: name.into(),
        value: 1.0,
        experiment_name: Some("pg-failover".into()),
        ..MetricSumRow::default()
    }
}

fn gauge(name: &str, ts_ns: i64) -> MetricGaugeRow {
    MetricGaugeRow {
        ts_ns,
        metric_name: name.into(),
        value: 1.0,
        experiment_name: Some("pg-failover".into()),
        ..MetricGaugeRow::default()
    }
}

/// The names of the metric points of a page, in its order.
fn metric_names(page: &Value) -> Vec<&str> {
    let points = page["metrics"].as_array().expect("metrics");
    points
        .iter()
        .map(|point| point["metric_name"].as_str().expect("metric_name"))
        .collect()
}

#[tokio::test]
async fn the_metric_points_of_a_run_are_the_ones_of_its_time() {
    let srv = spawn_server().await;
    let before = page_of(&srv, "exp-pass").await;
    let started = before["experiment"]["started_ns"].as_i64().expect("start");
    let ended = started
        + before["experiment"]["duration_ns"]
            .as_i64()
            .expect("duration");
    // The seed has three points with the name of this run: one of its own
    // time, and two of a run of the same name twenty minutes later.
    assert_eq!(before["experiment"]["name"], "pg-failover");
    exec_write(&srv, move |w| {
        w.insert_metric_sums(&[
            sum("sum.just-before-the-start", started - 1),
            sum("sum.at-the-start", started),
            sum("sum.at-the-end-of-the-grace", ended + EXPORT_GRACE_NS),
            sum("sum.just-after-the-grace", ended + EXPORT_GRACE_NS + 1),
        ])
        .map_err(|e| e.to_string())?;
        w.insert_metric_gauges(&[
            gauge("gauge.just-before-the-start", started - 1),
            gauge("gauge.during", started + 1),
            gauge("gauge.just-after-the-grace", ended + EXPORT_GRACE_NS + 1),
        ])
        .map_err(|e| e.to_string())
    })
    .await;

    let page = page_of(&srv, "exp-pass").await;

    assert_eq!(
        metric_names(&page),
        [
            "sum.at-the-start",
            "gauge.during",
            "tumult.experiments.total",
            "sum.at-the-end-of-the-grace",
        ]
    );
}

//! The impact of a run says what the run measured: the guard, the checks of
//! the steady state and the values they read, before any comparison with a
//! usual range. A run that passed reads as one that passed.
//!
//! The store is filled the way a run fills it: a journal goes through the
//! writer of the server.

use serde_json::{json, Value};
use tumult_core::types::{
    ActivityResult, ActivityStatus, ActivityType, ExperimentStatus, HypothesisResult, Journal,
    LoadResult, LoadSample, LoadTool, PlannedOutage, PostResult, ProbeSample, RequestCounts,
    SamplePhase, SpanId, TraceId,
};
use tumult_lake::duckdb_store::sample_journal;

use crate::common::*;

const START: i64 = 1_794_867_319_000_000_000;
const CHECK: &str = "query-scalar-is-healthy";

/// One look of the check, `at_s` seconds after the start of the method.
fn look(phase: SamplePhase, at_s: i64, duration_ms: u64, ok: bool) -> ProbeSample {
    ProbeSample {
        probe: CHECK.into(),
        phase,
        ts_ns: START + at_s * NS,
        duration_ms,
        ok,
        reading: None,
    }
}

/// The look at the steady state before the method.
fn before(duration_ms: u64) -> HypothesisResult {
    HypothesisResult {
        title: "orders-db is healthy".into(),
        met: true,
        probe_results: vec![ActivityResult {
            name: CHECK.into(),
            activity_type: ActivityType::Probe,
            status: ActivityStatus::Succeeded,
            started_at_ns: START - 2 * NS,
            duration_ms,
            output: Some("1".into()),
            error: None,
            trace_id: TraceId::default(),
            span_id: SpanId::default(),
        }],
    }
}

/// What the post phase of a run says of the outage its checks saw, in seconds
/// from the start of the method.
fn post(outage_at_s: Option<i64>, back_at_s: Option<i64>) -> PostResult {
    let seconds = |s: i64| f64::from(i32::try_from(s).unwrap());
    PostResult {
        started_at_ns: START + 15 * NS,
        ended_at_ns: START + 15 * NS + NS / 10,
        duration_s: 0.1,
        samples: 1,
        probes: vec![],
        recovery_time_s: 0.0,
        full_recovery: outage_at_s.is_none() || back_at_s.is_some(),
        mttr_s: outage_at_s
            .zip(back_at_s)
            .map(|(from, to)| seconds(to - from)),
        impact_observed: Some(outage_at_s.is_some()),
        outage_started_at_ns: outage_at_s.map(|s| START + s * NS),
        recovered_at_ns: back_at_s.map(|s| START + s * NS),
    }
}

/// The run that the demo showed as "peak impact 6268x" and "recovery
/// undetermined": its container was paused for 4 seconds, the guard gave it 10,
/// and it passed.
fn paused_for_four_seconds(id: &str) -> Journal {
    let mut looks = vec![
        look(SamplePhase::During, 0, 81, true),
        look(SamplePhase::During, 1, 3_214, false),
        look(SamplePhase::During, 5, 80, true),
    ];
    looks.extend((6..14).map(|s| look(SamplePhase::During, s, 80, true)));
    looks.push(look(SamplePhase::Post, 15, 82, true));
    Journal {
        probe_samples: looks,
        steady_state_before: Some(before(84)),
        post_result: Some(post(Some(1), Some(5))),
        planned_outages: vec![PlannedOutage {
            guard: "orders-db-guard".into(),
            allowed_s: 10.0,
            down_after_s: 1.0,
            back_after_s: Some(5.1),
        }],
        ..sample_journal(id, ExperimentStatus::Completed)
    }
}

/// The impact of the run that left `journal`.
async fn impact_of(srv: &TestServer, journal: Journal) -> Value {
    let id = journal.experiment_id.clone();
    let run = format!("run-{id}");
    let of = run.clone();
    exec_write(srv, move |w| {
        w.insert_run(&tumult_lake::NewRun {
            id: run.clone(),
            registry_id: "reg-impact".into(),
            params_json: None,
            queued_at_ns: START,
            actor: None,
        })
        .map_err(|e| e.to_string())?;
        w.ingest_journal(&journal, None)
            .map_err(|e| e.to_string())?;
        w.finish_run(&run, "passed", Some(&id), None, None)
            .map_err(|e| e.to_string())
    })
    .await;
    let (status, body) = get(&srv.base, &format!("/api/runs/{of}/impact")).await;
    assert_eq!(status, 200, "{body}");
    body
}

#[tokio::test]
async fn a_run_that_passed_says_how_long_its_target_was_down_and_what_its_check_read() {
    let srv = spawn_server().await;
    let body = impact_of(&srv, paused_for_four_seconds("paused")).await;

    // What the guard measured, against the time it gave.
    assert_eq!(
        body["planned_outages"],
        json!([{
            "guard": "orders-db-guard", "allowed_s": 10.0, "down_after_s": 1.0, "back_after_s": 5.1,
        }])
    );
    // The recovery is the one the run stored, as every other page shows it.
    assert_eq!(body["recovery_status"], "recovered", "{body}");
    assert_eq!(body["recovery_time_s"], 4.0);
    assert_eq!(body["recovery_from"], "checks");
    // One sample after the fault is no range, so there is no multiple of one.
    assert_eq!(body["impact_peak"], Value::Null);
    let probe = &body["probes"][0];
    assert_eq!(probe["impact"]["during_peak"], Value::Null, "{probe}");
    assert_eq!(probe["comparison"], "too_few_samples");
    assert_eq!(
        probe["comparison_reason"],
        "it has 1 steady reading after the last step, and a usual range takes 8"
    );
    let band = &probe["series"]["bands"][0];
    for line in [&probe["series"]["median"], &band["lower"], &band["upper"]] {
        let drawn = line.as_array().unwrap().iter().filter(|v| !v.is_null());
        assert_eq!(drawn.count(), 0, "no range is drawn: {line}");
    }
    // The values themselves, in their unit.
    assert_eq!(
        probe["values"],
        json!({
            "unit": "ms",
            "before": 84.0,
            "highest": 3_214.0,
            "highest_ts_ms": START / 1_000_000 + 1_000,
            "lowest": 80.0,
            "last": 82.0,
        })
    );
    assert_eq!(probe["checks"], json!({"total": 12, "failed": 1}));
}

/// The three other ways a run that watched can end, and a run that was stored
/// before 3.0.4, which has no word on what its checks saw.
#[tokio::test]
async fn the_recovery_of_a_run_is_what_its_checks_saw() {
    let srv = spawn_server().await;
    let run = |id: &str, post_result: PostResult| Journal {
        post_result: Some(post_result),
        planned_outages: vec![],
        ..paused_for_four_seconds(id)
    };
    let not_measured = PostResult {
        mttr_s: None,
        ..post(Some(1), Some(5))
    };
    let older = PostResult {
        impact_observed: None,
        ..post(None, None)
    };
    for (id, post_result, status, from) in [
        ("calm", post(None, None), "no_outage", "checks"),
        ("stuck", post(Some(1), None), "unrecovered", "checks"),
        // An action failed, so the run does not measure the recovery from it.
        ("half-applied", not_measured, "undetermined", "checks"),
        ("older", older, "undetermined", "usual_range"),
    ] {
        let body = impact_of(&srv, run(id, post_result)).await;
        assert_eq!(body["recovery_status"], status, "{id}: {body}");
        assert_eq!(body["recovery_from"], from, "{id}");
        assert_eq!(body["recovery_time_s"], Value::Null, "{id}");
        assert_eq!(body["planned_outages"], json!([]), "{id}");
    }
}

/// Eight readings that vary are a range: it is drawn, and the check says how
/// much of the fault lay outside it. Eight that do not vary are none.
#[tokio::test]
async fn a_range_is_drawn_only_from_readings_that_have_one() {
    let srv = spawn_server().await;
    let settled = |id: &str, spread: [u64; 8]| {
        let mut journal = paused_for_four_seconds(id);
        journal.probe_samples = (0..4)
            .map(|s| look(SamplePhase::During, s, 900, true))
            .collect();
        let after = (4..).zip(spread);
        journal
            .probe_samples
            .extend(after.map(|(s, ms)| look(SamplePhase::Post, s, ms, true)));
        journal
    };
    let varied = impact_of(&srv, settled("varied", [80, 84, 78, 86, 81, 79, 85, 82])).await;
    let probe = &varied["probes"][0];
    assert_eq!(probe["comparison"], "usable", "{probe}");
    assert_eq!(probe["comparison_reason"], Value::Null);
    assert_eq!(probe["impact"]["during_outside_ratio"], 1.0);
    assert!(varied["impact_peak"].is_number());
    assert!(probe["series"]["median"][0].is_number());

    let flat = impact_of(&srv, settled("flat", [80; 8])).await;
    let probe = &flat["probes"][0];
    assert_eq!(probe["comparison"], "flat", "{probe}");
    assert_eq!(
        probe["comparison_reason"],
        "its readings after the last step give a range of next to nothing"
    );
    assert_eq!(flat["impact_peak"], Value::Null);
    assert_eq!(probe["values"]["highest"], 900.0);
    // Of four readings that are as high, the first is the one marked.
    assert_eq!(probe["values"]["highest_ts_ms"], START / 1_000_000);
}

/// A check that can not be compared still says what it read.
#[tokio::test]
async fn a_check_that_was_read_only_during_the_fault_still_says_what_it_read() {
    let srv = spawn_server().await;
    let mut journal = paused_for_four_seconds("cut-short");
    journal
        .probe_samples
        .retain(|look| look.phase == SamplePhase::During);
    let body = impact_of(&srv, journal).await;
    let probe = &body["probes"][0];
    assert!(probe["error"].is_string(), "{probe}");
    assert_eq!(probe["values"]["before"], 84.0);
    assert_eq!(probe["values"]["highest"], 3_214.0);
    assert_eq!(probe["checks"], json!({"total": 11, "failed": 1}));
}

/// The numbers of a load have units of their own, and it checks nothing.
#[tokio::test]
async fn the_numbers_of_a_load_carry_their_own_units() {
    let srv = spawn_server().await;
    let window = |at_s: i64| LoadSample {
        ts_ns: START + at_s * NS,
        duration_s: 1.0,
        vus: 4,
        requests: 40,
        throughput_rps: 40.0,
        latency_p50_ms: 12.0,
        latency_p95_ms: 30.0,
        latency_p99_ms: 45.0,
        error_rate: 0.25,
        counts: Some(RequestCounts {
            sent: 40,
            ok: 30,
            ..RequestCounts::default()
        }),
        request_timeout_ms: None,
    };
    let journal = Journal {
        load_result: Some(LoadResult {
            tool: LoadTool::K6,
            started_at_ns: START,
            ended_at_ns: START + 15 * NS,
            duration_s: 15.0,
            vus: 4,
            throughput_rps: 40.0,
            latency_p50_ms: 12.0,
            latency_p95_ms: 30.0,
            latency_p99_ms: 45.0,
            error_rate: 0.25,
            total_requests: 600,
            thresholds_met: true,
            samples: (0..15).map(window).collect(),
            execution: tumult_core::types::LoadExecution::default(),
        }),
        ..paused_for_four_seconds("loaded")
    };
    let body = impact_of(&srv, journal).await;
    let probes = body["probes"].as_array().unwrap();
    let unit = |name: &str| {
        let probe = probes.iter().find(|p| p["probe"] == name).unwrap();
        assert_eq!(probe["checks"], Value::Null, "{name}");
        probe["values"]["unit"].clone()
    };
    assert_eq!(unit("load.throughput_rps"), "requests/s");
    assert_eq!(unit("load.latency_p95_ms"), "ms");
    assert_eq!(unit("load.error_rate"), "share");
    assert_eq!(unit("load.window_s"), "s");
    for count in ["sent", "ok", "timed_out"] {
        assert_eq!(unit(&format!("load.requests_{count}")), "requests");
    }
}

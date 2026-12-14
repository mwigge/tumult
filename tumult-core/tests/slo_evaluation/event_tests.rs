//! Where the events come from: the probe samples of a run, and the points
//! of a request-duration histogram.

use std::path::Path;

use tumult_core::journal::read_journal;
use tumult_core::slo::{evaluate, probes_to_read, run_events, HistogramPoint, SloDefinition};
use tumult_core::types::{Journal, ProbeSample, SamplePhase};

use super::common::{availability, availability_of, counts, latency, parsed, MINUTE_NS};

/// A recorded run, with its own probe samples taken out.
fn recorded_run() -> Journal {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../examples/recorded/container-pause-recovery.journal.toon");
    let mut journal = read_journal(&path).expect("the recorded journal");
    journal.probe_samples.clear();
    journal
}

/// A sample of `probe`, `minute` minutes into the run, that took
/// `duration_ms` and passed when `ok`.
fn sample(journal: &Journal, probe: &str, minute: i64, duration_ms: u64, ok: bool) -> ProbeSample {
    ProbeSample {
        probe: probe.to_string(),
        phase: SamplePhase::During,
        ts_ns: journal.started_at_ns + minute * MINUTE_NS,
        duration_ms,
        ok,
        reading: None,
    }
}

/// A run with these samples: probe, minute, duration and whether it passed.
fn run(samples: &[(&str, i64, u64, bool)]) -> Journal {
    let mut journal = recorded_run();
    journal.probe_samples = samples
        .iter()
        .map(|(probe, minute, ms, ok)| sample(&journal, probe, *minute, *ms, *ok))
        .collect();
    journal
}

/// The good and the valid events of `slo` in `journal`, with the probes
/// it read.
fn read(slo: &SloDefinition, journal: &Journal, probes: &[&str]) -> (u64, u64, Vec<String>) {
    let probes: Vec<String> = probes.iter().map(|p| (*p).to_string()).collect();
    let events = run_events(journal, slo.sli(), &probes);
    let found = evaluate(slo, &events.series, events.end_ns);
    (found.counts.good(), found.counts.valid(), events.probes)
}

#[test]
fn each_sample_of_a_run_is_an_event_that_is_good_when_it_passed() {
    let journal = run(&[
        ("orders", 0, 20, true),
        ("orders", 1, 20, false),
        ("orders", 2, 20, true),
        ("orders", 3, 20, true),
    ]);

    let found = read(&availability(0.99, 28, &[]), &journal, &[]);

    assert_eq!(found, (3, 4, vec!["orders".to_string()]));
}

#[test]
fn a_latency_sample_is_good_when_it_took_at_most_the_threshold() {
    let journal = run(&[
        ("orders", 0, 100, true),
        ("orders", 1, 300, true),
        // Fast, but failed: a latency SLI judges the time only.
        ("orders", 2, 120, false),
        ("orders", 3, 301, true),
    ]);

    let found = read(&latency(300, 0.99, &[]), &journal, &[]);

    assert_eq!((found.0, found.1), (3, 4));
}

#[test]
fn the_operations_of_the_slo_name_the_probes_of_the_run() {
    let journal = run(&[
        ("orders", 0, 20, true),
        ("db-ping", 0, 5, false),
        ("orders", 1, 20, false),
        ("db-ping", 1, 5, false),
    ]);

    let found = read(&availability_of(&["orders", "payments"]), &journal, &[]);

    assert_eq!(found, (1, 2, vec!["orders".to_string()]));
}

#[test]
fn probes_named_for_the_check_take_the_place_of_the_operations() {
    let journal = run(&[
        ("orders", 0, 20, true),
        ("db-ping", 0, 5, false),
        ("db-ping", 1, 5, true),
    ]);

    let found = read(&availability_of(&["GET /orders"]), &journal, &["db-ping"]);

    assert_eq!(found, (1, 2, vec!["db-ping".to_string()]));
}

#[test]
fn an_slo_without_operations_reads_every_probe_and_names_each_once() {
    let journal = run(&[
        ("orders", 0, 20, true),
        ("db-ping", 0, 5, true),
        ("orders", 1, 20, true),
    ]);

    let found = read(&availability(0.99, 28, &[]), &journal, &[]);

    assert_eq!(
        found,
        (3, 3, vec!["orders".to_string(), "db-ping".to_string()])
    );
}

#[test]
fn a_run_without_a_sample_of_the_probes_has_no_events() {
    let journal = run(&[("db-ping", 0, 5, true)]);

    let found = read(&availability_of(&["GET /orders"]), &journal, &[]);

    assert_eq!(found, (0, 0, Vec::<String>::new()));
}

#[test]
fn probes_asked_for_come_first_then_the_probes_the_objectives_measure() {
    let metrics = [
        "probe.orders.error_rate",
        "during.error_rate",
        "probe.orders.p95_ms",
        "probe.db.ping.max_ms",
        "probe.health",
    ];

    assert_eq!(
        probes_to_read(&["db-ping".to_string()], metrics),
        ["db-ping"]
    );
    assert_eq!(probes_to_read(&[], metrics), ["orders", "db.ping"]);
    assert!(
        probes_to_read(&[], ["during.error_rate", "load.latency_p95_ms"]).is_empty(),
        "no objective measures a probe: the SLO chooses"
    );
}

#[test]
fn the_events_of_a_run_end_when_the_run_ended_or_at_a_later_sample() {
    let slo = availability(0.99, 28, &[]);
    let mut journal = run(&[("orders", 1, 20, true)]);
    journal.ended_at_ns = journal.started_at_ns + 10 * MINUTE_NS;

    let events = run_events(&journal, slo.sli(), &[]);
    assert_eq!(events.end_ns, journal.ended_at_ns);

    journal.ended_at_ns = journal.started_at_ns;
    let events = run_events(&journal, slo.sli(), &[]);
    assert_eq!(events.end_ns, journal.started_at_ns + MINUTE_NS);
}

fn point(http_status: Option<i64>, count: u64, bucket_counts: &[u64]) -> HistogramPoint {
    HistogramPoint {
        http_status,
        count,
        bucket_counts: bucket_counts.to_vec(),
        bounds_s: vec![0.1, 0.25, 0.3, 0.5],
    }
}

/// An availability SLO over a histogram: a status below 500 is good.
fn available_below_500() -> SloDefinition {
    parsed(
        "id: orders-availability
name: Orders answer
service: demo-app
sli:
  kind: availability
  source: metric
  metric: http.server.request.duration
  good:
    http_status_below: 500
objective:
  target: 0.99
  window_days: 28
",
    )
}

#[test]
fn a_histogram_point_counts_the_buckets_at_or_below_the_threshold_as_good() {
    // Buckets: up to 0.1 s, 0.25 s, 0.3 s, 0.5 s, and above 0.5 s.
    let seen = point(Some(200), 66, &[10, 20, 30, 5, 1]);

    for (threshold_ms, good) in [(300, 60), (260, 30), (250, 30), (50, 0), (2_000, 65)] {
        let slo = latency(threshold_ms, 0.99, &[]);
        assert_eq!(
            seen.counts(slo.sli().good()),
            counts(good, 66),
            "at {threshold_ms} ms"
        );
    }
}

#[test]
fn a_histogram_point_is_available_when_its_status_is_below_the_bound_or_unknown() {
    let slo = available_below_500();
    let good = slo.sli().good();

    assert_eq!(point(Some(503), 7, &[7]).counts(good), counts(0, 7));
    assert_eq!(point(Some(500), 7, &[7]).counts(good), counts(0, 7));
    assert_eq!(point(Some(404), 7, &[7]).counts(good), counts(7, 7));
    assert_eq!(point(None, 7, &[7]).counts(good), counts(7, 7));
}

#[test]
fn a_histogram_point_without_buckets_says_nothing_of_latency() {
    let slo = latency(300, 0.99, &[]);

    assert_eq!(
        point(Some(200), 9, &[]).counts(slo.sli().good()),
        counts(0, 0)
    );
}

#[test]
fn a_histogram_point_never_has_more_good_events_than_it_counted() {
    let slo = latency(300, 0.99, &[]);

    assert_eq!(
        point(None, 5, &[10, 0, 0, 0, 0]).counts(slo.sli().good()),
        counts(5, 5)
    );
}

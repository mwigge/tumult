//! The HTML report `tumult report` writes for what a journal can hold and
//! a run in the lab does not produce: a load that fell short, a breached
//! objective, a step that timed out, several versions of a target.
//!
//! Each journal is written to a file as a run writes it, and the binary
//! reads it from there.
#![cfg(unix)]

mod lab;
mod report_page;

use lab::Lab;
use report_page::journals::{
    during, journal, load, post, report_for, step, verdict, window, MILLISECOND, STARTED,
};
use report_page::{
    card, card_labels, chart_script, failed_rows, has_section, report_command, row, rows, section,
    words, written,
};
use tumult_core::journal::write_journal;
use tumult_core::types::{
    ActivityResult, ActivityStatus, ActivityType, AnalysisResult, BlastRadiusRecord, Confidence,
    DegradationLevel, DuringResult, Estimate, ExpectedOutcome, ExperimentStatus, HaltRecord,
    HypothesisResult, Journal, Layer, LoadExecution, LoadResult, LoadSample, Look, NfrCriticality,
    NfrKind, NfrOperator, NfrState, NfrVerdict, ObjectiveOutcome, PostResult, ProbeDuring,
    ProbePost, RegulatoryMapping, RegulatoryRequirement, RequestCounts, SaidBy, TargetVersion,
    Tester, TesterKind, TraceId, Trend, VersionShare, VersionSource,
};

/// Every section a report can have but its summary.
const SECTIONS: [&str; 11] = [
    "halt",
    "steady-state",
    "steps",
    "objectives",
    "load",
    "measurements",
    "target-versions",
    "blast-radius",
    "estimate",
    "analysis",
    "regulatory",
];

#[test]
fn a_run_that_did_nothing_has_a_summary_and_no_other_section() {
    let html = report_for(&journal());

    assert!(
        html.contains("<title>Tumult report: A run that was written down</title>"),
        "{html}"
    );
    assert!(
        html.contains("<h1>A run that was written down</h1>"),
        "{html}"
    );
    assert_eq!(
        card_labels(&html),
        [
            "Kind",
            "Started",
            "Duration",
            "Steady state before",
            "Steady state after",
            "Rollbacks"
        ]
    );
    assert_eq!(card(&html, "Kind"), "chaos");
    assert_eq!(card(&html, "Started"), "2026-11-16 22:15:19 UTC");
    assert_eq!(card(&html, "Duration"), "1 min 0 s");
    assert_eq!(card(&html, "Steady state before"), "not checked");
    assert_eq!(card(&html, "Steady state after"), "not checked");
    assert_eq!(card(&html, "Rollbacks"), "none run");
    for id in SECTIONS {
        assert!(!has_section(&html, id), "{id} in: {html}");
    }
}

#[test]
fn every_status_of_a_run_has_its_colour() {
    // A run that passed is ok, a run that failed is fail, and a run that
    // proves nothing either way is muted, as its verdict in the lake says.
    let colours = [
        (ExperimentStatus::Completed, "ok", "completed"),
        (ExperimentStatus::Deviated, "fail", "deviated"),
        (ExperimentStatus::Aborted, "muted", "aborted"),
        (ExperimentStatus::Failed, "fail", "failed"),
        (ExperimentStatus::Interrupted, "muted", "interrupted"),
        (ExperimentStatus::Halted, "fail", "halted"),
    ];
    for (status, class, word) in colours {
        let html = report_for(&Journal {
            status,
            ..journal()
        });

        let header = format!(
            r#"<p class="lede"><span class="badge {class}">{word}</span> Run <code>run-1</code></p>"#
        );
        assert!(html.contains(&header), "no {header} in: {html}");
    }
}

#[test]
fn the_steps_of_a_run_say_how_each_ended_and_when() {
    let trace = "b".repeat(32);
    let html = report_for(&Journal {
        method_results: vec![
            ActivityResult {
                output: Some("partial output".into()),
                ..step("timed-out", ActivityStatus::Failed, 1500, 30_000)
            },
            ActivityResult {
                activity_type: ActivityType::Probe,
                ..step("skipped-step", ActivityStatus::Skipped, 31_500, 0)
            },
            ActivityResult {
                trace_id: TraceId(trace),
                ..step("no-detail", ActivityStatus::Failed, 31_500, 250)
            },
            ActivityResult {
                output: Some("half done".into()),
                error: Some("then it broke".into()),
                ..step("both", ActivityStatus::Failed, 31_800, 9)
            },
            step("quiet", ActivityStatus::Succeeded, 31_809, 1),
        ],
        rollback_results: vec![ActivityResult {
            error: Some("no way back".into()),
            ..step("undo", ActivityStatus::Failed, 32_000, 65_000)
        }],
        rollback_failures: 1,
        ..journal()
    });

    let steps = section(&html, "steps");
    assert_eq!(
        rows(steps),
        [
            row(&["Phase", "Step", "Type", "Status", "Start", "Duration", "Trace", "Detail"]),
            row(&[
                "method",
                "timed-out",
                "action",
                "failed",
                "+1.5 s",
                "30.0 s",
                "",
                "partial output"
            ]),
            row(&[
                "method",
                "skipped-step",
                "probe",
                "skipped",
                "+31.5 s",
                "0 ms",
                "",
                ""
            ]),
            row(&[
                "method",
                "no-detail",
                "action",
                "failed",
                "+31.5 s",
                "250 ms",
                "bbbbbbbbbbbbbbbb",
                "(no detail captured)"
            ]),
            row(&[
                "method",
                "both",
                "action",
                "failed",
                "+31.8 s",
                "9 ms",
                "",
                "half done then it broke"
            ]),
            row(&[
                "method",
                "quiet",
                "action",
                "succeeded",
                "+31.8 s",
                "1 ms",
                "",
                ""
            ]),
            row(&[
                "rollback",
                "undo",
                "action",
                "failed",
                "+32.0 s",
                "1 min 5 s",
                "",
                "no way back"
            ]),
        ]
    );
    assert_eq!(
        failed_rows(steps),
        ["method", "method", "method", "rollback"]
    );
    for badge in [
        r#"<span class="badge muted">skipped</span>"#,
        r#"<span class="badge fail">failed</span>"#,
        r#"<span class="badge ok">succeeded</span>"#,
        r#"<span class="detail-output">half done</span> <span class="detail-error">then it broke</span>"#,
    ] {
        assert!(steps.contains(badge), "no {badge} in: {steps}");
    }
    assert_eq!(card(&html, "Rollbacks"), "1 run, 1 failed");
}

#[test]
fn a_steady_state_that_was_checked_once_is_shown_once() {
    let html = report_for(&Journal {
        status: ExperimentStatus::Aborted,
        steady_state_before: Some(HypothesisResult {
            title: "The target answers".into(),
            met: false,
            probe_results: vec![ActivityResult {
                activity_type: ActivityType::Probe,
                error: Some("connection refused".into()),
                ..step("answers", ActivityStatus::Failed, 0, 1300)
            }],
        }),
        ..journal()
    });

    let steady = section(&html, "steady-state");
    assert!(
        steady.contains(
            r#"<h3>Before the method: The target answers <span class="badge fail">not met</span></h3>"#
        ),
        "{steady}"
    );
    assert!(!steady.contains("After the method"), "{steady}");
    assert_eq!(
        rows(steady),
        [
            row(&["Probe", "Status", "Duration", "Trace", "Output"]),
            row(&["answers", "failed", "1.3 s", "", "connection refused"]),
        ]
    );
    assert_eq!(card(&html, "Steady state before"), "not met");
    assert_eq!(card(&html, "Steady state after"), "not checked");
}

/// Two steps may have one name. The steady state has the first look of the
/// name and the method the last, and what did not look has none.
#[test]
fn each_step_has_the_look_of_its_own_phase() {
    let look = |step: &str, layer, by| Look {
        step: step.into(),
        layer,
        by,
    };
    let probe = |name: &str, status| ActivityResult {
        activity_type: ActivityType::Probe,
        ..step(name, status, 0, 1)
    };
    let html = report_for(&Journal {
        steady_state_before: Some(HypothesisResult {
            title: "The target answers".into(),
            met: true,
            probe_results: vec![
                probe("page", ActivityStatus::Succeeded),
                probe("late", ActivityStatus::Succeeded),
            ],
        }),
        method_results: vec![
            probe("page", ActivityStatus::Succeeded),
            probe("late", ActivityStatus::Skipped),
            step("page", ActivityStatus::Succeeded, 0, 1),
        ],
        rollback_results: vec![probe("page", ActivityStatus::Succeeded)],
        looks: Some(vec![
            look("page", Some(Layer::Black), None),
            look("late", None, None),
            look("page", Some(Layer::Grey), Some(SaidBy::Step)),
        ]),
        ..journal()
    });

    let cells = |id: &str, name: usize, looked: usize| -> Vec<Vec<String>> {
        rows(section(&html, id))[1..]
            .iter()
            .map(|cells| vec![cells[name].clone(), cells[looked].clone()])
            .collect()
    };
    assert_eq!(
        cells("steady-state", 0, 1),
        [row(&["page", "Outside"]), row(&["late", "? Not said"])]
    );
    assert_eq!(
        cells("steps", 1, 3),
        [
            row(&["page", "Told, as the test says"]),
            row(&["late", "–"]),
            row(&["page", "–"]),
            row(&["page", "–"]),
        ]
    );
}

/// The part says which places no check looked from, and only when it can know.
#[test]
fn the_report_names_the_places_that_no_check_looked_from() {
    let part = |looks: Option<Vec<Look>>, with_load: bool| {
        let html = report_for(&Journal {
            looks,
            load_result: with_load.then(|| load(LoadExecution::default(), vec![])),
            ..journal()
        });
        words(section(&html, "looked-from"))
    };
    let told = Look {
        step: "healthy".into(),
        layer: Some(Layer::Grey),
        by: None,
    };
    let silent = Look {
        step: "<b>script</b>".into(),
        layer: None,
        by: None,
    };

    assert!(part(Some(vec![told.clone()]), false).starts_with(
        "What this test looked at Looked from: Told (1 check). Outside: no check. \
         Inside: no check. Outside (black box)"
    ));
    assert!(part(Some(vec![told.clone()]), true).contains(
        "Looked from: Outside (the load test), Told (1 check). Inside: no check. Outside ("
    ));
    let unsure = part(Some(vec![told, silent]), false);
    assert!(
        unsure.contains(
            "Looked from: Told (1 check). Not said: Tumult can not know what \
             '&lt;b&gt;script&lt;/b&gt;' looks at."
        ),
        "{unsure}"
    );
    assert_eq!(
        part(None, true),
        "What this test looked at Not recorded: this run is older than 3.2.0."
    );
}

#[test]
fn the_objectives_of_a_run_say_what_was_breached_and_by_how_much() {
    let html = report_for(&Journal {
        objectives: Some(ObjectiveOutcome {
            rpo_measured_s: Some(2.5),
            verdicts: vec![
                NfrVerdict {
                    observed: Some(312.5),
                    margin: Some(-62.5),
                    criticality: NfrCriticality::Blocking,
                    ..verdict("p99", NfrOperator::Lte, 250.0, NfrState::Breached)
                },
                NfrVerdict {
                    kind: NfrKind::Capacity,
                    metric: "load.vus".into(),
                    observed: Some(3.0),
                    margin: Some(0.0),
                    criticality: NfrCriticality::Minor,
                    ..verdict("exact", NfrOperator::Eq, 3.0, NfrState::Met)
                },
                NfrVerdict {
                    kind: NfrKind::Availability,
                    metric: "during.availability".into(),
                    observed: Some(0.995),
                    margin: Some(0.005),
                    ..verdict("floor", NfrOperator::Gte, 0.99, NfrState::Met)
                },
                verdict("unknown", NfrOperator::Lte, 1.5, NfrState::Inconclusive),
            ],
            ..ObjectiveOutcome::default()
        }),
        ..journal()
    });

    let objectives = section(&html, "objectives");
    assert_eq!(
        rows(objectives),
        [
            row(&["Recovery", "Target", "Measured"]),
            row(&["RPO", "not set", "2.5 s"]),
            row(&[
                "Objective",
                "Kind",
                "Metric",
                "Must be",
                "Observed",
                "Margin",
                "State",
                "Criticality"
            ]),
            row(&[
                "p99",
                "latency",
                "load.latency_p99_ms",
                "at most 250",
                "312.5",
                "-62.5",
                "breached",
                "blocking"
            ]),
            row(&[
                "exact",
                "capacity",
                "load.vus",
                "equal to 3",
                "3",
                "0",
                "met",
                "minor"
            ]),
            row(&[
                "floor",
                "availability",
                "during.availability",
                "at least 0.99",
                "0.995",
                "0.005",
                "met",
                "major"
            ]),
            row(&[
                "unknown",
                "latency",
                "load.latency_p99_ms",
                "at most 1.5",
                "not measured",
                "",
                "inconclusive",
                "major"
            ]),
        ]
    );
    assert_eq!(failed_rows(objectives), ["p99"]);
    for badge in [
        r#"<span class="badge fail">breached</span>"#,
        r#"<span class="badge ok">met</span>"#,
        r#"<span class="badge warn">inconclusive</span>"#,
    ] {
        assert!(objectives.contains(badge), "no {badge} in: {objectives}");
    }
    assert_eq!(card(&html, "Objectives"), "2 of 4 met");
}

#[test]
fn a_recovery_target_without_a_verdict_is_shown_without_a_count() {
    let html = report_for(&Journal {
        objectives: Some(ObjectiveOutcome {
            rto_target_s: Some(30.0),
            ..ObjectiveOutcome::default()
        }),
        ..journal()
    });

    assert_eq!(
        rows(section(&html, "objectives")),
        [
            row(&["Recovery", "Target", "Measured"]),
            row(&["RTO", "30.0 s", "not measured"]),
        ]
    );
    assert!(!card_labels(&html).contains(&"Objectives".to_string()));
}

#[test]
fn the_rto_of_a_run_that_never_recovered_says_so_and_has_no_margin() {
    let html = report_for(&Journal {
        objectives: Some(ObjectiveOutcome {
            rto_target_s: Some(2.0),
            verdicts: vec![NfrVerdict {
                kind: NfrKind::Rto,
                metric: "recovery.mttr_s".into(),
                observed: Some(29.1),
                criticality: NfrCriticality::Blocking,
                recovered: Some(false),
                ..verdict("rto", NfrOperator::Lte, 2.0, NfrState::Breached)
            }],
            ..ObjectiveOutcome::default()
        }),
        ..journal()
    });

    let objectives = section(&html, "objectives");
    assert_eq!(
        rows(objectives)[1],
        row(&["RTO", "2.0 s", "at least 29.1 s, not recovered"])
    );
    assert_eq!(
        rows(objectives)[3],
        row(&[
            "rto",
            "rto",
            "recovery.mttr_s",
            "at most 2",
            "at least 29.1, not recovered",
            "",
            "breached",
            "blocking"
        ])
    );
    assert_eq!(failed_rows(objectives), ["rto"]);
}

#[test]
fn the_rto_of_a_run_that_saw_no_outage_says_so() {
    let html = report_for(&Journal {
        objectives: Some(ObjectiveOutcome {
            rto_target_s: Some(2.0),
            verdicts: vec![NfrVerdict {
                kind: NfrKind::Rto,
                metric: "recovery.mttr_s".into(),
                criticality: NfrCriticality::Blocking,
                reason: Some(NfrVerdict::NO_OUTAGE_OBSERVED.into()),
                ..verdict("rto", NfrOperator::Lte, 2.0, NfrState::Inconclusive)
            }],
            ..ObjectiveOutcome::default()
        }),
        ..journal()
    });

    let objectives = section(&html, "objectives");
    assert_eq!(
        rows(objectives)[3],
        row(&[
            "rto",
            "rto",
            "recovery.mttr_s",
            "at most 2",
            "no outage observed",
            "",
            "inconclusive",
            "blocking"
        ])
    );
    assert!(failed_rows(objectives).is_empty());
}

#[test]
fn a_load_that_did_not_come_back_from_its_spike_is_no_rto() {
    let html = report_for(&Journal {
        objectives: Some(ObjectiveOutcome {
            rto_target_s: Some(30.0),
            verdicts: vec![NfrVerdict {
                kind: NfrKind::Recovery,
                metric: "load.spike_recovery_s".into(),
                observed: Some(12.0),
                recovered: Some(false),
                ..verdict("back", NfrOperator::Lte, 10.0, NfrState::Breached)
            }],
            ..ObjectiveOutcome::default()
        }),
        ..journal()
    });

    assert_eq!(
        rows(section(&html, "objectives"))[1],
        row(&["RTO", "30.0 s", "not measured"])
    );
}

#[test]
fn objectives_that_say_nothing_are_no_section() {
    let html = report_for(&Journal {
        objectives: Some(ObjectiveOutcome::default()),
        ..journal()
    });

    assert!(!has_section(&html, "objectives"), "{html}");
    assert!(!card_labels(&html).contains(&"Objectives".to_string()));
}

#[test]
fn a_load_whose_plan_fell_short_says_how() {
    let html = report_for(&Journal {
        load_result: Some(load(
            LoadExecution {
                planned_windows: Some(6),
                completed_windows: Some(3),
                unanswered_windows: 2,
                lost_to_unanswered: 1,
                aborted: false,
                reasons: vec![
                    "two windows got no answer".into(),
                    "one window never ran".into(),
                ],
                requests: Some(RequestCounts {
                    sent: 100,
                    ok: 60,
                    timed_out: 20,
                    transport: 5,
                    http_4xx: 4,
                    http_5xx: 3,
                    http_other: 2,
                    unclassified: 6,
                }),
                censored_windows: 1,
            },
            vec![
                window(2000, 20.0, 80.0, 999.9),
                window(12_000, 200.0, 1000.0, 1000.5),
            ],
        )),
        ..journal()
    });

    assert_eq!(
        rows(section(&html, "load")),
        [
            row(&["Tool", "k6"]),
            row(&["Users", "4"]),
            row(&["Duration", "1 min 0 s"]),
            row(&["Requests", "750"]),
            row(&["Throughput", "12.5 requests/s"]),
            row(&["Latency p50", "40.0 ms"]),
            row(&["Latency p95", "900.3 ms"]),
            row(&["Latency p99", "1000.0 ms"]),
            row(&["Error rate", "40.00 %"]),
            row(&["Thresholds", "not met"]),
            row(&["Windows", "3 of 6 completed"]),
            row(&["Windows without an answer", "2"]),
            row(&["Windows that never ran in a blackout", "1"]),
            row(&["Windows with a p99 among the timeouts", "1"]),
            row(&[
                "Why the plan fell short",
                "two windows got no answer; one window never ran"
            ]),
            row(&[
                "Requests by outcome",
                "sent 100, ok 60, timed out 20, transport errors 5, 4xx 4, 5xx 3, \
                 other status 2, unclassified 6"
            ]),
            row(&[
                "Start",
                "Length",
                "Users",
                "Requests",
                "Throughput",
                "p50",
                "p95",
                "p99",
                "Error rate"
            ]),
            row(&[
                "+2.0 s",
                "10.0 s",
                "4",
                "125",
                "12.5 requests/s",
                "20.0 ms",
                "80.0 ms",
                "999.9 ms",
                "25.00 %"
            ]),
            row(&[
                "+12.0 s",
                "10.0 s",
                "4",
                "125",
                "12.5 requests/s",
                "200.0 ms",
                "at least 1000.0 ms",
                "at least 1000.5 ms",
                "25.00 %"
            ]),
        ]
    );
}

#[test]
fn a_load_says_only_what_its_tool_told() {
    let html = report_for(&Journal {
        load_result: Some(LoadResult {
            thresholds_met: true,
            ..load(
                LoadExecution {
                    // A count of the plan alone says nothing of how it went.
                    planned_windows: Some(6),
                    requests: Some(RequestCounts {
                        sent: 750,
                        timed_out: 750,
                        ..RequestCounts::default()
                    }),
                    ..LoadExecution::default()
                },
                vec![LoadSample {
                    request_timeout_ms: None,
                    ..window(2000, 20.0, 80.0, 5000.0)
                }],
            )
        }),
        ..journal()
    });

    let load = rows(section(&html, "load"));
    assert_eq!(
        load[9..],
        [
            row(&["Thresholds", "met"]),
            row(&["Requests by outcome", "sent 750, timed out 750"]),
            row(&[
                "Start",
                "Length",
                "Users",
                "Requests",
                "Throughput",
                "p50",
                "p95",
                "p99",
                "Error rate"
            ]),
            // Without a request timeout no percentile is a lower bound.
            row(&[
                "+2.0 s",
                "10.0 s",
                "4",
                "125",
                "12.5 requests/s",
                "20.0 ms",
                "80.0 ms",
                "5000.0 ms",
                "25.00 %"
            ]),
        ]
    );
}

#[test]
fn a_load_without_windows_has_no_table_of_windows() {
    let html = report_for(&Journal {
        load_result: Some(load(
            LoadExecution {
                aborted: true,
                ..LoadExecution::default()
            },
            vec![],
        )),
        ..journal()
    });

    let load = section(&html, "load");
    assert_eq!(
        rows(load)[10..],
        [row(&["Cut", "the load was cut before its planned end"])]
    );
    assert!(!load.contains("<thead>"), "{load}");
}

#[test]
fn the_versions_the_telemetry_of_the_target_named_are_in_the_report() {
    let share = |version: &str, requests| VersionShare {
        version: version.into(),
        requests,
    };
    let html = report_for(&Journal {
        target_version: Some(TargetVersion {
            version: "1.4.2".into(),
            version_source: VersionSource::Mixed,
            shares: vec![share("1.4.2", 900), share("1.4.3", 100)],
        }),
        ..journal()
    });

    assert_eq!(
        card(&html, "Target version"),
        "1.4.2 (mixed, 90.00 % of the requests)"
    );
    assert_eq!(
        rows(section(&html, "target-versions")),
        [
            row(&["Version", "Requests"]),
            row(&["1.4.2", "900"]),
            row(&["1.4.3", "100"]),
        ]
    );
}

#[test]
fn a_version_one_build_served_alone_has_no_shares() {
    let html = report_for(&Journal {
        target_version: Some(TargetVersion {
            version: "1.4.2".into(),
            version_source: VersionSource::Observed,
            shares: vec![],
        }),
        ..journal()
    });

    assert_eq!(card(&html, "Target version"), "1.4.2 (observed)");
    assert!(!has_section(&html, "target-versions"), "{html}");
}

#[test]
fn the_measurements_of_a_run_are_those_of_each_probe_during_and_after_the_fault() {
    let html = report_for(&Journal {
        during_result: Some(during()),
        post_result: Some(post()),
        ..journal()
    });

    let measured = section(&html, "measurements");
    let titles: Vec<String> = measured
        .split("<h3>")
        .skip(1)
        .map(|part| words(part.split("</h3>").next().unwrap_or(part)))
        .collect();
    assert_eq!(titles, ["During the fault", "After the fault"]);
    assert_eq!(
        rows(measured),
        [
            row(&["Fault active", "12.5 s"]),
            row(&["Sample interval", "500 ms"]),
            row(&[
                "Probe",
                "Before",
                "Samples",
                "Mean",
                "Min",
                "Max",
                "Error rate",
                "Breaches",
                "First breach"
            ]),
            row(&[
                "api",
                "not measured",
                "25",
                "12.3 ms",
                "2.0 ms",
                "80.0 ms",
                "20.00 %",
                "5",
                "+1.5 s"
            ]),
            row(&[
                "db",
                "not measured",
                "24",
                "3.0 ms",
                "1.0 ms",
                "4.0 ms",
                "0.00 %",
                "0",
                ""
            ]),
            row(&["Watched for", "30.0 s"]),
            row(&["Samples", "30"]),
            row(&[
                "Recovery, from the end of the method",
                "at least 30.0 s, not recovered"
            ]),
            row(&["Full recovery", "no"]),
            row(&[
                "Probe",
                "Mean",
                "p95",
                "Error rate",
                "Back in tolerance",
                "Recovery time"
            ]),
            row(&["api", "10.0 ms", "20.5 ms", "10.00 %", "yes", "4.2 s"]),
            row(&[
                "db",
                "3.0 ms",
                "4.0 ms",
                "100.00 %",
                "no",
                "at least 30.0 s, not recovered"
            ]),
        ]
    );
}

#[test]
fn the_time_a_run_took_to_recover_is_in_the_report() {
    let html = report_for(&Journal {
        during_result: Some(DuringResult {
            probes: vec![],
            ..during()
        }),
        post_result: Some(PostResult {
            probes: vec![],
            recovery_time_s: 4.2,
            full_recovery: true,
            mttr_s: Some(5.5),
            ..post()
        }),
        ..journal()
    });

    assert_eq!(
        rows(section(&html, "measurements")),
        [
            row(&["Fault active", "12.5 s"]),
            row(&["Sample interval", "500 ms"]),
            row(&["Watched for", "30.0 s"]),
            row(&["Samples", "30"]),
            row(&["Recovery, from the end of the method", "4.2 s"]),
            row(&["Full recovery", "yes"]),
            row(&["Recovery, from the first failed read", "5.5 s"]),
        ]
    );
}

#[test]
fn a_run_that_never_watched_the_recovery_has_no_part_for_it() {
    let html = report_for(&Journal {
        during_result: Some(during()),
        ..journal()
    });

    let measured = section(&html, "measurements");
    assert!(measured.contains("<h3>During the fault</h3>"), "{measured}");
    assert!(!measured.contains("After the fault"), "{measured}");
}

#[test]
fn a_halt_says_what_the_guard_saw_and_how_long_the_halt_took() {
    let halt = HaltRecord {
        guard_name: "error-budget".into(),
        observed: Some("0.31".into()),
        safe_condition: "range [0, 0.05]".into(),
        breach_count: 3,
        breached_at_ns: STARTED + 2500 * MILLISECOND,
        time_to_halt_ms: 2600,
        rollback_ms: 40,
    };
    let halted = Journal {
        status: ExperimentStatus::Halted,
        halt: Some(halt.clone()),
        ..journal()
    };

    let html = report_for(&halted);

    assert!(
        html.contains("<section id=\"halt\" class=\"callout\">\n<h2>Halted by a guard</h2>"),
        "{html}"
    );
    assert_eq!(
        rows(section(&html, "halt")),
        [
            row(&["Guard", "error-budget"]),
            row(&["Safe condition", "range [0, 0.05]"]),
            row(&["Observed", "0.31"]),
            row(&["Breaches", "3"]),
            row(&["Breached at", "+2.5 s"]),
            row(&["Time to halt", "2.6 s"]),
            row(&["Rollback time", "40 ms"]),
        ]
    );
    // The halt is what a reader must see first.
    let (before_halt, _) = html.split_once("<section id=\"halt\"").expect("the halt");
    assert!(!before_halt.contains("<section"), "{before_halt}");

    let silent = report_for(&Journal {
        halt: Some(HaltRecord {
            observed: None,
            ..halt
        }),
        ..halted
    });
    assert_eq!(
        rows(section(&silent, "halt"))[2],
        row(&["Observed", "no output"])
    );
}

#[test]
fn what_a_run_was_planned_with_is_shown_as_far_as_it_was_said() {
    let html = report_for(&Journal {
        estimate: Some(Estimate {
            expected_outcome: ExpectedOutcome::Deviated,
            expected_recovery_s: None,
            expected_degradation: None,
            expected_data_loss: None,
            confidence: None,
            rationale: None,
            prior_runs: None,
        }),
        blast_radius: Some(BlastRadiusRecord {
            note: None,
            max_concurrent_faults: None,
            peak_concurrent_faults: 3,
        }),
        analysis: Some(AnalysisResult {
            estimate_accuracy: None,
            estimate_recovery_delta_s: Some(-1.5),
            estimate_data_loss_correct: None,
            trend: Some(Trend::Improving),
            resilience_score: None,
        }),
        regulatory: Some(RegulatoryMapping {
            frameworks: vec!["dora".into()],
            requirements: vec![],
            tester: None,
            scenarios: Vec::new(),
        }),
        ..journal()
    });

    assert_eq!(
        rows(section(&html, "estimate")),
        [row(&["Expected outcome", "deviated"])]
    );
    assert_eq!(
        rows(section(&html, "blast-radius")),
        [row(&["Peak concurrent faults", "3"])]
    );
    assert_eq!(
        rows(section(&html, "analysis")),
        [
            row(&["Recovery against the estimate", "-1.5 s"]),
            row(&["Trend", "improving"]),
        ]
    );
    assert_eq!(
        words(section(&html, "regulatory")),
        "Regulatory mapping Frameworks: dora"
    );
}

#[test]
fn an_estimate_and_an_analysis_say_all_that_they_hold() {
    let html = report_for(&Journal {
        estimate: Some(Estimate {
            expected_outcome: ExpectedOutcome::Unaffected,
            expected_recovery_s: Some(90.0),
            expected_degradation: Some(DegradationLevel::Severe),
            expected_data_loss: Some(true),
            confidence: Some(Confidence::Low),
            rationale: Some("The replica is a region away".into()),
            prior_runs: Some(0),
        }),
        analysis: Some(AnalysisResult {
            estimate_accuracy: Some(0.625),
            estimate_recovery_delta_s: Some(12.25),
            estimate_data_loss_correct: Some(false),
            trend: Some(Trend::Degrading),
            resilience_score: Some(0.75),
        }),
        ..journal()
    });

    assert_eq!(
        rows(section(&html, "estimate")),
        [
            row(&["Expected outcome", "unaffected"]),
            row(&["Expected recovery", "1 min 30 s"]),
            row(&["Expected degradation", "severe"]),
            row(&["Expected data loss", "yes"]),
            row(&["Confidence", "low"]),
            row(&["Rationale", "The replica is a region away"]),
            row(&["Prior runs", "0"]),
        ]
    );
    // The value of 0 or 1 of the run is no score: the status of the run
    // says whether it completed.
    assert_eq!(
        rows(section(&html, "analysis")),
        [
            row(&["Estimate accuracy", "62.50 %"]),
            row(&["Recovery against the estimate", "12.25 s"]),
            row(&["Data loss as expected", "no"]),
            row(&["Trend", "degrading"]),
        ]
    );
}

#[test]
fn an_analysis_and_a_mapping_that_say_nothing_are_no_sections() {
    let html = report_for(&Journal {
        analysis: Some(AnalysisResult {
            estimate_accuracy: None,
            estimate_recovery_delta_s: None,
            estimate_data_loss_correct: None,
            trend: None,
            resilience_score: None,
        }),
        regulatory: Some(RegulatoryMapping {
            frameworks: vec![],
            requirements: vec![],
            tester: None,
            scenarios: Vec::new(),
        }),
        ..journal()
    });

    assert!(!has_section(&html, "analysis"), "{html}");
    assert!(!has_section(&html, "regulatory"), "{html}");
}

#[test]
fn requirements_without_a_framework_are_a_table_alone() {
    let html = report_for(&Journal {
        regulatory: Some(RegulatoryMapping {
            frameworks: vec![],
            requirements: vec![RegulatoryRequirement {
                id: "A.17.1".into(),
                description: "Continuity is tested".into(),
                evidence: "This run".into(),
            }],
            tester: None,
            scenarios: Vec::new(),
        }),
        ..journal()
    });

    let regulatory = section(&html, "regulatory");
    assert!(!regulatory.contains("Frameworks"), "{regulatory}");
    assert_eq!(
        rows(regulatory),
        [
            row(&["Requirement", "Description", "Evidence"]),
            row(&["A.17.1", "Continuity is tested", "This run"]),
        ]
    );
}

#[test]
fn a_dora_requirement_shows_the_registry_id_it_names_and_the_tester_is_named() {
    let requirement = |id: &str| RegulatoryRequirement {
        id: id.into(),
        description: "d".into(),
        evidence: "e".into(),
    };
    let html = report_for(&Journal {
        regulatory: Some(RegulatoryMapping {
            frameworks: vec!["DORA".into()],
            requirements: vec![
                requirement("Art. 12(1)"),
                requirement("dora.art25.1"),
                requirement("DORA-Art24"),
            ],
            tester: Some(Tester {
                name: "Red Team Ltd".into(),
                kind: TesterKind::External,
            }),
            scenarios: Vec::new(),
        }),
        ..journal()
    });

    let regulatory = section(&html, "regulatory");
    assert!(
        words(regulatory).contains("Tester: Red Team Ltd (external)"),
        "{regulatory}"
    );
    assert_eq!(
        rows(regulatory),
        [
            row(&["Requirement", "Description", "Evidence"]),
            row(&["Art. 12(1) (dora.art12.1)", "d", "e"]),
            row(&["dora.art25.1", "d", "e"]),
            row(&["DORA-Art24 (dora.art24)", "d", "e"]),
        ]
    );
}

/// A text no report may take for markup, with a number to find it by.
fn markup(number: &mut u32) -> String {
    *number += 1;
    format!("<x-{number}> & \"co\"")
}

/// A journal in which every text is markup; the journal and how many texts
/// it holds.
fn journal_of_markup() -> (Journal, u32) {
    let mut n = 0;
    let mut said = |status: ActivityStatus| ActivityResult {
        name: markup(&mut n),
        output: Some(markup(&mut n)),
        error: Some(markup(&mut n)),
        trace_id: TraceId(markup(&mut n)),
        ..step("", status, 0, 1)
    };
    let before = said(ActivityStatus::Succeeded);
    let after = said(ActivityStatus::Failed);
    let method = said(ActivityStatus::Failed);
    let rollback = said(ActivityStatus::Succeeded);
    let journal = Journal {
        experiment_title: markup(&mut n),
        experiment_id: markup(&mut n),
        status: ExperimentStatus::Halted,
        steady_state_before: Some(HypothesisResult {
            title: markup(&mut n),
            met: true,
            probe_results: vec![before],
        }),
        steady_state_after: Some(HypothesisResult {
            title: markup(&mut n),
            met: false,
            probe_results: vec![after],
        }),
        method_results: vec![method],
        rollback_results: vec![rollback],
        halt: Some(HaltRecord {
            guard_name: markup(&mut n),
            observed: Some(markup(&mut n)),
            safe_condition: markup(&mut n),
            breach_count: 1,
            breached_at_ns: STARTED,
            time_to_halt_ms: 1,
            rollback_ms: 1,
        }),
        target_version: Some(TargetVersion {
            version: "<x-version>".into(),
            version_source: VersionSource::Mixed,
            shares: vec![
                VersionShare {
                    version: "<x-version>".into(),
                    requests: 1,
                },
                VersionShare {
                    version: markup(&mut n),
                    requests: 1,
                },
            ],
        }),
        objectives: Some(ObjectiveOutcome {
            verdicts: vec![NfrVerdict {
                nfr_id: markup(&mut n),
                metric: markup(&mut n),
                ..verdict("", NfrOperator::Lte, 1.0, NfrState::Inconclusive)
            }],
            ..ObjectiveOutcome::default()
        }),
        load_result: Some(load(
            LoadExecution {
                reasons: vec![markup(&mut n), markup(&mut n)],
                ..LoadExecution::default()
            },
            vec![],
        )),
        during_result: Some(DuringResult {
            probes: vec![ProbeDuring {
                name: markup(&mut n),
                ..during().probes.remove(0)
            }],
            ..during()
        }),
        post_result: Some(PostResult {
            probes: vec![ProbePost {
                name: markup(&mut n),
                ..post().probes.remove(0)
            }],
            ..post()
        }),
        blast_radius: Some(BlastRadiusRecord {
            note: Some(markup(&mut n)),
            max_concurrent_faults: None,
            peak_concurrent_faults: 0,
        }),
        estimate: Some(Estimate {
            expected_outcome: ExpectedOutcome::Recovered,
            expected_recovery_s: None,
            expected_degradation: None,
            expected_data_loss: None,
            confidence: None,
            rationale: Some(markup(&mut n)),
            prior_runs: None,
        }),
        regulatory: Some(RegulatoryMapping {
            frameworks: vec![markup(&mut n), markup(&mut n)],
            requirements: vec![RegulatoryRequirement {
                id: markup(&mut n),
                description: markup(&mut n),
                evidence: markup(&mut n),
            }],
            tester: None,
            scenarios: Vec::new(),
        }),
        ..journal()
    };
    (journal, n)
}

#[test]
fn no_text_of_a_journal_is_markup_in_its_report() {
    let (journal, texts) = journal_of_markup();
    let lab = Lab::with_state("ok");
    write_journal(&journal, &lab.path("journal.toon")).expect("write the journal");

    let output = report_command(&lab, &lab.path("journal.toon"))
        .args(["--trace-ui-base", "https://traces.example/\"><x-base>"])
        .output()
        .expect("run tumult");
    // The script of the charts is no text of the journal.
    let html = written(&lab, &output).replace(&chart_script(), "");

    assert!(!html.contains("<x-"), "{html}");
    assert!(!html.contains("\"co\""), "{html}");
    for number in 1..=texts {
        let escaped = format!("&lt;x-{number}&gt; &amp; &quot;co&quot;");
        assert!(html.contains(&escaped), "no {escaped} in: {html}");
    }
    assert!(html.contains("&lt;x-version&gt;"), "{html}");
    assert!(
        html.contains(r#"href="https://traces.example/&quot;&gt;&lt;x-base&gt;/trace/&lt;x-"#),
        "{html}"
    );
}

//! The HTML report `tumult report` writes for the journal of a real run.
//!
//! The journals are the ones of runs in the lab (`sh` steps on a state
//! file) and one that the proof of the examples recorded. The report is
//! read from the file the binary wrote.
#![cfg(unix)]

mod lab;
mod report_page;

use std::path::{Path, PathBuf};

use lab::{
    experiment, heal, inject, leave_marker, seen_by_the_probe, step, step_within, with_block, Lab,
    UNTIL_SEEN,
};
use report_page::{
    between, card, card_labels, chart_script, chart_script_source, columns, failed_rows,
    has_section, report, report_command, report_of, row, rows, section, words, written,
    GENERATED_TEXT,
};
use tumult_core::types::{ExperimentStatus, HypothesisResult, Journal};
use tumult_test_utils::assert_kept;

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the workspace")
        .to_path_buf()
}

/// Where the first lines differ, for the message of a failed comparison.
fn first_difference(report: &str, kept: &str) -> String {
    let mut kept_lines = kept.lines();
    for (number, line) in report.lines().enumerate() {
        let kept_line = kept_lines.next().unwrap_or("(no further line)");
        if line != kept_line {
            return format!(
                "line {}:\n  report: {line}\n  kept:   {kept_line}",
                number + 1
            );
        }
    }
    "the kept report is longer".to_string()
}

#[test]
fn the_report_of_a_recorded_run_is_the_one_kept_with_the_tests() {
    let lab = Lab::with_state("ok");
    let recorded = workspace().join("examples/recorded/api-saturation.journal.toon");
    let kept_at = workspace().join("tumult-cli/tests/golden/api-saturation.report.html");
    let version = concat!("<strong>Tumult</strong> v", env!("CARGO_PKG_VERSION"));

    // The script of the charts is kept in a file of its own, and the report
    // of the next version is the same report.
    let html = report_of(&lab, &recorded)
        .replace(&chart_script_source(), "'{sha256 of the script}'")
        .replace(&chart_script(), "{report-charts.js}")
        .replace(version, "<strong>Tumult</strong> v{version}");

    assert_kept(&kept_at, &html);
}

/// A saved report has no header, so the file says what it may do: its own
/// script draws the charts, no other runs, and nothing is loaded.
#[test]
fn a_report_names_the_one_script_it_may_run() {
    let lab = Lab::with_state("ok");
    let recorded = workspace().join("examples/recorded/api-saturation.journal.toon");

    let html = report_of(&lab, &recorded);

    let policy = format!(
        "<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; \
         script-src {}; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'\">",
        chart_script_source()
    );
    let at = html.find(&policy).expect("a policy with the hash");
    assert!(at < html.find("<title>").unwrap());
}

#[test]
fn the_text_of_an_experiment_is_no_markup_in_its_report() {
    let lab = Lab::with_state("ok");
    let method = [
        step("show", "probe", "echo '<img src=x>'"),
        step("break", "action", "echo '<u>broken</u>' >&2; exit 3"),
    ]
    .concat();
    let definition = experiment(&method, &leave_marker())
        .replace(
            "title: Probe tolerance",
            r#"title: "<script>alert(1)</script> & co""#,
        )
        .replace("title: The target says ok", r#"title: "<b>steady</b>""#);
    let output = lab.run_command(&definition).output().expect("run tumult");
    let journal = lab.journal(&output);
    assert_eq!(journal.experiment_title, "<script>alert(1)</script> & co");

    // The run has steps, so its report has a chart and the script of the
    // charts, which is not text of the experiment.
    let html = report(&lab).replace(&chart_script(), "");

    assert!(
        html.contains(
            "<title>Tumult report: &lt;script&gt;alert(1)&lt;/script&gt; &amp; co</title>"
        ),
        "{html}"
    );
    assert!(
        html.contains("<h1>&lt;script&gt;alert(1)&lt;/script&gt; &amp; co</h1>"),
        "{html}"
    );
    assert!(html.contains("&lt;b&gt;steady&lt;/b&gt;"), "{html}");
    assert!(html.contains("&lt;img src=x&gt;"), "{html}");
    assert!(html.contains("&lt;u&gt;broken&lt;/u&gt;"), "{html}");
    for markup in ["<script>alert", "<b>steady", "<img", "<u>"] {
        assert!(!html.contains(markup), "{markup} in: {html}");
    }
}

/// Everything a definition can ask a run to judge and to write down.
const EVERY_BLOCK: &str = r#"kind: dr
target:
  system: lab-target
  technology: file
  environment: lab
  version: "1.4.2"

rpo_target_s: 5.0

nfr[1]{id,kind,metric,operator,threshold}:
  stays-up,availability,during.availability,gte,0.0

blast_radius: One state file in the lab
max_concurrent_faults: 2

estimate:
  expected_outcome: recovered
  expected_recovery_s: 2.0
  expected_degradation: moderate
  expected_data_loss: false
  confidence: high
  rationale: The heal step writes ok again
  prior_runs: 3

load:
  tool: oha
  script: "http://127.0.0.1:9/health"
  vus: 2
  duration_s: 2.0

regulatory:
  frameworks[2]: dora,nis2
  requirements[1]{id,description,evidence}:
    dora.art25,Test of ICT tools and systems,The journal of this run
"#;

/// Run the experiment of every block in a new lab; the journal of the run
/// and its report.
fn report_of_every_block() -> (Journal, String) {
    let lab = Lab::with_state("ok");
    // The probes read once a second. The fault holds until a read saw the
    // target down, and half a second more.
    let fault = format!("echo down > state; {UNTIL_SEEN}; sleep 0.5");
    let method = [step_within("inject", "action", &fault, 30.0), heal()].concat();
    let definition = with_block(
        &seen_by_the_probe(&experiment(&method, &leave_marker())),
        EVERY_BLOCK,
    );
    let output = lab
        .run_command(&definition)
        .env("TUMULT_OHA_BINARY", lab.oha_stand_in())
        .output()
        .expect("run tumult");
    let journal = lab.journal(&output);
    assert_eq!(journal.status, ExperimentStatus::Completed);
    (journal, report(&lab))
}

#[test]
fn the_report_sums_the_run_up_in_its_cards() {
    let (_, html) = report_of_every_block();

    assert!(
        html.contains(r#"<span class="badge ok">completed</span>"#),
        "{html}"
    );
    assert_eq!(card(&html, "Kind"), "dr");
    assert_eq!(card(&html, "Target version"), "1.4.2 (declared)");
    assert_eq!(card(&html, "Steady state before"), "met");
    assert_eq!(card(&html, "Steady state after"), "met");
    assert_eq!(card(&html, "Objectives"), "2 of 3 met");
    assert_eq!(card(&html, "Rollbacks"), "none run");
    // A declared version is one version: there are no shares to show.
    assert!(!has_section(&html, "target-versions"), "{html}");
}

#[test]
fn the_header_of_the_report_names_the_target_and_its_environment() {
    let (_, html) = report_of_every_block();

    let header = words(between(&html, "<header>", "</header>"));

    assert!(header.ends_with("Target lab-target in lab"), "{header}");
}

#[test]
fn the_header_of_the_report_of_a_run_without_a_target_names_none() {
    let lab = Lab::with_state("ok");
    lab.run(&[inject(), heal()].concat());

    let header = words(between(&report(&lab), "<header>", "</header>"));

    assert!(!header.contains("Target"), "{header}");
}

#[test]
fn the_report_shows_the_steady_state_and_the_steps_of_the_run() {
    let (journal, html) = report_of_every_block();

    let steady = section(&html, "steady-state");
    let titles: Vec<String> = steady
        .split("<h3>")
        .skip(1)
        .map(|check| words(check.split("</h3>").next().unwrap_or(check)))
        .collect();
    assert_eq!(
        titles,
        [
            "Before the method: The target says ok met",
            "After the method: The target says ok met"
        ]
    );
    assert_eq!(
        rows(steady),
        [
            row(&[
                "Probe",
                "Looked from",
                "Status",
                "Duration",
                "Trace",
                "Output"
            ]),
            row(&[
                "steady",
                "? Not said",
                "succeeded",
                &probe_time(journal.steady_state_before.as_ref()),
                "",
                "ok"
            ]),
            row(&[
                "Probe",
                "Looked from",
                "Status",
                "Duration",
                "Trace",
                "Output"
            ]),
            row(&[
                "steady",
                "? Not said",
                "succeeded",
                &probe_time(journal.steady_state_after.as_ref()),
                "",
                "ok"
            ]),
        ]
    );
    assert_eq!(
        columns(section(&html, "steps"), &[0, 1, 2, 4]),
        [
            row(&["Phase", "Step", "Type", "Status"]),
            row(&["method", "inject", "action", "succeeded"]),
            row(&["method", "heal", "action", "succeeded"]),
        ]
    );
}

/// A probe step that asks `url`, where nothing answers.
fn asks(name: &str, url: &str) -> String {
    format!(
        "  - name: {name}\n    activity_type: probe\n    provider:\n      type: native\n      \
         plugin: tumult-http\n      function: check\n      arguments:\n        url: \"{url}\"\n"
    )
}

/// The journal, the lines on stdout and the report of one real run say the
/// same of where its checks looked from.
#[test]
fn a_run_says_where_its_checks_looked_from_on_stdout_and_in_its_report() {
    let lab = Lab::with_state("ok");
    let said =
        step("script", "probe", "true").replace("    provider:", "    layer: white\n    provider:");
    let method = [
        inject(),
        asks("checkout", "http://127.0.0.1:1/checkout"),
        asks("health", "http://127.0.0.1:1/health"),
        said,
    ]
    .concat();
    let output = lab
        .run_command(&experiment(&method, &leave_marker()))
        .output()
        .expect("run tumult");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let places = "Looked from: Outside (1 check), Told (1 check), Inside (1 check)";
    let not_said = "Not said: Tumult can not know what 'steady' looks at. Add a line to the step: \
                    layer: black (outside), grey (told), white (inside) or none (it looks at \
                    nothing)";
    assert!(
        stdout.contains(&format!("{places}\n  {not_said}\n")),
        "{stdout}"
    );
    let html = report(&lab);
    let part = words(section(&html, "looked-from"));
    assert!(part.contains(&format!("{places}. {not_said}")), "{part}");
    assert!(
        part.ends_with("Krönika shows the signals it recorded."),
        "{part}"
    );
    assert_eq!(
        columns(section(&html, "steps"), &[1, 3])[1..],
        [
            row(&["inject", "–"]),
            row(&["checkout", "Outside"]),
            row(&["health", "Told"]),
            row(&["script", "Inside, as the test says"]),
            row(&["leave-marker", "–"]),
        ]
    );
}

/// How long the probe of `check` took, as a report writes it: the journal
/// has the milliseconds, and a probe of the lab takes less than a minute.
fn probe_time(check: Option<&HypothesisResult>) -> String {
    let check = check.expect("the journal has the check");
    let ms = check.probe_results[0].duration_ms;
    if ms < 1000 {
        return format!("{ms} ms");
    }
    format!(
        "{:.1} s",
        std::time::Duration::from_millis(ms).as_secs_f64()
    )
}

/// A time in seconds as the report writes one below a second.
fn below_a_second(value: f64) -> String {
    assert!(value < 1.0, "{value}");
    format!("{:.0} ms", (value * 1000.0).round())
}

#[test]
fn the_report_shows_the_objectives_and_the_load_of_the_run() {
    let (journal, html) = report_of_every_block();

    // The RTO runs from the read that saw the outage to the read after
    // the heal: half a second, the heal and one read.
    let objectives_of_run = journal.objectives.expect("a recovery target");
    let rto_s = objectives_of_run.rto_measured_s.expect("a measured rto");
    let measured = if rto_s < 1.0 {
        below_a_second(rto_s)
    } else {
        format!("{rto_s:.1} s")
    };
    assert!((0.3..1.8).contains(&rto_s), "{rto_s}");
    let objectives = section(&html, "objectives");
    assert_eq!(
        columns(objectives, &[0, 1, 2, 3, 6, 7]),
        [
            row(&["Recovery", "Target", "Measured"]),
            row(&["RTO", "30.0 s", &measured]),
            row(&["RPO", "5.0 s", "not measured"]),
            row(&[
                "Objective",
                "Kind",
                "Metric",
                "Must be",
                "State",
                "Criticality"
            ]),
            row(&[
                "stays-up",
                "availability",
                "during.availability",
                "at least 0",
                "met",
                "major"
            ]),
            row(&[
                "rto",
                "rto",
                "recovery.mttr_s",
                "at most 30",
                "met",
                "blocking"
            ]),
            row(&["rpo", "rpo", "rpo", "at most 5", "inconclusive", "blocking"]),
        ]
    );
    assert!(
        rows(objectives).contains(&row(&[
            "rpo",
            "rpo",
            "rpo",
            "at most 5",
            "no objective measures lost data",
            "",
            "inconclusive",
            "blocking"
        ])),
        "{objectives}"
    );
    let load = rows(section(&html, "load"));
    let stable: Vec<Vec<String>> = load
        .into_iter()
        .filter(|row| row[0] != "Duration")
        .map(|row| match row.len() {
            // A window: when it started is the time of this run.
            9 => row[1..].to_vec(),
            _ => row,
        })
        .collect();
    assert_eq!(
        stable,
        [
            row(&["Tool", "oha"]),
            row(&["Users", "2"]),
            row(&["Requests", "40"]),
            row(&["Throughput", "13.3 requests/s"]),
            row(&["Latency p50", "20.0 ms"]),
            row(&["Latency p95", "80.0 ms"]),
            row(&["Latency p99", "100.0 ms"]),
            row(&["Error rate", "0.00 %"]),
            row(&["Thresholds", "met"]),
            row(&["Windows", "1 of 1 completed"]),
            row(&["Requests by outcome", "sent 40, ok 40"]),
            row(&[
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
                "3.0 s",
                "2",
                "40",
                "13.3 requests/s",
                "20.0 ms",
                "80.0 ms",
                "100.0 ms",
                "0.00 %"
            ]),
        ]
    );
}

#[test]
fn the_report_shows_what_the_run_measured_and_what_it_was_planned_with() {
    let (journal, html) = report_of_every_block();

    let measured = rows(section(&html, "measurements"));
    for fact in [
        row(&["Sample interval", "1.0 s"]),
        row(&["Full recovery", "yes"]),
        row(&["Recovery, from the end of the method", "0 ms"]),
    ] {
        assert!(measured.contains(&fact), "{fact:?} not in {measured:?}");
    }
    assert_eq!(
        rows(section(&html, "blast-radius")),
        [
            row(&["Note", "One state file in the lab"]),
            row(&["Cap on concurrent faults", "2"]),
            row(&["Peak concurrent faults", "0"]),
        ]
    );
    assert_eq!(
        rows(section(&html, "estimate")),
        [
            row(&["Expected outcome", "recovered"]),
            row(&["Expected recovery", "2.0 s"]),
            row(&["Expected degradation", "moderate"]),
            row(&["Expected data loss", "no"]),
            row(&["Confidence", "high"]),
            row(&["Rationale", "The heal step writes ok again"]),
            row(&["Prior runs", "3"]),
        ]
    );
    // The run saw the outage and recovered, as estimated, and it was back
    // sooner than the two seconds of the estimate.
    let mttr_s = journal.recovery_time_s().expect("a measured recovery time");
    let delta = journal
        .analysis
        .as_ref()
        .and_then(|analysis| analysis.estimate_recovery_delta_s)
        .expect("the recovery against the estimate");
    assert!(
        (delta - (mttr_s - 2.0)).abs() < 1e-9,
        "{delta} and {mttr_s}"
    );
    assert!(delta < 0.0, "{delta}");
    let analysis = rows(section(&html, "analysis"));
    assert_eq!(analysis.len(), 2, "{analysis:?}");
    assert_eq!(analysis[0], row(&["Estimate accuracy", "100.00 %"]));
    assert_eq!(analysis[1][0], "Recovery against the estimate");
    assert!(
        analysis[1][1].starts_with('-') && analysis[1][1].ends_with(" s"),
        "{analysis:?}"
    );
    let regulatory = section(&html, "regulatory");
    assert!(
        words(regulatory).starts_with("Regulatory mapping Frameworks: dora, nis2 "),
        "{regulatory}"
    );
    assert_eq!(
        rows(regulatory),
        [
            row(&["Requirement", "Description", "Evidence"]),
            row(&[
                "dora.art25",
                "Test of ICT tools and systems",
                "The journal of this run"
            ]),
        ]
    );
}

/// An estimate that the run recovers from its fault.
const RECOVERS: &str = "estimate:\n  expected_outcome: recovered\n";

/// Run the experiment of `method` with an estimate in a new lab; the
/// journal of the run and its report.
fn report_with_estimate(method: &str) -> (Journal, String) {
    let lab = Lab::with_state("ok");
    let definition = with_block(&experiment(method, &leave_marker()), RECOVERS);
    let output = lab.run_command(&definition).output().expect("run tumult");
    (lab.journal(&output), report(&lab))
}

#[test]
fn the_report_says_once_whether_the_hypothesis_held_and_gives_the_run_no_score() {
    // The fault is not healed, so the run deviates. A step that fails ends
    // the run as failed while the target still says ok.
    let deviated = report_with_estimate(&inject());
    let failed = report_with_estimate(&step("break", "action", "exit 3"));

    for ((journal, html), status, after) in [
        (deviated, ExperimentStatus::Deviated, "not met"),
        (failed, ExperimentStatus::Failed, "met"),
    ] {
        assert_eq!(journal.status, status);
        // The run has its value of 0 or 1: 0, as it did not complete.
        let value = journal
            .analysis
            .and_then(|analysis| analysis.resilience_score);
        assert_eq!(value, Some(0.0), "{status}");
        // The card says whether the hypothesis held; nothing says it again.
        assert_eq!(card(&html, "Steady state after"), after, "{status}");
        assert!(!html.contains("Resilience score"), "{html}");
        // The deviated run did not recover, as was estimated. The failed
        // run has no outcome to judge the estimate against, so its report
        // has no analysis.
        if status == ExperimentStatus::Failed {
            assert!(!has_section(&html, "analysis"), "{html}");
            continue;
        }
        assert_eq!(
            rows(section(&html, "analysis")),
            [row(&["Estimate accuracy", "0.00 %"])],
            "{status}"
        );
    }
}

#[test]
fn the_report_of_a_plain_run_has_no_section_for_what_the_run_did_not_have() {
    let lab = Lab::with_state("ok");
    let method = [inject(), heal()].concat();
    lab.run(&method);

    let html = report(&lab);

    for id in [
        "summary",
        "steady-state",
        "steps",
        "objectives",
        "measurements",
    ] {
        assert!(has_section(&html, id), "no {id}: {html}");
    }
    for id in [
        "halt",
        "slos",
        "load",
        "blast-radius",
        "estimate",
        "analysis",
        "regulatory",
    ] {
        assert!(!has_section(&html, id), "{id} in: {html}");
    }
    assert_eq!(
        card_labels(&html),
        [
            "Kind",
            "Started",
            "Duration",
            "Steady state before",
            "Steady state after",
            "Objectives",
            "Rollbacks"
        ]
    );
}

/// A guard that holds while the state file says `ok`, and a load of a
/// minute.
const GUARD_AND_LOAD: &str = r#"guards[1]:
  - name: state-guard
    probe:
      name: state-watch
      activity_type: probe
      provider:
        type: process
        path: sh
        arguments[2]: "-c", "cat state"
        timeout_s: 5.0
      tolerance:
        type: regex
        pattern: "^ok$"
    min_breaches: 1

load:
  tool: oha
  script: "http://127.0.0.1:9/health"
  vus: 2
  duration_s: 60.0
"#;

#[test]
fn the_report_of_a_halted_run_names_the_guard_and_says_that_the_load_was_cut() {
    let lab = Lab::with_state("ok");
    // The step would run for a minute. It breaks the guard at once. The
    // state is written to a new file and moved into place, so the guard
    // never reads it half written.
    let method = step_within(
        "inject",
        "action",
        "echo down > state.new; mv state.new state; sleep 60",
        90.0,
    );
    let definition = with_block(&experiment(&method, &leave_marker()), GUARD_AND_LOAD);
    let output = lab
        .run_command(&definition)
        .env("TUMULT_OHA_BINARY", lab.oha_stand_in())
        .output()
        .expect("run tumult");
    let journal = lab.journal(&output);
    assert_eq!(journal.status, ExperimentStatus::Halted);
    let halt = journal.halt.expect("the journal has the halt");

    let html = report(&lab);

    assert!(
        html.contains(r#"<span class="badge fail">halted</span>"#),
        "{html}"
    );
    assert_eq!(card(&html, "Rollbacks"), "1 run, 0 failed");
    let halted = section(&html, "halt");
    assert!(words(halted).starts_with("Halted by a guard "), "{halted}");
    assert_eq!(
        rows(halted)[..4],
        [
            row(&["Guard", "state-guard"]),
            row(&["Safe condition", &halt.safe_condition]),
            row(&["Observed", "down"]),
            row(&["Breaches", "1"]),
        ]
    );
    let load = rows(section(&html, "load"));
    assert!(
        load.contains(&row(&["Cut", "the load was cut before its planned end"])),
        "{load:?}"
    );
    assert_eq!(
        columns(section(&html, "steps"), &[0, 1, 2, 4]),
        [
            row(&["Phase", "Step", "Type", "Status"]),
            row(&["method", "inject", "action", "failed"]),
            row(&["rollback", "leave-marker", "action", "succeeded"]),
        ]
    );
    assert_eq!(failed_rows(section(&html, "steps")), ["method"]);
    // The run was halted before it could look at the target again.
    assert_eq!(card(&html, "Steady state after"), "not checked");
    assert!(!has_section(&html, "objectives"), "{html}");
}

#[test]
fn the_report_of_a_run_that_deviated_shows_what_the_probe_read() {
    let lab = Lab::with_state("ok");
    // The fault is not healed: the target is down when the run checks it.
    let (_, journal) = lab.run(&inject());
    assert_eq!(journal.status, ExperimentStatus::Deviated);

    let html = report(&lab);

    assert!(
        html.contains(r#"<span class="badge fail">deviated</span>"#),
        "{html}"
    );
    assert_eq!(card(&html, "Steady state before"), "met");
    assert_eq!(card(&html, "Steady state after"), "not met");
    let steady = section(&html, "steady-state");
    assert!(
        words(steady).contains("After the method: The target says ok not met "),
        "{steady}"
    );
    let checks = columns(steady, &[0, 2, 5]);
    assert_eq!(
        checks,
        [
            row(&["Probe", "Status", "Output"]),
            row(&["steady", "succeeded", "ok"]),
            row(&["Probe", "Status", "Output"]),
            row(&[
                "steady",
                "failed",
                "down the output is outside the tolerance"
            ]),
        ]
    );
    assert_eq!(failed_rows(steady), ["steady"]);
}

#[test]
fn the_report_says_when_it_was_generated_and_can_be_built_again_to_the_byte() {
    let lab = Lab::with_state("ok");
    lab.run(&[inject(), heal()].concat());

    let first = report(&lab);
    let again = report(&lab);

    assert!(
        first.contains(&format!("Report generated: {GENERATED_TEXT}<br>")),
        "{first}"
    );
    assert!(first == again, "{}", first_difference(&first, &again));
}

#[test]
fn a_report_without_a_given_time_says_the_time_it_was_written() {
    let lab = Lab::with_state("ok");
    lab.run(&[inject(), heal()].concat());
    let before = chrono::Utc::now().timestamp();

    let output = report_command(&lab, &lab.path("journal.toon"))
        .env_remove("SOURCE_DATE_EPOCH")
        .output()
        .expect("run tumult");

    let html = written(&lab, &output);
    let generated = between(&html, "Report generated: ", "<br>");
    let at = chrono::DateTime::parse_from_rfc3339(generated)
        .unwrap_or_else(|e| panic!("{generated}: {e}"))
        .timestamp();
    assert!(
        (before..=before + 300).contains(&at),
        "generated at {generated}, asked for at {before}"
    );
}

#[test]
fn a_time_that_is_no_number_of_seconds_fails_the_report() {
    let lab = Lab::with_state("ok");
    lab.run(&[inject(), heal()].concat());

    let output = report_command(&lab, &lab.path("journal.toon"))
        .env("SOURCE_DATE_EPOCH", "tomorrow")
        .output()
        .expect("run tumult");

    assert!(!output.status.success());
    assert_eq!(
        lab::fatal_error(&output.stderr),
        "SOURCE_DATE_EPOCH is not a number of seconds: tomorrow"
    );
    assert!(!lab.path("report.html").exists(), "a report was written");
}

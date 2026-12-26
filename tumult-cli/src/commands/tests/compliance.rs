//! Tests for `tumult compliance`: directory scanning (including malformed
//! journals), the missing-path, missing-journals and no-journal errors,
//! and the evidence lines when no run watched for recovery.

use super::super::*;
use super::helpers::*;
use crate::output::testing::capture;
use tempfile::TempDir;
use tumult_core::types::ExperimentStatus;

#[test]
fn compliance_scans_directory_and_skips_malformed_journals() {
    let dir = TempDir::new().unwrap();
    tumult_core::journal::write_journal(&journal_with_failure(), &dir.path().join("run.toon"))
        .unwrap();
    std::fs::write(dir.path().join("broken.toon"), "not a journal {{{").unwrap();
    // Non-toon files are ignored entirely.
    std::fs::write(dir.path().join("notes.txt"), "hello").unwrap();

    let (result, printed) =
        capture(|| cmd_compliance(Some(dir.path()), ComplianceFramework::Dora, false));

    result.unwrap();
    let out = printed.stdout;
    let heading = format!(
        "=== {} ===\n",
        ComplianceFramework::Dora.to_core().full_name()
    );
    assert!(out.starts_with(&heading), "{out}");
    // Only the one readable journal counts, and it deviated.
    assert!(out.contains("Journals analyzed: 1\n"), "{out}");
    assert!(out.contains("  deviated: 1 run(s)\n"), "{out}");
    assert!(
        out.contains("  Pass rate: 0.0% (0 passed, 1 failed, 0 with no evidence)\n"),
        "{out}"
    );
    assert!(out.ends_with("=== End Report ===\n"), "{out}");
}

#[test]
fn compliance_missing_path_errors() {
    let dir = TempDir::new().unwrap();
    let err = cmd_compliance(
        Some(&dir.path().join("nope")),
        ComplianceFramework::Soc2,
        false,
    )
    .unwrap_err();
    assert!(
        err.to_string().contains("there is no file or folder '"),
        "{err}"
    );
}

#[test]
fn compliance_without_journals_or_sources_errors() {
    let err = cmd_compliance(None, ComplianceFramework::Nis2, false).unwrap_err();
    assert!(
        err.to_string().contains("a journals path is required"),
        "{err}"
    );
}

#[test]
fn a_run_that_only_completed_is_no_sign_of_recovery() {
    // The run completed with a full score and never watched its target
    // come back. That is its pass, counted once, in the pass rate.
    let dir = TempDir::new().unwrap();
    let mut journal = journal_with_failure();
    journal.status = ExperimentStatus::Completed;
    journal.analysis = Some(tumult_core::types::AnalysisResult {
        estimate_accuracy: None,
        estimate_recovery_delta_s: None,
        estimate_data_loss_correct: None,
        trend: None,
        resilience_score: Some(1.0),
    });
    assert!(journal.post_result.is_none());
    let path = dir.path().join("plain.toon");
    tumult_core::journal::write_journal(&journal, &path).unwrap();

    let (result, printed) =
        capture(|| cmd_compliance(Some(&path), ComplianceFramework::PciDss, false));

    result.unwrap();
    let out = printed.stdout;
    assert!(
        out.contains(
            "  Pass rate: 100.0% (1 passed, 0 failed, 0 with no evidence)\n  \
             Recovery within target: not measured, no run measured a recovery.\n\n"
        ),
        "{out}"
    );
}

#[test]
fn a_folder_with_no_journal_is_an_error_that_says_there_is_nothing_to_count() {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("notes.txt"), "hello").unwrap();

    let (result, printed) =
        capture(|| cmd_compliance(Some(dir.path()), ComplianceFramework::Dora, false));

    let err = result.unwrap_err();
    assert_eq!(
        err.to_string(),
        format!(
            "no journal to count in {}: run an experiment first, \
             or name a folder that holds its .toon journal",
            dir.path().display()
        )
    );
    assert_eq!(printed.stdout, "");
}

#[test]
fn runs_that_prove_nothing_show_no_pass_rate_and_no_verdict() {
    let dir = TempDir::new().unwrap();
    for (name, status) in [
        ("aborted", ExperimentStatus::Aborted),
        ("interrupted", ExperimentStatus::Interrupted),
    ] {
        let mut journal = journal_with_failure();
        journal.status = status;
        let path = dir.path().join(format!("{name}.toon"));
        tumult_core::journal::write_journal(&journal, &path).unwrap();
    }

    let (result, printed) =
        capture(|| cmd_compliance(Some(dir.path()), ComplianceFramework::Dora, false));

    result.unwrap();
    let out = printed.stdout;
    assert!(
        out.contains(
            "  Pass rate: none (0 passed, 0 failed, 2 with no evidence)\n  \
             Recovery within target: not measured, no run measured a recovery.\n\n"
        ),
        "{out}"
    );
    assert!(!out.contains("COMPLIANT"), "{out}");
}

#[test]
fn compliance_sources_lists_registry_for_each_framework() {
    // The registry path needs no journals and covers every framework mapping.
    for framework in [
        ComplianceFramework::Dora,
        ComplianceFramework::Nis2,
        ComplianceFramework::PciDss,
        ComplianceFramework::Iso22301,
        ComplianceFramework::Iso27001,
        ComplianceFramework::Soc2,
        ComplianceFramework::BaselIii,
    ] {
        let (result, printed) = capture(|| cmd_compliance(None, framework, true));

        result.unwrap();
        let out = printed.stdout;
        let core = framework.to_core();
        let heading = format!("=== {} — citation registry ===\n", core.full_name());
        assert!(out.starts_with(&heading), "{out}");
        assert!(
            out.contains(&format!(
                "Registry version: {}\n",
                tumult_core::compliance::REGISTRY_VERSION
            )),
            "{out}"
        );
        assert!(!core.citations().is_empty(), "{heading} has no citations");
        for citation in core.citations() {
            let line = format!("  {} — {}\n", citation.control_id, citation.title);
            assert!(out.contains(&line), "{line} missing from {out}");
        }
        // No report without journals.
        assert!(!out.contains("Journals analyzed"), "{out}");
    }
}

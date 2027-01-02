//! The native plugin `tumult-agentic`: a step of an experiment runs a
//! bundled agentic smoke or trajectory pack, with the local fixtures of
//! the pack. No model, network, MCP server or secret is reached, and no
//! file is written: the journal of the run keeps the output of the step.

use std::fmt::Write as _;

use tumult_plugin::native::{NativeArgs, NativeArgument, NativeError, NativeExecutor};
use tumult_plugin::Layer;

use crate::smoke::{SmokeReport, TrajectorySmokeReport};

/// The name of the plugin, as a step writes it.
pub const PLUGIN: &str = "tumult-agentic";

const FUNCTIONS: &[&str] = &["smoke", "trajectory"];

const PACK: &[NativeArgument] = &[NativeArgument {
    name: "pack",
    kind: "text",
    required: true,
    meaning: "a bundled trajectory pack, as tumult agentic list-packs names it",
}];

/// The registry entry of `tumult-agentic`.
pub struct AgenticExecutor;

#[async_trait::async_trait(?Send)]
impl NativeExecutor for AgenticExecutor {
    fn name(&self) -> &'static str {
        PLUGIN
    }

    fn functions(&self) -> &'static [&'static str] {
        FUNCTIONS
    }

    fn layer(&self, _function: &str, _args: &NativeArgs) -> Option<Layer> {
        // It runs a bundled stand-in, no system of the user.
        Some(Layer::Nothing)
    }

    fn arguments(&self, function: &str) -> &'static [NativeArgument] {
        if function == "trajectory" {
            return PACK;
        }
        &[]
    }

    async fn execute(&self, function: &str, args: &NativeArgs) -> Result<String, NativeError> {
        match function {
            "smoke" => smoke(args),
            "trajectory" => trajectory(args),
            _ => Err(NativeError::unknown_function(PLUGIN, function, FUNCTIONS)),
        }
    }
}

/// Refuse an argument of `args` that `function` does not take: it takes
/// only `taken`, or none.
fn only_takes(args: &NativeArgs, function: &str, taken: Option<&str>) -> Result<(), NativeError> {
    let Some(other) = args.keys().find(|key| Some(key.as_str()) != taken) else {
        return Ok(());
    };
    let what = taken.map_or("no argument".to_string(), |name| format!("only {name}"));
    Err(NativeError::invalid_argument(
        other.clone(),
        format!("{function} takes {what}"),
    ))
}

/// Run the malformed-output smoke, as `tumult agentic smoke` does.
fn smoke(args: &NativeArgs) -> Result<String, NativeError> {
    only_takes(args, "smoke", None)?;
    let report = crate::smoke::fake_http_malformed_json_smoke().map_err(NativeError::execution)?;
    smoke_result(&report)
}

/// The output of a smoke: a pass when its fault was applied and its
/// contract passed, else a failure with the same lines.
fn smoke_result(report: &SmokeReport) -> Result<String, NativeError> {
    let output = smoke_lines(report).map_err(NativeError::execution)?;
    if fault_applied(report) && report.passed {
        return Ok(output + "result: pass (fault observed and contract feedback captured)\n");
    }
    Err(NativeError::Failed(output + "result: fail"))
}

/// Whether the run applied the fault of the smoke.
fn fault_applied(report: &SmokeReport) -> bool {
    report
        .run_result
        .faults
        .iter()
        .any(|fault| fault.fault_type == report.fault && fault.applied)
}

/// The lines of a smoke report, as the CLI prints them, without a journal.
fn smoke_lines(report: &SmokeReport) -> Result<String, std::fmt::Error> {
    let result = &report.run_result;
    let applied = fault_applied(report);
    let reason = result
        .contracts
        .iter()
        .find(|contract| contract.contract_type == report.contract)
        .and_then(|contract| contract.reason.as_deref())
        .unwrap_or("missing");
    let mut output = String::new();
    writeln!(output, "Agentic smoke: malformed-json-recovery")?;
    writeln!(output, "adapter: {}", report.adapter)?;
    writeln!(output, "scenario: {}", report.scenario)?;
    writeln!(output, "fault: {}", report.fault)?;
    writeln!(output, "fault_applied: {applied}")?;
    writeln!(output, "contract: {}", report.contract)?;
    writeln!(output, "expected_contract: {}", report.expected)?;
    writeln!(output, "actual_contract: {}", report.actual)?;
    writeln!(output, "reason: {reason}")?;
    // Adding zero makes -0 a plain 0: a score of zero prints as 0.000,
    // never as -0.000.
    let score = result.resilience_score + 0.0;
    writeln!(output, "resilience_score: {score:.3}")?;
    writeln!(output, "network: not required")?;
    Ok(output)
}

/// Run the trajectory pack the step names, as `tumult agentic trajectory`
/// does.
fn trajectory(args: &NativeArgs) -> Result<String, NativeError> {
    only_takes(args, "trajectory", Some("pack"))?;
    let pack = tumult_plugin::native::arg_str(args, "pack")?;
    let known: Vec<&str> = crate::trajectory::bundled_trajectory_packs()
        .into_iter()
        .map(|known| known.name)
        .collect();
    if !known.contains(&pack) {
        return Err(NativeError::invalid_argument(
            "pack",
            format!("it must be a bundled trajectory pack: {}", known.join(", ")),
        ));
    }
    let report = crate::smoke::run_trajectory_pack_smoke(pack).map_err(NativeError::execution)?;
    let output = trajectory_lines(&report).map_err(NativeError::execution)?;
    if report.passed {
        return Ok(output + "result: pass (trajectory contracts observed and subscores captured)\n");
    }
    Err(NativeError::Failed(output + "result: fail"))
}

/// The lines of a trajectory report, as the CLI prints them, without a
/// journal.
fn trajectory_lines(report: &TrajectorySmokeReport) -> Result<String, std::fmt::Error> {
    let mut output = String::new();
    writeln!(output, "Agentic trajectory: {}", report.pack)?;
    writeln!(output, "adapter: {}", report.adapter)?;
    writeln!(output, "steps: {}", report.result.steps.len())?;
    for injected in &report.injected {
        writeln!(
            output,
            "injected: {} @ step {}",
            injected.fault_type, injected.step_index
        )?;
    }
    for contract in &report.result.trajectory_contracts {
        writeln!(
            output,
            "trajectory_contract: {} = {} ({})",
            contract.contract_type,
            if contract.passed { "pass" } else { "fail" },
            contract.reason.as_deref().unwrap_or("ok")
        )?;
    }
    writeln!(output, "headline_contract: {}", report.headline_contract)?;
    writeln!(output, "expected: {}", report.expected)?;
    writeln!(output, "actual: {}", report.actual)?;
    writeln!(output, "network: not required")?;
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_on_the_bundled_stand_in_looks_at_nothing() {
        assert_eq!(
            AgenticExecutor.layer("smoke", &NativeArgs::new()),
            Some(tumult_plugin::Layer::Nothing)
        );
    }

    fn args(value: serde_json::Value) -> NativeArgs {
        let serde_json::Value::Object(map) = value else {
            panic!("arguments are an object");
        };
        map.into_iter().collect()
    }

    async fn run(function: &str, value: serde_json::Value) -> Result<String, NativeError> {
        AgenticExecutor.execute(function, &args(value)).await
    }

    #[test]
    fn the_plugin_names_its_two_functions_and_the_pack_argument() {
        assert_eq!(AgenticExecutor.name(), "tumult-agentic");
        assert_eq!(AgenticExecutor.functions(), ["smoke", "trajectory"]);
        let pack: Vec<&str> = AgenticExecutor
            .arguments("trajectory")
            .iter()
            .map(|argument| argument.name)
            .collect();
        assert_eq!(pack, ["pack"]);
        assert!(AgenticExecutor.arguments("smoke").is_empty());
    }

    #[tokio::test]
    async fn smoke_passes_when_the_fault_is_seen_and_the_contract_fires() {
        let output = run("smoke", serde_json::json!({})).await.unwrap();

        assert!(
            output.starts_with("Agentic smoke: malformed-json-recovery\n"),
            "{output}"
        );
        assert!(output.contains("fault_applied: true\n"), "{output}");
        assert!(
            output.ends_with("result: pass (fault observed and contract feedback captured)\n"),
            "{output}"
        );
    }

    /// The report of the bundled smoke, changed by `change`.
    fn smoke_report(change: impl FnOnce(&mut SmokeReport)) -> SmokeReport {
        let mut report = crate::smoke::fake_http_malformed_json_smoke().unwrap();
        change(&mut report);
        report
    }

    #[test]
    fn smoke_fails_when_its_fault_was_not_applied_or_the_contract_did_not_pass() {
        let not_applied = smoke_report(|report| {
            for fault in &mut report.run_result.faults {
                fault.applied = false;
            }
        });
        let another_fault = smoke_report(|report| {
            for fault in &mut report.run_result.faults {
                fault.fault_type = "another-fault".into();
            }
        });
        let not_passed = smoke_report(|report| report.passed = false);

        for (name, report) in [
            ("not applied", not_applied),
            ("another fault", another_fault),
        ] {
            let failed = smoke_result(&report).unwrap_err().to_string();
            assert!(
                failed.contains("fault_applied: false\n"),
                "{name}: {failed}"
            );
            assert!(failed.ends_with("result: fail"), "{name}: {failed}");
        }
        let failed = smoke_result(&not_passed).unwrap_err().to_string();
        assert!(failed.contains("fault_applied: true\n"), "{failed}");
        assert!(failed.ends_with("result: fail"), "{failed}");
        assert!(smoke_result(&smoke_report(|_| ())).is_ok());
    }

    #[test]
    fn smoke_prints_the_reason_of_its_own_contract_and_a_score_of_zero_without_a_sign() {
        let report = smoke_report(|report| {
            let own = report.contract.clone();
            report.run_result.contracts = vec![
                crate::model::ContractOutcome {
                    contract_type: "another-contract".into(),
                    scenario: report.scenario.clone(),
                    passed: true,
                    reason: Some("the reason of another".into()),
                    severity: 0.0,
                },
                crate::model::ContractOutcome {
                    contract_type: own,
                    scenario: report.scenario.clone(),
                    passed: true,
                    reason: Some("its own reason".into()),
                    severity: 0.0,
                },
            ];
            report.run_result.resilience_score = -0.0;
        });
        let half = smoke_report(|report| report.run_result.resilience_score = 0.5);

        let lines = smoke_lines(&report).unwrap();
        assert!(lines.contains("reason: its own reason\n"), "{lines}");
        assert!(lines.contains("resilience_score: 0.000\n"), "{lines}");
        let lines = smoke_lines(&half).unwrap();
        assert!(lines.contains("resilience_score: 0.500\n"), "{lines}");
    }

    #[tokio::test]
    async fn a_trajectory_pack_says_which_contract_failed_as_the_cli_does() {
        for (pack, actual) in [
            (
                "rag-grounding-failure",
                "actual: trajectory_contract_failed:final_step_unhealthy\n",
            ),
            (
                "reflection-loop",
                "actual: trajectory_contract_failed:loop_detected\n",
            ),
        ] {
            let output = run("trajectory", serde_json::json!({ "pack": pack }))
                .await
                .unwrap();

            assert!(
                output.starts_with(&format!("Agentic trajectory: {pack}\n")),
                "{output}"
            );
            assert!(output.contains(actual), "{pack}: {output}");
            assert!(output.contains("result: pass"), "{pack}: {output}");
        }
    }

    #[tokio::test]
    async fn an_unknown_pack_another_argument_or_function_is_refused() {
        let pack = run("trajectory", serde_json::json!({ "pack": "no-such-pack" }))
            .await
            .unwrap_err()
            .to_string();
        let missing = run("trajectory", serde_json::json!({})).await.unwrap_err();
        let other = run("smoke", serde_json::json!({ "journal": "/tmp/x" }))
            .await
            .unwrap_err()
            .to_string();
        let function = run("replay", serde_json::json!({})).await.unwrap_err();

        assert!(pack.starts_with("argument `pack`"), "{pack}");
        assert!(pack.contains("rag-grounding-failure"), "{pack}");
        assert!(
            matches!(missing, NativeError::MissingArgument { .. }),
            "{missing}"
        );
        assert_eq!(other, "argument `journal`: smoke takes no argument");
        assert!(
            matches!(function, NativeError::UnknownFunction { .. }),
            "{function}"
        );
    }
}

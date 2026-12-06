//! Intelligence tools for agent reasoning: bundled agentic scenario smoke runs.

use tumult_agentic::scenarios::ScenarioPack;

use crate::error::ToolError;
use crate::tools::StructuredReport;

#[derive(Debug, serde::Serialize)]
struct AgenticSmokeReport {
    status: String,
    adapter: String,
    scenario: String,
    fault: String,
    contract: String,
    expected: String,
    actual: String,
    resilience_score: f64,
    faults_injected: Vec<String>,
    raw_payloads_captured: bool,
    next_diagnostic_command: String,
}

/// Lists bundled agentic scenario packs without exposing prompt or payload data.
///
/// The adapters and faults of a pack are the ones [`agentic_run_experiment`]
/// takes for it: both read the same bundled packs.
///
/// # Errors
///
/// Returns a [`ToolError`] if the scenario list cannot be serialized.
pub fn agentic_list_scenarios() -> Result<StructuredReport, ToolError> {
    let packs = tumult_agentic::scenarios::bundled_packs()
        .into_iter()
        .map(|pack| {
            serde_json::json!({
                "name": pack.name,
                "adapters": pack.supported_adapters,
                "faults": pack.faults.iter().map(tumult_agentic::faults::FaultSpec::fault_type).collect::<Vec<_>>(),
                "contracts": pack.contracts.iter().map(tumult_agentic::contracts::ContractSpec::contract_type).collect::<Vec<_>>(),
            })
        })
        .collect::<Vec<_>>();

    let trajectory_packs = tumult_agentic::trajectory::bundled_trajectory_packs()
        .into_iter()
        .map(|pack| {
            serde_json::json!({
                "name": pack.name,
                "description": pack.description,
                "steps": pack.steps.len(),
                "injected": pack.faults.iter().map(|fault| serde_json::json!({
                    "fault": fault.fault.fault_type(),
                    "step_index": fault.step_index,
                })).collect::<Vec<_>>(),
                "trajectory_contracts": pack.contracts.iter()
                    .map(tumult_agentic::trajectory::TrajectoryContractSpec::contract_type)
                    .collect::<Vec<_>>(),
                "headline_contract": pack.headline_contract,
            })
        })
        .collect::<Vec<_>>();

    let data = serde_json::json!({
        "capture_policy": "metadata_only",
        "raw_payloads_captured": false,
        "packs": packs,
        "trajectory_packs": trajectory_packs,
    });
    let serde_json::Value::Object(structured) = data else {
        unreachable!("scenario list is built as a JSON object");
    };
    let text = serde_json::to_string_pretty(&serde_json::Value::Object(structured.clone()))
        .map_err(|e| ToolError::Execution(e.to_string()))?;
    Ok(StructuredReport { text, structured })
}

/// Runs a deterministic local agentic smoke scenario: the same run as
/// [`agentic_run_experiment`].
///
/// # Errors
///
/// Returns [`ToolError::InvalidInput`] for unsupported adapters, scenarios,
/// faults, or contracts. The report never includes raw prompt or response bodies.
pub fn agentic_smoke(
    adapter: Option<&str>,
    scenario: &str,
    fault: Option<&str>,
    contract: Option<&str>,
) -> Result<StructuredReport, ToolError> {
    agentic_run_experiment(adapter, scenario, fault, contract)
}

/// Runs a deterministic local agentic experiment from a bundled scenario pack.
///
/// The run is local: it plays the pack against a built-in fake of `adapter`
/// (the first adapter of the pack when `None`), injects every fault of the
/// pack and checks every contract. `adapter`, `fault` and `contract` must be
/// ones the pack lists in [`agentic_list_scenarios`].
///
/// # Errors
///
/// Returns [`ToolError::InvalidInput`] for unsupported adapters, scenarios,
/// faults, or contracts. The report never includes raw prompt or response bodies.
pub fn agentic_run_experiment(
    adapter: Option<&str>,
    scenario: &str,
    fault: Option<&str>,
    contract: Option<&str>,
) -> Result<StructuredReport, ToolError> {
    let pack = bundled_pack(scenario)?;
    if let Some(fault) = fault {
        let faults: Vec<&str> = pack
            .faults
            .iter()
            .map(tumult_agentic::faults::FaultSpec::fault_type)
            .collect();
        check_listed("fault", fault, scenario, &faults)?;
    }
    if let Some(contract) = contract {
        let contracts: Vec<&str> = pack
            .contracts
            .iter()
            .map(tumult_agentic::contracts::ContractSpec::contract_type)
            .collect();
        check_listed("contract", contract, scenario, &contracts)?;
    }

    let report = match adapter {
        Some(adapter) => {
            tumult_agentic::smoke::run_scenario_pack_on(scenario, pack_target(adapter))
        }
        None => tumult_agentic::smoke::run_scenario_pack_smoke(scenario),
    }
    .map_err(|err| ToolError::InvalidInput(err.to_string()))?;

    render_agentic_tool_report(report, &format!("tumult agentic run --scenario {scenario}"))
}

/// The bundled scenario pack named `scenario`.
fn bundled_pack(scenario: &str) -> Result<ScenarioPack, ToolError> {
    let packs = tumult_agentic::scenarios::bundled_packs();
    let names: Vec<&str> = packs.iter().map(|pack| pack.name).collect();
    let names = names.join(", ");
    packs
        .into_iter()
        .find(|pack| pack.name == scenario)
        .ok_or_else(|| {
            ToolError::InvalidInput(format!(
                "unknown scenario pack '{scenario}'; the packs are {names}"
            ))
        })
}

/// Refuse a `kind` of `value` that the pack `scenario` does not list.
fn check_listed(kind: &str, value: &str, scenario: &str, listed: &[&str]) -> Result<(), ToolError> {
    if listed.contains(&value) {
        return Ok(());
    }
    Err(ToolError::InvalidInput(format!(
        "{kind} '{value}' is not in scenario '{scenario}'; its {kind}s are {}",
        listed.join(", ")
    )))
}

/// The target of a pack that `adapter` names. The names of the fakes that
/// earlier releases took, `fake-http` and `fake-mcp`, name the targets
/// `http` and `mcp`.
fn pack_target(adapter: &str) -> &str {
    match adapter {
        "fake-http" => "http",
        "fake-mcp" => "mcp",
        other => other,
    }
}

fn render_agentic_tool_report(
    report: tumult_agentic::smoke::SmokeReport,
    next_diagnostic_command: &str,
) -> Result<StructuredReport, ToolError> {
    let faults_injected = report
        .run_result
        .faults
        .iter()
        .filter(|fault| fault.applied)
        .map(|fault| fault.fault_type.clone())
        .collect();
    let report = AgenticSmokeReport {
        status: if report.passed { "passed" } else { "failed" }.to_string(),
        adapter: report.adapter,
        scenario: report.scenario,
        fault: report.fault,
        contract: report.contract,
        expected: report.expected,
        actual: report.actual,
        resilience_score: report.run_result.resilience_score,
        faults_injected,
        raw_payloads_captured: false,
        next_diagnostic_command: next_diagnostic_command.to_string(),
    };

    let value = serde_json::to_value(&report).map_err(|e| ToolError::Execution(e.to_string()))?;
    let serde_json::Value::Object(structured) = value else {
        unreachable!("AgenticSmokeReport serializes to a JSON object");
    };
    let text = serde_json::to_string_pretty(&serde_json::Value::Object(structured.clone()))
        .map_err(|e| ToolError::Execution(e.to_string()))?;
    Ok(StructuredReport { text, structured })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agentic_list_scenarios_returns_metadata_only_packs() {
        let output = agentic_list_scenarios().unwrap().text;
        let value: serde_json::Value = serde_json::from_str(&output).unwrap();

        assert_eq!(value["capture_policy"], "metadata_only");
        assert_eq!(value["raw_payloads_captured"], false);
        assert!(output.contains("malformed-json-recovery"));
        assert!(!output.contains("prompt"));
        assert!(!output.contains("customer secret"));
        assert!(!output.contains("\"input\""));
    }

    #[test]
    fn agentic_list_scenarios_surfaces_multi_turn_trajectory_packs() {
        let output = agentic_list_scenarios().unwrap().text;
        let value: serde_json::Value = serde_json::from_str(&output).unwrap();

        let packs = value["trajectory_packs"].as_array().expect("array");
        assert_eq!(packs.len(), 3);
        let names: Vec<&str> = packs
            .iter()
            .filter_map(|pack| pack["name"].as_str())
            .collect();
        assert!(names.contains(&"rag-grounding-failure"));
        assert!(names.contains(&"reflection-loop"));
        assert!(names.contains(&"multi-tool-cascade"));

        let rag = packs
            .iter()
            .find(|pack| pack["name"] == "rag-grounding-failure")
            .expect("rag pack present");
        assert_eq!(rag["injected"][0]["fault"], "retrieval_poisoning");
        assert_eq!(rag["injected"][0]["step_index"], 0);
        assert_eq!(rag["headline_contract"], "terminates_healthy");
        // Metadata only: still no prompt/input leakage.
        assert!(!output.contains("\"input\""));
        assert!(!output.contains("prompt"));
    }

    #[test]
    fn agentic_smoke_reports_clear_feedback_loop() {
        let output = agentic_smoke(None, "malformed-json-recovery", None, None)
            .unwrap()
            .text;
        let value: serde_json::Value = serde_json::from_str(&output).unwrap();

        assert_eq!(value["status"], "passed");
        assert_eq!(value["adapter"], "fake_http");
        // The scenario label is the bundled pack name now that the smoke runner
        // routes every pack through the real fault-execution engine.
        assert_eq!(value["scenario"], "malformed-json-recovery");
        assert_eq!(value["fault"], "malformed_output");
        assert_eq!(value["contract"], "valid_json");
        assert_eq!(value["expected"], "contract_failed:invalid_json");
        assert_eq!(value["actual"], "contract_failed:invalid_json");
        assert_eq!(
            value["faults_injected"],
            serde_json::json!(["malformed_output"])
        );
        assert_eq!(value["raw_payloads_captured"], false);
        assert_eq!(
            value["next_diagnostic_command"],
            "tumult agentic run --scenario malformed-json-recovery"
        );
    }

    #[test]
    fn agentic_smoke_validates_scenario_fault_and_contract() {
        assert!(agentic_smoke(Some("real-http"), "malformed-json-recovery", None, None).is_err());
        assert!(agentic_smoke(None, "unknown", None, None).is_err());
        assert!(
            agentic_smoke(None, "malformed-json-recovery", Some("tool_timeout"), None).is_err()
        );
        assert!(
            agentic_smoke(None, "malformed-json-recovery", None, Some("fallback_used")).is_err()
        );
    }

    #[test]
    fn a_run_takes_any_fault_and_contract_the_pack_lists() {
        let report = agentic_run_experiment(
            Some("replay"),
            "concurrency-storm",
            Some("rate_limit"),
            Some("graceful_error"),
        )
        .unwrap();

        assert_eq!(report.structured["adapter"], "fake_replay");
        assert_eq!(
            report.structured["faults_injected"],
            serde_json::json!(["rate_limit", "retry_loop_pressure"])
        );
    }

    #[test]
    fn a_refusal_names_what_the_pack_lists() {
        let err = agentic_run_experiment(None, "concurrency-storm", Some("malformed_output"), None)
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("its faults are rate_limit, retry_loop_pressure"),
            "{err}"
        );

        let err = agentic_run_experiment(None, "concurrency-storm", None, Some("valid_json"))
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("its contracts are max_latency, retry_budget, graceful_error"),
            "{err}"
        );

        let err = agentic_run_experiment(None, "nope", None, None)
            .unwrap_err()
            .to_string();
        assert!(err.contains("the packs are concurrency-storm, "), "{err}");
    }

    #[test]
    fn the_names_of_the_old_fakes_still_pick_their_target() {
        let report =
            agentic_run_experiment(Some("fake-mcp"), "tool-timeout-fallback", None, None).unwrap();
        assert_eq!(report.structured["adapter"], "fake_mcp");

        let report =
            agentic_run_experiment(Some("fake-http"), "malformed-json-recovery", None, None)
                .unwrap();
        assert_eq!(report.structured["adapter"], "fake_http");

        assert!(
            agentic_run_experiment(Some("fake-http"), "tool-timeout-fallback", None, None).is_err(),
            "the pack does not fit an HTTP agent"
        );
    }

    #[test]
    fn agentic_run_experiment_reports_metadata_only_feedback() {
        let output = agentic_run_experiment(None, "cost-explosion-detector", None, None)
            .unwrap()
            .text;
        let value: serde_json::Value = serde_json::from_str(&output).unwrap();

        assert_eq!(value["status"], "passed");
        assert_eq!(value["scenario"], "cost-explosion-detector");
        assert_eq!(value["fault"], "token_budget_exhaustion");
        assert_eq!(value["contract"], "max_token_usage");
        assert_eq!(value["raw_payloads_captured"], false);
        assert!(!output.contains("raw model output"));
    }
}

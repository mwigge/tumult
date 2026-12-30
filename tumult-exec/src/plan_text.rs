//! What a dry run says: the plan of an experiment and the verdict of the tool
//! policy on it, in the words of `tumult run --dry-run`. The CLI prints them
//! and the MCP server gives them back, so both say the same.

use tumult_core::types::{Experiment, ExperimentTarget, LoadConfig, LoadProfile, Provider};

/// What `tumult validate` and a dry run say of the tool policy: that each
/// step is a tool Tumult provides, or which steps run under an entry of
/// the admin.
#[must_use]
pub fn tool_verdict_lines(admin: &[String]) -> Vec<String> {
    if admin.is_empty() {
        return vec!["Tool policy: every step is a tool Tumult provides".to_string()];
    }
    std::iter::once(format!(
        "Tool policy: {} under an entry of the admin:",
        if admin.len() == 1 {
            "1 step runs".to_string()
        } else {
            format!("{} steps run", admin.len())
        }
    ))
    .chain(admin.iter().map(|line| format!("  {line}")))
    .collect()
}

/// What the run is judged by: its kind, target and recovery targets, then
/// the objectives and the load, each as its own paragraph.
fn judged_by_lines(experiment: &Experiment) -> Vec<String> {
    let mut lines = vec![format!("Kind: {}", experiment.kind)];
    lines.extend(experiment.target.as_ref().map(target_line));
    lines.extend(recovery_targets_line(experiment));
    if !experiment.nfr.is_empty() {
        lines.push(String::new());
        lines.push(format!("Objectives ({}):", experiment.nfr.len()));
    }
    for o in &experiment.nfr {
        lines.push(format!(
            "  - {} ({}, {}): {} {} {}",
            o.id, o.kind, o.criticality, o.metric, o.operator, o.threshold
        ));
    }
    if let Some(load) = &experiment.load {
        lines.push(String::new());
        lines.push(load_line(load));
    }
    lines
}

fn target_line(target: &ExperimentTarget) -> String {
    let details: Vec<String> = [
        ("technology", &target.technology),
        ("environment", &target.environment),
        ("criticality", &target.criticality),
        ("namespace", &target.namespace),
        ("version", &target.version),
    ]
    .into_iter()
    .filter_map(|(label, value)| value.as_ref().map(|v| format!("{label}: {v}")))
    .collect();
    if details.is_empty() {
        return format!("Target: {}", target.system);
    }
    format!("Target: {} ({})", target.system, details.join(", "))
}

fn recovery_targets_line(experiment: &Experiment) -> Option<String> {
    let targets: Vec<String> = [
        ("RTO", experiment.rto_target_s),
        ("RPO", experiment.rpo_target_s),
    ]
    .into_iter()
    .filter_map(|(label, seconds)| seconds.map(|s| format!("{label} {s}s")))
    .collect();
    (!targets.is_empty()).then(|| format!("Recovery targets: {}", targets.join(", ")))
}

/// `count` of a thing, with the word for `one` of it or for `many`.
fn counted<N>(count: N, one: &str, many: &str) -> String
where
    N: Copy + std::fmt::Display + PartialEq + From<u8>,
{
    let word = if count == N::from(1) { one } else { many };
    format!("{count} {word}")
}

fn load_line(load: &LoadConfig) -> String {
    let shape = match load.profile {
        None => "flat",
        Some(LoadProfile::Ramp { .. }) => "ramp",
        Some(LoadProfile::Spike { .. }) => "spike",
        Some(LoadProfile::Soak { .. }) => "soak",
    };
    let users = load.vus.map(|vus| counted(vus, "user", "users"));
    let duration = load.duration_s.map(|s| format!("{s}s"));
    let rate = load
        .max_rps
        .map(|rate| format!("at most {rate} requests a second"));
    let parts: Vec<String> = users
        .into_iter()
        .chain(rate)
        .chain(duration)
        .chain([shape.to_string()])
        .collect();
    format!(
        "Load: {} {} ({})",
        load.tool,
        tumult_core::types::shown_address(&load.script.to_string_lossy()),
        parts.join(", ")
    )
}

/// What a provider calls: the program of a process, or the plugin and the
/// function of a script or a native provider.
fn called(provider: &Provider) -> String {
    match provider {
        Provider::Process { path, .. } => format!("process {path}"),
        Provider::Script {
            plugin, function, ..
        } => format!("script {plugin}::{function}"),
        Provider::Native {
            plugin, function, ..
        } => format!("native {plugin}::{function}"),
    }
}

/// The plan of `experiment` and the verdict of the tool policy on it, one
/// line each, with a line break at the end. `tool_policy` holds a line for
/// each step that runs under an entry of the admin.
#[must_use]
#[allow(clippy::too_many_lines)] // One block for each part of the plan, in the order of the run
pub fn dry_run(experiment: &Experiment, tool_policy: &[String]) -> String {
    let mut lines: Vec<String> = Vec::new();
    lines.extend([
        "=== DRY RUN ===".to_string(),
        String::new(),
        format!("Experiment: {}", experiment.title),
    ]);
    if let Some(ref desc) = experiment.description {
        lines.push(format!("Description: {desc}"));
    }
    lines.extend(judged_by_lines(experiment));
    lines.push(String::new());

    if let Some(ref estimate) = experiment.estimate {
        lines.push("Phase 0 — Estimate:".into());
        lines.push(format!(
            "  Expected outcome: {:?}",
            estimate.expected_outcome
        ));
        if let Some(recovery) = estimate.expected_recovery_s {
            lines.push(format!("  Expected recovery: {recovery}s"));
        }
        lines.push(String::new());
    }

    if let Some(ref baseline) = experiment.baseline {
        lines.push("Phase 1 — Baseline, measured before the fault:".into());
        lines.push(format!("  Duration: {}s", baseline.duration_s));
        lines.push(format!("  Interval: {}s", baseline.interval_s));
        lines.push(format!("  Method: {:?}", baseline.method));
        lines.push(String::new());
    }

    if let Some(ref hypothesis) = experiment.steady_state_hypothesis {
        lines.push(format!("Hypothesis: {}", hypothesis.title));
        for probe in &hypothesis.probes {
            lines.push(format!("  Probe: {}", probe.name));
        }
        lines.push(String::new());
    }

    if !experiment.guards.is_empty() {
        lines.push(format!("Guards ({}):", experiment.guards.len()));
        for guard in &experiment.guards {
            let planned = guard.back_within_s.map_or(String::new(), |seconds| {
                format!(", or when the target is not back within {seconds} s")
            });
            lines.push(format!(
                "  - {}: probe {}, halts after {}{planned}",
                guard.name,
                guard.probe.name,
                counted(guard.min_breaches, "breach", "breaches")
            ));
        }
        lines.push(String::new());
    }

    if !experiment.controls.is_empty() {
        lines.push(format!(
            "Controls ({}), called at each event of the run:",
            experiment.controls.len()
        ));
        for control in &experiment.controls {
            lines.push(format!(
                "  - {}: {}",
                control.name,
                called(&control.provider)
            ));
        }
        lines.push(String::new());
    }

    lines.push(format!(
        "Phase 2 — Method ({}):",
        counted(experiment.method.len(), "step", "steps")
    ));
    for (i, activity) in experiment.method.iter().enumerate() {
        let bg = if activity.background {
            " [background]"
        } else {
            ""
        };
        lines.push(format!(
            "  {}. {} ({:?}){}",
            i + 1,
            activity.name,
            activity.activity_type,
            bg
        ));
    }
    lines.push(String::new());

    if !experiment.rollbacks.is_empty() {
        lines.push(format!(
            "Rollbacks ({}):",
            counted(experiment.rollbacks.len(), "step", "steps")
        ));
        for activity in &experiment.rollbacks {
            lines.push(format!(
                "  - {} ({:?})",
                activity.name, activity.activity_type
            ));
        }
        if experiment.rollbacks_only_after_method {
            lines.push("  Run only once the method started".into());
        }
        lines.push(String::new());
    }

    if let Some(ref regulatory) = experiment.regulatory {
        lines.push(format!("Regulatory: {}", regulatory.frameworks.join(", ")));
    }

    lines.extend(tool_verdict_lines(tool_policy));
    lines.push(String::new());
    lines.push("=== END DRY RUN ===".into());
    lines.push(String::new());
    lines.join("\n")
}

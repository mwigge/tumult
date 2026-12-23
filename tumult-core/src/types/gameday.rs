//! `GameDay` types (Phase 8 — coordinated experiment campaigns).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::definition::{LoadConfig, RegulatoryMapping};
use super::enums::LoadTool;
use super::journal::Journal;
use super::results::LoadResult;

/// A single experiment reference within a `GameDay`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GameDayExperiment {
    pub path: PathBuf,
    #[serde(default)]
    pub compliance_maps: Vec<String>,
}

/// Scoring thresholds for `GameDay` resilience evaluation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScoringConfig {
    /// Minimum experiment pass rate (0.0-1.0) for compliance.
    #[serde(default = "default_pass_threshold")]
    pub pass_threshold: f64,
    /// Maximum acceptable MTTR in seconds of a run that declares no
    /// `rto_target_s`. A run that declares one is judged against it.
    #[serde(default = "default_mttr_target")]
    pub mttr_target_s: f64,
    /// Whether each run must show a recovery. When it is set, a run that
    /// watched for recovery and measured none (its probes saw no outage,
    /// its method failed, or a stop cut the watch short) counts as a
    /// recovery that failed. When it is not, such a run is left out of the
    /// recovery score.
    #[serde(default)]
    pub recovery_required: bool,
}

fn default_pass_threshold() -> f64 {
    0.75
}
fn default_mttr_target() -> f64 {
    30.0
}

impl Default for ScoringConfig {
    fn default() -> Self {
        Self {
            pass_threshold: default_pass_threshold(),
            mttr_target_s: default_mttr_target(),
            recovery_required: false,
        }
    }
}

/// A role on the day of a `GameDay` and who holds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DayRole {
    /// The role, such as `facilitator`, `responder`, `observer` or `scribe`.
    pub role: String,
    /// Who holds it: a name, a team or an on-call rota.
    pub who: String,
}

/// One item of the agenda of the day: what happens, minutes from the start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgendaItem {
    /// Minutes from the start of the day.
    pub at_min: u32,
    /// What happens then, such as `Briefing` or `Debrief`.
    pub title: String,
}

/// How the day of a `GameDay` is held: when, where, who plays and in what
/// order, and the medal the teams aim for. It is for the people who play:
/// it changes nothing of a run or of the score.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DayPlan {
    /// When the day starts, RFC 3339 with an offset, such as
    /// `2026-12-17T09:00:00+01:00`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starts_at: Option<String>,
    /// How long the day lasts, in minutes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_min: Option<u32>,
    /// Where the teams meet: a room or a call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    /// The medal the teams aim for: `gold`, `silver` or `bronze`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aim: Option<String>,
    /// The teams that play, as the org file names them.
    #[serde(default)]
    pub teams: Vec<String>,
    /// Who does what on the day.
    #[serde(default)]
    pub roles: Vec<DayRole>,
    /// What happens when, in order.
    #[serde(default)]
    pub agenda: Vec<AgendaItem>,
}

impl DayPlan {
    /// The medals a plan can aim for.
    pub const MEDALS: [&'static str; 3] = ["gold", "silver", "bronze"];

    /// Check the plan as it is written: a start that is a time with an
    /// offset, a medal that exists, roles and agenda items with words, and
    /// an agenda in order that fits in the day.
    ///
    /// # Errors
    ///
    /// The first fault, in words, such as
    /// `plan.starts_at: '17 Dec' is not an RFC 3339 time, such as 2026-12-17T09:00:00+01:00`.
    pub fn check(&self) -> Result<(), String> {
        if let Some(start) = &self.starts_at {
            chrono::DateTime::parse_from_rfc3339(start).map_err(|_| {
                format!(
                    "plan.starts_at: '{start}' is not an RFC 3339 time, such as \
                     2026-12-17T09:00:00+01:00"
                )
            })?;
        }
        if self.duration_min == Some(0) {
            return Err("plan.duration_min: a day lasts at least one minute".into());
        }
        if let Some(aim) = &self.aim {
            if !Self::MEDALS.contains(&aim.as_str()) {
                return Err(format!(
                    "plan.aim: '{aim}' is not a medal; use gold, silver or bronze"
                ));
            }
        }
        if self.teams.iter().any(|team| team.trim().is_empty()) {
            return Err("plan.teams: a team has no name".into());
        }
        for role in &self.roles {
            if role.role.trim().is_empty() || role.who.trim().is_empty() {
                return Err("plan.roles: each role needs a role and a who".into());
            }
        }
        let mut last = 0;
        for item in &self.agenda {
            if item.title.trim().is_empty() {
                return Err(format!(
                    "plan.agenda: the item at {} min has no title",
                    item.at_min
                ));
            }
            if item.at_min < last {
                return Err(format!(
                    "plan.agenda: '{}' at {} min comes before the item above it",
                    item.title, item.at_min
                ));
            }
            if let Some(duration) = self.duration_min {
                if item.at_min >= duration {
                    return Err(format!(
                        "plan.agenda: '{}' at {} min is after the end of the day ({duration} min)",
                        item.title, item.at_min
                    ));
                }
            }
            last = item.at_min;
        }
        Ok(())
    }
}

/// A `GameDay` — a coordinated campaign of experiments under shared load.
///
/// Runs multiple experiments in sequence while a load generator
/// hammers the target system. Produces an aggregate `GameDay` score
/// mapped to regulatory compliance articles.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GameDay {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub regulatory: Option<RegulatoryMapping>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load: Option<LoadConfig>,
    pub experiments: Vec<GameDayExperiment>,
    #[serde(default)]
    pub scoring: ScoringConfig,
    /// How the day is held. Optional, and no part of a run or the score.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<DayPlan>,
}

/// The `GameDay` score and its components.
///
/// Each component is a value between 0.0 and 1.0. The overall score
/// is a weighted mean: `pass_rate` (0.30) + recovery (0.25) +
/// `load_impact` (0.25) + compliance (0.20). A game day where no run
/// measured a recovery has no recovery component: the overall score is
/// then the weighted mean of the other three, over their weights (0.75).
/// A declared load that did not run leaves the mean in the same way.
/// A game day where no run passed or failed proves nothing: its overall
/// score is 0.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResilienceScore {
    /// Of the runs that passed or failed, the share that passed. An aborted
    /// or interrupted run proves nothing and is in neither part. `None`
    /// when no run passed or failed. A score stored before 3.0.7 keeps the
    /// share of the runs that completed, as it was computed then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pass_rate: Option<f64>,
    /// Recovery compliance: of the runs that measured a recovery, the
    /// share that came back within the RTO of the run, or within
    /// `scoring.mttr_target_s` for a run that declares none. `None` when
    /// no run measured one: not measured, never full marks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery_compliance: Option<f64>,
    /// Load impact tolerance: of the requests of the shared load, the
    /// share without an error, and 1.0 when the game day declares no load.
    /// `None` when a declared load did not run, as in a campaign of the
    /// daemon: not measured, never full marks. A journal of
    /// `tumult gameday run` always has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load_impact_tolerance: Option<f64>,
    /// Fraction of mapped compliance articles that are met.
    pub compliance_coverage: f64,
    /// Weighted overall score (0.0-1.0).
    pub overall: f64,
}

impl ResilienceScore {
    /// What a report shows of a recovery compliance or a load that was not
    /// measured.
    pub const NOT_MEASURED: &'static str = "not measured";

    /// What a report shows of a pass rate when no run passed or failed.
    pub const NO_PASS_RATE: &'static str = "none";

    /// Computes the weighted overall score from the four components. A
    /// recovery or a load that was not measured leaves the mean, and the
    /// parts that were measured share its weight. With no pass rate the
    /// overall score is 0.
    #[must_use]
    pub fn compute(
        pass_rate: Option<f64>,
        recovery: Option<f64>,
        load_impact: Option<f64>,
        compliance: f64,
    ) -> Self {
        let score = Self {
            pass_rate,
            recovery_compliance: recovery,
            load_impact_tolerance: load_impact,
            compliance_coverage: compliance,
            overall: 0.0,
        };
        let Some(pass_rate) = pass_rate else {
            return score;
        };
        // A part that was not measured adds nothing and leaves the weights,
        // so the measured parts share its weight. With every part measured
        // the weights add up to 1.
        let (load, load_weight) = load_impact.map_or((0.0, 0.0), |share| (share * 0.25, 0.25));
        let (recovery, recovery_weight) = recovery.map_or((0.0, 0.0), |share| (share * 0.25, 0.25));
        let measured = pass_rate * 0.30 + load + compliance * 0.20 + recovery;
        let overall = measured / (0.50 + load_weight + recovery_weight);
        Self { overall, ..score }
    }

    /// The pass rate as a report shows it: two decimals, or
    /// [`NO_PASS_RATE`](Self::NO_PASS_RATE).
    #[must_use]
    pub fn pass_rate_text(&self) -> String {
        self.pass_rate.map_or_else(
            || Self::NO_PASS_RATE.to_string(),
            |share| format!("{share:.2}"),
        )
    }

    /// The recovery compliance as a report shows it: two decimals, or
    /// [`NOT_MEASURED`](Self::NOT_MEASURED).
    #[must_use]
    pub fn recovery_text(&self) -> String {
        self.recovery_compliance.map_or_else(
            || Self::NOT_MEASURED.to_string(),
            |share| format!("{share:.2}"),
        )
    }

    /// The load impact tolerance as a report shows it: two decimals, or
    /// [`NOT_MEASURED`](Self::NOT_MEASURED).
    #[must_use]
    pub fn load_text(&self) -> String {
        self.load_impact_tolerance.map_or_else(
            || Self::NOT_MEASURED.to_string(),
            |share| format!("{share:.2}"),
        )
    }

    /// The overall score a game day needs for `tumult gameday run` to exit
    /// 0. It is the one threshold of a game day, and no compliance verdict.
    pub const SCORE_BAR: f64 = 0.90;

    /// Whether the overall score is [`SCORE_BAR`](Self::SCORE_BAR) or more.
    #[must_use]
    pub fn reaches_bar(&self) -> bool {
        self.overall >= Self::SCORE_BAR
    }

    /// The overall score against [`SCORE_BAR`](Self::SCORE_BAR), as a report
    /// shows it: `score 0.92 is at or above 0.90` or `score 0.86 is below
    /// 0.90`.
    #[must_use]
    pub fn bar_text(&self) -> String {
        let side = if self.reaches_bar() {
            "is at or above"
        } else {
            "is below"
        };
        format!("score {:.2} {side} {:.2}", self.overall, Self::SCORE_BAR)
    }
}

/// Journal output for a completed `GameDay`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameDayJournal {
    pub gameday_id: String,
    pub title: String,
    pub started_at_ns: i64,
    pub ended_at_ns: i64,
    pub duration_s: f64,
    pub experiment_journals: Vec<Journal>,
    pub load_result: Option<LoadResult>,
    pub resilience_score: ResilienceScore,
    /// The verdict word (`COMPLIANT`, `PARTIAL` or `NON-COMPLIANT`) that a
    /// journal written before 3.0.9 holds. It is read so that such a
    /// journal still opens, and nothing shows it. A new journal does not
    /// write it: Tumult gives evidence, not a compliance verdict. The
    /// score and [`ResilienceScore::bar_text`] say the same for every
    /// journal, old or new.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compliance_status: Option<String>,
    pub regulatory: Option<RegulatoryMapping>,
    /// Where and why the game day stopped before its last experiment. A
    /// game day that stopped fails, whatever its score. `None` when every
    /// experiment ran, and in a journal written before 3.0.10.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<GameDayStop>,
}

/// The first experiment of a game day that has no run, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameDayStop {
    /// The path of the experiment, as the game day file names it.
    pub experiment: PathBuf,
    /// Its place in the game day, from 1.
    pub position: usize,
    /// Why it has no run: the error that stopped the game day, or the
    /// cancel.
    pub reason: String,
}

impl GameDayJournal {
    /// Whether the game day passed: it ran every experiment, and its score
    /// reaches the bar.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.stopped.is_none() && self.resilience_score.reaches_bar()
    }

    /// The status of the game day as a report shows it: where and why it
    /// stopped, or its score against the bar.
    #[must_use]
    pub fn status_text(&self) -> String {
        let Some(stop) = &self.stopped else {
            return self.resilience_score.bar_text();
        };
        format!(
            "failed, stopped at experiment {} ({}): {}",
            stop.position,
            stop.experiment.display(),
            stop.reason
        )
    }
}

// ── GameDay scaffolding template ──────────────────────────────

/// The load of a game day that `gameday create` writes: a tool with the
/// script it runs. The `load` block of a game day file needs a script, so
/// the type has no tool without one, and no script or VU count without a
/// tool. [`LoadSpec::from_options`] is the one way to build it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadSpec<'a> {
    tool: LoadTool,
    script: &'a std::path::Path,
    vus: Option<u32>,
}

/// Why the load options of a surface make no [`LoadSpec`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LoadSpecError {
    /// A tool came without the script it runs.
    #[error("the load tool {0} needs a script (for oha, the URL to hit)")]
    ScriptMissing(LoadTool),
    /// A script or a VU count came without a tool to run it.
    #[error("a load script or a VU count needs a load tool")]
    ToolMissing,
    /// The tool has no adapter, so no game day could start its load. The
    /// reason is the one of the runner.
    #[error("{0}")]
    NoAdapter(String),
}

impl<'a> LoadSpec<'a> {
    /// The load of the options `tool`, `script` and `vus` of a surface, or
    /// `None` when none of them is given.
    ///
    /// # Errors
    ///
    /// Returns [`LoadSpecError::ToolMissing`] for a script or VUs without a
    /// tool, [`LoadSpecError::NoAdapter`] for a tool the runner cannot run,
    /// and [`LoadSpecError::ScriptMissing`] for a tool without a script.
    pub fn from_options(
        tool: Option<LoadTool>,
        script: Option<&'a std::path::Path>,
        vus: Option<u32>,
    ) -> Result<Option<Self>, LoadSpecError> {
        let Some(tool) = tool else {
            if script.is_some() || vus.is_some() {
                return Err(LoadSpecError::ToolMissing);
            }
            return Ok(None);
        };
        // The runner decides which tools can run, as it does for the
        // validation of an experiment. The verdict on a load tool does not
        // depend on a policy file.
        let policy = crate::tool_policy::ToolPolicy::without_file();
        crate::runner::load_executor_for(&tool, &policy).map_err(LoadSpecError::NoAdapter)?;
        let Some(script) = script else {
            return Err(LoadSpecError::ScriptMissing(tool));
        };
        Ok(Some(Self { tool, script, vus }))
    }
}

/// Parameters for [`gameday_toon_template`] — the `gameday create`
/// scaffolding shared by the CLI and the MCP server.
#[derive(Debug, Clone, Default)]
pub struct GameDayTemplateSpec<'a> {
    /// `GameDay` title.
    pub name: &'a str,
    /// Experiment `.toon` paths referenced by the campaign.
    pub experiments: &'a [PathBuf],
    /// Load to run during the campaign, if any.
    pub load: Option<LoadSpec<'a>>,
    /// Compliance framework report identifier (e.g. `DORA`), if mapped.
    pub framework_report_str: Option<&'a str>,
}

/// Render the `.gameday.toon` scaffolding for [`GameDayTemplateSpec`].
///
/// The output decodes as a [`GameDay`] and includes empty
/// `compliance_maps` / `requirements` stubs for the operator to fill in.
#[must_use]
pub fn gameday_toon_template(spec: &GameDayTemplateSpec<'_>) -> String {
    use std::fmt::Write;

    let mut content = String::new();
    writeln!(content, "title: {}", spec.name).ok();
    writeln!(content, "description: GameDay campaign\n").ok();
    writeln!(content, "tags[1]: gameday\n").ok();

    if let Some(ref load) = spec.load {
        let tool_str = match load.tool {
            LoadTool::K6 => "k6",
            LoadTool::Jmeter => "jmeter",
            LoadTool::Oha => "oha",
        };
        writeln!(content, "load:").ok();
        writeln!(content, "  tool: {tool_str}").ok();
        writeln!(content, "  script: {}", load.script.display()).ok();
        if let Some(vus) = load.vus {
            writeln!(content, "  vus: {vus}").ok();
        }
        writeln!(content, "  duration_s: 120.0\n").ok();
    }

    if let Some(fw_str) = spec.framework_report_str {
        writeln!(content, "regulatory:").ok();
        writeln!(content, "  frameworks[1]: {fw_str}").ok();
        writeln!(content, "  requirements[0]:\n").ok();
    }

    writeln!(content, "experiments[{}]:", spec.experiments.len()).ok();
    for exp in spec.experiments {
        writeln!(content, "  - path: {}", exp.display()).ok();
        writeln!(content, "    compliance_maps[0]:").ok();
    }

    writeln!(content, "\nscoring:").ok();
    writeln!(content, "  pass_threshold: 0.75").ok();
    writeln!(content, "  mttr_target_s: 30.0").ok();
    writeln!(content, "  recovery_required: true").ok();

    content
}

#[cfg(test)]
mod tests {
    use crate::types::test_support::toon_round_trip;
    use crate::types::*;
    use std::collections::HashMap;
    use std::path::PathBuf;

    fn day_plan() -> DayPlan {
        DayPlan {
            starts_at: Some("2026-12-17T09:00:00+01:00".into()),
            duration_min: Some(120),
            location: Some("Room 4 and the drill call".into()),
            aim: Some("gold".into()),
            teams: vec!["runtime-team".into(), "data-team".into()],
            roles: vec![DayRole {
                role: "facilitator".into(),
                who: "Morgan".into(),
            }],
            agenda: vec![
                AgendaItem {
                    at_min: 0,
                    title: "Briefing".into(),
                },
                AgendaItem {
                    at_min: 90,
                    title: "Debrief".into(),
                },
            ],
        }
    }

    #[test]
    fn a_gameday_with_its_plan_round_trips() {
        let text = "title: drill\nexperiments[1]:\n  - path: a.toon\n    compliance_maps[0]:\nplan:\n  starts_at: \"2026-12-17T09:00:00+01:00\"\n  duration_min: 120\n  aim: gold\n  teams[2]: runtime-team, data-team\n  roles[1]:\n    - role: facilitator\n      who: Morgan\n  agenda[2]:\n    - at_min: 0\n      title: Briefing\n    - at_min: 90\n      title: Debrief\n";
        let gameday: GameDay = toon_format::decode_default(text).expect("plan");
        let plan = gameday.plan.clone().expect("a plan");
        assert_eq!(plan.starts_at.as_deref(), Some("2026-12-17T09:00:00+01:00"));
        assert_eq!(plan.teams, ["runtime-team", "data-team"]);
        assert_eq!(plan.roles[0].who, "Morgan");
        assert_eq!(plan.agenda[1].at_min, 90);
        assert_eq!(plan.check(), Ok(()));
        let decoded: GameDay = toon_round_trip(&gameday);
        assert_eq!(decoded, gameday);
        let none: GameDay =
            toon_format::decode_default("title: d\nexperiments[1]:\n  - path: a.toon\n")
                .expect("no plan");
        assert_eq!(none.plan, None);
    }

    #[test]
    fn a_day_plan_is_checked_as_it_is_written() {
        assert_eq!(day_plan().check(), Ok(()));
        let fault = |change: fn(&mut DayPlan)| {
            let mut plan = day_plan();
            change(&mut plan);
            plan.check().unwrap_err()
        };
        assert_eq!(
            fault(|p| p.starts_at = Some("17 Dec 9:00".into())),
            "plan.starts_at: '17 Dec 9:00' is not an RFC 3339 time, such as \
             2026-12-17T09:00:00+01:00"
        );
        assert_eq!(
            fault(|p| p.aim = Some("platinum".into())),
            "plan.aim: 'platinum' is not a medal; use gold, silver or bronze"
        );
        assert_eq!(
            fault(|p| p.duration_min = Some(0)),
            "plan.duration_min: a day lasts at least one minute"
        );
        assert_eq!(
            fault(|p| p.roles[0].who = " ".into()),
            "plan.roles: each role needs a role and a who"
        );
        assert_eq!(
            fault(|p| p.agenda.swap(0, 1)),
            "plan.agenda: 'Briefing' at 0 min comes before the item above it"
        );
        assert_eq!(
            fault(|p| p.agenda[1].at_min = 120),
            "plan.agenda: 'Debrief' at 120 min is after the end of the day (120 min)"
        );
        assert_eq!(
            fault(|p| p.teams.push(String::new())),
            "plan.teams: a team has no name"
        );
    }

    #[test]
    fn gameday_type_round_trips() {
        let gameday = GameDay {
            title: "Q2 PG Resilience".into(),
            description: Some("Quarterly test".into()),
            tags: vec!["postgres".into(), "dora".into()],
            regulatory: None,
            load: Some(LoadConfig {
                tool: LoadTool::K6,
                script: PathBuf::from("load.js"),
                vus: Some(10),
                duration_s: Some(60.0),
                thresholds: HashMap::new(),
                profile: None,
                max_rps: None,
            }),
            experiments: vec![
                GameDayExperiment {
                    path: PathBuf::from("exp1.toon"),
                    compliance_maps: vec!["DORA-Art25".into()],
                },
                GameDayExperiment {
                    path: PathBuf::from("exp2.toon"),
                    compliance_maps: vec!["DORA-Art25".into(), "DORA-Art11".into()],
                },
            ],
            scoring: ScoringConfig {
                pass_threshold: 0.75,
                mttr_target_s: 30.0,
                recovery_required: true,
            },
            plan: None,
        };
        let decoded: GameDay = toon_round_trip(&gameday);
        assert_eq!(decoded, gameday);
    }

    #[test]
    fn resilience_score_round_trips() {
        let score = ResilienceScore::compute(Some(0.8), Some(1.0), Some(0.9), 0.75);
        let decoded: ResilienceScore = toon_round_trip(&score);
        assert_eq!(decoded, score);
    }

    #[test]
    fn a_score_without_a_measured_recovery_shares_its_weight_among_the_other_three() {
        let measured = ResilienceScore::compute(Some(0.5), Some(1.0), Some(1.0), 1.0);
        let not_measured = ResilienceScore::compute(Some(0.5), None, Some(1.0), 1.0);

        assert!((measured.overall - 0.85).abs() < 1e-9, "{measured:?}");
        assert_eq!(not_measured.recovery_compliance, None);
        // (0.30 * 0.5 + 0.25 * 1.0 + 0.20 * 1.0) / 0.75
        assert!(
            (not_measured.overall - 0.8).abs() < 1e-9,
            "{not_measured:?}"
        );
        assert_eq!(measured.recovery_text(), "1.00");
        assert_eq!(not_measured.recovery_text(), "not measured");
        let full = ResilienceScore::compute(Some(1.0), None, Some(1.0), 1.0);
        assert!((full.overall - 1.0).abs() < 1e-9, "{full:?}");
    }

    #[test]
    fn a_score_with_no_recovery_writes_none_and_an_older_one_still_reads() {
        let not_measured = ResilienceScore::compute(Some(1.0), None, Some(1.0), 1.0);
        let written = toon_format::encode_default(&not_measured).expect("encode");
        assert!(!written.contains("recovery_compliance"), "{written}");
        assert_eq!(toon_round_trip(&not_measured), not_measured);

        let older = "pass_rate: 1\nrecovery_compliance: 1\nload_impact_tolerance: 1\n\
                     compliance_coverage: 1\noverall: 1\n";
        let read: ResilienceScore = toon_format::decode_default(older).expect("decode");
        assert_eq!(read.pass_rate, Some(1.0));
        assert_eq!(read.recovery_compliance, Some(1.0));
        assert_eq!(read.load_impact_tolerance, Some(1.0));
        assert!((read.overall - 1.0).abs() < f64::EPSILON);
    }

    #[test]
    fn a_part_that_was_not_measured_shares_its_weight_among_the_measured_parts() {
        // (pass rate, recovery, load, compliance) and the overall score.
        let cases = [
            // Every part measured: 0.30, 0.25, 0.25 and 0.20 as before.
            ((Some(0.6), Some(0.8), Some(0.4), 0.5), 0.58),
            // No load: (0.30 x 0.6 + 0.25 x 0.8 + 0.20 x 0.5) / 0.75.
            ((Some(0.6), Some(0.8), None, 0.5), 0.64),
            // No recovery: (0.30 x 0.6 + 0.25 x 0.4 + 0.20 x 0.5) / 0.75.
            ((Some(0.6), None, Some(0.4), 0.5), 0.38 / 0.75),
            // Neither: (0.30 x 0.6 + 0.20 x 0.5) / 0.50.
            ((Some(0.6), None, None, 0.5), 0.56),
            // A load that was not run does not keep a full run from gold.
            ((Some(1.0), Some(1.0), None, 1.0), 1.0),
            // With no pass rate the score is 0, whatever was measured.
            ((None, Some(1.0), None, 1.0), 0.0),
        ];
        for ((pass, recovery, load, compliance), want) in cases {
            let score = ResilienceScore::compute(pass, recovery, load, compliance);
            assert!(
                (score.overall - want).abs() < 1e-9,
                "{pass:?} {recovery:?} {load:?} {compliance}: {score:?}"
            );
            assert_eq!(score.load_impact_tolerance, load);
        }
        assert!(ResilienceScore::compute(Some(1.0), Some(1.0), None, 1.0).reaches_bar());
    }

    #[test]
    fn a_load_that_was_not_measured_reads_not_measured_and_writes_nothing() {
        let measured = ResilienceScore::compute(Some(1.0), Some(1.0), Some(0.75), 1.0);
        let not_measured = ResilienceScore::compute(Some(1.0), Some(1.0), None, 1.0);

        assert_eq!(measured.load_text(), "0.75");
        assert_eq!(not_measured.load_text(), "not measured");
        let written = toon_format::encode_default(&not_measured).expect("encode");
        assert!(!written.contains("load_impact_tolerance"), "{written}");
        assert_eq!(toon_round_trip(&not_measured), not_measured);
        let written = toon_format::encode_default(&measured).expect("encode");
        assert!(written.contains("load_impact_tolerance: 0.75"), "{written}");
    }

    #[test]
    fn gameday_journal_round_trips() {
        let journal = GameDayJournal {
            gameday_id: "gd-2026-q2".into(),
            title: "Q2 PG Resilience".into(),
            started_at_ns: 1_774_980_000_000_000_000,
            ended_at_ns: 1_774_981_000_000_000_000,
            duration_s: 10_000.0,
            experiment_journals: vec![Journal::for_experiment(
                &Experiment::default(),
                "exp-1".into(),
                ExperimentStatus::Completed,
                1_774_980_000_000_000_000,
            )],
            load_result: Some(LoadResult {
                tool: LoadTool::K6,
                started_at_ns: 1_774_980_000_000_000_000,
                ended_at_ns: 1_774_980_060_000_000_000,
                duration_s: 60.0,
                vus: 10,
                throughput_rps: 120.5,
                latency_p50_ms: 12.0,
                latency_p95_ms: 45.0,
                latency_p99_ms: 90.0,
                error_rate: 0.001,
                total_requests: 7_230,
                thresholds_met: true,
                samples: vec![],
                execution: crate::types::LoadExecution::default(),
            }),
            resilience_score: ResilienceScore::compute(Some(1.0), Some(1.0), Some(0.9), 1.0),
            compliance_status: None,
            regulatory: None,
            stopped: Some(GameDayStop {
                experiment: "exp-2.toon".into(),
                position: 2,
                reason: "the game day was cancelled".into(),
            }),
        };
        let decoded: GameDayJournal = toon_round_trip(&journal);
        assert_eq!(decoded, journal);
    }

    /// A small game day journal, as `compliance_status` and the score make it.
    fn small_journal(compliance_status: Option<&str>) -> GameDayJournal {
        GameDayJournal {
            gameday_id: "gd-old".into(),
            title: "Old game day".into(),
            started_at_ns: 1_774_980_000_000_000_000,
            ended_at_ns: 1_774_981_000_000_000_000,
            duration_s: 10.0,
            experiment_journals: vec![],
            load_result: None,
            resilience_score: ResilienceScore::compute(Some(0.5), Some(1.0), Some(1.0), 1.0),
            compliance_status: compliance_status.map(String::from),
            regulatory: None,
            stopped: None,
        }
    }

    #[test]
    fn a_new_game_day_journal_writes_no_verdict_word() {
        let written = toon_format::encode_default(&small_journal(None)).expect("encode");

        assert!(!written.contains("compliance_status"), "{written}");
        for word in ["COMPLIANT", "PARTIAL"] {
            assert!(!written.contains(word), "{written}");
        }
    }

    #[test]
    fn a_game_day_journal_stored_with_a_verdict_word_still_reads() {
        let old = toon_format::encode_default(&small_journal(Some("PARTIAL"))).expect("encode");
        assert!(old.contains("compliance_status: PARTIAL"), "{old}");

        let read: GameDayJournal = toon_format::decode_default(&old).expect("decode");

        assert_eq!(read.compliance_status.as_deref(), Some("PARTIAL"));
        assert!((read.resilience_score.overall - 0.85).abs() < 1e-9);
        assert_eq!(read.resilience_score.bar_text(), "score 0.85 is below 0.90");
    }

    #[test]
    fn a_score_of_0_90_or_more_reaches_the_bar_of_the_run() {
        let at_bar = ResilienceScore {
            overall: 0.90,
            ..ResilienceScore::compute(Some(1.0), Some(1.0), Some(1.0), 1.0)
        };
        let below = ResilienceScore {
            overall: 0.899,
            ..at_bar.clone()
        };

        assert!((ResilienceScore::SCORE_BAR - 0.90).abs() < f64::EPSILON);
        assert!(at_bar.reaches_bar());
        assert_eq!(at_bar.bar_text(), "score 0.90 is at or above 0.90");
        assert!(!below.reaches_bar());
        assert!(ResilienceScore::compute(Some(1.0), Some(1.0), Some(1.0), 1.0).reaches_bar());
        assert_eq!(
            ResilienceScore::compute(Some(0.5), Some(0.5), Some(0.5), 0.5).bar_text(),
            "score 0.50 is below 0.90"
        );
    }

    #[test]
    fn a_score_with_no_pass_rate_is_0_and_below_the_bar() {
        let score = ResilienceScore::compute(None, Some(1.0), Some(1.0), 1.0);

        assert_eq!(score.pass_rate, None);
        assert_eq!(score.recovery_compliance, Some(1.0));
        assert_eq!(score.load_impact_tolerance, Some(1.0));
        assert!((score.compliance_coverage - 1.0).abs() < f64::EPSILON);
        assert!(score.overall.abs() < f64::EPSILON, "{score:?}");
        assert!(!score.reaches_bar());
        assert_eq!(score.pass_rate_text(), "none");
        assert_eq!(
            ResilienceScore::compute(Some(0.5), None, Some(1.0), 1.0).pass_rate_text(),
            "0.50"
        );
    }

    #[test]
    fn a_score_with_no_pass_rate_writes_none_and_reads_back() {
        let score = ResilienceScore::compute(None, None, Some(1.0), 1.0);
        let written = toon_format::encode_default(&score).expect("encode");

        assert!(!written.contains("pass_rate"), "{written}");
        assert_eq!(toon_round_trip(&score), score);
    }

    #[test]
    fn resilience_score_all_pass() {
        let score = ResilienceScore::compute(Some(1.0), Some(1.0), Some(1.0), 1.0);
        assert!((score.overall - 1.0).abs() < f64::EPSILON);
        assert!(score.reaches_bar());
    }

    #[test]
    fn resilience_score_between_0_75_and_0_90_is_below_the_bar() {
        let score = ResilienceScore::compute(Some(0.75), Some(0.80), Some(0.70), 0.80);
        assert!(score.overall >= 0.75);
        assert!(score.overall < 0.90);
        assert!(!score.reaches_bar());
    }

    #[test]
    fn gameday_template_decodes_as_gameday_with_all_options() {
        let experiments = vec![PathBuf::from("a.toon"), PathBuf::from("b.toon")];
        let load = LoadSpec::from_options(
            Some(LoadTool::K6),
            Some(std::path::Path::new("load.js")),
            Some(25),
        )
        .unwrap();
        let content = gameday_toon_template(&GameDayTemplateSpec {
            name: "Q3 Drill",
            experiments: &experiments,
            load,
            framework_report_str: Some("DORA"),
        });

        assert!(content.contains("title: Q3 Drill"));
        assert!(content.contains("tool: k6"));
        assert!(content.contains("vus: 25"));
        assert!(content.contains("frameworks[1]: DORA"));
        assert!(content.contains("experiments[2]:"));

        let gameday: GameDay = toon_format::decode_default(&content).expect("template must parse");
        assert_eq!(gameday.title, "Q3 Drill");
        assert_eq!(gameday.experiments.len(), 2);
        assert_eq!(gameday.experiments[0].path, PathBuf::from("a.toon"));
        assert!(gameday.load.is_some());
        assert!(gameday.scoring.recovery_required);
    }

    #[test]
    fn gameday_template_minimal_decodes_without_load_or_regulatory() {
        let experiments = vec![PathBuf::from("only.toon")];
        let content = gameday_toon_template(&GameDayTemplateSpec {
            name: "minimal",
            experiments: &experiments,
            ..Default::default()
        });
        let gameday: GameDay = toon_format::decode_default(&content).expect("template must parse");
        assert!(gameday.load.is_none());
        assert!(gameday.regulatory.is_none());
        assert_eq!(gameday.experiments.len(), 1);
    }

    #[test]
    fn a_load_is_a_tool_with_its_script_and_no_options_are_no_load() {
        let script = std::path::Path::new("load.js");

        assert_eq!(
            LoadSpec::from_options(Some(LoadTool::K6), Some(script), Some(5)),
            Ok(Some(LoadSpec {
                tool: LoadTool::K6,
                script,
                vus: Some(5),
            }))
        );
        assert_eq!(LoadSpec::from_options(None, None, None), Ok(None));
    }

    #[test]
    fn a_load_tool_without_a_script_makes_no_load() {
        assert_eq!(
            LoadSpec::from_options(Some(LoadTool::Oha), None, Some(5)),
            Err(LoadSpecError::ScriptMissing(LoadTool::Oha))
        );
    }

    #[test]
    fn a_load_script_or_a_vu_count_without_a_tool_makes_no_load() {
        let script = std::path::Path::new("load.js");

        assert_eq!(
            LoadSpec::from_options(None, Some(script), None),
            Err(LoadSpecError::ToolMissing)
        );
        assert_eq!(
            LoadSpec::from_options(None, None, Some(5)),
            Err(LoadSpecError::ToolMissing)
        );
    }

    #[test]
    fn a_load_tool_the_runner_cannot_run_makes_no_load() {
        let Err(reason) = crate::runner::load_executor_for(
            &LoadTool::Jmeter,
            &crate::tool_policy::ToolPolicy::without_file(),
        ) else {
            panic!("jmeter has no adapter");
        };

        assert_eq!(
            LoadSpec::from_options(
                Some(LoadTool::Jmeter),
                Some(std::path::Path::new("plan.jmx")),
                None
            ),
            Err(LoadSpecError::NoAdapter(reason))
        );
    }

    #[test]
    fn scoring_config_defaults() {
        let config = ScoringConfig::default();
        assert!((config.pass_threshold - 0.75).abs() < f64::EPSILON);
        assert!((config.mttr_target_s - 30.0).abs() < f64::EPSILON);
        assert!(!config.recovery_required);
    }
}

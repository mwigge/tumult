//! The score of a GameDay campaign, its medal, its achievements and the
//! team board, read from the lake.
//!
//! A campaign of the daemon keeps no journal of its own: its steps are
//! ordinary runs, each with its journal in the lake. The score of a
//! campaign is computed here from those rows by the rules of
//! `tumult gameday run`: the pass rate, the recovery compliance, the load
//! impact tolerance and the compliance coverage, weighted by
//! [`ResilienceScore::compute`] and held against
//! [`ResilienceScore::SCORE_BAR`]. Nothing is stored, so a campaign that
//! ran before this module has a score too.
//!
//! What the lake keeps of a run decides how its recovery is read:
//!
//! - a run watched for recovery when `experiments.impact_observed` is set
//!   (a journal written before 3.0.4 has none and is left out);
//! - it measured a recovery when `mttr_s` is a time (never 0);
//! - it watched to the end and did not see its target come back when it
//!   saw an outage, has no `recovered_at_ns`, every action of its method
//!   succeeded and no stop cut it short;
//! - else it watched and measured none.
//!
//! The daemon does not run the shared load of a GameDay. A declared load
//! is not measured: it leaves the mean, and the parts that were measured
//! share its weight, as they share the weight of a recovery that was not
//! measured.
//!
//! A campaign that `tumult gameday run` ran comes in with its runs
//! (`tumult_lake::GameDayImport`) and is read as one of the daemon. Its
//! `source` is `cli`, it names no environment, and the load part of its
//! score is the one the command gave it: what its shared load measured, or
//! 0 for a declared load that left no result.
//!
//! The medals, the achievements and the points of the team board are
//! shown next to the score and change nothing of it. A campaign that was
//! aborted, or that ran fewer steps than its plan, stopped: as
//! `tumult gameday run` fails a GameDay that stopped, such a campaign gets
//! no medal, whatever its score. It says where it stopped, earns no
//! achievement but "Weakness found", is never the best campaign or the one
//! the next campaign is held against, and its steps earn no pass points.

use std::collections::BTreeMap;

use serde_json::{json, Value};
use tumult_compliance::OrgTree;
use tumult_core::compliance::{ComplianceSignals, RecoveryMeasure};
use tumult_core::types::{ExperimentStatus, GameDay, ResilienceScore, RunVerdict};

macro_rules! campaign_steps_select {
    () => {
        "SELECT p.id AS campaign_id, p.registry_id AS gameday_id, p.state AS campaign_state, \
            p.queued_at_ns AS campaign_queued_at_ns, p.ended_at_ns AS campaign_ended_at_ns, \
            json_extract_string(p.params_json, '$.env') AS env, \
            json_extract_string(p.params_json, '$.source') AS campaign_source, \
            TRY_CAST(json_extract_string(p.params_json, '$.load_impact_tolerance') AS DOUBLE) \
                AS load_impact_tolerance, \
            c.id AS run_id, c.state AS run_state, d.name AS experiment, e.status AS status, \
            e.impact_observed AS impact_observed, nullif(e.mttr_s, 0) AS recovery_s, \
            e.rto_target_s AS rto_target_s, e.recovered_at_ns AS recovered_at_ns, \
            (SELECT count(*) FROM activity_results a \
                WHERE a.experiment_id = e.experiment_id AND a.phase = 'method') AS method_steps, \
            (SELECT count(*) FROM activity_results a \
                WHERE a.experiment_id = e.experiment_id AND a.phase = 'method' \
                AND a.activity_type = 'action' AND a.status <> 'succeeded') AS failed_actions \
        FROM runs p \
        JOIN run_registry g ON g.id = p.registry_id AND g.kind = 'gameday' \
        LEFT JOIN runs c ON c.gameday_id = p.id \
        LEFT JOIN run_registry d ON d.id = c.registry_id \
        LEFT JOIN experiments e ON e.experiment_id = c.experiment_id \
        WHERE p.gameday_id IS NULL"
    };
}

macro_rules! campaign_steps_order {
    () => {
        " ORDER BY p.queued_at_ns, p.id, c.queued_at_ns, c.id"
    };
}

/// The steps of every campaign of the GameDay `?`, oldest campaign first,
/// each campaign's steps in the order they were queued. A campaign with no
/// step yet is one row with no run.
pub(crate) const CAMPAIGN_STEPS: &str = concat!(
    campaign_steps_select!(),
    " AND p.registry_id = ? ",
    campaign_steps_order!()
);

/// The steps of every campaign of every GameDay, as [`CAMPAIGN_STEPS`].
pub(crate) const ALL_CAMPAIGN_STEPS: &str =
    concat!(campaign_steps_select!(), campaign_steps_order!());

/// The medals, best first, each with the lowest overall score that earns
/// it. Gold is the bar of a GameDay.
pub(crate) const TIERS: [(&str, f64); 3] = [
    ("gold", ResilienceScore::SCORE_BAR),
    ("silver", 0.75),
    ("bronze", 0.50),
];

/// Points of the team board for a step that came to a verdict.
const POINTS_PLAYED: u32 = 1;
/// Points more for a step that passed.
const POINTS_PASSED: u32 = 2;
/// Points more for a step that recovered within its target.
const POINTS_RECOVERED: u32 = 1;

/// The achievements of a GameDay: id, title and how it is earned.
const ACHIEVEMENTS: [(&str, &str, &str); 8] = [
    (
        "first-gameday",
        "First GameDay",
        "Finish a campaign of this GameDay.",
    ),
    (
        "weakness-found",
        "Weakness found",
        "A step fails: the GameDay found something to fix.",
    ),
    (
        "clean-sweep",
        "Clean sweep",
        "Every step of a campaign passes.",
    ),
    (
        "back-in-time",
        "Back in time",
        "Every recovery of a campaign is within its target.",
    ),
    (
        "over-the-bar",
        "Over the bar",
        "A campaign scores 0.90 or more.",
    ),
    (
        "comeback",
        "Comeback",
        "A campaign scores more than the one before it.",
    ),
    (
        "personal-best",
        "Personal best",
        "A campaign beats every earlier score.",
    ),
    (
        "regular",
        "Regular",
        "Finish three campaigns of this GameDay.",
    ),
];

/// The medal of the overall score `overall`, or `None` below bronze.
#[must_use]
pub(crate) fn tier(overall: f64) -> Option<&'static str> {
    TIERS
        .iter()
        .find(|(_, from)| overall >= *from)
        .map(|(name, _)| *name)
}

/// The medals as the API sends them.
pub(crate) fn tiers_json() -> Value {
    TIERS
        .iter()
        .map(|(name, from)| json!({"tier": name, "from": from}))
        .collect()
}

/// How a step's recovery reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Recovery {
    /// The run has no journal, or did not watch for recovery.
    NotWatched,
    /// It watched and measured none.
    NotMeasured,
    /// It measured a recovery within its target.
    Within,
    /// It measured a recovery later than its target.
    Late,
    /// It watched to the end and its target did not come back.
    NotBack,
}

impl Recovery {
    const fn as_str(self) -> &'static str {
        match self {
            Self::NotWatched => "not_watched",
            Self::NotMeasured => "not_measured",
            Self::Within => "within",
            Self::Late => "late",
            Self::NotBack => "not_back",
        }
    }
}

/// One step of a campaign: a run, as the lake keeps it.
#[derive(Debug, Clone)]
pub(crate) struct Step {
    run_id: String,
    state: String,
    experiment: Option<String>,
    /// The status of the journal, `None` for a run that left none.
    status: Option<ExperimentStatus>,
    watched: bool,
    measure: Option<RecoveryMeasure>,
}

impl Step {
    fn from_row(row: &Value) -> Option<Self> {
        let run_id = row["run_id"].as_str()?.to_string();
        let status: Option<ExperimentStatus> =
            serde_json::from_value(row["status"].clone()).ok().flatten();
        let outage = row["impact_observed"].as_bool();
        let recovery_s = row["recovery_s"].as_f64();
        let rto_target_s = row["rto_target_s"].as_f64();
        let method_ran = row["method_steps"].as_i64().unwrap_or(0) > 0
            && row["failed_actions"].as_i64().unwrap_or(0) == 0;
        let watched_to_the_end = method_ran && status != Some(ExperimentStatus::Interrupted);
        let not_back =
            outage == Some(true) && row["recovered_at_ns"].is_null() && watched_to_the_end;
        let measure = (recovery_s.is_some() || not_back).then_some(RecoveryMeasure {
            recovery_s,
            rto_target_s,
        });
        let watched = status.is_some() && outage.is_some();
        Some(Self {
            run_id,
            state: row["run_state"].as_str().unwrap_or_default().to_string(),
            experiment: row["experiment"].as_str().map(str::to_string),
            status,
            watched,
            measure,
        })
    }

    fn verdict(&self) -> Option<RunVerdict> {
        self.status.as_ref().map(ExperimentStatus::verdict)
    }

    fn recovery(&self, default_target_s: f64) -> Recovery {
        match self.measure {
            Some(measure) if measure.within(default_target_s) => Recovery::Within,
            Some(RecoveryMeasure {
                recovery_s: Some(_),
                ..
            }) => Recovery::Late,
            Some(_) => Recovery::NotBack,
            None if self.watched => Recovery::NotMeasured,
            None => Recovery::NotWatched,
        }
    }
}

/// The source of a campaign of the daemon.
const DAEMON_SOURCE: &str = "daemon";

/// One campaign of a GameDay and its steps.
#[derive(Debug, Clone)]
pub(crate) struct Campaign {
    pub(crate) run_id: String,
    pub(crate) gameday_id: String,
    pub(crate) state: String,
    pub(crate) queued_at_ns: i64,
    pub(crate) ended_at_ns: Option<i64>,
    pub(crate) env: Option<String>,
    /// Where it ran: `cli` for `tumult gameday run`, else `daemon`.
    source: &'static str,
    /// The load part of the score of `tumult gameday run`, which only a
    /// campaign of the command keeps.
    load_impact: Option<f64>,
    steps: Vec<Step>,
}

impl Campaign {
    /// Whether the campaign is over: only then it has a score.
    fn finished(&self) -> bool {
        tumult_lake::run_state::TERMINAL.contains(&self.state.as_str())
    }

    /// Where the campaign stopped, or `None` when it was not aborted and
    /// every experiment of `gameday` ran. A step ran when its run left a
    /// journal, as `tumult gameday run` counts the experiments that ran.
    fn stop(&self, gameday: &GameDay) -> Option<Stop> {
        let ran = self
            .steps
            .iter()
            .filter(|step| step.status.is_some())
            .count();
        let planned = gameday.experiments.len();
        let aborted = self.state == tumult_lake::run_state::ABORTED;
        (aborted || ran < planned).then_some(Stop { ran, planned })
    }
}

/// Where a finished campaign stopped: the steps that ran and the steps of
/// its plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stop {
    ran: usize,
    planned: usize,
}

impl Stop {
    /// Why the campaign has no medal, such as `stopped after 1 of 3 steps`.
    fn reason(self) -> String {
        let steps = if self.planned == 1 { "step" } else { "steps" };
        format!("stopped after {} of {} {steps}", self.ran, self.planned)
    }
}

/// The campaigns of the rows of [`CAMPAIGN_STEPS`], in their order.
pub(crate) fn campaigns(rows: &[Value]) -> Vec<Campaign> {
    let mut out: Vec<Campaign> = Vec::new();
    for row in rows {
        let Some(id) = row["campaign_id"].as_str() else {
            continue;
        };
        if out.last().is_none_or(|last| last.run_id != id) {
            out.push(Campaign {
                run_id: id.to_string(),
                gameday_id: row["gameday_id"].as_str().unwrap_or_default().to_string(),
                state: row["campaign_state"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
                queued_at_ns: row["campaign_queued_at_ns"].as_i64().unwrap_or(0),
                ended_at_ns: row["campaign_ended_at_ns"].as_i64(),
                env: row["env"].as_str().map(str::to_string),
                source: if row["campaign_source"] == tumult_lake::CLI_SOURCE {
                    tumult_lake::CLI_SOURCE
                } else {
                    DAEMON_SOURCE
                },
                load_impact: row["load_impact_tolerance"].as_f64(),
                steps: Vec::new(),
            });
        }
        if let (Some(step), Some(campaign)) = (Step::from_row(row), out.last_mut()) {
            campaign.steps.push(step);
        }
    }
    out
}

/// The score of `campaign` of `gameday`, by the rules of
/// `tumult gameday run`. Step `n` of the campaign is experiment `n` of the
/// plan; an experiment with no run, or whose run left no journal, did not
/// run.
pub(crate) fn score(gameday: &GameDay, campaign: &Campaign) -> ResilienceScore {
    let mut signals = ComplianceSignals::default();
    for step in &campaign.steps {
        let Some(verdict) = step.verdict() else {
            continue;
        };
        signals.runs.add(verdict);
        match step.measure {
            Some(measure) => signals.recoveries.push(measure),
            None if step.watched => signals.recovery_unmeasured += 1,
            None => {}
        }
    }
    let scoring = &gameday.scoring;
    let recovery = if scoring.recovery_required {
        signals.required_recovery_compliance(scoring.mttr_target_s)
    } else {
        signals.recovery_compliance(scoring.mttr_target_s)
    };
    // A campaign of `tumult gameday run` keeps the load part of its own
    // score. Else a declared load did not run: it is not measured. With no
    // load the target had none to hold.
    let load_impact = campaign
        .load_impact
        .or_else(|| gameday.load.is_none().then_some(1.0));
    ResilienceScore::compute(
        signals.pass_rate(),
        recovery,
        load_impact,
        compliance_coverage(gameday, campaign),
    )
}

/// The share of the mapped articles that a completed step covers: 1.0 for
/// a plan that maps none.
fn compliance_coverage(gameday: &GameDay, campaign: &Campaign) -> f64 {
    let mut articles: BTreeMap<&str, bool> = BTreeMap::new();
    for (index, declared) in gameday.experiments.iter().enumerate() {
        let completed = campaign
            .steps
            .get(index)
            .is_some_and(|step| step.status == Some(ExperimentStatus::Completed));
        for article in &declared.compliance_maps {
            *articles.entry(article.as_str()).or_default() |= completed;
        }
    }
    if articles.is_empty() {
        return 1.0;
    }
    let met = articles.values().filter(|met| **met).count();
    #[allow(clippy::cast_precision_loss)]
    {
        met as f64 / articles.len() as f64
    }
}

/// What a campaign that stopped can still earn: a step that failed found
/// a weakness all the same.
const STOPPED_CAN_EARN: [&str; 1] = ["weakness-found"];

/// A finished campaign with its score, as the scoreboard ranks it.
struct Scored<'a> {
    campaign: &'a Campaign,
    score: ResilienceScore,
    /// The overall score minus the one of the last campaign before that
    /// ran whole. `None` for a campaign that stopped.
    delta: Option<f64>,
    /// The ids of the achievements this campaign earned.
    earned: Vec<&'static str>,
    /// Where the campaign stopped, `None` when it ran whole.
    stop: Option<Stop>,
}

impl Scored<'_> {
    /// The medal of the campaign: none for one that stopped, whatever its
    /// score.
    fn medal(&self) -> Option<&'static str> {
        if self.stop.is_some() {
            return None;
        }
        tier(self.score.overall)
    }

    /// Why the campaign has no medal, when it stopped.
    fn stopped(&self) -> Option<String> {
        self.stop.map(Stop::reason)
    }
}

/// The campaign of `scored` with the best score among those that ran
/// whole.
fn best_of<'s, 'a>(scored: &'s [Scored<'a>]) -> Option<&'s Scored<'a>> {
    scored
        .iter()
        .filter(|s| s.stop.is_none())
        .max_by(|a, b| a.score.overall.total_cmp(&b.score.overall))
}

/// The finished campaigns of one GameDay, oldest first, each with its
/// score, its change and the achievements it earned. Only a campaign that
/// ran whole counts as one that finished, sets the score to beat and is
/// held against the one before.
fn scored<'a>(gameday: &GameDay, campaigns: &'a [Campaign]) -> Vec<Scored<'a>> {
    let mut out: Vec<Scored<'a>> = Vec::new();
    // The campaigns that ran whole: how many, the last score and the best.
    let mut whole = 0usize;
    let mut before: Option<f64> = None;
    let mut best: Option<f64> = None;
    for campaign in campaigns.iter().filter(|c| c.finished()) {
        let score = score(gameday, campaign);
        let stop = campaign.stop(gameday);
        let verdicts: Vec<RunVerdict> = campaign.steps.iter().filter_map(Step::verdict).collect();
        let all_passed = verdicts.len() == gameday.experiments.len()
            && !verdicts.is_empty()
            && verdicts.iter().all(|v| *v == RunVerdict::Pass);
        let conditions = [
            ("first-gameday", whole == 0),
            ("weakness-found", verdicts.contains(&RunVerdict::Fail)),
            ("clean-sweep", all_passed),
            (
                "back-in-time",
                score.recovery_compliance.is_some_and(|r| r >= 1.0),
            ),
            ("over-the-bar", score.reaches_bar()),
            ("comeback", before.is_some_and(|b| score.overall > b)),
            ("personal-best", best.is_some_and(|b| score.overall > b)),
            ("regular", whole == 2),
        ];
        let earned = conditions
            .iter()
            .filter(|(id, met)| *met && (stop.is_none() || STOPPED_CAN_EARN.contains(id)))
            .map(|(id, _)| *id)
            .collect();
        let delta = before.filter(|_| stop.is_none()).map(|b| score.overall - b);
        if stop.is_none() {
            whole += 1;
            before = Some(score.overall);
            best = Some(best.map_or(score.overall, |b| b.max(score.overall)));
        }
        out.push(Scored {
            campaign,
            delta,
            score,
            earned,
            stop,
        });
    }
    out
}

/// The name of the team that owns `experiment` in `org`, or the name of
/// the unassigned bucket.
fn team_of(org: &OrgTree, experiment: Option<&str>) -> String {
    experiment
        .and_then(|name| org.owner_of_experiment(name))
        .map_or_else(
            || tumult_compliance::org::UNASSIGNED.to_string(),
            |node| org.node(node).name.clone(),
        )
}

fn score_json(score: &ResilienceScore) -> Value {
    json!({
        "overall": score.overall,
        "pass_rate": score.pass_rate,
        "recovery_compliance": score.recovery_compliance,
        "load_impact_tolerance": score.load_impact_tolerance,
        "compliance_coverage": score.compliance_coverage,
    })
}

fn steps_json(gameday: &GameDay, campaign: &Campaign, org: &OrgTree) -> Vec<Value> {
    campaign
        .steps
        .iter()
        .map(|step| {
            let verdict = match step.verdict() {
                Some(RunVerdict::Pass) => "pass",
                Some(RunVerdict::Fail) => "fail",
                Some(RunVerdict::NoEvidence) => "no_evidence",
                None => "not_run",
            };
            let measure = step.measure;
            json!({
                "run_id": step.run_id,
                "experiment": step.experiment,
                "state": step.state,
                "verdict": verdict,
                "recovery": step.recovery(gameday.scoring.mttr_target_s).as_str(),
                "recovery_s": measure.and_then(|m| m.recovery_s),
                "target_s": measure
                    .map(|m| m.rto_target_s.unwrap_or(gameday.scoring.mttr_target_s)),
                "team": team_of(org, step.experiment.as_deref()),
            })
        })
        .collect()
}

/// The scoreboard of one GameDay: its campaigns newest first, each
/// finished one with its score, its medal or where it stopped, its change
/// and the achievements it earned; the best campaign; and every
/// achievement with whether and when it was first earned.
pub(crate) fn scoreboard(gameday: &GameDay, campaigns: &[Campaign], org: &OrgTree) -> Value {
    let scored = scored(gameday, campaigns);
    let best = best_of(&scored).map(|s| s.campaign.run_id.clone());
    let mut rows: Vec<Value> = campaigns
        .iter()
        .map(|campaign| {
            let found = scored.iter().find(|s| s.campaign.run_id == campaign.run_id);
            json!({
                "run_id": campaign.run_id,
                "state": campaign.state,
                "queued_at_ns": campaign.queued_at_ns,
                "ended_at_ns": campaign.ended_at_ns,
                "env": campaign.env,
                "source": campaign.source,
                "score": found.map(|s| score_json(&s.score)),
                "tier": found.and_then(Scored::medal),
                "stopped": found.and_then(Scored::stopped),
                "to_bar": found
                    .map(|s| (ResilienceScore::SCORE_BAR - s.score.overall).max(0.0)),
                "delta": found.and_then(|s| s.delta),
                "best": best.as_deref() == Some(campaign.run_id.as_str()),
                "earned": found.map(|s| s.earned.clone()).unwrap_or_default(),
                "steps": steps_json(gameday, campaign, org),
            })
        })
        .collect();
    rows.reverse();
    let achievements: Vec<Value> = ACHIEVEMENTS
        .iter()
        .map(|(id, title, how)| {
            let earners: Vec<&Scored> = scored.iter().filter(|s| s.earned.contains(id)).collect();
            let first = earners.first();
            json!({
                "id": id,
                "title": title,
                "how": how,
                "earned": first.is_some(),
                "times": earners.len(),
                "first_run_id": first.map(|s| s.campaign.run_id.clone()),
                "first_at_ns": first.and_then(|s| s.campaign.ended_at_ns),
            })
        })
        .collect();
    json!({
        "bar": ResilienceScore::SCORE_BAR,
        "tiers": tiers_json(),
        "campaigns": rows,
        "best_run_id": best,
        "achievements": achievements,
    })
}

/// What a team earned on the board.
#[derive(Debug, Default)]
struct TeamRow {
    gamedays: std::collections::BTreeSet<String>,
    steps: u32,
    passed: u32,
    failed: u32,
    recovered_in_time: u32,
    points: u32,
}

/// The board of every GameDay: per GameDay its latest and best score, and
/// the teams ranked by the points their experiments earned in finished
/// campaigns. `gamedays` holds each registered GameDay as (id, name,
/// plan); a GameDay whose plan no longer parses is left out.
pub(crate) fn board(
    gamedays: &[(String, String, GameDay)],
    campaigns: &[Campaign],
    org: &OrgTree,
) -> Value {
    let mut teams: BTreeMap<String, TeamRow> = BTreeMap::new();
    let mut days = Vec::with_capacity(gamedays.len());
    for (id, name, gameday) in gamedays {
        let own: Vec<Campaign> = campaigns
            .iter()
            .filter(|c| c.gameday_id == *id)
            .cloned()
            .collect();
        let scored = scored(gameday, &own);
        for entry in &scored {
            for step in &entry.campaign.steps {
                let Some(verdict) = step.verdict() else {
                    continue;
                };
                if verdict == RunVerdict::NoEvidence {
                    continue;
                }
                let row = teams
                    .entry(team_of(org, step.experiment.as_deref()))
                    .or_default();
                row.gamedays.insert(id.clone());
                row.steps += 1;
                row.points += POINTS_PLAYED;
                if verdict == RunVerdict::Pass {
                    row.passed += 1;
                    // A campaign that stopped earns no pass points.
                    if entry.stop.is_none() {
                        row.points += POINTS_PASSED;
                    }
                } else {
                    row.failed += 1;
                }
                if step.recovery(gameday.scoring.mttr_target_s) == Recovery::Within {
                    row.recovered_in_time += 1;
                    row.points += POINTS_RECOVERED;
                }
            }
        }
        let summary = |entry: &Scored| {
            json!({
                "run_id": entry.campaign.run_id,
                "overall": entry.score.overall,
                "tier": entry.medal(),
                "stopped": entry.stopped(),
                "ended_at_ns": entry.campaign.ended_at_ns,
            })
        };
        let best = best_of(&scored);
        let earned: std::collections::BTreeSet<&str> = scored
            .iter()
            .flat_map(|s| s.earned.iter().copied())
            .collect();
        let plan = gameday.plan.as_ref();
        let sources: std::collections::BTreeSet<&str> = own.iter().map(|c| c.source).collect();
        days.push(json!({
            "id": id,
            "name": name,
            "starts_at": plan.and_then(|p| p.starts_at.as_deref()),
            "aim": plan.and_then(|p| p.aim.as_deref()),
            "campaigns": scored.len(),
            "sources": sources,
            "active": own.iter().any(|c| !c.finished()),
            "latest": scored.last().map(summary),
            "best": best.map(summary),
            "delta": scored.last().and_then(|s| s.delta),
            "achievements": earned.len(),
            "achievements_total": ACHIEVEMENTS.len(),
        }));
    }
    let mut ranked: Vec<(String, TeamRow)> = teams.into_iter().collect();
    ranked.sort_by(|a, b| b.1.points.cmp(&a.1.points).then_with(|| a.0.cmp(&b.0)));
    let mut rank = 0usize;
    let mut last_points = None;
    let teams: Vec<Value> = ranked
        .iter()
        .enumerate()
        .map(|(index, (team, row))| {
            if last_points != Some(row.points) {
                rank = index + 1;
                last_points = Some(row.points);
            }
            json!({
                "rank": rank,
                "team": team,
                "gamedays": row.gamedays.len(),
                "steps": row.steps,
                "passed": row.passed,
                "failed": row.failed,
                "recovered_in_time": row.recovered_in_time,
                "points": row.points,
            })
        })
        .collect();
    json!({
        "bar": ResilienceScore::SCORE_BAR,
        "tiers": tiers_json(),
        "points": {
            "played": POINTS_PLAYED,
            "passed": POINTS_PASSED,
            "recovered_in_time": POINTS_RECOVERED,
        },
        "gamedays": days,
        "teams": teams,
        "achievements": ACHIEVEMENTS
            .iter()
            .map(|(id, title, how)| json!({"id": id, "title": title, "how": how}))
            .collect::<Vec<Value>>(),
    })
}

/// The statements of the scores, for the SQL corpus.
#[cfg(test)]
pub(crate) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    tumult_test_utils::sql_statements![CAMPAIGN_STEPS, ALL_CAMPAIGN_STEPS]
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAN: &str = "
title: drill
experiments[4]:
  - path: a.toon
    compliance_maps[2]: Art. 25, Art. 11
  - path: b.toon
    compliance_maps[2]: Art. 25, Art. 11
  - path: c.toon
    compliance_maps[1]: Art. 25
  - path: d.toon
    compliance_maps[1]: Art. 25
scoring:
  pass_threshold: 0.75
  mttr_target_s: 30.0
  recovery_required: true
";

    fn plan() -> GameDay {
        toon_format::decode_default(PLAN).expect("plan")
    }

    /// A row of a step of the campaign `campaign` in the state `state`.
    fn row(campaign: &str, state: &str, queued: i64, step: Value) -> Value {
        let mut row = json!({
            "campaign_id": campaign, "gameday_id": "gd", "campaign_state": state,
            "campaign_queued_at_ns": queued, "campaign_ended_at_ns": queued + 1, "env": "dev",
        });
        row.as_object_mut()
            .unwrap()
            .extend(step.as_object().unwrap().clone());
        row
    }

    /// A step that completed and recovered in `recovery_s` seconds.
    fn recovered(run: &str, name: &str, recovery_s: f64) -> Value {
        json!({
            "run_id": run, "run_state": "passed", "experiment": name, "status": "completed",
            "impact_observed": true, "recovery_s": recovery_s, "rto_target_s": null,
            "recovered_at_ns": 5, "method_steps": 1, "failed_actions": 0,
        })
    }

    /// A step that failed: it watched to the end and its target stayed down.
    fn not_back(run: &str, name: &str) -> Value {
        json!({
            "run_id": run, "run_state": "failed", "experiment": name, "status": "failed",
            "impact_observed": true, "recovery_s": null, "rto_target_s": 60.0,
            "recovered_at_ns": null, "method_steps": 1, "failed_actions": 0,
        })
    }

    /// The campaign of the demo: three steps pass and recover in time, one
    /// fails and does not come back.
    fn demo_rows(campaign: &str, queued: i64) -> Vec<Value> {
        vec![
            row(
                campaign,
                "failed",
                queued,
                recovered("r1", "api-worker freeze", 4.0),
            ),
            row(
                campaign,
                "failed",
                queued,
                recovered("r2", "worker-process kill", 6.0),
            ),
            row(
                campaign,
                "failed",
                queued,
                not_back("r3", "message-queue loss"),
            ),
            row(
                campaign,
                "failed",
                queued,
                recovered("r4", "service partition", 2.0),
            ),
        ]
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    /// The GameDay that the planning form of Krönika writes
    /// (`web/src/lib/gameday-plan.ts`, whose test writes the same text):
    /// the daemon reads it as it was meant.
    #[test]
    fn the_gameday_of_the_planning_form_decodes() {
        let text = include_str!("../../web/src/lib/gameday-plan.fixture.toon");
        let plan: GameDay = toon_format::decode_default(text).expect("the form's GameDay");
        assert_eq!(plan.title, "Q1 drill: \"payments\", queue & cache");
        assert_eq!(
            plan.description.as_deref(),
            Some("Can checkout survive a queue outage?\nSecond line.")
        );
        assert_eq!(plan.tags, ["gameday", "payments"]);
        assert_eq!(plan.experiments.len(), 3);
        assert_eq!(
            plan.experiments[0].path,
            std::path::PathBuf::from("1-queue-loss-30-s.toon")
        );
        assert_eq!(plan.experiments[0].compliance_maps, ["Art. 25", "Art. 11"]);
        assert!(plan.experiments[1].compliance_maps.is_empty());
        assert!(close(plan.scoring.pass_threshold, 0.8));
        assert!(close(plan.scoring.mttr_target_s, 45.0));
        assert!(plan.scoring.recovery_required);
        let day = plan.plan.expect("the plan of the day");
        assert_eq!(day.check(), Ok(()));
        assert_eq!(day.starts_at.as_deref(), Some("2026-12-17T09:00:00+01:00"));
        assert_eq!(day.duration_min, Some(120));
        assert_eq!(day.location.as_deref(), Some("Room 4, and the drill call"));
        assert_eq!(day.aim.as_deref(), Some("gold"));
        assert_eq!(day.teams, ["runtime-team", "data-team"]);
        assert_eq!(day.roles.len(), 1);
        assert_eq!(day.roles[0].who, "Morgan");
        assert_eq!(day.agenda[1].title, "Debrief: \"what\" failed");
    }

    #[test]
    fn the_demo_campaign_scores_as_the_command_does() {
        let campaigns = campaigns(&demo_rows("c1", 10));
        assert_eq!(campaigns.len(), 1);
        let score = score(&plan(), &campaigns[0]);
        assert_eq!(score.pass_rate, Some(0.75));
        assert_eq!(score.recovery_compliance, Some(0.75));
        assert_eq!(score.load_impact_tolerance, Some(1.0));
        assert!(close(score.compliance_coverage, 1.0));
        assert!(close(score.overall, 0.8625), "{}", score.overall);
        assert_eq!(tier(score.overall), Some("silver"));
    }

    #[test]
    fn a_step_that_watched_and_measured_nothing_fails_a_required_recovery() {
        let mut rows = demo_rows("c1", 10);
        rows[0]["impact_observed"] = json!(false);
        rows[0]["recovery_s"] = Value::Null;
        let campaigns = campaigns(&rows);
        let score = score(&plan(), &campaigns[0]);
        assert_eq!(score.recovery_compliance, Some(0.5));

        let mut lenient = plan();
        lenient.scoring.recovery_required = false;
        let score = super::score(&lenient, &campaigns[0]);
        assert_eq!(score.recovery_compliance, Some(2.0 / 3.0));
    }

    #[test]
    fn a_step_whose_method_failed_measured_no_recovery() {
        let mut rows = demo_rows("c1", 10);
        rows[2]["failed_actions"] = json!(1);
        let step = Step::from_row(&rows[2]).unwrap();
        assert_eq!(step.measure, None);
        assert_eq!(step.recovery(30.0), Recovery::NotMeasured);
    }

    #[test]
    fn a_step_whose_method_ran_no_step_measured_no_recovery() {
        let mut rows = demo_rows("c1", 10);
        rows[2]["method_steps"] = json!(0);
        let step = Step::from_row(&rows[2]).unwrap();
        assert_eq!(step.measure, None);
        rows[2]["method_steps"] = json!(1);
        let step = Step::from_row(&rows[2]).unwrap();
        assert_eq!(step.recovery(30.0), Recovery::NotBack);
    }

    #[test]
    fn a_step_that_did_not_watch_counts_for_no_recovery() {
        let mut rows = demo_rows("c1", 10);
        rows[0]["impact_observed"] = Value::Null;
        rows[0]["recovery_s"] = Value::Null;
        let step = Step::from_row(&rows[0]).unwrap();
        assert_eq!(step.recovery(30.0), Recovery::NotWatched);
        let campaigns = campaigns(&rows);
        let score = score(&plan(), &campaigns[0]);
        assert_eq!(score.recovery_compliance, Some(2.0 / 3.0));
    }

    #[test]
    fn the_same_score_again_is_no_comeback_and_no_personal_best() {
        let mut rows = demo_rows("c1", 10);
        rows.extend(demo_rows("c2", 20));
        let board = scoreboard(&plan(), &campaigns(&rows), &OrgTree::empty());
        let again = &board["campaigns"][0];
        assert!(close(again["delta"].as_f64().unwrap(), 0.0));
        assert_eq!(again["earned"], json!(["weakness-found"]));
    }

    #[test]
    fn a_step_with_no_journal_is_not_run_and_its_articles_stay_unmet() {
        let rows = vec![
            row("c1", "failed", 10, recovered("r1", "a", 4.0)),
            row(
                "c1",
                "failed",
                10,
                json!({"run_id": "r2", "run_state": "rejected", "experiment": "b", "status": null}),
            ),
        ];
        let campaigns = campaigns(&rows);
        let mut plan = plan();
        plan.experiments.truncate(2);
        plan.experiments[1].compliance_maps = vec!["Art. 24".into()];
        let score = score(&plan, &campaigns[0]);
        assert_eq!(score.pass_rate, Some(1.0));
        // Art. 25 and Art. 11 by the first step, Art. 24 by none.
        assert!(close(score.compliance_coverage, 2.0 / 3.0));
    }

    #[test]
    fn a_campaign_with_no_step_yet_has_no_step() {
        let rows = vec![row("c1", "queued", 10, json!({"run_id": null}))];
        let campaigns = campaigns(&rows);
        assert_eq!(campaigns.len(), 1);
        assert!(campaigns[0].steps.is_empty());
        assert!(!campaigns[0].finished());
    }

    #[test]
    fn the_scoreboard_gives_medal_change_best_and_achievements() {
        let mut rows = demo_rows("c1", 10);
        // The second campaign passes every step.
        rows.extend([
            row(
                "c2",
                "passed",
                20,
                recovered("s1", "api-worker freeze", 4.0),
            ),
            row(
                "c2",
                "passed",
                20,
                recovered("s2", "worker-process kill", 6.0),
            ),
            row(
                "c2",
                "passed",
                20,
                recovered("s3", "message-queue loss", 9.0),
            ),
            row(
                "c2",
                "passed",
                20,
                recovered("s4", "service partition", 2.0),
            ),
        ]);
        // A third one is still running.
        rows.push(row("c3", "running", 30, json!({"run_id": null})));
        let board = scoreboard(&plan(), &campaigns(&rows), &OrgTree::empty());

        let newest = &board["campaigns"][0];
        assert_eq!(newest["run_id"], "c3");
        assert_eq!(newest["score"], Value::Null);
        assert_eq!(newest["tier"], Value::Null);

        let second = &board["campaigns"][1];
        assert!(close(second["score"]["overall"].as_f64().unwrap(), 1.0));
        assert_eq!(second["tier"], "gold");
        assert!(close(second["delta"].as_f64().unwrap(), 0.1375));
        assert_eq!(second["best"], true);
        assert_eq!(
            second["earned"],
            json!([
                "clean-sweep",
                "back-in-time",
                "over-the-bar",
                "comeback",
                "personal-best"
            ])
        );

        let first = &board["campaigns"][2];
        assert_eq!(first["tier"], "silver");
        assert!(close(first["to_bar"].as_f64().unwrap(), 0.0375));
        assert_eq!(first["delta"], Value::Null);
        assert_eq!(first["earned"], json!(["first-gameday", "weakness-found"]));
        assert_eq!(first["steps"][2]["recovery"], "not_back");
        assert_eq!(first["steps"][2]["target_s"], 60.0);
        assert_eq!(first["steps"][0]["recovery"], "within");

        assert_eq!(board["best_run_id"], "c2");
        let regular = &board["achievements"][7];
        assert_eq!(regular["id"], "regular");
        assert_eq!(regular["earned"], false);
        assert_eq!(board["achievements"][0]["first_run_id"], "c1");
    }

    /// A plan of three steps that maps no article and declares no load.
    const THREE: &str = "
title: three
experiments[3]:
  - path: a.toon
  - path: b.toon
  - path: c.toon
scoring:
  mttr_target_s: 30.0
  recovery_required: true
";

    fn three() -> GameDay {
        toon_format::decode_default(THREE).expect("plan")
    }

    /// The plan of three steps with a shared load, which the daemon does
    /// not run.
    fn three_under_load() -> GameDay {
        let text = format!("{THREE}load:\n  tool: k6\n  script: load.js\n");
        toon_format::decode_default(&text).expect("plan")
    }

    /// A step whose run left no journal, such as one that was rejected.
    fn no_journal(run: &str, name: &str) -> Value {
        json!({"run_id": run, "run_state": "rejected", "experiment": name, "status": null})
    }

    /// One case of the score rules: the plan, the state the campaign ended
    /// in, its steps, and what the scoreboard says of it.
    struct Case {
        name: &'static str,
        plan: GameDay,
        state: &'static str,
        steps: Vec<Value>,
        overall: f64,
        load: Option<f64>,
        tier: Option<&'static str>,
        stopped: Option<&'static str>,
    }

    #[test]
    fn the_score_rules_give_a_medal_only_to_a_campaign_that_ran_whole() {
        let q2: GameDay = toon_format::decode_default(include_str!(
            "../../gamedays/q2-postgres-resilience.gameday.toon"
        ))
        .expect("the GameDay of the repo");
        let cases = [
            Case {
                name: "every step passed in time",
                plan: three(),
                state: "passed",
                steps: vec![
                    recovered("r1", "a", 4.0),
                    recovered("r2", "b", 6.0),
                    recovered("r3", "c", 2.0),
                ],
                overall: 1.0,
                load: Some(1.0),
                tier: Some("gold"),
                stopped: None,
            },
            Case {
                name: "two steps left no journal",
                plan: three(),
                state: "deviated",
                steps: vec![
                    recovered("r1", "a", 4.0),
                    no_journal("r2", "b"),
                    no_journal("r3", "c"),
                ],
                overall: 1.0,
                load: Some(1.0),
                tier: None,
                stopped: Some("stopped after 1 of 3 steps"),
            },
            Case {
                name: "aborted after two steps",
                plan: three(),
                state: "aborted",
                steps: vec![recovered("r1", "a", 4.0), recovered("r2", "b", 6.0)],
                overall: 1.0,
                load: Some(1.0),
                tier: None,
                stopped: Some("stopped after 2 of 3 steps"),
            },
            Case {
                name: "aborted while its last step ran",
                plan: three(),
                state: "aborted",
                steps: vec![
                    recovered("r1", "a", 4.0),
                    recovered("r2", "b", 6.0),
                    recovered("r3", "c", 2.0),
                ],
                overall: 1.0,
                load: Some(1.0),
                tier: None,
                stopped: Some("stopped after 3 of 3 steps"),
            },
            Case {
                name: "a declared load the daemon did not run",
                plan: three_under_load(),
                state: "passed",
                steps: vec![
                    recovered("r1", "a", 4.0),
                    recovered("r2", "b", 6.0),
                    recovered("r3", "c", 2.0),
                ],
                overall: 1.0,
                load: None,
                tier: Some("gold"),
                stopped: None,
            },
            Case {
                // (0.30 x 2/3 + 0.25 x 2/3 + 0.20) / 0.75
                name: "a declared load and a step that failed",
                plan: three_under_load(),
                state: "failed",
                steps: vec![
                    recovered("r1", "a", 4.0),
                    not_back("r2", "b"),
                    recovered("r3", "c", 2.0),
                ],
                overall: (0.55 * 2.0 / 3.0 + 0.20) / 0.75,
                load: None,
                tier: Some("silver"),
                stopped: None,
            },
            Case {
                // No load: the four weights, 0.30 x 2/3 + 0.25 x 2/3 + 0.25 + 0.20.
                name: "no load and a step that failed",
                plan: three(),
                state: "failed",
                steps: vec![
                    recovered("r1", "a", 4.0),
                    not_back("r2", "b"),
                    recovered("r3", "c", 2.0),
                ],
                overall: 0.55 * 2.0 / 3.0 + 0.45,
                load: Some(1.0),
                tier: Some("silver"),
                stopped: None,
            },
            Case {
                name: "the Q2 GameDay of the repo, every step in time",
                plan: q2.clone(),
                state: "passed",
                steps: vec![
                    recovered("r1", "pg-connection-kill", 4.0),
                    recovered("r2", "pg-container-pause", 6.0),
                    recovered("r3", "pg-cpu-stress", 2.0),
                    recovered("r4", "pg-mem-stress", 3.0),
                ],
                overall: 1.0,
                load: None,
                tier: Some("gold"),
                stopped: None,
            },
            Case {
                name: "the Q2 GameDay of the repo, stopped after its first step",
                plan: q2,
                state: "aborted",
                steps: vec![recovered("r1", "pg-connection-kill", 4.0)],
                // Art. 25 is met and Art. 11 is not: (0.30 + 0.25 + 0.20 x 0.5) / 0.75.
                overall: 0.65 / 0.75,
                load: None,
                tier: None,
                stopped: Some("stopped after 1 of 4 steps"),
            },
        ];
        for case in cases {
            let rows: Vec<Value> = case
                .steps
                .into_iter()
                .map(|step| row("c1", case.state, 10, step))
                .collect();
            let board = scoreboard(&case.plan, &campaigns(&rows), &OrgTree::empty());
            let campaign = &board["campaigns"][0];
            let name = case.name;
            assert!(
                close(campaign["score"]["overall"].as_f64().unwrap(), case.overall),
                "{name}: {campaign}"
            );
            assert_eq!(
                campaign["score"]["load_impact_tolerance"].as_f64(),
                case.load,
                "{name}: {campaign}"
            );
            assert_eq!(campaign["tier"].as_str(), case.tier, "{name}: {campaign}");
            assert_eq!(
                campaign["stopped"].as_str(),
                case.stopped,
                "{name}: {campaign}"
            );
        }
    }

    #[test]
    fn a_plan_of_one_step_says_step() {
        let mut plan = three();
        plan.experiments.truncate(1);
        let rows = vec![row("c1", "aborted", 10, json!({"run_id": null}))];
        let board = scoreboard(&plan, &campaigns(&rows), &OrgTree::empty());
        assert_eq!(
            board["campaigns"][0]["stopped"],
            "stopped after 0 of 1 step"
        );
    }

    #[test]
    fn a_stopped_campaign_earns_only_a_weakness_and_is_never_the_one_to_beat() {
        let mut rows = Vec::new();
        // c1 stopped after its first step, which failed.
        rows.push(row(
            "c1",
            "aborted",
            10,
            not_back("a1", "api-worker freeze"),
        ));
        // c2 ran whole: the first campaign that counts.
        rows.extend(demo_rows("c2", 20));
        // c3 was aborted after every step passed in time.
        rows.extend([
            row(
                "c3",
                "aborted",
                30,
                recovered("b1", "api-worker freeze", 4.0),
            ),
            row(
                "c3",
                "aborted",
                30,
                recovered("b2", "worker-process kill", 6.0),
            ),
            row(
                "c3",
                "aborted",
                30,
                recovered("b3", "message-queue loss", 9.0),
            ),
            row(
                "c3",
                "aborted",
                30,
                recovered("b4", "service partition", 2.0),
            ),
        ]);
        // c4 ran whole again, with the score of c2.
        rows.extend(demo_rows("c4", 40));
        let board = scoreboard(&plan(), &campaigns(&rows), &OrgTree::empty());
        let campaign = |id: &str| {
            board["campaigns"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["run_id"] == id)
                .unwrap()
                .clone()
        };

        let c1 = campaign("c1");
        assert_eq!(c1["tier"], Value::Null);
        assert_eq!(c1["stopped"], "stopped after 1 of 4 steps");
        assert_eq!(c1["earned"], json!(["weakness-found"]));

        let c2 = campaign("c2");
        assert_eq!(c2["tier"], "silver");
        assert_eq!(c2["stopped"], Value::Null);
        assert_eq!(c2["delta"], Value::Null);
        assert_eq!(c2["earned"], json!(["first-gameday", "weakness-found"]));

        let c3 = campaign("c3");
        assert!(close(c3["score"]["overall"].as_f64().unwrap(), 1.0));
        assert_eq!(c3["tier"], Value::Null);
        assert_eq!(c3["stopped"], "stopped after 4 of 4 steps");
        assert_eq!(c3["delta"], Value::Null);
        assert_eq!(c3["best"], false);
        assert_eq!(c3["earned"], json!([]));

        // c4 is held against c2, not against the stopped c3.
        let c4 = campaign("c4");
        assert!(close(c4["delta"].as_f64().unwrap(), 0.0), "{c4}");
        assert_eq!(c4["earned"], json!(["weakness-found"]));
        assert_eq!(c4["best"], true);
        assert_eq!(board["best_run_id"], "c4");

        let achievement = |id: &str| {
            board["achievements"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["id"] == id)
                .unwrap()
                .clone()
        };
        assert_eq!(achievement("first-gameday")["first_run_id"], "c2");
        assert_eq!(achievement("over-the-bar")["earned"], false);
        assert_eq!(achievement("regular")["earned"], false);
    }

    #[test]
    fn a_third_campaign_that_ran_whole_is_regular_after_a_stopped_one() {
        let mut rows = demo_rows("c1", 10);
        rows.push(row("c2", "aborted", 20, json!({"run_id": null})));
        rows.extend(demo_rows("c3", 30));
        rows.extend(demo_rows("c4", 40));
        let board = scoreboard(&plan(), &campaigns(&rows), &OrgTree::empty());
        let regular = &board["achievements"][7];
        assert_eq!(regular["id"], "regular");
        assert_eq!(regular["first_run_id"], "c4");
    }

    #[test]
    fn a_step_of_a_stopped_campaign_scores_no_pass_points() {
        let rows = vec![
            row("c1", "aborted", 10, recovered("r1", "a", 4.0)),
            row("c1", "aborted", 10, not_back("r2", "b")),
        ];
        let board = board(
            &[("gd".into(), "drill".into(), plan())],
            &campaigns(&rows),
            &OrgTree::empty(),
        );

        let day = &board["gamedays"][0];
        assert_eq!(day["latest"]["tier"], Value::Null);
        assert_eq!(day["latest"]["stopped"], "stopped after 2 of 4 steps");
        assert_eq!(day["best"], Value::Null);
        assert_eq!(day["delta"], Value::Null);
        // A verdict each (1 + 1) and a recovery in time (1); no pass points.
        let team = &board["teams"][0];
        assert_eq!(team["steps"], 2);
        assert_eq!(team["passed"], 1);
        assert_eq!(team["failed"], 1);
        assert_eq!(team["recovered_in_time"], 1);
        assert_eq!(team["points"], 3);
    }

    #[test]
    fn the_board_ranks_teams_by_the_points_of_their_steps() {
        let org = OrgTree::from_yaml(
            "nodes:\n  - {name: platform, kind: domain}\n  - {name: runtime-team, kind: team, parent: platform}\n  - {name: data-team, kind: team, parent: platform}\nassignments:\n  - team: runtime-team\n    targets: [\"api-worker*\", \"worker-process*\"]\n  - team: data-team\n    targets: [\"message-queue*\"]\n",
        )
        .expect("org");
        let campaigns = campaigns(&demo_rows("c1", 10));
        let board = board(&[("gd".into(), "drill".into(), plan())], &campaigns, &org);

        let day = &board["gamedays"][0];
        assert_eq!(day["campaigns"], 1);
        assert_eq!(day["latest"]["tier"], "silver");
        assert_eq!(day["achievements"], 2);
        assert_eq!(
            board["achievements"].as_array().map(Vec::len),
            Some(ACHIEVEMENTS.len())
        );
        assert_eq!(board["achievements"][2]["title"], "Clean sweep");

        let teams = board["teams"].as_array().unwrap();
        // runtime-team: two steps passed and recovered in time: 2 x (1+2+1).
        assert_eq!(teams[0]["team"], "runtime-team");
        assert_eq!(teams[0]["points"], 8);
        assert_eq!(teams[0]["rank"], 1);
        // The unassigned step passed and recovered: 4 points.
        assert_eq!(teams[1]["team"], tumult_compliance::org::UNASSIGNED);
        assert_eq!(teams[1]["points"], 4);
        // data-team played one step, which failed: 1 point.
        assert_eq!(teams[2]["team"], "data-team");
        assert_eq!(teams[2]["points"], 1);
        assert_eq!(teams[2]["failed"], 1);
    }

    /// The demo campaign `campaign`, as `tumult gameday run` stores it:
    /// from the command line, with the load impact `load` it measured.
    fn cli_rows(campaign: &str, queued: i64, load: Value) -> Vec<Value> {
        let mut rows = demo_rows(campaign, queued);
        for row in &mut rows {
            row["campaign_source"] = json!("cli");
            row["load_impact_tolerance"] = load.clone();
        }
        rows
    }

    #[test]
    fn a_campaign_of_the_command_line_scores_the_load_it_measured() {
        let loaded: GameDay =
            toon_format::decode_default(&format!("{PLAN}load:\n  tool: k6\n  script: load.js\n"))
                .expect("a plan with a load");
        let cli = campaigns(&cli_rows("c1", 10, json!(0.8)));
        assert_eq!(score(&loaded, &cli[0]).load_impact_tolerance, Some(0.8));
        // The command scores a declared load that left no result 0.
        let failed = campaigns(&cli_rows("c1", 10, json!(0.0)));
        assert_eq!(score(&loaded, &failed[0]).load_impact_tolerance, Some(0.0));
        // The daemon runs no load: a declared load is not measured.
        let daemon = campaigns(&demo_rows("c1", 10));
        assert_eq!(score(&loaded, &daemon[0]).load_impact_tolerance, None);
        let unmeasured = campaigns(&cli_rows("c1", 10, Value::Null));
        assert_eq!(score(&loaded, &unmeasured[0]).load_impact_tolerance, None);
    }

    #[test]
    fn each_campaign_says_where_it_ran() {
        let mut rows = demo_rows("c1", 10);
        rows.extend(cli_rows("c2", 20, Value::Null));
        let all = campaigns(&rows);
        let board = scoreboard(&plan(), &all, &OrgTree::empty());
        assert_eq!(board["campaigns"][0]["source"], "cli");
        assert_eq!(board["campaigns"][1]["source"], "daemon");

        let days = super::board(
            &[("gd".into(), "drill".into(), plan())],
            &all,
            &OrgTree::empty(),
        );
        assert_eq!(days["gamedays"][0]["sources"], json!(["cli", "daemon"]));
        let only_cli = campaigns(&cli_rows("c2", 20, Value::Null));
        let days = super::board(
            &[("gd".into(), "drill".into(), plan())],
            &only_cli,
            &OrgTree::empty(),
        );
        assert_eq!(days["gamedays"][0]["sources"], json!(["cli"]));
    }
}

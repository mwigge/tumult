//! How each service was seen: from outside, by what it says about itself
//! (told), and from inside, in the last 30 days.
//!
//! This is the one place for that answer. [`Seen`] gives it for the table on
//! the page Resilience (`GET /api/coverage/layers?env=`), for
//! `tumult_coverage`, and for any other reader that names a service, tested
//! or not. The page of a run takes its gaps from here too.
//!
//! **Checked**: a check of a test read it, as the run kept it
//! (`experiments.looks`). **Recorded**: the lake has signals of the service.
//! Most empty places are normal, so there are two gaps only, see [`Rule`].
//! A run that did not keep where it looked from, or a check that does not
//! say it, is never a gap, until the same test ran again and says it. A gap
//! changes no score.

use std::collections::BTreeMap;

use axum::extract::{Query, State};
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tumult_core::types::Layer;
use tumult_lake::bind::{Binds, Bound};
use tumult_lake::{scope, Reader, RunVerdict};

use super::looks;
use super::risks::{envs_for, ScopeQuery};
use crate::auth::Principal;
use crate::error::ApiError;
use crate::sql_util::{bound_rows, now_ns, read_then_build};
use crate::ApiState;

/// How many days back a check or a signal counts.
pub const DAYS: i64 = 30;

const WINDOW_NS: i64 = DAYS * 86_400 * 1_000_000_000;

/// The places one can look from, in the order of every table.
const PLACES: [Layer; 3] = [Layer::Black, Layer::Grey, Layer::White];

/// What is known of one place of a service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaceState {
    /// A check read it.
    Checked,
    /// The lake has signals, and no check read them.
    Recorded,
    /// The last check that read it is older than [`DAYS`].
    Stale,
    /// Nothing is there, and one of the two rules asks for it.
    Gap,
    /// A check does not say where it looks from.
    NotSaid,
    /// A run did not keep where it looked from.
    NotRecorded,
    /// Nothing is there, and that is fine.
    None,
}

impl PlaceState {
    /// The word a person reads.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Checked => "checked",
            Self::Recorded => "recorded",
            Self::Stale => "stale",
            Self::Gap => "gap",
            Self::NotSaid => "not said",
            Self::NotRecorded => "not recorded",
            Self::None => "none",
        }
    }
}

/// One place of a service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Place {
    pub layer: Layer,
    pub state: PlaceState,
    /// When the last run started whose check read it.
    pub checked_ns: Option<i64>,
    /// When the last signal came, of the last [`DAYS`] days.
    pub recorded_ns: Option<i64>,
}

/// When a missing layer is a gap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rule {
    /// The service was tested, it is known where every check looked from,
    /// and none looked from outside.
    NeverFromOutside,
    /// A test of the service failed, and there is nothing told and nothing
    /// from inside, neither checked nor recorded.
    NothingSaysWhy,
}

/// A gap, and what to do about it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Gap {
    pub rule: Rule,
    pub text: String,
    pub what_to_do: &'static str,
    /// The page that shows how.
    pub guide: &'static str,
}

impl Gap {
    fn of(rule: Rule, target: &str, environment: Option<&str>) -> Self {
        let place = environment.map_or_else(String::new, |env| format!(" in {env}"));
        match rule {
            Rule::NeverFromOutside => Self {
                rule,
                text: format!(
                    "In the last {DAYS} days, no test of {target}{place} used it as a user does."
                ),
                what_to_do: "Add a check of a page or a request.",
                guide: "https://tumult.rs/guides/add-an-outside-check.html",
            },
            Rule::NothingSaysWhy => Self {
                rule,
                text: format!(
                    "A test of {target} failed in the last {DAYS} days, and Tumult has no \
                     metrics, logs or traces of \"{target}\"{place}."
                ),
                what_to_do: "Send telemetry under that name, or add a check of its status.",
                guide: "https://tumult.rs/guides/read-the-evidence.html#when-nothing-says-why",
            },
        }
    }
}

impl Gap {
    /// The same gap of several services, in one sentence. The environment
    /// stands once when they share it, else behind each name.
    fn of_several(rule: Rule, services: &[&Service]) -> Self {
        let count = services.len();
        let first = services[0].environment.as_deref();
        let shared = services.iter().all(|s| s.environment.as_deref() == first);
        let place = first
            .filter(|_| shared)
            .map_or_else(String::new, |env| format!(" in {env}"));
        let names: Vec<String> = services
            .iter()
            .map(|service| {
                if shared {
                    return service.target.clone();
                }
                let environment = service.environment.as_deref();
                let environment = environment.unwrap_or("no environment");
                format!("{} ({environment})", service.target)
            })
            .collect();
        let names = names.join(", ");
        let one = Self::of(rule, "", None);
        match rule {
            Rule::NeverFromOutside => Self {
                text: format!(
                    "In the last {DAYS} days, no test used these {count} services{place} as a \
                     user does: {names}."
                ),
                ..one
            },
            Rule::NothingSaysWhy => Self {
                text: format!(
                    "Tests of these {count} services{place} failed in the last {DAYS} days, and \
                     Tumult has no metrics, logs or traces of them: {names}."
                ),
                what_to_do: "Send telemetry under these names, or add a check of their status.",
                ..one
            },
        }
    }
}

/// Each kind of gap of `services` once, for a person to read: with the names
/// of its services when there are several.
#[must_use]
pub fn gaps_together(services: &[Service]) -> Vec<Gap> {
    let of = |rule: Rule| {
        let with: Vec<&Service> = services
            .iter()
            .filter(|service| service.gaps.iter().any(|gap| gap.rule == rule))
            .collect();
        match with[..] {
            [] => None,
            [one] => Some(Gap::of(rule, &one.target, one.environment.as_deref())),
            _ => Some(Gap::of_several(rule, &with)),
        }
    };
    [Rule::NeverFromOutside, Rule::NothingSaysWhy]
        .into_iter()
        .filter_map(of)
        .collect()
}

/// How one service was seen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Service {
    pub target: String,
    pub environment: Option<String>,
    /// Outside, told and inside, in this order.
    pub places: [Place; 3],
    pub gaps: Vec<Gap>,
}

/// What the runs of a target kept.
#[derive(Debug, Clone, Default)]
struct Tested {
    /// The last check from each of [`PLACES`], however old.
    checked_ns: [Option<i64>; 3],
    /// Of the runs in the window: whether one passed or failed, and whether
    /// one failed.
    ended: bool,
    failed: bool,
    /// What is not known of the latest run of each test in the window.
    not_said: bool,
    not_recorded: bool,
}

/// The last signal of a name in an environment, from one of [`PLACES`].
struct Signal {
    environment: Option<String>,
    layer: Layer,
    last_ns: i64,
}

/// How the services of a lake were seen in the [`DAYS`] days before a moment.
pub struct Seen {
    from_ns: i64,
    tested: BTreeMap<(String, Option<String>), Tested>,
    signals: BTreeMap<String, Vec<Signal>>,
}

impl Seen {
    /// Read it from the lake, as of `as_of_ns`, in the environments `envs`:
    /// every one when it is empty. Else what names no environment is left
    /// out, as on every page.
    ///
    /// # Errors
    ///
    /// Returns the error of the lake when a query fails.
    pub fn read(reader: &Reader, as_of_ns: i64, envs: &[String]) -> Result<Self, String> {
        let asked = Asked {
            as_of_ns,
            envs,
            only: None,
        };
        Ok(Self {
            from_ns: asked.since_ns(),
            tested: tested(reader, &asked)?,
            signals: signals(reader, &asked)?,
        })
    }

    /// Each service that a run named as its target, those with most gaps
    /// first, then by name. A manual exercise has no check, so it is no run
    /// here.
    #[must_use]
    pub fn targets(&self) -> Vec<Service> {
        let mut targets: Vec<Service> = self
            .tested
            .keys()
            .map(|(target, environment)| self.of(target, environment.as_deref()))
            .collect();
        targets.sort_by_key(|service| std::cmp::Reverse(service.gaps.len()));
        targets
    }

    /// How the service `target` was seen in `environment`. With no
    /// environment, a signal counts whatever environment it names. A service
    /// that no run tested has no check and no gap.
    #[must_use]
    pub fn of(&self, target: &str, environment: Option<&str>) -> Service {
        let key = (target.to_string(), environment.map(str::to_string));
        let tested = self.tested.get(&key).cloned().unwrap_or_default();
        let recorded = PLACES.map(|layer| self.last_signal(target, environment, layer));
        let checked = tested
            .checked_ns
            .map(|at| at.is_some_and(|ns| ns >= self.from_ns));
        let seen = |at: usize| checked[at] || recorded[at].is_some();
        let known = !tested.not_said && !tested.not_recorded;
        let never_from_outside = known && tested.ended && !checked[0];
        let nothing_says_why = known && tested.failed && !seen(1) && !seen(2);
        let state = |at: usize| {
            if checked[at] {
                PlaceState::Checked
            } else if recorded[at].is_some() {
                PlaceState::Recorded
            } else if (at == 0 && never_from_outside) || (at == 1 && nothing_says_why) {
                PlaceState::Gap
            } else if tested.checked_ns[at].is_some() {
                PlaceState::Stale
            } else if tested.not_said {
                PlaceState::NotSaid
            } else if tested.not_recorded {
                PlaceState::NotRecorded
            } else {
                PlaceState::None
            }
        };
        let gaps = [
            (never_from_outside, Rule::NeverFromOutside),
            (nothing_says_why, Rule::NothingSaysWhy),
        ];
        Service {
            target: target.to_string(),
            environment: environment.map(str::to_string),
            places: [0, 1, 2].map(|at| Place {
                layer: PLACES[at],
                state: state(at),
                checked_ns: tested.checked_ns[at],
                recorded_ns: recorded[at],
            }),
            gaps: gaps
                .into_iter()
                .filter(|(holds, _)| *holds)
                .map(|(_, rule)| Gap::of(rule, target, environment))
                .collect(),
        }
    }

    /// How the service `target` was seen where a run tested it, for a reader
    /// that knows no environment: a run that named none comes first, then the
    /// first environment by name. A service that no run tested is asked for
    /// whatever its environment.
    #[must_use]
    pub fn anywhere(&self, target: &str) -> Service {
        let environment = self
            .tested
            .keys()
            .find(|(tested, _)| tested == target)
            .and_then(|(_, environment)| environment.as_deref());
        self.of(target, environment)
    }

    fn last_signal(&self, name: &str, environment: Option<&str>, layer: Layer) -> Option<i64> {
        let of_the_environment = |signal: &&Signal| {
            let named = signal.environment.as_deref();
            environment.is_none() || named.is_none() || named == environment
        };
        self.signals
            .get(name)?
            .iter()
            .filter(|signal| signal.layer == layer)
            .filter(of_the_environment)
            .map(|signal| signal.last_ns)
            .max()
    }
}

/// What to read.
struct Asked<'a> {
    as_of_ns: i64,
    envs: &'a [String],
    /// Only this service; every one when `None`.
    only: Option<&'a str>,
}

impl Asked<'_> {
    fn since_ns(&self) -> i64 {
        self.as_of_ns - WINDOW_NS
    }
}

/// One row for each target of a run: the last check from each place, of all
/// time, and what the runs of the window say. A load test looks from outside.
///
/// What is not known comes from the latest run of each test alone: to run the
/// test again is what answers it. Two runs are of the same test when they have
/// the same name, target and environment, as for the scores. An aborted or
/// interrupted run may have ended before its checks, so it is the latest only
/// when no run of the window passed or failed.
fn tested_sql(asked: &Asked<'_>) -> Bound {
    let from_ns = asked.since_ns();
    let status = tumult_lake::run_outcome_sql("s", "l");
    let mut binds = Binds::new();
    let scope = scope::and(scope::in_list(
        "s.target_environment",
        asked.envs,
        &mut binds,
    ));
    let only = scope::and(
        asked
            .only
            .map(|name| format!("s.target_system = {}", binds.text(name))),
    );
    let last = |layer: &str| format!("max(ts_ns) FILTER (WHERE list_contains(layers, '{layer}'))");
    let sql = format!(
        "SELECT target, environment, \
         greatest({}, max(ts_ns) FILTER (WHERE under_load)) AS black_ns, \
         {} AS grey_ns, {} AS white_ns, \
         bool_or(recent AND proves) AS ended, \
         bool_or(recent AND verdict = '{fail}') AS failed, \
         bool_or(latest AND len(layers) < checks) AS not_said, \
         bool_or(latest AND checks IS NULL) AS not_recorded \
         FROM (SELECT *, verdict IN ('{pass}', '{fail}') AS proves, \
         recent AND row_number() OVER (PARTITION BY target, environment, test \
         ORDER BY recent DESC, proves DESC, ts_ns DESC, experiment_id DESC) = 1 AS latest \
         FROM (SELECT s.target_system AS target, s.target_environment AS environment, \
         s.experiment_name AS test, s.experiment_id, s.ts_ns, \
         s.ts_ns >= {from_ns} AS recent, {} AS verdict, \
         json_extract_string(e.looks, '$[*].layer') AS layers, \
         json_array_length(e.looks) AS checks, \
         s.experiment_id IN (SELECT experiment_id FROM load_results) AS under_load \
         FROM run_roots AS s {} \
         LEFT JOIN experiments AS e ON s.experiment_id = e.experiment_id \
         WHERE s.target_system <> '' AND s.ts_ns <= {}{scope}{only})) \
         GROUP BY target, environment",
        last("black"),
        last("grey"),
        last("white"),
        tumult_lake::run_verdict_sql(&status),
        tumult_lake::run_completion_join_sql("s", "l", Some(from_ns)),
        asked.as_of_ns,
        pass = RunVerdict::Pass.as_str(),
        fail = RunVerdict::Fail.as_str(),
    );
    Bound { sql, binds }
}

fn text(row: &Value, key: &str) -> Option<String> {
    row[key].as_str().map(str::to_string)
}

fn tested(
    reader: &Reader,
    asked: &Asked<'_>,
) -> Result<BTreeMap<(String, Option<String>), Tested>, String> {
    let rows = bound_rows(reader, &tested_sql(asked))?;
    let holds = |row: &Value, key: &str| row[key].as_bool().unwrap_or(false);
    Ok(rows
        .iter()
        .filter_map(|row| {
            let of = Tested {
                checked_ns: ["black_ns", "grey_ns", "white_ns"].map(|key| row[key].as_i64()),
                ended: holds(row, "ended"),
                failed: holds(row, "failed"),
                not_said: holds(row, "not_said"),
                not_recorded: holds(row, "not_recorded"),
            };
            Some(((text(row, "target")?, text(row, "environment")), of))
        })
        .collect())
}

/// The last signal of each name, environment and layer in the window. A
/// signal has the name of its service and may name a system too.
fn signals_sql(asked: &Asked<'_>) -> Bound {
    let mut binds = Binds::new();
    let only = asked.only.map(|name| binds.text(name));
    let tables = looks::tables(&mut binds);
    let each: Vec<String> = tables
        .iter()
        .map(|rows| {
            let environment = rows.environment(&mut binds);
            let names: Vec<&str> = std::iter::once(&rows.service)
                .chain(&rows.system)
                .map(String::as_str)
                .collect();
            let layer = if rows.layer == Layer::White {
                "white"
            } else {
                "grey"
            };
            format!(
                "SELECT [{}] AS services, {environment} AS environment, '{layer}' AS layer, \
                 max(ts_ns) AS last_ns FROM {} \
                 WHERE ts_ns BETWEEN {} AND {} AND {}{}{} GROUP BY ALL",
                names.join(", "),
                rows.table,
                asked.since_ns(),
                asked.as_of_ns,
                rows.of_others,
                scope::and(only.as_ref().map(|name| rows.is_of(name))),
                scope::and(scope::in_list(&environment, asked.envs, &mut binds)),
            )
        })
        .collect();
    Bound {
        sql: each.join(" UNION ALL "),
        binds,
    }
}

fn signals(reader: &Reader, asked: &Asked<'_>) -> Result<BTreeMap<String, Vec<Signal>>, String> {
    let mut found: BTreeMap<String, Vec<Signal>> = BTreeMap::new();
    for row in bound_rows(reader, &signals_sql(asked))? {
        let layer = if row["layer"] == "white" {
            Layer::White
        } else {
            Layer::Grey
        };
        let Some(last_ns) = row["last_ns"].as_i64() else {
            continue;
        };
        let names = row["services"].as_array().into_iter().flatten();
        for name in names.filter_map(Value::as_str) {
            found.entry(name.to_string()).or_default().push(Signal {
                environment: text(&row, "environment"),
                layer,
                last_ns,
            });
        }
    }
    Ok(found)
}

/// The gaps to show on the page of the run `info`: those of its target, as
/// the table has them today, so both say the same. A run older than the
/// table has none, and only a run that failed asks why. The signals are read
/// only then, for they are the slow part.
pub(super) fn gaps_of_run(
    reader: &Reader,
    info: &Value,
    scopes: &[String],
) -> Result<Vec<Gap>, String> {
    let (Some(target), Some(started_ns)) =
        (info["target_system"].as_str(), info["started_ns"].as_i64())
    else {
        return Ok(Vec::new());
    };
    let asked = Asked {
        as_of_ns: now_ns(),
        envs: scopes,
        only: Some(target),
    };
    if started_ns < asked.since_ns() {
        return Ok(Vec::new());
    }
    let failed =
        info["status"].as_str().and_then(tumult_lake::run_verdict) == Some(RunVerdict::Fail);
    let seen = Seen {
        from_ns: asked.since_ns(),
        tested: tested(reader, &asked)?,
        signals: if failed {
            signals(reader, &asked)?
        } else {
            BTreeMap::new()
        },
    };
    let mut gaps = seen.of(target, info["target_environment"].as_str()).gaps;
    gaps.retain(|gap| failed || gap.rule != Rule::NothingSaysWhy);
    Ok(gaps)
}

/// The coverage by layer, as the API and `tumult_coverage` give it.
#[derive(Debug, Serialize)]
pub struct Coverage {
    pub as_of_ns: i64,
    pub days: i64,
    pub targets: Vec<Service>,
}

impl Coverage {
    #[must_use]
    pub fn of(seen: &Seen, as_of_ns: i64) -> Self {
        Self {
            as_of_ns,
            days: DAYS,
            targets: seen.targets(),
        }
    }
}

pub(crate) async fn coverage(
    State(state): State<ApiState>,
    Extension(principal): Extension<Principal>,
    Query(q): Query<ScopeQuery>,
) -> Result<Json<Coverage>, ApiError> {
    let envs = envs_for(&principal, q.env)?;
    let as_of_ns = now_ns();
    let read = move |reader: &Reader| Seen::read(reader, as_of_ns, &envs);
    let build = move |seen: Seen| Ok(Coverage::of(&seen, as_of_ns));
    read_then_build(&state.db_path, read, build).await.map(Json)
}

/// The statements of how a service was seen, for the SQL corpus.
#[cfg(test)]
pub(super) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    let prod = ["prod".to_string()];
    let every = Asked {
        as_of_ns: 1_774_900_000_000_000_000,
        envs: &[],
        only: None,
    };
    let one = Asked {
        envs: &prod,
        only: Some("orders"),
        ..every
    };
    tumult_test_utils::sql_statements![
        tested_sql(&every),
        tested_sql(&one),
        signals_sql(&every),
        signals_sql(&one),
    ]
}

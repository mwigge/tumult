//! What the CI gate and the risk list read of the DORA score of one legal
//! entity: the functions behind a target, the open re-tests after a
//! change, and whether a new version of a service would ask for one.
//!
//! A re-test is open when nothing answered it yet ([`change::open`]). Each
//! row read after a change, each function it binds and each environment
//! has at most one open re-test: the one asked first. The risk list shows
//! it as the finding `retest_after_change`, and the gate can warn or fail
//! on it. A function whose versions nothing tells has no open re-test: its
//! rows are unknown, and [`unknown_retests`] says why.

use std::collections::BTreeSet;

use tumult_core::compliance::{applicable, Requirement, Selector};

use super::change::{self, Retest};
use super::coverage::Ctx;
use super::model::{Evidence, Function, Inputs, Outcome};
use crate::org::glob_match;

/// One open re-test: a row read after a change, a function the row binds,
/// and the re-test of one environment that no test answered yet.
#[derive(Debug, Clone)]
pub struct OpenRetest<'a> {
    pub function: &'a Function,
    pub requirement: &'static Requirement,
    /// The test kinds that answer the re-test.
    pub kinds: &'static [&'static str],
    pub retest: Retest<'a>,
}

/// What a new version of a service would ask for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preview {
    /// Whether the change from the version before is substantive under
    /// the house rule.
    pub substantive: bool,
    /// The rows that would ask for a re-test, by id.
    pub rows: Vec<&'static str>,
}

/// A row of the entity read after a change, the kinds of test that answer
/// it and a function it binds.
type Binding<'a> = (&'static Requirement, &'static [&'static str], &'a Function);

/// Every row read after a change that applies to the entity, with each
/// function it binds, in the order of the registry, then of the
/// functions.
fn bindings(inputs: &Inputs) -> Vec<Binding<'_>> {
    let mut out = Vec::new();
    for req in applicable(&inputs.entity) {
        let Selector::AfterChange { kinds } = req.selector else {
            continue;
        };
        for function in &inputs.functions {
            if req.binds(function.tier.is_critical_or_important()) {
                out.push((req, kinds, function));
            }
        }
    }
    out
}

/// Every open re-test of the entity as of the time of the inputs: for
/// each row read after a change, each function it binds and each
/// environment, the one [`change::open`] picks.
#[must_use]
pub fn open_retests<'a>(ctx: &Ctx<'a>) -> Vec<OpenRetest<'a>> {
    let inputs: &'a Inputs = ctx.inputs;
    let as_of_ns = inputs.as_of_ns;
    let mut out = Vec::new();
    for (requirement, kinds, function) in bindings(inputs) {
        if inputs.changes.unknown(&function.id, as_of_ns).is_some() {
            continue;
        }
        let retests = ctx.retests(requirement, &function.id, kinds, as_of_ns);
        let environments: BTreeSet<Option<&str>> = retests.iter().map(|r| r.environment).collect();
        for environment in environments {
            let of_one: Vec<Retest<'a>> = retests
                .iter()
                .filter(|r| r.environment == environment)
                .cloned()
                .collect();
            if let Some(retest) = change::open(&of_one) {
                out.push(OpenRetest {
                    function,
                    requirement,
                    kinds,
                    retest: retest.clone(),
                });
            }
        }
    }
    out
}

/// The functions bound by a row read after a change whose re-test cannot
/// be worked out, each once, with the reason.
#[must_use]
pub fn unknown_retests(inputs: &Inputs) -> Vec<(&Function, &'static str)> {
    let mut out: Vec<(&Function, &'static str)> = Vec::new();
    for (_, _, function) in bindings(inputs) {
        if out.iter().any(|(held, _)| held.id == function.id) {
            continue;
        }
        if let Some(reason) = inputs.changes.unknown(&function.id, inputs.as_of_ns) {
            out.push((function, reason));
        }
    }
    out
}

/// The open re-test, of those in `open`, that a DR test of `target` in
/// `environment` answers: of a row that a `dr` test counts for, of a
/// function behind the target ([`functions_of`]), and asked in that
/// environment or in none. Of several, the one due first. `None` when no
/// change asks for a DR test of the target.
#[must_use]
pub fn dr_retest<'r, 'a>(
    open: &'r [OpenRetest<'a>],
    inputs: &Inputs,
    target: &str,
    environment: Option<&str>,
) -> Option<&'r OpenRetest<'a>> {
    let behind: Vec<&str> = functions_of(inputs, target)
        .into_iter()
        .map(|i| inputs.functions[i].id.as_str())
        .collect();
    open.iter()
        .filter(|o| o.kinds.contains(&"dr"))
        .filter(|o| behind.contains(&o.function.id.as_str()))
        .filter(|o| o.retest.environment.is_none() || o.retest.environment == environment)
        .min_by_key(|o| o.retest.due_at_ns)
}

/// Whether a piece of evidence is about `target`: a run against it, or a
/// record of it.
fn about(evidence: &Evidence, target: &str) -> bool {
    evidence.system.as_deref() == Some(target) || evidence.services.iter().any(|s| s == target)
}

/// The functions behind a target, as indexes into the functions of the
/// inputs: the one whose id is the name of the target, those of a service
/// of that name or whose glob matches it, and those the runs against the
/// target and the changes of it are bound to.
#[must_use]
pub fn functions_of(inputs: &Inputs, target: &str) -> Vec<usize> {
    let by_service = inputs
        .services
        .iter()
        .filter(|s| glob_match(&s.name, target))
        .flat_map(|s| &s.functions);
    let by_evidence = inputs
        .evidence
        .iter()
        .filter(|e| about(e, target))
        .flat_map(|e| &e.functions);
    let by_change = inputs
        .changes
        .list
        .iter()
        .filter(|c| c.service == target)
        .flat_map(|c| &c.functions);
    let bound: BTreeSet<&str> = by_service
        .chain(by_evidence)
        .chain(by_change)
        .map(String::as_str)
        .collect();
    inputs
        .functions
        .iter()
        .enumerate()
        .filter(|(_, f)| f.id == target || bound.contains(f.id.as_str()))
        .map(|(index, _)| index)
        .collect()
}

/// Whether a passing test of `kinds` of `function` recorded `version` of
/// `service`, as of the time of the inputs.
fn tested(ctx: &Ctx<'_>, function: &str, service: &str, version: &str, kinds: &[&str]) -> bool {
    ctx.evidence_for(function, ctx.inputs.as_of_ns).any(|e| {
        e.outcome == Outcome::Passed
            && e.version.as_deref() == Some(version)
            && e.services.iter().any(|s| s == service)
            && e.kind
                .as_deref()
                .is_some_and(|k| kinds.is_empty() || kinds.contains(&k))
    })
}

/// Whether `version` of `service` would ask for a re-test of the
/// functions `functions` (indexes into the functions of the inputs),
/// after `previous`, the version it runs now. The house rule judges the
/// change; with no version before it known it is substantive. A row asks
/// unless a passing test of its kinds already recorded the version for
/// each function it binds among them.
#[must_use]
pub fn preview(
    ctx: &Ctx<'_>,
    functions: &[usize],
    service: &str,
    version: &str,
    previous: Option<&str>,
) -> Preview {
    let part = ctx.params.retest.version_part;
    let substantive = previous.is_none_or(|p| change::substantive(p, version, part));
    let mut rows: Vec<&'static str> = Vec::new();
    if !substantive {
        return Preview { substantive, rows };
    }
    let behind: Vec<&str> = functions
        .iter()
        .filter_map(|i| ctx.inputs.functions.get(*i))
        .map(|f| f.id.as_str())
        .collect();
    for (req, kinds, function) in bindings(ctx.inputs) {
        if rows.contains(&req.id) || !behind.contains(&function.id.as_str()) {
            continue;
        }
        if !tested(ctx, &function.id, service, version, kinds) {
            rows.push(req.id);
        }
    }
    Preview { substantive, rows }
}

#[cfg(test)]
mod tests {
    use tumult_core::compliance::EntityProfile;

    use super::super::change::{self, Change, ChangeOrigin, RetestState};
    use super::super::model::{parse_day, Evidence, Outcome, Service, Tier, DAY_NS};
    use super::super::params::HouseParams;
    use super::*;

    const CHANGE_ROW: &str = "dora.art11.6.a.change";
    const STRESS_ROW: &str = "rts1774.art17.2";

    /// Noon of a day.
    fn ns(day: &str) -> i64 {
        parse_day(day).unwrap() * DAY_NS + DAY_NS / 2
    }

    /// A critical, an important and an other function, each supported by
    /// payments-api, whose versions the telemetry tells, as of
    /// 2026-11-13.
    fn inputs(entity: EntityProfile) -> Inputs {
        let mut inputs = Inputs::empty(ns("2026-11-13"), entity);
        inputs.functions = vec![
            Function::new("cif-0042", Tier::Critical),
            Function::new("cif-0017", Tier::Important),
            Function::new("cif-0090", Tier::Other),
        ];
        inputs.changes.versioned = ["cif-0042", "cif-0017", "cif-0090"]
            .map(String::from)
            .into();
        inputs
    }

    /// payments-api went from 1.4.2 to `version` in `env` on `day`, as
    /// the telemetry showed it, with all three functions behind it.
    fn bump(env: &str, version: &str, day: &str) -> Change {
        Change {
            id: format!("payments-api@{env}:{version}"),
            service: "payments-api".into(),
            environment: Some(env.into()),
            version: version.into(),
            previous: Some("1.4.2".into()),
            at_ns: ns(day),
            origin: ChangeOrigin::Observed,
            substantive: None,
            reference: None,
            last_seen_ns: Some(ns(day) + DAY_NS),
            functions: ["cif-0042", "cif-0017", "cif-0090"]
                .map(String::from)
                .into(),
        }
    }

    /// A passed `kind` run against payments-api in `env` on `day` that
    /// recorded `version`. The register binds it to the critical and the
    /// important function.
    fn run_on(id: &str, kind: &str, env: &str, version: &str, day: &str) -> Evidence {
        Evidence {
            env: Some(env.into()),
            functions: vec!["cif-0042".into(), "cif-0017".into()],
            services: vec!["payments-api".into()],
            version: Some(version.into()),
            ..Evidence::run(id, "cif-0042", kind, ns(day))
        }
    }

    /// (function, row, environment, state) of each open re-test.
    fn summary<'o>(
        open: &'o [OpenRetest<'_>],
    ) -> Vec<(&'o str, &'o str, Option<&'o str>, RetestState)> {
        open.iter()
            .map(|o| {
                (
                    o.function.id.as_str(),
                    o.requirement.id,
                    o.retest.environment,
                    o.retest.state,
                )
            })
            .collect()
    }

    #[test]
    fn a_minor_bump_opens_a_retest_for_each_critical_or_important_function_and_environment() {
        let params = HouseParams::default();
        let mut inputs = inputs(EntityProfile::full());
        inputs.changes.list = vec![
            bump("prod", "1.5.0", "2026-11-01"),
            bump("staging", "1.5.0", "2026-10-01"),
        ];
        let ctx = Ctx::new(&inputs, &params);

        let open = open_retests(&ctx);

        assert_eq!(
            summary(&open),
            [
                ("cif-0042", CHANGE_ROW, Some("prod"), RetestState::Asked),
                (
                    "cif-0042",
                    CHANGE_ROW,
                    Some("staging"),
                    RetestState::Overdue
                ),
                ("cif-0017", CHANGE_ROW, Some("prod"), RetestState::Asked),
                (
                    "cif-0017",
                    CHANGE_ROW,
                    Some("staging"),
                    RetestState::Overdue
                ),
            ],
            "the other function is never asked"
        );
        assert_eq!(open[0].kinds, ["dr", "chaos"]);
        assert_eq!(open[0].retest.cause().version, "1.5.0");
        assert_eq!(open[0].retest.due_at_ns, ns("2026-12-01"));
    }

    #[test]
    fn a_passing_run_on_the_new_version_answers_the_retest_and_a_patch_asks_nothing() {
        let params = HouseParams::default();
        let mut inputs = inputs(EntityProfile::full());
        inputs.changes.list = vec![
            bump("prod", "1.4.3", "2026-10-01"),
            bump("prod", "1.5.0", "2026-11-01"),
        ];
        let open = open_retests(&Ctx::new(&inputs, &params));
        assert_eq!(
            summary(&open),
            [
                ("cif-0042", CHANGE_ROW, Some("prod"), RetestState::Asked),
                ("cif-0017", CHANGE_ROW, Some("prod"), RetestState::Asked),
            ]
        );
        assert_eq!(
            open[0].retest.changes.len(),
            1,
            "the patch is no part of it"
        );

        inputs.evidence = vec![run_on("run-1", "dr", "staging", "1.5.0", "2026-11-02")];

        assert!(open_retests(&Ctx::new(&inputs, &params)).is_empty());
    }

    #[test]
    fn the_stress_row_of_a_central_counterparty_opens_its_own_retest() {
        let params = HouseParams::default();
        let ccp = EntityProfile::parse("full", &["ccp".to_string()]).unwrap();
        let mut inputs = inputs(ccp);
        inputs.changes.list = vec![bump("prod", "1.5.0", "2026-11-01")];
        inputs.evidence = vec![run_on("run-dr", "dr", "prod", "1.5.0", "2026-11-02")];
        let ctx = Ctx::new(&inputs, &params);

        let open = open_retests(&ctx);

        assert_eq!(
            summary(&open),
            [
                ("cif-0042", STRESS_ROW, Some("prod"), RetestState::Asked),
                ("cif-0017", STRESS_ROW, Some("prod"), RetestState::Asked),
            ],
            "a dr run answers the change row, not the stress row"
        );
        assert_eq!(open[0].kinds, ["performance", "chaos"]);
    }

    #[test]
    fn the_simplified_framework_and_a_function_with_no_versions_open_no_retest() {
        let params = HouseParams::default();
        let mut simplified = inputs(EntityProfile::parse("simplified", &[]).unwrap());
        simplified.changes.list = vec![bump("prod", "1.5.0", "2026-11-01")];
        assert!(open_retests(&Ctx::new(&simplified, &params)).is_empty());
        assert!(unknown_retests(&simplified).is_empty());

        let mut silent = inputs(EntityProfile::full());
        silent.changes.list = vec![bump("prod", "1.5.0", "2026-11-01")];
        silent.changes.versioned.remove("cif-0017");
        silent.changes.list[0].origin = ChangeOrigin::Declared;
        silent.changes.list[0].functions = vec!["cif-0042".into()];
        let open = open_retests(&Ctx::new(&silent, &params));
        assert_eq!(
            summary(&open),
            [("cif-0042", CHANGE_ROW, Some("prod"), RetestState::Asked)]
        );
        let unknown: Vec<(&str, &str)> = unknown_retests(&silent)
            .iter()
            .map(|(f, reason)| (f.id.as_str(), *reason))
            .collect();
        assert_eq!(unknown, [("cif-0017", change::NO_VERSION)]);

        silent.changes.backfill_running = true;
        assert!(open_retests(&Ctx::new(&silent, &params)).is_empty());
        let unknown: Vec<&str> = unknown_retests(&silent)
            .iter()
            .map(|(f, _)| f.id.as_str())
            .collect();
        assert_eq!(unknown, ["cif-0042", "cif-0017"], "each function once");
    }

    #[test]
    fn the_functions_behind_a_target_come_from_its_id_its_services_its_runs_and_its_changes() {
        let mut inputs = inputs(EntityProfile::full());
        inputs
            .functions
            .push(Function::new("ledger", Tier::Important));
        inputs.services = vec![
            Service::observed("payments-api", 2, &["cif-0042"], ns("2026-11-12")),
            Service::silent("pay-*", &["cif-0017"]),
        ];
        inputs.evidence = vec![
            Evidence {
                system: Some("batch".into()),
                services: vec!["batch".into(), "batch-1".into()],
                ..Evidence::run("run-1", "cif-0090", "chaos", ns("2026-11-02"))
            },
            Evidence {
                system: Some("vault".into()),
                ..Evidence::manual("rec-1", &["cif-0017"], "tabletop", ns("2026-11-03"))
            },
        ];
        inputs.changes.list = vec![Change {
            service: "fx".into(),
            ..bump("prod", "1.5.0", "2026-11-01")
        }];

        assert_eq!(functions_of(&inputs, "payments-api"), [0]);
        assert_eq!(functions_of(&inputs, "pay-gw"), [1]);
        assert_eq!(functions_of(&inputs, "batch"), [2]);
        assert_eq!(
            functions_of(&inputs, "batch-1"),
            [2],
            "the target name of a run"
        );
        assert_eq!(
            functions_of(&inputs, "vault"),
            [1],
            "the system of a manual record"
        );
        assert_eq!(functions_of(&inputs, "ledger"), [3]);
        assert_eq!(functions_of(&inputs, "fx"), [0, 1, 2]);
        assert!(functions_of(&inputs, "nobody").is_empty());
    }

    /// A passed dr run against payments-db in prod on 2026-10-15, before
    /// every change, bound to the critical and the important function.
    fn db_run() -> Evidence {
        Evidence {
            system: Some("payments-db".into()),
            env: Some("prod".into()),
            functions: vec!["cif-0042".into(), "cif-0017".into()],
            ..Evidence::run("run-db", "cif-0042", "dr", ns("2026-10-15"))
        }
    }

    /// (function, row, environment) of the re-test a DR test of `target`
    /// in `environment` answers.
    fn dr_of<'o>(
        open: &'o [OpenRetest<'_>],
        inputs: &Inputs,
        target: &str,
        environment: Option<&str>,
    ) -> Option<(&'o str, &'o str, Option<&'o str>)> {
        dr_retest(open, inputs, target, environment).map(|o| {
            (
                o.function.id.as_str(),
                o.requirement.id,
                o.retest.environment,
            )
        })
    }

    #[test]
    fn a_dr_target_takes_the_open_retest_of_a_function_behind_it_in_its_environment() {
        let params = HouseParams::default();
        let ccp = EntityProfile::parse("full", &["ccp".to_string()]).unwrap();
        let mut inputs = inputs(ccp);
        inputs.evidence = vec![db_run()];
        inputs.changes.list = vec![
            bump("prod", "1.5.0", "2026-11-01"),
            bump("staging", "1.5.0", "2026-10-01"),
        ];
        let open = open_retests(&Ctx::new(&inputs, &params));

        assert_eq!(
            dr_of(&open, &inputs, "payments-db", Some("prod")),
            Some(("cif-0042", CHANGE_ROW, Some("prod"))),
            "the first function its run binds"
        );
        assert_eq!(
            dr_of(&open, &inputs, "payments-db", Some("staging")),
            Some(("cif-0042", CHANGE_ROW, Some("staging")))
        );
        assert_eq!(dr_of(&open, &inputs, "payments-db", Some("dev")), None);
        assert_eq!(
            dr_of(&open, &inputs, "payments-db", None),
            None,
            "a test that names no environment answers no change in prod"
        );
        assert_eq!(dr_of(&open, &inputs, "ledger", Some("prod")), None);

        inputs
            .evidence
            .push(run_on("run-dr", "dr", "prod", "1.5.0", "2026-11-02"));
        let open = open_retests(&Ctx::new(&inputs, &params));
        assert!(
            !open.is_empty()
                && summary(&open)
                    .iter()
                    .all(|(_, row, _, _)| *row == STRESS_ROW),
            "only the stress row is open"
        );

        assert_eq!(
            dr_of(&open, &inputs, "payments-db", Some("prod")),
            None,
            "the stress row asks for a performance or a chaos test"
        );
    }

    #[test]
    fn a_dr_target_takes_the_retest_due_first_and_one_that_names_no_environment() {
        let params = HouseParams::default();
        let mut inputs = inputs(EntityProfile::full());
        inputs.evidence = vec![db_run()];
        inputs.changes.list = vec![
            Change {
                functions: vec!["cif-0042".into()],
                ..bump("prod", "1.5.0", "2026-11-05")
            },
            Change {
                functions: vec!["cif-0017".into()],
                ..bump("prod", "1.6.0", "2026-11-01")
            },
        ];
        let open = open_retests(&Ctx::new(&inputs, &params));

        assert_eq!(
            dr_of(&open, &inputs, "payments-db", Some("prod")),
            Some(("cif-0017", CHANGE_ROW, Some("prod"))),
            "due on 2026-12-01, before the re-test of cif-0042"
        );

        inputs.changes.list = vec![Change {
            environment: None,
            origin: ChangeOrigin::Declared,
            functions: vec!["cif-0042".into()],
            ..bump("prod", "1.5.0", "2026-11-05")
        }];
        let open = open_retests(&Ctx::new(&inputs, &params));

        assert_eq!(
            dr_of(&open, &inputs, "payments-db", Some("dev")),
            Some(("cif-0042", CHANGE_ROW, None))
        );
    }

    #[test]
    fn a_preview_asks_for_a_minor_bump_unless_a_passing_run_tested_the_version() {
        let params = HouseParams::default();
        let mut inputs = inputs(EntityProfile::full());
        inputs.evidence = vec![
            run_on("run-staging", "dr", "staging", "1.6.0", "2026-11-02"),
            Evidence {
                outcome: Outcome::Failed,
                ..run_on("run-failed", "chaos", "staging", "1.7.0", "2026-11-02")
            },
            run_on("run-load", "performance", "staging", "1.7.0", "2026-11-02"),
        ];
        let ctx = Ctx::new(&inputs, &params);
        let all = [0, 1, 2];

        let asks = |version: &str, previous: Option<&str>, functions: &[usize]| {
            let p = preview(&ctx, functions, "payments-api", version, previous);
            (p.substantive, p.rows)
        };
        assert_eq!(asks("1.5.0", Some("1.4.2"), &all), (true, vec![CHANGE_ROW]));
        assert_eq!(asks("1.4.3", Some("1.4.2"), &all), (false, vec![]));
        assert_eq!(asks("1.5.0", None, &all), (true, vec![CHANGE_ROW]));
        assert_eq!(
            asks("1.6.0", Some("1.5.0"), &all),
            (true, vec![]),
            "a passing dr run recorded 1.6.0"
        );
        assert_eq!(
            asks("1.7.0", Some("1.6.0"), &all),
            (true, vec![CHANGE_ROW]),
            "a failed run and a run of another kind test nothing"
        );
        assert_eq!(asks("1.6.0", Some("1.5.0"), &[1]), (true, vec![]));
        assert_eq!(asks("1.5.0", Some("1.4.2"), &[2]), (true, vec![]));
    }
}

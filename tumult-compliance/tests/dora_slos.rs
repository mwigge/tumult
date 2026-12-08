//! The SLO rows and pillar S of the DORA score on a real lake: the SLOs a
//! team saved and the days the daemon counted for them, read back by the
//! loader the way `GET /api/dora` and `GET /api/maturity` read them.
//!
//! Each test writes a register of two functions of one full-framework
//! entity to a lake in a temp dir, saves SLOs and their days, and scores
//! the lake on 2026-06-30 at noon UTC. The SLOs aim at 99 % of good events
//! over 28 days, so the window holds the 27 whole days before that noon.

use tumult_compliance::dora::coverage::{CellState, Ctx, Matrix};
use tumult_compliance::dora::loader::{self, Loaded, Request, FEED_NO_SLO_DAYS};
use tumult_compliance::dora::maturity::{self, Excluded, Maturity, Pillar, Scope};
use tumult_compliance::dora::model::{Slo, SloFeed};
use tumult_compliance::dora::params::HouseParams;
use tumult_compliance::dora::register;
use tumult_core::compliance::requirement;
use tumult_core::slo::{EventCounts, SloDefinition};
use tumult_lake::{SloDay, SloDayKey, SloStatus, Store};

const S: i64 = 1_000_000_000;
const DAY: i64 = 86_400 * S;
/// 2026-06-30 12:00 UTC, the time the lake is scored at.
const AS_OF: i64 = 1_782_820_800 * S;
/// 2026-06-30, the day of [`AS_OF`], as days since the Unix epoch.
const TODAY: i64 = AS_OF / DAY;

/// The two rows that read the SLO feed.
const SLO_ROWS: [&str; 2] = ["dora.art10.2", "dora.art17.3.a"];

const ORG: &str = "
nodes:
  - {name: firm, kind: domain}
legal_entities:
  - {lei: 529900T8BM49AURSDO55, name: Firm One, profile: full, feeds: [slo]}
functions:
  - {id: cif-0001, name: Payments, tier: critical, org_unit: firm, services: [payments-api, shared-api]}
  - {id: cif-0002, name: Reporting, tier: important, org_unit: firm, services: [reporting-api, shared-api]}
  - {id: cif-0003, name: Archive, tier: other, org_unit: firm, services: [archive-api]}
";

/// How an SLO is written for a test.
struct Spec<'a> {
    id: &'a str,
    service: &'a str,
    function: Option<&'a str>,
    environment: Option<&'a str>,
    alert: bool,
}

impl<'a> Spec<'a> {
    /// An SLO of `service` with a page alert, naming no function.
    fn of(id: &'a str, service: &'a str) -> Self {
        Self {
            id,
            service,
            function: None,
            environment: None,
            alert: true,
        }
    }

    fn definition(&self) -> SloDefinition {
        let function = self
            .function
            .map(|f| format!("function: {f}\n"))
            .unwrap_or_default();
        let environment = self
            .environment
            .map(|e| format!("environment: {e}\n"))
            .unwrap_or_default();
        let alerting = if self.alert {
            "alerting:\n  - {name: page, long: 1h, short: 5m, burn_rate: 14.4}\n"
        } else {
            ""
        };
        let yaml = format!(
            "id: {id}\nname: {id}\nservice: {service}\n{function}{environment}\
             sli:\n  kind: availability\n  source: spans\n  good:\n    http_status_below: 500\n\
             objective:\n  target: 0.99\n  window_days: 28\n{alerting}",
            id = self.id,
            service = self.service,
        );
        SloDefinition::from_yaml(&yaml).unwrap_or_else(|e| panic!("{e}:\n{yaml}"))
    }
}

/// A lake in a temp dir that holds the register of [`ORG`].
struct Lake {
    _dir: tempfile::TempDir,
    store: Store,
}

impl Lake {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("a temp dir");
        let store = Store::open(&dir.path().join("lake.duckdb")).expect("a store");
        let declared = register::parse(ORG).expect("a valid org file");
        store
            .writer()
            .expect("a writer")
            .sync_ict_register(&declared.ict, AS_OF - 500 * DAY)
            .expect("the register is stored");
        Self { _dir: dir, store }
    }

    /// Save `spec` with `status` at `at_ns`, and return the version.
    fn save(&self, spec: &Spec<'_>, status: SloStatus, at_ns: i64) -> i64 {
        self.store
            .writer()
            .expect("a writer")
            .save_slo(&spec.definition(), status, "ops", at_ns)
            .expect("the SLO is kept")
    }

    /// Keep `good` of `valid` events on each day `from` to `to` days
    /// before today, both in, for the version `version` of `spec`.
    fn days(&self, spec: &Spec<'_>, version: i64, (from, to): (i64, i64), good: u64, valid: u64) {
        let key = SloDayKey {
            slo_id: spec.id.to_string(),
            version,
            environment: spec.environment.map(str::to_string),
        };
        let counts = EventCounts::new(good, valid).expect("good at most valid");
        let days: Vec<SloDay> = (from..=to)
            .map(|back| SloDay {
                day: TODAY - back,
                counts,
            })
            .collect();
        self.store
            .writer()
            .expect("a writer")
            .store_slo_days(&key, &days, AS_OF - DAY)
            .expect("the days are kept");
    }

    /// Save `spec` as active a year ago, with `good` of 1000 events on
    /// each of the 30 days before today.
    fn active(&self, spec: &Spec<'_>, good: u64) {
        let version = self.save(spec, SloStatus::Active, AS_OF - 365 * DAY);
        self.days(spec, version, (1, 30), good, 1000);
    }

    fn loaded_for(&self, envs: &[String], as_of_ns: i64) -> Loaded {
        let reader = self.store.read_only().expect("a reader");
        let request = Request {
            envs,
            lei: None,
            profile: None,
            as_of_ns,
            workloads: &[],
            proof_days: false,
        };
        loader::load(&reader, request, &HouseParams::default()).expect("the lake loads")
    }

    fn loaded(&self) -> Loaded {
        self.loaded_for(&[], AS_OF)
    }
}

/// The SLOs the loader read, or a panic when the feed is not connected.
fn slos(loaded: &Loaded) -> &[Slo] {
    let SloFeed::Connected { slos, .. } = &loaded.inputs.slos else {
        panic!("the SLO feed is not connected");
    };
    slos
}

fn history_days(loaded: &Loaded) -> u32 {
    let SloFeed::Connected { history_days, .. } = &loaded.inputs.slos else {
        panic!("the SLO feed is not connected");
    };
    *history_days
}

/// `(id, function, alerting, met)` of each SLO the loader read.
fn read(loaded: &Loaded) -> Vec<(&str, Option<&str>, bool, Option<bool>)> {
    slos(loaded)
        .iter()
        .map(|s| (s.id.as_str(), s.function.as_deref(), s.alerting, s.met))
        .collect()
}

/// The state the loader gives the SLO feed.
fn slo_feed(loaded: &Loaded) -> (bool, bool, Option<&'static str>) {
    let feed = loaded
        .feeds
        .iter()
        .find(|f| f.name == "slo")
        .expect("an SLO feed");
    (feed.declared, feed.connected, feed.reason)
}

/// What the row `id` shows for the function `function`: state, value and
/// reason.
fn cell(loaded: &Loaded, id: &str, function: &str) -> (CellState, f64, Option<String>) {
    let params = HouseParams::default();
    let row = requirement(id).unwrap_or_else(|| panic!("no row {id}"));
    let function = loaded
        .inputs
        .function(function)
        .unwrap_or_else(|| panic!("no function {function}"));
    let cell = Ctx::new(&loaded.inputs, &params).evaluate(row, function, loaded.inputs.as_of_ns);
    (cell.state, cell.v, cell.reason)
}

/// Both SLO rows show the same for `function`.
fn slo_rows(loaded: &Loaded, function: &str) -> (CellState, f64, Option<String>) {
    let [first, second] = SLO_ROWS.map(|id| cell(loaded, id, function));
    assert_eq!(first, second, "both SLO rows read the feed the same way");
    first
}

fn assessed(loaded: &Loaded, scope: Scope) -> Maturity {
    let params = HouseParams::default();
    let matrix = Matrix::build(&loaded.inputs, &params);
    maturity::assess(&matrix, scope)
}

fn pillar_s(loaded: &Loaded, scope: Scope) -> Pillar {
    assessed(loaded, scope).pillars.slo
}

fn function_scope(loaded: &Loaded, id: &str) -> Scope {
    let index = loaded
        .inputs
        .functions
        .iter()
        .position(|f| f.id == id)
        .unwrap_or_else(|| panic!("no function {id}"));
    Scope::Function(index)
}

/// The value of S to one decimal, or a panic when it has none.
fn value_of(pillar: &Pillar) -> String {
    let value = pillar
        .value()
        .unwrap_or_else(|| panic!("S has no value: {pillar:?}"));
    format!("{value:.1}")
}

#[test]
fn with_no_active_slo_counted_in_the_lake_the_slo_rows_and_pillar_s_are_unknown() {
    let lake = Lake::new();
    let empty = lake.loaded();
    assert_eq!(empty.inputs.slos, SloFeed::NotConnected);
    assert_eq!(slo_feed(&empty), (true, false, Some(FEED_NO_SLO_DAYS)));
    assert_eq!(
        slo_rows(&empty, "cif-0001"),
        (
            CellState::Unknown,
            0.0,
            Some("SLO registry not connected".into())
        )
    );
    assert_eq!(
        pillar_s(&empty, Scope::Entity),
        Pillar::Unknown("SLO registry not connected".into())
    );

    // A draft with counted days, and an active SLO the daemon has not
    // counted yet, do not connect the feed.
    let draft = Spec::of("payments-draft", "payments-api");
    let version = lake.save(&draft, SloStatus::Draft, AS_OF - 40 * DAY);
    lake.days(&draft, version, (1, 30), 1000, 1000);
    lake.save(
        &Spec::of("reporting-new", "reporting-api"),
        SloStatus::Active,
        AS_OF - DAY,
    );
    let uncounted = lake.loaded();
    assert_eq!(uncounted.inputs.slos, SloFeed::NotConnected);
    assert_eq!(slo_feed(&uncounted), (true, false, Some(FEED_NO_SLO_DAYS)));
}

#[test]
fn an_active_slo_with_only_empty_days_connects_the_feed_with_no_events() {
    let lake = Lake::new();
    let quiet = Spec::of("payments-availability", "payments-api");
    // The daemon keeps a day with no event as none of none.
    let version = lake.save(&quiet, SloStatus::Active, AS_OF - 365 * DAY);
    lake.days(&quiet, version, (1, 30), 0, 0);
    let loaded = lake.loaded();
    assert_eq!(slo_feed(&loaded), (true, true, None));
    assert_eq!(
        read(&loaded),
        [("payments-availability", Some("cif-0001"), true, None)]
    );
    assert_eq!(history_days(&loaded), 0, "an empty day is no history");
    assert_eq!(
        slo_rows(&loaded, "cif-0001"),
        (CellState::NoEvents, 0.0, None)
    );
    assert_eq!(
        pillar_s(&loaded, Scope::Entity),
        Pillar::Excluded(Excluded::NoEvents)
    );
}

#[test]
fn a_met_objective_earns_s_and_a_missed_one_none_while_both_alerts_count_for_the_rows() {
    let lake = Lake::new();
    // 995 of 1000 good: 99.5 %, half of the budget left.
    lake.active(&Spec::of("payments-availability", "payments-api"), 995);
    // 980 of 1000 good: 98 %, below the target.
    lake.active(&Spec::of("reporting-availability", "reporting-api"), 980);
    let loaded = lake.loaded();
    assert_eq!(slo_feed(&loaded), (true, true, None));
    assert_eq!(
        read(&loaded),
        [
            ("payments-availability", Some("cif-0001"), true, Some(true)),
            (
                "reporting-availability",
                Some("cif-0002"),
                true,
                Some(false)
            ),
        ]
    );
    let remaining: Vec<f64> = slos(&loaded)
        .iter()
        .map(|s| (s.remaining.expect("a budget") * 100.0).round() / 100.0)
        .collect();
    assert_eq!(remaining, [0.5, 0.0]);
    assert_eq!(history_days(&loaded), 30);

    // Each function has an active SLO with an alert and counted events.
    for function in ["cif-0001", "cif-0002"] {
        assert_eq!(
            slo_rows(&loaded, function),
            (CellState::Scored, 1.0, None),
            "{function}"
        );
    }
    // S weighs each SLO by its criticality (major, 2) and the tier of its
    // function (critical 3, important 2): 100 x 6 / (6 + 4).
    assert_eq!(value_of(&pillar_s(&loaded, Scope::Entity)), "60.0");
    let payments = function_scope(&loaded, "cif-0001");
    let reporting = function_scope(&loaded, "cif-0002");
    assert_eq!(value_of(&pillar_s(&loaded, payments)), "100.0");
    assert_eq!(value_of(&pillar_s(&loaded, reporting)), "0.0");
}

#[test]
fn a_met_objective_with_under_a_quarter_of_its_budget_left_earns_three_quarters() {
    let lake = Lake::new();
    // 992 of 1000 good: 99.2 %, a fifth of the budget left.
    lake.active(&Spec::of("payments-availability", "payments-api"), 992);
    let loaded = lake.loaded();
    assert_eq!(read(&loaded)[0].3, Some(true));
    assert_eq!(value_of(&pillar_s(&loaded, Scope::Entity)), "75.0");
}

/// `(source, id, outcome, value, days old)` of each record the row `id`
/// reads for the function `function`.
fn records<'a>(
    loaded: &'a Loaded,
    params: &'a HouseParams,
    id: &str,
    function: &str,
) -> Vec<(&'static str, &'a str, &'static str, f64, i64)> {
    let row = requirement(id).unwrap_or_else(|| panic!("no row {id}"));
    let function = loaded
        .inputs
        .function(function)
        .unwrap_or_else(|| panic!("no function {function}"));
    Ctx::new(&loaded.inputs, params)
        .feed_records(row, function, AS_OF)
        .into_iter()
        .map(|r| (r.source.as_str(), r.id, r.outcome, r.v, r.age_days))
        .collect()
}

/// The SLO rows name each SLO they read, so an auditor can open it. Only
/// an SLO with a burn-rate alert and counted events gives the cell its
/// value. An SLO is dated by the as-of time, the end of its window.
#[test]
fn the_slo_rows_read_each_slo_of_the_function_and_say_what_it_gives_the_cell() {
    let lake = Lake::new();
    lake.active(&Spec::of("payments-availability", "payments-api"), 995);
    let silent = Spec {
        alert: false,
        ..Spec::of("payments-latency", "payments-api")
    };
    lake.active(&silent, 995);
    let quiet = Spec::of("payments-errors", "payments-api");
    let version = lake.save(&quiet, SloStatus::Active, AS_OF - 365 * DAY);
    lake.days(&quiet, version, (1, 30), 0, 0);
    let loaded = lake.loaded();
    let params = HouseParams::default();

    for row in SLO_ROWS {
        assert_eq!(
            records(&loaded, &params, row, "cif-0001"),
            [
                ("slo", "payments-availability", "alerting", 1.0, 0),
                ("slo", "payments-errors", "no events", 0.0, 0),
                ("slo", "payments-latency", "no alert", 0.0, 0),
            ],
            "{row}"
        );
        let archive = records(&loaded, &params, row, "cif-0003");
        assert!(archive.is_empty(), "{row}");
    }
    assert!(records(&loaded, &params, "dora.art24.6", "cif-0001").is_empty());
}

#[test]
fn an_slo_without_a_burn_rate_alert_counts_for_s_and_not_for_the_rows() {
    let lake = Lake::new();
    let silent = Spec {
        alert: false,
        ..Spec::of("payments-availability", "payments-api")
    };
    lake.active(&silent, 995);
    let loaded = lake.loaded();
    assert_eq!(
        slo_rows(&loaded, "cif-0001"),
        (
            CellState::Scored,
            0.0,
            Some("no SLO of the function has a burn-rate alert".into())
        )
    );
    assert_eq!(
        slo_rows(&loaded, "cif-0002"),
        (
            CellState::Scored,
            0.0,
            Some("no active SLO serves the function".into())
        )
    );
    assert_eq!(value_of(&pillar_s(&loaded, Scope::Entity)), "100.0");
    let reporting = function_scope(&loaded, "cif-0002");
    assert_eq!(
        pillar_s(&loaded, reporting),
        Pillar::Unknown("no SLO declared".into())
    );
}

#[test]
fn a_retired_slo_is_not_counted_and_a_past_view_reads_the_version_then_in_force() {
    let lake = Lake::new();
    lake.active(&Spec::of("payments-availability", "payments-api"), 995);
    let reporting = Spec::of("reporting-availability", "reporting-api");
    lake.active(&reporting, 980);
    lake.save(&reporting, SloStatus::Retired, AS_OF - DAY);

    let today = lake.loaded();
    assert_eq!(
        read(&today),
        [("payments-availability", Some("cif-0001"), true, Some(true))]
    );
    assert_eq!(
        slo_rows(&today, "cif-0002"),
        (
            CellState::Scored,
            0.0,
            Some("no active SLO serves the function".into())
        )
    );
    assert_eq!(value_of(&pillar_s(&today, Scope::Entity)), "100.0");

    // Two days ago the first version, active, was in force.
    let before = lake.loaded_for(&[], AS_OF - 2 * DAY);
    assert_eq!(read(&before).len(), 2);
    assert_eq!(value_of(&pillar_s(&before, Scope::Entity)), "60.0");
}

#[test]
fn an_slo_serves_the_function_it_names_else_the_functions_of_its_service() {
    let lake = Lake::new();
    // Named: the service is of cif-0001, the SLO names cif-0002.
    lake.active(
        &Spec {
            function: Some("cif-0002"),
            ..Spec::of("reporting-on-payments", "payments-api")
        },
        995,
    );
    // Not named, and the service supports both functions.
    lake.active(&Spec::of("shared-availability", "shared-api"), 980);
    let loaded = lake.loaded();
    assert_eq!(
        read(&loaded),
        [
            ("reporting-on-payments", Some("cif-0002"), true, Some(true)),
            ("shared-availability", None, true, Some(false)),
        ]
    );
    for function in ["cif-0001", "cif-0002"] {
        let (state, value, _) = slo_rows(&loaded, function);
        assert_eq!((state, value), (CellState::Scored, 1.0), "{function}");
    }
    // The shared service does not support cif-0003.
    assert_eq!(
        slo_rows(&loaded, "cif-0003"),
        (
            CellState::Scored,
            0.0,
            Some("no active SLO serves the function".into())
        )
    );
    // cif-0001 has only the shared SLO, which missed.
    let payments = function_scope(&loaded, "cif-0001");
    assert_eq!(value_of(&pillar_s(&loaded, payments)), "0.0");
    // The shared SLO weighs as its most critical function, 3.
    assert_eq!(value_of(&pillar_s(&loaded, Scope::Entity)), "40.0");
}

#[test]
fn an_slo_that_names_a_function_the_register_does_not_hold_serves_the_function_of_its_service() {
    let lake = Lake::new();
    lake.active(
        &Spec {
            function: Some("cif-9999"),
            ..Spec::of("reporting-availability", "reporting-api")
        },
        995,
    );
    let loaded = lake.loaded();
    assert_eq!(
        read(&loaded),
        [("reporting-availability", Some("cif-0002"), true, Some(true))]
    );
    assert_eq!(
        slo_rows(&loaded, "cif-0002"),
        (CellState::Scored, 1.0, None)
    );
}

#[test]
fn slo_history_counts_the_days_with_events_of_the_active_versions() {
    let lake = Lake::new();
    let spec = Spec::of("payments-availability", "payments-api");
    // A draft: its days are no history.
    let draft = lake.save(&spec, SloStatus::Draft, AS_OF - 310 * DAY);
    lake.days(&spec, draft, (151, 170), 1000, 1000);
    // The first active version: 80 days with events, then 10 empty days.
    // A day before the 180 days the gate looks back is not read.
    let first = lake.save(&spec, SloStatus::Active, AS_OF - 300 * DAY);
    lake.days(&spec, first, (61, 140), 995, 1000);
    lake.days(&spec, first, (141, 150), 0, 0);
    lake.days(&spec, first, (200, 200), 995, 1000);
    // A change of the SLO makes a second active version, counted from
    // day 70.
    let second = lake.save(
        &Spec {
            function: Some("cif-0001"),
            ..Spec::of("payments-availability", "payments-api")
        },
        SloStatus::Active,
        AS_OF - 60 * DAY,
    );
    // Today is not over, so its events are no history yet.
    lake.days(&spec, second, (0, 70), 995, 1000);
    let loaded = lake.loaded();
    assert_eq!(history_days(&loaded), 140, "days 1 to 140, each once");
    let level_3 = assessed(&loaded, Scope::Entity)
        .gates
        .into_iter()
        .find(|gate| gate.level == 3)
        .expect("a gate of level 3");
    assert!(
        level_3
            .failing
            .contains(&"SLO history is 140 days, needs 180".to_string()),
        "{:?}",
        level_3.failing
    );
}

#[test]
fn a_caller_scoped_to_other_environments_does_not_see_the_slo() {
    let lake = Lake::new();
    lake.active(
        &Spec {
            environment: Some("prod"),
            ..Spec::of("payments-availability", "payments-api")
        },
        995,
    );
    let prod = lake.loaded_for(&["prod".to_string()], AS_OF);
    assert_eq!(read(&prod).len(), 1);
    let staging = lake.loaded_for(&["staging".to_string()], AS_OF);
    assert_eq!(staging.inputs.slos, SloFeed::NotConnected);
}

//! The load candidate over a real lake: the busiest minute the telemetry
//! shows of a service becomes a load profile that passes the checks of a run,
//! unless a run put a load on the service already.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use tumult_core::types::{
    Activity, ActivityType, Experiment, ExperimentStatus, ExperimentTarget, LoadExecution,
    LoadProfile, LoadResult, LoadTool, Provider, TestKind,
};
use tumult_intelligence::generator::{
    generate, target_of_definition, Candidate, FitTable, Generated, Knowledge, Lake, Loaded, Peak,
    TestState, PEAK_WITHOUT_LOAD_TEST,
};
use tumult_lake::{AnalyticsStore, RegisteredDefinition, SpanRow, Store};

const MINUTE_NS: i64 = 60 * 1_000_000_000;
/// The start of a minute.
const NOON_NS: i64 = 30_000_000 * MINUTE_NS;
const URL: &str = "http://cart.shop:8080/health";

/// The HTTP service `cart` of `environment`, answered at `url`.
fn cart(environment: &str, url: Option<&str>) -> Experiment {
    let arguments = url
        .map(|url| ("url".to_string(), url.into()))
        .into_iter()
        .collect::<HashMap<_, _>>();
    Experiment {
        title: format!("cart answers in {environment}"),
        target: Some(ExperimentTarget {
            system: "cart".into(),
            technology: Some("http".into()),
            environment: Some(environment.into()),
            criticality: None,
            namespace: None,
            version: None,
        }),
        method: vec![Activity {
            name: "look".into(),
            activity_type: ActivityType::Probe,
            provider: Provider::Native {
                plugin: "tumult-http".into(),
                function: "check".into(),
                arguments,
            },
            ..Default::default()
        }],
        ..Default::default()
    }
}

struct Made {
    _dir: tempfile::TempDir,
    path: PathBuf,
}

impl Made {
    /// A lake with the definitions `definitions`.
    fn new(definitions: &[Experiment]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lake.duckdb");
        let store = Store::open(&path).unwrap();
        let writer = store.writer().unwrap();
        for experiment in definitions {
            let toon = tumult_authoring::encode_experiment(experiment).unwrap();
            let hash = tumult_lake::definition_hash(&toon);
            let definition = RegisteredDefinition {
                id: tumult_lake::definition_id(&hash),
                name: experiment.title.clone(),
                definition_toon: toon,
                content_hash: hash,
                registered_at_ns: 1,
                registered_by: None,
            };
            writer.register_definition(&definition).unwrap();
        }
        Self { _dir: dir, path }
    }

    /// `requests` of `cart` in the minute `minutes` after noon, each of
    /// `took_ms`.
    fn served(self, environment: &str, minutes: i64, requests: usize, took_ms: i64) -> Self {
        let spans: Vec<SpanRow> = (0..requests)
            .map(|n| SpanRow {
                ts_ns: NOON_NS + minutes * MINUTE_NS + i64::try_from(n).unwrap(),
                trace_id: format!("t-{environment}-{minutes}-{n}"),
                span_id: format!("s-{environment}-{minutes}-{n}"),
                span_name: "GET /cart".into(),
                span_kind: "Server".into(),
                duration_ns: took_ms * 1_000_000,
                status_code: "Ok".into(),
                service_name: "cart".into(),
                target_environment: Some(environment.into()),
                events: "[]".into(),
                ..SpanRow::default()
            })
            .collect();
        let store = Store::open(&self.path).unwrap();
        store.writer().unwrap().insert_spans(&spans).unwrap();
        drop(store);
        self
    }

    /// A run that put a load on `cart` in `environment` in that minute.
    fn loaded(self, environment: &str, minutes: i64) -> Self {
        let id = format!("load-{environment}-{minutes}");
        let mut journal =
            tumult_lake::duckdb_store::sample_journal(&id, ExperimentStatus::Completed);
        let started_at_ns = NOON_NS + minutes * MINUTE_NS;
        journal.started_at_ns = started_at_ns;
        journal.ended_at_ns = started_at_ns + MINUTE_NS;
        journal.load_result = Some(LoadResult {
            tool: LoadTool::Oha,
            started_at_ns,
            ended_at_ns: started_at_ns + MINUTE_NS - 1,
            duration_s: 60.0,
            vus: 5,
            throughput_rps: 100.0,
            latency_p50_ms: 1.0,
            latency_p95_ms: 2.0,
            latency_p99_ms: 3.0,
            error_rate: 0.0,
            total_requests: 6_000,
            thresholds_met: true,
            samples: Vec::new(),
            execution: LoadExecution::default(),
        });
        let store = AnalyticsStore::open(&self.path).unwrap();
        store
            .ingest_journal_with_experiment(&journal, Some(&cart(environment, Some(URL))))
            .unwrap();
        drop(store);
        self
    }

    fn seen_by(&self, envs: &[&str]) -> Lake {
        let envs: Vec<String> = envs.iter().map(ToString::to_string).collect();
        Lake::read(&self.path, &envs).unwrap()
    }
}

fn loads(generated: &Generated) -> Vec<&Candidate> {
    generated
        .candidates
        .iter()
        .filter(|candidate| candidate.kind == "load")
        .collect()
}

#[test]
fn the_busiest_minute_becomes_a_load_with_the_users_that_repeat_it() {
    let made = Made::new(&[cart("staging", Some(URL))])
        .served("staging", 0, 600, 100)
        .served("staging", 1, 1_200, 300)
        .served("staging", 2, 90, 900);
    let lake = made.seen_by(&["staging"]);
    let generated = lake.suggest(10);
    let [candidate] = loads(&generated)[..] else {
        panic!("{generated:#?}");
    };

    assert_eq!(candidate.function, "load::oha");
    assert_eq!(candidate.why[0].rule, PEAK_WITHOUT_LOAD_TEST);
    assert_eq!(candidate.why[0].inputs["requests_in_a_minute"], "1200");
    assert_eq!(
        candidate.why[0].inputs["minute_at_ns"],
        (NOON_NS + MINUTE_NS).to_string()
    );
    // 20 requests a second, each of 0.3 s: six at a time.
    let named: Vec<(&str, &str)> = candidate
        .arguments()
        .iter()
        .map(|a| (a.name.as_str(), a.value.as_str()))
        .collect();
    assert_eq!(
        named,
        [
            ("duration_s", "120"),
            ("max_rps", "20"),
            ("ramp_up_s", "30"),
            ("url", URL),
            ("vus", "6")
        ]
    );
    let [set] = candidate.may_set.as_slice() else {
        panic!("{:?}", candidate.may_set);
    };
    assert_eq!(set.name, "duration_s");
    assert_eq!(
        (set.default.as_deref(), set.min, set.max),
        (Some("120"), Some(60), Some(600))
    );
    let source = &candidate.arguments()[4].source;
    assert!(source.contains("1200 requests"), "{source}");

    let longer = BTreeMap::from([("duration_s".to_string(), "300".to_string())]);
    let drafted = lake.draft(&candidate.id, &longer).unwrap();
    let read = tumult_core::engine::parse_experiment(&drafted.draft).unwrap();
    assert_eq!(read.kind, TestKind::Performance);
    assert_eq!(
        read.title,
        "Send cart the traffic of its busiest minute for 5 minutes"
    );
    assert_eq!(read.tags, ["load", "generated"]);
    assert_eq!(
        read.description.as_ref(),
        Some(&candidate.proves.hypothesis),
        "what it proves"
    );
    let before = read
        .steady_state_hypothesis
        .as_ref()
        .expect("a check first");
    assert_eq!(before.title, "cart answers");
    assert_eq!(before.probes.len(), 1);
    assert_eq!(read.blast_radius.as_ref(), Some(&drafted.blast_radius));
    let load = read.load.expect("a load");
    assert_eq!(
        (load.tool, load.vus, load.max_rps, load.duration_s),
        (LoadTool::Oha, Some(6), Some(20), Some(300.0))
    );
    assert_eq!(load.script.to_str(), Some(URL));
    assert_eq!(
        load.profile,
        Some(LoadProfile::Ramp {
            start_vus: 1,
            ramp_up_s: 30.0
        })
    );
    let limits: Vec<f64> = read
        .nfr
        .iter()
        .map(|objective| objective.threshold)
        .collect();
    assert_eq!(limits, [0.01, 600.0]);
    // The method lasts as long as the load, and the guard watches it.
    let Provider::Native { arguments, .. } = &read.method[0].provider else {
        panic!("{:?}", read.method);
    };
    assert_eq!(arguments["seconds"], 300);
    assert_eq!(read.guards.len(), 1);
    assert!(drafted
        .blast_radius
        .contains("at most 6 users for 5 minutes"));
}

#[test]
fn a_load_that_ran_is_no_reason_and_its_minutes_are_no_traffic() {
    let quiet = Made::new(&[cart("staging", Some(URL))])
        .served("staging", 0, 600, 100)
        .served("prod", 1, 6_000, 100)
        .loaded("prod", 1);
    let lake = quiet.seen_by(&[]);
    let generated = lake.suggest(10);
    let [candidate] = loads(&generated)[..] else {
        panic!("a load on prod is none on staging: {generated:#?}");
    };
    assert_eq!(candidate.why[0].inputs["requests_in_a_minute"], "600");

    let own = Made::new(&[cart("staging", Some(URL))])
        .served("staging", 0, 600, 100)
        .served("staging", 5, 6_000, 100)
        .loaded("prod", 5);
    let generated = own.seen_by(&[]).suggest(10);
    let inputs = &loads(&generated)[0].why[0].inputs;
    assert_eq!(
        inputs["requests_in_a_minute"], "600",
        "not the load of the run"
    );

    let tested = quiet.loaded("staging", 9);
    assert!(loads(&tested.seen_by(&[]).suggest(10)).is_empty());
}

#[test]
fn traffic_of_another_environment_is_no_reason_and_is_not_told() {
    let made = Made::new(&[cart("staging", Some(URL)), cart("prod", Some(URL))])
        .served("prod", 0, 600, 100);
    assert!(loads(&made.seen_by(&["staging"]).suggest(10)).is_empty());
    let generated = made.seen_by(&[]).suggest(10);
    let [candidate] = loads(&generated)[..] else {
        panic!("{generated:#?}");
    };
    assert_eq!(candidate.environment.value, "prod");
}

/// Telemetry that names no environment may be of any: its traffic is a
/// reason, and a load that names none took it away.
#[test]
fn traffic_and_a_load_of_no_named_environment_count_for_the_service() {
    let table = FitTable::bundled().unwrap();
    let plugins = tumult_plugin::discovery::bundled();
    let cart = cart("staging", Some(URL));
    let target = target_of_definition("def:cart", &cart, &table, &plugins, "a test").unwrap();
    let peaks = vec![Peak {
        service: "cart".into(),
        requests: 600,
        at_ns: NOON_NS,
        mean_ms: 100.0,
        p95_ms: 100.0,
        environment: None,
    }];
    let found = |loaded: Vec<Loaded>| {
        let knowledge = Knowledge {
            peaks: peaks.clone(),
            loaded,
            ..Knowledge::default()
        };
        let generated = generate(
            std::slice::from_ref(&target),
            &table,
            &knowledge,
            &plugins,
            10,
        );
        loads(&generated).len()
    };
    let loaded = |environment: Option<&str>| {
        vec![Loaded {
            target: "cart".into(),
            last_at_ns: 1,
            environment: environment.map(str::to_string),
        }]
    };
    assert_eq!(found(Vec::new()), 1);
    assert_eq!(found(loaded(Some("prod"))), 1);
    assert_eq!(found(loaded(None)), 0);
}

#[test]
fn a_service_with_little_traffic_no_address_or_this_machine_gets_no_load() {
    let made = |url: Option<&str>, requests| {
        Made::new(&[cart("staging", url)]).served("staging", 0, requests, 10)
    };
    assert_eq!(
        loads(&made(Some(URL), 60).seen_by(&[]).suggest(10)).len(),
        1
    );
    let quiet = made(Some(URL), 59).seen_by(&[]).suggest(10);
    assert!(quiet.candidates.is_empty() && quiet.not_offered.is_empty());
    for (url, said) in [
        (None, "Tumult knows no address of "),
        (
            Some("http://127.0.0.1:8080/"),
            "the machine that runs Tumult",
        ),
    ] {
        let generated = made(url, 600).seen_by(&[]).suggest(10);
        assert!(loads(&generated).is_empty(), "{url:?}");
        let [refused] = generated.not_offered.as_slice() else {
            panic!("{generated:#?}");
        };
        assert_eq!(refused.function, "load::oha");
        assert!(refused.reason.why.contains(said), "{refused:?}");
    }
}

/// Who sees staging alone gets the same answer with a load on prod and
/// without one.
#[test]
fn a_load_of_a_hidden_environment_changes_nothing() {
    let lab = || Made::new(&[cart("staging", Some(URL))]).served("staging", 0, 600, 100);
    let told =
        |made: &Made| serde_json::to_string(&made.seen_by(&["staging"]).suggest(50)).unwrap();
    let beside = lab().loaded("prod", 0);
    assert_eq!(loads(&beside.seen_by(&["staging"]).suggest(10)).len(), 1);
    assert_eq!(told(&beside), told(&lab()));
}

/// Most requests are fast and some are slow: the load asks for the rate of
/// the minute, whatever the one address answers.
#[test]
fn a_load_asks_for_the_rate_of_the_minute_and_says_that_one_address_gets_it() {
    let made = Made::new(&[cart("staging", Some(URL))])
        .served("staging", 0, 1_100, 5)
        .served("staging", 0, 100, 2_000);
    let generated = made.seen_by(&["staging"]).suggest(10);
    let candidate = loads(&generated)[0];
    let value = |name: &str| {
        let found = candidate.arguments().iter().find(|a| a.name == name);
        found.map(|a| a.value.clone()).unwrap_or_default()
    };
    // 20 requests a second of 0.171 s on average, not of the 2 s of the slow.
    assert_eq!((value("max_rps"), value("vus")), ("20".into(), "4".into()));
    assert!(
        candidate.draft.contains("max_rps: 20"),
        "{}",
        candidate.draft
    );
    let radius = &candidate.blast_radius;
    assert!(radius.contains("at most 20 requests a second"), "{radius}");
    assert!(radius.contains(&format!("all to {URL}")), "{radius}");
}

/// For a load it is not known whether it passed, here as for an alert.
#[test]
fn a_load_answers_a_cause_from_when_it_ran_and_one_before_is_there_to_run_again() {
    let made = Made::new(&[cart("staging", Some(URL))]).served("staging", 0, 600, 100);
    let test_since = |made: &Made, since_ns: i64| {
        let lake = made.seen_by(&[]);
        let mut tests = lake.tests_for(&["traffic".into()], &["cart".into()], since_ns);
        tests.remove(0).state
    };
    let TestState::Missing(tests) = test_since(&made, NOON_NS) else {
        panic!("a busy minute gives a load");
    };
    assert_eq!(tests[0].function, "load::oha");

    let made = made.loaded("staging", 5);

    let at_ns = NOON_NS + 5 * MINUTE_NS;
    assert_eq!(test_since(&made, at_ns - 1), TestState::Tested { at_ns });
    assert_eq!(test_since(&made, at_ns), TestState::RunAgain);
}

#[test]
fn a_cause_that_asks_for_a_load_says_so_when_there_is_no_traffic_to_repeat() {
    let made = Made::new(&[cart("staging", Some(URL))]);
    let lake = made.seen_by(&[]);
    let tests = lake.tests_for(&["traffic".into()], &["cart".into()], NOON_NS);
    let TestState::NoTest(why) = &tests[0].state else {
        panic!("{tests:#?}");
    };
    assert!(
        why.why_not
            .contains("shows no minute of cart with 60 requests or more"),
        "{why:?}"
    );
}

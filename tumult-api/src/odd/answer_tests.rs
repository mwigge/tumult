//! The answer of `GET /api/odd-behaviour`, from rows as the lake gives them.

use serde_json::{json, Value};
use tumult_core::slo::{SloDefinition, SloSpec};
use tumult_lake::{RunTime, SeriesHour};

use super::made_up::{made_up_hours, MADE_UP_SOURCE};
use super::{answer, HOUR_NS, ODD_SHOWN};

/// The hour of the request, at noon of a day: hour 6 weeks from the first.
const NOW: i64 = 20_000 * 24 + 12;
const WEEK: i64 = 7 * 24;

/// The six weeks before [`NOW`] of `series` of `service` in staging, with
/// `value` of each hour.
fn six_weeks(service: &str, series: &str, value: impl Fn(i64) -> f64) -> Vec<SeriesHour> {
    (NOW - 6 * WEEK..NOW)
        .map(|hour| SeriesHour {
            environment: "staging".into(),
            service: service.into(),
            source: "signoz".into(),
            series: series.into(),
            hour_ns: hour * HOUR_NS,
            mean: value(hour),
        })
        .collect()
}

/// 100 each hour, and `value` in the hours `at`.
fn with_a_step(at: std::ops::Range<i64>, value: f64) -> impl Fn(i64) -> f64 {
    move |hour| if at.contains(&hour) { value } else { 100.0 }
}

/// A run on `target` in `environment` from the hour `from` on, for `minutes`.
fn run(id: &str, environment: &str, target: &str, from: i64, minutes: i64) -> RunTime {
    let started_ns = from * HOUR_NS;
    RunTime {
        run_id: id.into(),
        title: None,
        target: Some(target.into()),
        environment: environment.into(),
        started_ns,
        ended_ns: started_ns + minutes * HOUR_NS / 60,
    }
}

fn of(rows: Vec<SeriesHour>, runs: &[RunTime], slos: &[SloDefinition]) -> Value {
    answer(rows, runs, slos, NOW * HOUR_NS + 1)
}

fn slo(id: &str, sli: &Value, target: f64, more: &Value) -> SloDefinition {
    let mut spec = json!({
        "id": id,
        "name": id,
        "service": "checkout",
        "sli": sli,
        "objective": {"target": target, "window_days": 28},
    });
    for (key, value) in more.as_object().unwrap() {
        spec[key] = value.clone();
    }
    let spec: SloSpec = serde_json::from_value(spec).unwrap();
    SloDefinition::try_from(spec).unwrap()
}

fn faster_than(threshold_ms: u32) -> Value {
    json!({"kind": "latency", "source": "spans", "good": {"threshold_ms": threshold_ms}})
}

#[test]
fn a_faster_answer_is_not_odd_and_less_traffic_is() {
    let at = NOW - 30..NOW - 28;
    let faster = of(
        six_weeks("checkout", "p99_ns", with_a_step(at.clone(), 20.0)),
        &[],
        &[],
    );
    assert_eq!(faster["odd_total"], 0, "{faster}");
    assert_eq!(faster["compared"]["hours"], WEEK);
    let less = of(
        six_weeks("checkout", "spans_per_s", with_a_step(at, 20.0)),
        &[],
        &[],
    );
    assert_eq!(less["odd"][0]["direction"], "below", "{less}");
}

/// Tests at one hour of each week made that hour slow. Only the runs on this
/// service in this environment take those hours out of what is usual.
#[test]
fn only_a_run_on_the_service_in_its_environment_is_left_out_of_the_usual() {
    let at = NOW - 30;
    let slow = move |hour: i64| {
        let is_a_test = hour < at && (at - hour) % WEEK == 0;
        if is_a_test {
            900.0
        } else {
            100.0
        }
    };
    let look = |environment: &str, target: &str| {
        let runs: Vec<RunTime> = (1..=4)
            .map(|week| run("weekly", environment, target, at - week * WEEK, 10))
            .collect();
        of(six_weeks("checkout", "spans_per_s", slow), &runs, &[])
    };

    let own = look("staging", "checkout");
    assert_eq!(own["odd_total"], 0, "{own}");
    assert_eq!(own["compared"]["hours_not_judged"], 1);
    for (environment, target) in [("staging", "cache"), ("production", "checkout")] {
        let other = look(environment, target);
        assert_eq!(other["odd"][0]["usual"], 900.0, "{other}");
        assert_eq!(other["compared"]["hours_not_judged"], 0);
    }
}

#[test]
fn a_limit_is_the_lowest_threshold_of_an_slo_that_speaks_of_the_slowest_answers() {
    let none = json!({});
    let operations = json!({
        "kind": "latency", "source": "spans", "operations": ["GET /"],
        "good": {"threshold_ms": 1},
    });
    let up = json!({"kind": "availability", "source": "spans"});
    let slos = [
        slo("one-operation", &operations, 0.99, &none),
        slo("loose", &faster_than(2), 0.98, &none),
        slo("up", &up, 0.99, &none),
        slo(
            "elsewhere",
            &faster_than(3),
            0.99,
            &json!({"environment": "production"}),
        ),
        slo("other", &faster_than(4), 0.99, &json!({"service": "mail"})),
        slo("high", &faster_than(900), 0.999, &none),
        slo(
            "here",
            &faster_than(700),
            0.99,
            &json!({"environment": "staging"}),
        ),
    ];
    let limit = |series: &str, slos: &[SloDefinition]| {
        let found = of(six_weeks("checkout", series, |_| 100.0), &[], slos);
        found["ahead"][0]["limit"].clone()
    };

    assert_eq!(
        limit("p99_ns", &slos),
        json!({"value": 700e6, "slo": "here"})
    );
    assert_eq!(
        limit("p99_ns", &slos[..6]),
        json!({"value": 900e6, "slo": "high"})
    );
    assert_eq!(limit("p99_ns", &slos[..5]), Value::Null);
    assert_eq!(limit("spans_per_s", &slos), Value::Null, "no times");
}

#[test]
fn three_runs_that_touch_the_time_are_shown_those_of_the_service_first() {
    let at = NOW - 30;
    let runs = [
        run("ends-as-it-begins", "staging", "cache", at - 1, 60),
        run("elsewhere", "production", "cache", at, 10),
        run("cache-1", "staging", "cache", at, 10),
        run("cache-2", "staging", "cache", at, 20),
        run("cache-3", "staging", "cache", at + 1, 10),
        run("own", "staging", "checkout", at + 1, 30),
        run("starts-as-it-ends", "staging", "cache", at + 2, 10),
    ];
    let rows = six_weeks("checkout", "p99_ns", with_a_step(at..at + 2, 500.0));

    let odd = of(rows, &runs, &[])["odd"][0].clone();

    assert_eq!(odd["from_ns"], at * HOUR_NS);
    assert_eq!(odd["to_ns"], (at + 2) * HOUR_NS);
    let shown: Vec<&str> = odd["runs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|run| run["id"].as_str().unwrap())
        .collect();
    assert_eq!(shown, ["own", "cache-1", "cache-2"]);
    assert_eq!(odd["more_runs"], 1);
}

#[test]
fn the_newest_odd_time_comes_first_and_fifty_are_shown() {
    let mut rows = Vec::new();
    for service in 0..=50_i64 {
        let at = NOW - 60 + service;
        let name = format!("svc-{service:02}");
        rows.extend(six_weeks(&name, "p99_ns", with_a_step(at..at + 2, 500.0)));
    }

    let found = of(rows, &[], &[]);

    assert_eq!(found["odd_total"], 51);
    let odd = found["odd"].as_array().unwrap();
    assert_eq!(odd.len(), ODD_SHOWN);
    assert_eq!(odd[0]["service"], "svc-50");
    assert_eq!(odd[49]["service"], "svc-01");
}

#[test]
fn a_series_is_silent_after_three_hours_and_gone_after_a_week() {
    let until = |last: i64| {
        let mut rows = six_weeks("checkout", "p99_ns", |_| 100.0);
        rows.retain(|row| row.hour_ns <= last * HOUR_NS);
        let found = of(rows, &[], &[]);
        assert_eq!(found["too_little"], json!([]), "it is not short of hours");
        let compared = &found["compared"];
        (compared["silent"].clone(), compared["series"].clone())
    };
    assert_eq!(until(NOW - 3), (json!(0), json!(1)));
    assert_eq!(until(NOW - 4), (json!(1), json!(1)));
    assert_eq!(until(NOW - WEEK), (json!(1), json!(1)));
    assert_eq!(until(NOW - WEEK - 1), (json!(1), json!(0)));
}

#[test]
fn what_is_past_its_limit_comes_first_then_what_will_be() {
    let slo_of = |service: &str, threshold_ms: u32| {
        slo(
            service,
            &faster_than(threshold_ms),
            0.99,
            &json!({"service": service}),
        )
    };
    let mut rows = six_weeks("a-free", "p99_ns", |_| 100e6);
    rows.extend(six_weeks("b-calm", "p99_ns", |_| 100e6));
    rows.extend(six_weeks("c-grows", "p99_ns", |hour| {
        let days = f64::from(i32::try_from(hour / 24 - 20_000).unwrap());
        (500.0 + 5.0 * days) * 1e6
    }));
    rows.extend(six_weeks("d-past", "p99_ns", |_| 100e6));
    let slos = [
        slo_of("b-calm", 900),
        slo_of("c-grows", 510),
        slo_of("d-past", 50),
    ];

    let found = of(rows, &[], &slos);

    let ahead = found["ahead"].as_array().unwrap();
    let states: Vec<(&str, &Value)> = ahead
        .iter()
        .map(|row| (row["service"].as_str().unwrap(), &row["reach"]["state"]))
        .collect();
    assert_eq!(
        states,
        [
            ("d-past", &json!("past")),
            ("c-grows", &json!("expected")),
            ("b-calm", &json!("no")),
            ("a-free", &Value::Null),
        ]
    );
    let day = ahead[1]["reach"]["day_ns"].as_i64().unwrap() / (24 * HOUR_NS);
    assert!((20_001..=20_004).contains(&day), "{day}");
    assert_eq!(ahead[0]["reach"]["day_ns"], Value::Null);
    assert_eq!(ahead[0]["days"][0]["day_ns"], 20_000 * 24 * HOUR_NS);
    assert_eq!(ahead[0]["days"].as_array().unwrap().len(), 7);
}

/// The made-up rows of a demo at `now_ns`, as the lake gives them.
fn of_a_demo(now_ns: i64) -> Vec<SeriesHour> {
    let hours = made_up_hours(now_ns).into_iter();
    hours
        .map(|hour| SeriesHour {
            environment: "demo".into(),
            service: hour.service,
            source: MADE_UP_SOURCE.into(),
            series: hour.series,
            hour_ns: hour.hour_ns,
            mean: hour.mean,
        })
        .collect()
}

/// The SLO that the seed of the demo saves.
fn limit_of_the_demo() -> SloDefinition {
    let file = include_str!("../../../demo/kronika/slos/made-up/search-speed.json");
    SloDefinition::try_from(serde_json::from_str::<SloSpec>(file).unwrap()).unwrap()
}

#[test]
fn a_demo_gets_six_weeks_of_hours_of_each_service_up_to_the_last_whole_one() {
    let now_ns = NOW * HOUR_NS + 1;
    let hours: Vec<i64> = made_up_hours(now_ns)
        .into_iter()
        .filter(|hour| hour.service == "made-up-mail")
        .map(|hour| hour.hour_ns / HOUR_NS)
        .collect();

    assert_eq!(hours, (NOW - 6 * WEEK..NOW).collect::<Vec<_>>());
}

/// A demo can start at any hour of the week, and again days later.
#[test]
fn the_made_up_hours_tell_the_same_at_each_hour_of_two_weeks() {
    let slos = [limit_of_the_demo()];
    for hour in NOW..NOW + 2 * WEEK {
        let now_ns = hour * HOUR_NS + 1;

        let body = answer(of_a_demo(now_ns), &[], &slos, now_ns);

        assert_eq!(body["odd_total"], 1, "{hour}: {body}");
        let odd = &body["odd"][0];
        assert_eq!(odd["service"], "made-up-shop", "{hour}");
        assert_eq!(odd["direction"], "above");
        let yesterday = (hour / 24 - 1) * 24;
        assert_eq!(odd["from_ns"], (yesterday + 14) * HOUR_NS, "{hour}");
        assert_eq!(odd["to_ns"], (yesterday + 17) * HOUR_NS, "{hour}");
        let ahead = body["ahead"].as_array().unwrap();
        assert_eq!(ahead.len(), 3, "{hour}");
        assert_eq!(ahead[0]["service"], "made-up-search", "{hour}");
        assert_eq!(ahead[0]["reach"]["state"], "expected", "{hour}: {body}");
        assert!(ahead[1..].iter().all(|row| row["limit"].is_null()));
        assert_eq!(body["compared"]["silent"], 0, "{hour}");
        assert_eq!(body["compared"]["hours_not_judged"], 0, "{hour}");
        assert_eq!(body["too_little"], json!([]), "{hour}");
    }
}

#[test]
fn made_up_hours_are_marked_and_no_real_run_stands_beside_them() {
    let (now_ns, yesterday) = (NOW * HOUR_NS + 1, (NOW / 24 - 1) * 24);
    let runs = [
        run("in-the-demo", "demo", "cache", yesterday + 15, 5),
        run("in-staging", "staging", "cache", NOW - 20, 5),
    ];
    let mut rows = of_a_demo(now_ns);
    rows.extend(six_weeks(
        "mail",
        "p99_ns",
        with_a_step(NOW - 20..NOW - 18, 900.0),
    ));

    let body = answer(rows, &runs, &[], now_ns);

    let odd = body["odd"].as_array().unwrap();
    let of = |service: &str| odd.iter().find(|row| row["service"] == service).unwrap();
    let (made_up, real) = (of("made-up-shop"), of("mail"));
    assert_eq!(made_up["made_up"], true, "{body}");
    assert_eq!(
        (&made_up["runs"], &made_up["more_runs"]),
        (&json!([]), &json!(0))
    );
    assert_eq!(real["made_up"], false, "{body}");
    assert_eq!(real["runs"][0]["id"], "in-staging");
}

//! The SLI proposer: from the traffic of the entry operations of each
//! service to proposed SLIs with a suggested target. These tests drive the
//! pure rules; `tumult-lake/tests/slo_suggest.rs` drives them through a
//! real lake.

// A target is a step such as 0.995 or a whole percent, made the same way
// each time, so the tests compare it exactly.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::float_cmp
)]

use std::num::NonZeroU32;

use tumult_core::slo::{
    propose_slis, DataNote, EventSource, GoodEvents, OperationTraffic, ProposedSli, SliKind,
    SloDefinition, TrafficDay, HTTP_SERVER_DURATION,
};

/// A day of `events` events, `available` of them not failed, all timed,
/// with `within` the events at or under each threshold.
fn day(day: i64, events: u64, available: u64, within: &[(u32, u64)]) -> TrafficDay {
    TrafficDay {
        day,
        events,
        available,
        timed: events,
        within: within.to_vec(),
    }
}

/// Seven days of `events` events each, every one fast and not failed.
fn week(events: u64) -> Vec<TrafficDay> {
    (0..7)
        .map(|n| day(20_000 + n, events, events, &[(100, events)]))
        .collect()
}

fn spans(service: &str, operation: &str, days: Vec<TrafficDay>) -> OperationTraffic {
    OperationTraffic {
        service: service.into(),
        environment: Some("demo".into()),
        operation: operation.into(),
        source: EventSource::Spans,
        has_http_status: true,
        days,
    }
}

fn proposed(traffic: &[OperationTraffic]) -> Vec<ProposedSli> {
    propose_slis(traffic).expect("every proposal is a valid SLO")
}

/// The operations of the proposals, once each, in their order.
fn operations(proposals: &[ProposedSli]) -> Vec<&str> {
    let mut seen: Vec<&str> = Vec::new();
    for proposal in proposals {
        if !seen.contains(&proposal.operation.as_str()) {
            seen.push(&proposal.operation);
        }
    }
    seen
}

fn one(proposals: &[ProposedSli], operation: &str, kind: SliKind) -> ProposedSli {
    proposals
        .iter()
        .find(|p| p.operation == operation && p.kind == kind)
        .unwrap_or_else(|| panic!("no {kind:?} proposal of {operation} in {proposals:#?}"))
        .clone()
}

#[test]
fn the_busiest_operations_up_to_nine_tenths_of_the_traffic_are_proposed() {
    let traffic = [
        spans("demo-app", "/quiet", week(50)),
        spans("demo-app", "/orders", week(600)),
        spans("demo-app", "/also-quiet", week(50)),
        spans("demo-app", "/checkout/{id}", week(300)),
    ];

    let proposals = proposed(&traffic);

    // 600 of 1,000 is under 90 %; with 300 more the two carry 90 %.
    assert_eq!(operations(&proposals), ["/orders", "/checkout/{id}"]);
    assert_eq!(proposals.len(), 4, "{proposals:#?}");
}

#[test]
fn operations_of_equal_traffic_are_proposed_in_name_order() {
    let traffic = [
        spans("demo-app", "/b", week(100)),
        spans("demo-app", "/c", week(100)),
        spans("demo-app", "/a", week(100)),
    ];

    let proposals = proposed(&traffic);

    assert_eq!(operations(&proposals), ["/a", "/b", "/c"]);
}

#[test]
fn a_health_check_is_never_proposed_however_busy() {
    let traffic = [
        spans("demo-app", "/health", week(5_000)),
        spans("demo-app", "GET /healthz", week(5_000)),
        spans("demo-app", "/api/Health-Check", week(5_000)),
        spans("demo-app", "/readyz", week(5_000)),
        spans("demo-app", "/livez", week(5_000)),
        spans("demo-app", "/status/liveness", week(5_000)),
        spans("demo-app", "/status/readiness", week(5_000)),
        spans("demo-app", "/healthcheck", week(5_000)),
        spans("demo-app", "GET /ping", week(5_000)),
        spans("demo-app", "grpc.health.v1.Health/Check", week(5_000)),
        spans("demo-app", "/orders", week(10)),
    ];

    let proposals = proposed(&traffic);

    assert_eq!(operations(&proposals), ["/orders"]);
}

#[test]
fn a_name_an_slo_file_cannot_hold_is_left_out() {
    let mut untrimmed_environment = spans("demo-app", "/orders", week(100));
    untrimmed_environment.environment = Some(" demo".into());
    let mut blank_environment = spans("demo-app", "/orders", week(100));
    blank_environment.environment = Some(String::new());
    let traffic = [
        spans("demo-app", " /orders", week(100)),
        spans("demo-app", "/orders ", week(100)),
        spans("demo-app", "   ", week(100)),
        spans(" demo-app", "/orders", week(100)),
        spans("", "/orders", week(100)),
        untrimmed_environment,
        blank_environment,
    ];

    assert_eq!(proposed(&traffic), []);
}

#[test]
fn services_and_environments_are_proposed_apart_in_name_order() {
    let mut staging = spans("demo-app", "/orders", week(10));
    staging.environment = Some("staging".into());
    let mut anywhere = spans("demo-app", "/orders", week(10));
    anywhere.environment = None;
    let traffic = [
        spans("orders", "/pay", week(10)),
        staging,
        spans("demo-app", "/orders", week(10)),
        anywhere,
    ];

    let proposals = proposed(&traffic);

    let groups: Vec<(&str, Option<&str>)> = proposals
        .iter()
        .filter(|p| p.kind == SliKind::Availability)
        .map(|p| (p.service.as_str(), p.environment.as_deref()))
        .collect();
    assert_eq!(
        groups,
        [
            ("demo-app", None),
            ("demo-app", Some("demo")),
            ("demo-app", Some("staging")),
            ("orders", Some("demo")),
        ]
    );
}

/// The target proposed for an availability SLI whose days are `days`, as
/// `(good, valid)`.
fn availability_target(days: &[(u64, u64)]) -> Option<f64> {
    let days = days
        .iter()
        .enumerate()
        .map(|(n, (good, valid))| day(20_000 + n as i64, *valid, *good, &[]))
        .collect();
    proposed(&[spans("demo-app", "/orders", days)])
        .iter()
        .find(|p| p.kind == SliKind::Availability)
        .map(|p| p.target)
}

#[test]
fn the_target_is_the_tenth_percentile_day_rounded_down_to_a_step() {
    assert_eq!(availability_target(&[(1_000, 1_000)]), Some(0.999));
    assert_eq!(availability_target(&[(999, 1_000)]), Some(0.999));
    assert_eq!(availability_target(&[(998, 1_000)]), Some(0.995));
    assert_eq!(availability_target(&[(995, 1_000)]), Some(0.995));
    assert_eq!(availability_target(&[(994, 1_000)]), Some(0.99));
    assert_eq!(availability_target(&[(990, 1_000)]), Some(0.99));
    assert_eq!(availability_target(&[(989, 1_000)]), Some(0.98));
    assert_eq!(availability_target(&[(971, 1_000)]), Some(0.97));
    assert_eq!(availability_target(&[(10, 1_000)]), Some(0.01));
    // Below 1 % no target can be met: there is no availability SLI.
    assert_eq!(availability_target(&[(9, 1_000)]), None);
    assert_eq!(availability_target(&[(0, 1_000)]), None);
}

#[test]
fn the_target_is_never_above_the_day_of_the_tenth_percentile() {
    // Nine good days and one bad: the tenth percentile of ten days is the
    // worst day.
    let mut days = vec![(1_000, 1_000); 9];
    days.push((980, 1_000));
    assert_eq!(availability_target(&days), Some(0.98));
    // With eleven days, the tenth percentile is the second worst.
    days.push((1_000, 1_000));
    assert_eq!(availability_target(&days), Some(0.999));
    days[0] = (996, 1_000);
    assert_eq!(availability_target(&days), Some(0.995));
    // A day of 1 good event of 2 weighs as much as a day of 1,000.
    days[1] = (1, 2);
    assert_eq!(availability_target(&days), Some(0.98));
}

#[test]
fn a_day_without_events_is_no_day_of_the_target() {
    // A day of 0 of 0 has no SLI: it is neither good nor bad.
    let days = [(0, 0), (990, 1_000), (0, 0)];
    assert_eq!(availability_target(&days), Some(0.99));
}

#[test]
fn the_latency_threshold_is_the_lowest_that_keeps_95_of_100_events() {
    let days = vec![
        day(
            20_000,
            100,
            100,
            &[(100, 90), (200, 94), (250, 99), (300, 100)],
        ),
        day(
            20_001,
            100,
            100,
            &[(100, 90), (200, 96), (250, 99), (300, 100)],
        ),
    ];

    let proposals = proposed(&[spans("demo-app", "/orders", days)]);

    // 190 of 200 under 200 ms is exactly 95 %.
    let latency = one(&proposals, "/orders", SliKind::Latency);
    assert_eq!(latency.threshold_ms, Some(200));
    assert_eq!((latency.good_events, latency.valid_events), (190, 200));
    assert_eq!(latency.target, 0.94);
    assert_eq!(
        latency.slo.sli().good(),
        &GoodEvents::FastEnough {
            threshold_ms: NonZeroU32::new(200).unwrap()
        }
    );
    let availability = one(&proposals, "/orders", SliKind::Availability);
    assert_eq!(availability.threshold_ms, None);
}

#[test]
fn a_threshold_a_day_does_not_list_counts_the_events_of_the_one_below() {
    // Two histograms with other bounds: the first day tells 250 ms, the
    // second 300 ms. At 300 ms the first day keeps what it kept at 250.
    let days = vec![
        day(20_000, 100, 100, &[(250, 94)]),
        day(20_001, 100, 100, &[(100, 10), (300, 100)]),
    ];

    let proposals = proposed(&[spans("demo-app", "/orders", days)]);

    let latency = one(&proposals, "/orders", SliKind::Latency);
    assert_eq!(latency.threshold_ms, Some(300));
    assert_eq!((latency.good_events, latency.valid_events), (194, 200));
}

#[test]
fn no_latency_sli_when_the_95th_percentile_is_above_every_threshold() {
    let days = vec![day(20_000, 100, 100, &[(100, 50), (50_000, 94)])];

    let proposals = proposed(&[spans("demo-app", "/orders", days)]);

    assert_eq!(proposals.len(), 1, "{proposals:#?}");
    assert_eq!(proposals[0].kind, SliKind::Availability);
}

#[test]
fn no_latency_sli_without_a_timed_event() {
    let days = vec![TrafficDay {
        day: 20_000,
        events: 100,
        available: 100,
        timed: 0,
        within: Vec::new(),
    }];

    let proposals = proposed(&[spans("demo-app", "/orders", days)]);

    assert_eq!(proposals.len(), 1, "{proposals:#?}");
    assert_eq!(proposals[0].kind, SliKind::Availability);
}

#[test]
fn a_proposal_counts_its_events_and_days_and_notes_thin_data() {
    let few = vec![
        day(20_000, 300, 297, &[(100, 300)]),
        day(20_001, 0, 0, &[]),
        day(20_002, 699, 699, &[(100, 699)]),
    ];
    // 6 days of 143 and one of 142: exactly 1,000 events in 7 days.
    let enough: Vec<TrafficDay> = (0..7)
        .map(|n| {
            let events = if n == 0 { 142 } else { 143 };
            day(20_000 + n, events, events, &[(100, events)])
        })
        .collect();
    let traffic = [
        spans("few", "/orders", few),
        spans("enough", "/orders", enough),
    ];

    let proposals = proposed(&traffic);

    let thin = proposals.iter().find(|p| p.service == "few").unwrap();
    assert_eq!((thin.good_events, thin.valid_events), (996, 999));
    assert_eq!(thin.days, 2);
    assert_eq!(thin.notes, [DataNote::FewDays, DataNote::FewEvents]);
    let full = proposals.iter().find(|p| p.service == "enough").unwrap();
    assert_eq!((full.valid_events, full.days), (1_000, 7));
    assert_eq!(full.notes, []);
}

#[test]
fn a_span_proposal_reads_as_the_query_it_stands_for() {
    let traffic = [spans("demo-app", "/orders", week(1_000))];

    let proposals = proposed(&traffic);

    let availability = one(&proposals, "/orders", SliKind::Availability);
    let valid = "entry spans of service \"demo-app\" in environment \"demo\" \
                 with operation \"/orders\"";
    assert_eq!(availability.query.valid, valid);
    assert_eq!(
        availability.query.good,
        format!(
            "{valid} whose status is not Error and whose HTTP status, \
             when set, is below 500"
        )
    );
    let latency = one(&proposals, "/orders", SliKind::Latency);
    assert_eq!(latency.query.valid, valid);
    assert_eq!(
        latency.query.good,
        format!("{valid} that took at most 100 ms")
    );
}

#[test]
fn a_status_bound_is_proposed_only_when_events_carried_a_status() {
    let mut no_status = spans("worker", "orders.process", week(1_000));
    no_status.has_http_status = false;

    let proposals = proposed(&[no_status, spans("demo-app", "/orders", week(1_000))]);

    let worker = one(&proposals, "orders.process", SliKind::Availability);
    assert_eq!(
        worker.slo.sli().good(),
        &GoodEvents::Available {
            http_status_below: None
        }
    );
    assert_eq!(
        worker.query.good,
        "entry spans of service \"worker\" in environment \"demo\" with operation \
         \"orders.process\" whose status is not Error"
    );
    let app = one(&proposals, "/orders", SliKind::Availability);
    assert_eq!(
        app.slo.sli().good(),
        &GoodEvents::Available {
            http_status_below: Some(500)
        }
    );
}

#[test]
fn a_histogram_proposal_reads_its_metric_and_always_bounds_the_status() {
    let mut traffic = spans("demo-app", "/orders", week(1_000));
    traffic.source = EventSource::Metric {
        name: HTTP_SERVER_DURATION.into(),
    };
    traffic.has_http_status = false;
    traffic.environment = None;

    let proposals = proposed(&[traffic]);

    let availability = one(&proposals, "/orders", SliKind::Availability);
    assert_eq!(
        availability.slo.sli().source(),
        &EventSource::Metric {
            name: "http.server.request.duration".into()
        }
    );
    assert_eq!(
        availability.slo.sli().good(),
        &GoodEvents::Available {
            http_status_below: Some(500)
        }
    );
    let valid = "requests of histogram \"http.server.request.duration\" of service \
                 \"demo-app\" with http.route \"/orders\"";
    assert_eq!(availability.query.valid, valid);
    assert_eq!(
        availability.query.good,
        format!("{valid} whose HTTP status is below 500")
    );
    let latency = one(&proposals, "/orders", SliKind::Latency);
    assert_eq!(
        latency.query.good,
        format!("{valid} in the buckets up to 100 ms")
    );
}

#[test]
fn a_proposal_is_an_slo_of_its_service_operation_and_target() {
    let traffic = [spans("demo-app", "/orders", week(1_000))];

    let proposals = proposed(&traffic);

    let availability = one(&proposals, "/orders", SliKind::Availability);
    let slo = &availability.slo;
    assert_eq!(slo.id(), "demo-app-demo-orders-availability");
    assert_eq!(slo.name(), "/orders availability");
    assert_eq!(slo.service(), "demo-app");
    assert_eq!(slo.environment(), Some("demo"));
    assert_eq!(slo.sli().operations(), ["/orders"]);
    assert_eq!(slo.sli().source(), &EventSource::Spans);
    assert_eq!(slo.target(), availability.target);
    assert_eq!(slo.window_days(), 28);
    assert_eq!(slo.alerting(), []);
    let latency = one(&proposals, "/orders", SliKind::Latency);
    assert_eq!(latency.slo.id(), "demo-app-demo-orders-latency");
    assert_eq!(latency.slo.name(), "/orders latency at most 100 ms");
    // The file of a proposal reads back as the same SLO.
    let yaml = slo.to_yaml().unwrap();
    assert_eq!(&SloDefinition::from_yaml(&yaml).unwrap(), slo);
}

#[test]
fn every_id_is_unique_valid_and_at_most_63_characters() {
    let long = format!("/{}", "customers/{customer_id}/accounts/".repeat(3));
    let traffic = [
        spans("demo-app", "/orders/{id}", week(100)),
        spans("demo-app", "/orders/:id", week(100)),
        spans("demo-app", &format!("{long}a"), week(100)),
        spans("demo-app", &format!("{long}b"), week(100)),
        spans("9lives", "/orders", week(100)),
    ];

    let proposals = proposed(&traffic);

    let ids: Vec<&str> = proposals.iter().map(|p| p.slo.id()).collect();
    assert_eq!(ids.len(), 10, "{ids:#?}");
    let mut unique = ids.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), ids.len(), "{ids:#?}");
    assert!(ids.iter().all(|id| id.len() <= 63), "{ids:#?}");
    assert!(
        ids.contains(&"slo-9lives-demo-orders-availability"),
        "{ids:#?}"
    );
    // Two routes that read the same as an id: the second gets a number.
    assert!(
        ids.contains(&"demo-app-demo-orders-id-availability"),
        "{ids:#?}"
    );
    assert!(
        ids.contains(&"demo-app-demo-orders-id-2-availability"),
        "{ids:#?}"
    );
    assert!(ids.contains(&"demo-app-demo-orders-id-latency"), "{ids:#?}");
    assert!(
        ids.contains(&"demo-app-demo-orders-id-2-latency"),
        "{ids:#?}"
    );
    // A long route is cut, and the kind of the SLI stays at the end.
    let cut = "demo-app-demo-customers-customer-id-accounts-custo-availability";
    assert_eq!(cut.len(), 63);
    assert!(ids.contains(&cut), "{ids:#?}");
    assert!(
        ids.contains(&"demo-app-demo-customers-customer-id-accounts-cus-2-availability"),
        "{ids:#?}"
    );
}

#[test]
fn a_proposal_goes_to_json_and_back() {
    let proposals = proposed(&[spans("demo-app", "/orders", week(10))]);

    let json = serde_json::to_value(&proposals).unwrap();

    assert_eq!(json[0]["kind"], "availability");
    assert_eq!(json[0]["environment"], "demo");
    assert_eq!(json[0]["notes"], serde_json::json!(["few_events"]));
    assert_eq!(json[0]["slo"]["id"], "demo-app-demo-orders-availability");
    assert_eq!(json[0]["slo"]["objective"]["window_days"], 28);
    let back: Vec<ProposedSli> = serde_json::from_value(json).unwrap();
    assert_eq!(back, proposals);
}

/// A small seeded generator, as in the SLO definition tests.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }

    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.next() as usize % items.len()]
    }
}

#[test]
fn any_traffic_gives_only_valid_slos_with_targets_never_above_the_days() {
    let names = [
        "/orders",
        "GET /orders/{id}",
        "Ünïcödé /väg",
        "9",
        "-",
        "a b",
        "x".repeat(80).leak(),
        "/health",
        " padded ",
        "",
    ];
    let mut rng = Lcg(7);
    for round in 0..300 {
        // Each operation once: the lake counts an operation in one row a day.
        let traffic: Vec<OperationTraffic> = (0..=rng.next() % 6)
            .map(|n| {
                let days = (0..=rng.next() % 9)
                    .map(|d| {
                        let events = rng.next() % 2_000;
                        let available = rng.next() % (events + 1);
                        let fast = rng.next() % (events + 1);
                        day(d as i64, events, available, &[(100, fast), (300, events)])
                    })
                    .collect();
                let operation = format!("{}{n}", rng.pick(&names));
                let mut traffic = spans(rng.pick(&names), &operation, days);
                traffic.environment = Some(rng.pick(&names).to_string()).filter(|_| round % 3 > 0);
                traffic
            })
            .collect();

        let proposals =
            propose_slis(&traffic).unwrap_or_else(|e| panic!("round {round}: {e}\n{traffic:#?}"));

        for proposal in proposals.iter().filter(|p| p.kind == SliKind::Availability) {
            let of = traffic
                .iter()
                .find(|t| t.service == proposal.service && t.operation == proposal.operation)
                .unwrap();
            let mut ratios: Vec<f64> = of
                .days
                .iter()
                .filter(|d| d.events > 0)
                .map(|d| d.available as f64 / d.events as f64)
                .collect();
            ratios.sort_by(f64::total_cmp);
            let tenth = ratios[ratios.len().div_ceil(10) - 1];
            assert!(
                proposal.target <= tenth && proposal.target < 1.0,
                "round {round}: {proposal:#?}"
            );
        }
        for proposal in &proposals {
            let yaml = proposal.slo.to_yaml().unwrap();
            assert_eq!(SloDefinition::from_yaml(&yaml).unwrap(), proposal.slo);
        }
    }
}

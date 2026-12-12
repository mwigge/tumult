//! `slo suggest`: the SLIs the daemon proposes from the telemetry it
//! holds, each as an SLO for a person to review. It asks the daemon at
//! `--daemon-url` or `TUMULT_DAEMON_URL`, with the token of
//! `TUMULT_DAEMON_TOKEN`; nothing is stored.

use anyhow::{Context, Result};
use tumult_core::slo::{DataNote, ProposedSli};

use crate::commands::manual::Daemon;
use crate::commands::topology::SuggestRange;

/// The route of the daemon that answers `slo suggest`.
const SUGGEST_ROUTE: &str = "/api/slo/suggest";

/// `slo suggest`: the SLIs the daemon proposes for the window `range`, of
/// `service` when given, as text or as the JSON answer of the daemon.
///
/// # Errors
///
/// Returns an error if no daemon is named, the daemon refuses or cannot be
/// reached, or its answer holds no SLIs this client can read.
pub async fn cmd_slo_suggest(
    service: Option<&str>,
    range: SuggestRange,
    json: bool,
    daemon_url: Option<&str>,
) -> Result<()> {
    let mut query = vec![("range", range.as_str().to_string())];
    query.extend(service.map(|service| ("service", service.to_string())));
    let answer = Daemon::connect(daemon_url)?
        .get(SUGGEST_ROUTE, &query)
        .await?;
    if json {
        crate::outln!("{}", serde_json::to_string_pretty(&answer)?);
        return Ok(());
    }
    let slis: Vec<ProposedSli> = serde_json::from_value(answer["slis"].clone())
        .with_context(|| format!("{SUGGEST_ROUTE} answered with SLIs this client cannot read"))?;
    crate::out!("{}", render(range.as_str(), &slis));
    Ok(())
}

/// A share as a percentage with at most one decimal, such as `99.5 %`.
fn percent(share: f64) -> String {
    let text = format!("{:.1}", share * 100.0);
    format!("{} %", text.trim_end_matches(".0"))
}

/// What a note of a proposal says.
fn note(note: DataNote) -> &'static str {
    match note {
        DataNote::FewDays => "fewer than 7 days of data: check the target again later",
        DataNote::FewEvents => "fewer than 1,000 events: one bad event moves the SLI a lot",
    }
}

/// The proposals of the window `range` as text, by service and
/// environment.
fn render(range: &str, slis: &[ProposedSli]) -> String {
    if slis.is_empty() {
        return format!(
            "No SLI to propose: the last {range} hold no entry span or request histogram \
             of a service, other than health checks.\n"
        );
    }
    let mut lines = vec![format!(
        "Proposed SLIs from the telemetry of the last {range}. Each is an SLO to review \
         before you save it."
    )];
    let mut group = None;
    for sli in slis {
        let this = (&sli.service, &sli.environment);
        if group != Some(this) {
            let environment = sli
                .environment
                .as_ref()
                .map_or_else(String::new, |e| format!(" in {e}"));
            lines.push(String::new());
            lines.push(format!("{}{environment}", sli.service));
            group = Some(this);
        }
        lines.push(format!(
            "  {}: target {}, from {} good of {} events in {} {}",
            sli.slo.name(),
            percent(sli.target),
            sli.good_events,
            sli.valid_events,
            sli.days,
            if sli.days == 1 { "day" } else { "days" }
        ));
        lines.push(format!("    SLO id: {}", sli.slo.id()));
        lines.push(format!("    Good: {}", sli.query.good));
        lines.push(format!("    Valid: {}", sli.query.valid));
        lines.extend(
            sli.notes
                .iter()
                .map(|each| format!("    Note: {}", note(*each))),
        );
    }
    lines.push(String::new());
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use tumult_core::slo::{propose_slis, EventSource, OperationTraffic, TrafficDay};

    /// The proposals of one operation of `service` in `environment`, with
    /// `events` events a day on `days` days, all fast and all good.
    fn proposals(
        service: &str,
        environment: Option<&str>,
        days: i64,
        events: u64,
    ) -> Vec<ProposedSli> {
        let traffic = OperationTraffic {
            service: service.into(),
            environment: environment.map(str::to_string),
            operation: "/orders".into(),
            source: EventSource::Spans,
            has_http_status: false,
            days: (0..days)
                .map(|day| TrafficDay {
                    day,
                    events,
                    available: events,
                    timed: events,
                    within: vec![(100, events)],
                })
                .collect(),
        };
        propose_slis(&[traffic]).unwrap()
    }

    #[test]
    fn a_share_is_a_percentage_with_at_most_one_decimal() {
        assert_eq!(percent(0.999), "99.9 %");
        assert_eq!(percent(0.995), "99.5 %");
        assert_eq!(percent(0.99), "99 %");
        assert_eq!(percent(0.9), "90 %");
        assert_eq!(percent(0.01), "1 %");
    }

    #[test]
    fn each_proposal_is_listed_under_its_service_and_environment() {
        let mut slis = proposals("billing", None, 7, 200);
        slis.extend(proposals("demo-app", Some("demo"), 2, 10));

        let text = render("7d", &slis);

        assert_eq!(
            text,
            "Proposed SLIs from the telemetry of the last 7d. Each is an SLO to review \
             before you save it.\n\
             \n\
             billing\n\
             \x20 /orders availability: target 99.9 %, from 1400 good of 1400 events in 7 days\n\
             \x20   SLO id: billing-orders-availability\n\
             \x20   Good: entry spans of service \"billing\" with operation \"/orders\" \
             whose status is not Error\n\
             \x20   Valid: entry spans of service \"billing\" with operation \"/orders\"\n\
             \x20 /orders latency at most 100 ms: target 99.9 %, from 1400 good of 1400 \
             events in 7 days\n\
             \x20   SLO id: billing-orders-latency\n\
             \x20   Good: entry spans of service \"billing\" with operation \"/orders\" \
             that took at most 100 ms\n\
             \x20   Valid: entry spans of service \"billing\" with operation \"/orders\"\n\
             \n\
             demo-app in demo\n\
             \x20 /orders availability: target 99.9 %, from 20 good of 20 events in 2 days\n\
             \x20   SLO id: demo-app-demo-orders-availability\n\
             \x20   Good: entry spans of service \"demo-app\" in environment \"demo\" with \
             operation \"/orders\" whose status is not Error\n\
             \x20   Valid: entry spans of service \"demo-app\" in environment \"demo\" with \
             operation \"/orders\"\n\
             \x20   Note: fewer than 7 days of data: check the target again later\n\
             \x20   Note: fewer than 1,000 events: one bad event moves the SLI a lot\n\
             \x20 /orders latency at most 100 ms: target 99.9 %, from 20 good of 20 events \
             in 2 days\n\
             \x20   SLO id: demo-app-demo-orders-latency\n\
             \x20   Good: entry spans of service \"demo-app\" in environment \"demo\" with \
             operation \"/orders\" that took at most 100 ms\n\
             \x20   Valid: entry spans of service \"demo-app\" in environment \"demo\" with \
             operation \"/orders\"\n\
             \x20   Note: fewer than 7 days of data: check the target again later\n\
             \x20   Note: fewer than 1,000 events: one bad event moves the SLI a lot\n"
        );
    }

    #[test]
    fn one_day_is_one_day() {
        let text = render("24h", &proposals("demo-app", None, 1, 10));

        assert!(
            text.contains(" from 10 good of 10 events in 1 day\n"),
            "{text}"
        );
    }

    #[test]
    fn no_proposal_says_why() {
        assert_eq!(
            render("24h", &[]),
            "No SLI to propose: the last 24h hold no entry span or request histogram \
             of a service, other than health checks.\n"
        );
    }
}

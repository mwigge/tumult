//! Daemon self-observability: process-wide counters and gauges rendered as
//! Prometheus text by `GET /metrics`.
//!
//! Hand-rolled atomics — the workspace carries no metrics facade and the
//! daemon SLIs are a handful of counters, so a new dependency is not
//! justified. Instrumentation lives at the source (run worker, webhook
//! dispatcher, schedule scheduler, GameDay supervisor); tumultd's ops
//! router only renders.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

static RUNS_STARTED: AtomicU64 = AtomicU64::new(0);
static RUNS_COMPLETED: AtomicU64 = AtomicU64::new(0);
static RUNS_FAILED: AtomicU64 = AtomicU64::new(0);
static WEBHOOK_DELIVERED: AtomicU64 = AtomicU64::new(0);
static WEBHOOK_FAILED: AtomicU64 = AtomicU64::new(0);
static WEBHOOK_DEAD_LETTERED: AtomicU64 = AtomicU64::new(0);
/// The messages of alerts, by the place of their result in
/// [`AlertMessage::ALL`].
static ALERT_MESSAGES: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static ALERTS_NOT_KEPT: AtomicU64 = AtomicU64::new(0);
/// What became of the tries of each connector with each feed. Only the file
/// of the operator names them, so the map stays small.
static CONNECTOR_TRIES: Mutex<BTreeMap<(String, String), ConnectorTries>> =
    Mutex::new(BTreeMap::new());
static SCHEDULE_FIRES: AtomicU64 = AtomicU64::new(0);
static SCORE_SNAPSHOTS_SKIPPED: AtomicU64 = AtomicU64::new(0);
static ACTIVE_CAMPAIGNS: AtomicU64 = AtomicU64::new(0);
static SUPERVISOR_TICK_NS: AtomicU64 = AtomicU64::new(0);

fn inc(counter: &AtomicU64) {
    counter.fetch_add(1, Ordering::Relaxed);
}

/// A run began execution (the worker stamped `started`).
pub fn run_started() {
    inc(&RUNS_STARTED);
}

/// A run reached a completed terminal state (passed/deviated/aborted with a
/// journal).
pub fn run_completed() {
    inc(&RUNS_COMPLETED);
}

/// A run failed (validation, dispatch refusal, or the runner errored).
pub fn run_failed() {
    inc(&RUNS_FAILED);
}

/// One webhook event delivered successfully.
pub fn webhook_delivered() {
    inc(&WEBHOOK_DELIVERED);
}

/// One webhook event delivery failed (the event is retried next tick).
pub fn webhook_failed() {
    inc(&WEBHOOK_FAILED);
}

/// `n` webhook events moved to the dead-letter table (permanent loss,
/// recorded in `webhook_dead_letters`).
pub fn webhook_dead_lettered(n: u64) {
    WEBHOOK_DEAD_LETTERED.fetch_add(n, Ordering::Relaxed);
}

/// What became of one message of alerts that another tool sent. The share of
/// `stored` among all but `refused` is the SLI of the receiver: a refused
/// message is a fault of the sender.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlertMessage {
    /// Its alerts are in the lake.
    Stored,
    /// It could not be read, or names another environment than its token.
    Refused,
    /// The daemon was busy: the sender sends it again.
    Busy,
    /// The store failed: the sender sends it again.
    Failed,
}

impl AlertMessage {
    const ALL: [Self; 4] = [Self::Stored, Self::Refused, Self::Busy, Self::Failed];

    /// The value of the label `result`.
    fn as_str(self) -> &'static str {
        match self {
            Self::Stored => "stored",
            Self::Refused => "refused",
            Self::Busy => "busy",
            Self::Failed => "failed",
        }
    }
}

/// One message of alerts ended as `result`.
pub fn alert_message(result: AlertMessage) {
    inc(&ALERT_MESSAGES[result as usize]);
}

/// `n` alerts did not reach the lake: Tumult left them out of a message, or
/// the sender cut them out itself.
pub fn alerts_not_kept(n: u64) {
    ALERTS_NOT_KEPT.fetch_add(n, Ordering::Relaxed);
}

/// Append the counters of the receiver of alerts.
fn push_alerts(out: &mut String) {
    let name = "tumultd_alert_messages_total";
    out.push_str(&format!(
        "# HELP {name} Messages of alerts from other tools, by what became of them.\n\
         # TYPE {name} counter\n"
    ));
    for result in AlertMessage::ALL {
        let count = ALERT_MESSAGES[result as usize].load(Ordering::Relaxed);
        out.push_str(&format!(
            "{name}{{result=\"{}\"}} {count}\n",
            result.as_str()
        ));
    }
    push_counter(
        out,
        "tumultd_alerts_not_kept_total",
        "Alerts left out of a message by Tumult or by the sender.",
        ALERTS_NOT_KEPT.load(Ordering::Relaxed),
    );
}

/// The tries of one connector with one feed.
#[derive(Debug, Clone, Copy, Default)]
struct ConnectorTries {
    good: u64,
    failed: u64,
    last_good_ns: u64,
}

/// A connector tried one feed of its tool, or to send it runs, at `now_ns`.
/// The share of good tries is the SLI of the connector.
pub fn connector_tried(connector: &str, feed: &str, good: bool, now_ns: i64) {
    let mut all = CONNECTOR_TRIES
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let tries = all
        .entry((connector.to_owned(), feed.to_owned()))
        .or_default();
    if good {
        tries.good += 1;
        tries.last_good_ns = u64::try_from(now_ns).unwrap_or_default();
    } else {
        tries.failed += 1;
    }
}

/// Append the counters of the connectors: nothing with no connector.
fn push_connectors(out: &mut String) {
    let all = CONNECTOR_TRIES
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if all.is_empty() {
        return;
    }
    let name = "tumultd_connector_tries_total";
    out.push_str(&format!(
        "# HELP {name} Tries of a connector to read one feed of its tool, by what became of them.\n\
         # TYPE {name} counter\n"
    ));
    for ((connector, feed), tries) in all.iter() {
        for (result, count) in [("good", tries.good), ("failed", tries.failed)] {
            out.push_str(&format!(
                "{name}{{connector=\"{connector}\",feed=\"{feed}\",result=\"{result}\"}} {count}\n"
            ));
        }
    }
    let name = "tumultd_connector_last_good_ns";
    out.push_str(&format!(
        "# HELP {name} Last good try since the start, epoch nanoseconds, 0 before the first.\n\
         # TYPE {name} gauge\n"
    ));
    for ((connector, feed), tries) in all.iter() {
        out.push_str(&format!(
            "{name}{{connector=\"{connector}\",feed=\"{feed}\"}} {}\n",
            tries.last_good_ns
        ));
    }
}

/// A schedule fired a run.
pub fn schedule_fired() {
    inc(&SCHEDULE_FIRES);
}

/// A daily score snapshot was not stored because the default parameters
/// stood in for a refused org file.
pub fn score_snapshot_skipped() {
    inc(&SCORE_SNAPSHOTS_SKIPPED);
}

/// Daily score snapshots skipped since the process started.
#[must_use]
pub fn score_snapshots_skipped_total() -> u64 {
    SCORE_SNAPSHOTS_SKIPPED.load(Ordering::Relaxed)
}

/// Snapshot of campaigns currently advancing (gauge, set each supervisor
/// tick).
pub fn set_active_campaigns(n: u64) {
    ACTIVE_CAMPAIGNS.store(n, Ordering::Relaxed);
}

/// Heartbeat: a supervisor tick ran. Readiness requires this to be non-zero
/// (a supervisor whose task died stops ticking).
pub fn supervisor_tick() {
    SUPERVISOR_TICK_NS.store(crate::now_ns() as u64, Ordering::Relaxed);
}

/// The last supervisor heartbeat (0 = no tick since boot).
#[must_use]
pub fn supervisor_last_tick_ns() -> u64 {
    SUPERVISOR_TICK_NS.load(Ordering::Relaxed)
}

fn push_counter(out: &mut String, name: &str, help: &str, value: u64) {
    out.push_str(&format!(
        "# HELP {name} {help}\n# TYPE {name} counter\n{name} {value}\n"
    ));
}

fn push_gauge(out: &mut String, name: &str, help: &str, value: u64) {
    out.push_str(&format!(
        "# HELP {name} {help}\n# TYPE {name} gauge\n{name} {value}\n"
    ));
}

/// Render every daemon metric in Prometheus text exposition format.
#[must_use]
pub fn render_prometheus() -> String {
    let load = |c: &AtomicU64| c.load(Ordering::Relaxed);
    let mut out = String::new();
    push_counter(
        &mut out,
        "tumultd_runs_started_total",
        "Runs that began execution.",
        load(&RUNS_STARTED),
    );
    push_counter(
        &mut out,
        "tumultd_runs_completed_total",
        "Runs that reached a completed terminal state.",
        load(&RUNS_COMPLETED),
    );
    push_counter(
        &mut out,
        "tumultd_runs_failed_total",
        "Runs that failed.",
        load(&RUNS_FAILED),
    );
    push_counter(
        &mut out,
        "tumultd_webhook_deliveries_succeeded_total",
        "Webhook events delivered successfully.",
        load(&WEBHOOK_DELIVERED),
    );
    push_counter(
        &mut out,
        "tumultd_webhook_deliveries_failed_total",
        "Webhook event deliveries that failed (retried until dead-lettered).",
        load(&WEBHOOK_FAILED),
    );
    push_counter(
        &mut out,
        "tumultd_webhook_dead_letters_total",
        "Webhook events abandoned to the dead-letter table.",
        load(&WEBHOOK_DEAD_LETTERED),
    );
    push_counter(
        &mut out,
        "tumultd_schedule_fires_total",
        "Schedule fires.",
        load(&SCHEDULE_FIRES),
    );
    push_counter(
        &mut out,
        "tumultd_malformed_entity_ids_total",
        "Resources received with a malformed ict.entity.id.",
        tumult_otlp::common::malformed_entity_ids_total(),
    );
    push_counter(
        &mut out,
        "tumultd_score_snapshots_skipped_total",
        "Daily score snapshots not stored while defaults stood in for a refused org file.",
        load(&SCORE_SNAPSHOTS_SKIPPED),
    );
    push_alerts(&mut out);
    push_connectors(&mut out);
    crate::entity_events::render_prometheus(&mut out);
    push_gauge(
        &mut out,
        "tumultd_active_campaigns",
        "GameDay campaigns currently advancing.",
        load(&ACTIVE_CAMPAIGNS),
    );
    push_gauge(
        &mut out,
        "tumultd_supervisor_last_tick_ns",
        "Last supervisor tick (heartbeat), epoch nanoseconds.",
        load(&SUPERVISOR_TICK_NS),
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nothing else in this test binary skips a snapshot: the count is exact.
    #[test]
    fn a_skipped_score_snapshot_is_counted_and_rendered() {
        let before = score_snapshots_skipped_total();
        score_snapshot_skipped();
        score_snapshot_skipped();
        assert_eq!(score_snapshots_skipped_total(), before + 2);
        let text = render_prometheus();
        let line = format!("tumultd_score_snapshots_skipped_total {}\n", before + 2);
        assert!(text.contains(&line), "{text}");
        assert!(
            text.contains("# TYPE tumultd_score_snapshots_skipped_total counter"),
            "{text}"
        );
    }

    /// Nothing else in this test binary receives alerts: the counts are
    /// exact.
    #[test]
    fn each_message_of_alerts_is_counted_by_what_became_of_it() {
        for (result, times) in [
            (AlertMessage::Stored, 4),
            (AlertMessage::Refused, 3),
            (AlertMessage::Busy, 2),
            (AlertMessage::Failed, 1),
        ] {
            (0..times).for_each(|_| alert_message(result));
        }
        alerts_not_kept(5);
        let text = render_prometheus();
        for line in [
            "# TYPE tumultd_alert_messages_total counter",
            "tumultd_alert_messages_total{result=\"stored\"} 4",
            "tumultd_alert_messages_total{result=\"refused\"} 3",
            "tumultd_alert_messages_total{result=\"busy\"} 2",
            "tumultd_alert_messages_total{result=\"failed\"} 1",
            "tumultd_alerts_not_kept_total 5",
        ] {
            assert!(text.lines().any(|l| l == line), "{line}: {text}");
        }
    }

    /// Nothing else in this test binary has a connector: the counts are
    /// exact.
    #[test]
    fn each_try_of_a_connector_is_counted_and_the_last_good_one_has_its_time() {
        connector_tried("lab", "calls", false, 5);
        connector_tried("lab", "alerts", true, 7);
        connector_tried("lab", "alerts", true, 9);
        connector_tried("lab", "alerts", false, 11);
        let text = render_prometheus();
        for line in [
            "# TYPE tumultd_connector_tries_total counter",
            "tumultd_connector_tries_total{connector=\"lab\",feed=\"alerts\",result=\"good\"} 2",
            "tumultd_connector_tries_total{connector=\"lab\",feed=\"alerts\",result=\"failed\"} 1",
            "tumultd_connector_tries_total{connector=\"lab\",feed=\"calls\",result=\"good\"} 0",
            "# TYPE tumultd_connector_last_good_ns gauge",
            "tumultd_connector_last_good_ns{connector=\"lab\",feed=\"alerts\"} 9",
            "tumultd_connector_last_good_ns{connector=\"lab\",feed=\"calls\"} 0",
        ] {
            assert!(text.lines().any(|l| l == line), "{line}: {text}");
        }
    }

    #[test]
    fn render_emits_prometheus_text_for_every_metric() {
        webhook_delivered();
        webhook_dead_lettered(2);
        set_active_campaigns(3);
        supervisor_tick();
        let text = render_prometheus();
        for name in [
            "tumultd_runs_started_total",
            "tumultd_runs_completed_total",
            "tumultd_runs_failed_total",
            "tumultd_webhook_deliveries_succeeded_total",
            "tumultd_webhook_deliveries_failed_total",
            "tumultd_webhook_dead_letters_total",
            "tumultd_schedule_fires_total",
            "tumultd_malformed_entity_ids_total",
            "tumultd_score_snapshots_skipped_total",
            "tumultd_entity_events_total",
            "tumultd_entity_events_dropped_total",
            "tumultd_entity_versions_pruned_total",
            "tumultd_entity_evictions_total",
            "tumultd_entity_versions",
            "tumultd_active_campaigns",
            "tumultd_supervisor_last_tick_ns",
        ] {
            assert!(text.contains(&format!("# TYPE {name}")), "{name}: {text}");
        }
        assert!(text.contains("tumultd_active_campaigns 3"), "{text}");
        assert!(
            text.contains("tumultd_webhook_dead_letters_total 2"),
            "{text}"
        );
        assert!(supervisor_last_tick_ns() > 0);
    }
}

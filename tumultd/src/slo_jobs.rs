//! The SLO day job: for each SLO in use, count the good and the valid
//! events of each UTC day of its window, and store in `slo_daily` the days
//! the lake does not hold yet and the days that now have more valid events.
//!
//! The job runs at start, which fills the days missed while the daemon was
//! down, again as soon as a new UTC day is complete, and once an hour
//! ([`RECOUNT`]). A day is complete [`DAY_SETTLE`](tumult_lake::DAY_SETTLE)
//! after it ends, so the spans that exporters still held at midnight are
//! in. Each pass counts every day of the window again, so telemetry that
//! arrives after its day was counted (a backlog of a collector, an import
//! of old spans, an SLO saved before its telemetry came) enters the SLO
//! within the hour. A count with no more valid events than the lake holds
//! changes nothing: a day keeps its events when its spans are gone.
//!
//! The counts are read on a read-only connection, beside the writer; the
//! writer only stores the days that changed, in one short transaction for
//! each SLO. A pass that runs again, or a restart, stores nothing twice.
//!
//! An SLO in use is the newest version of each SLO, a draft or active; a
//! retired SLO is no longer counted. A new version fills its window of
//! days from the telemetry still in the lake.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use tokio_util::sync::CancellationToken;
use tumult_core::compliance::truncated;
use tumult_ingest::{Batch, IngestWriter};
use tumult_lake::{last_complete_day, SloDay, SloDayKey, SloStatus, Store, Writer};
use tumult_otel::logging::err;

use crate::score_jobs::until_cancelled;

/// A new complete day is noticed, and counted, within this time.
pub(crate) const DAY_CHECK: Duration = Duration::from_secs(60);

/// The job counts the windows again this long after the last pass ended,
/// so telemetry that came late enters the SLO.
pub(crate) const RECOUNT: Duration = Duration::from_secs(3_600);

/// Most bytes of an error in one log event.
const LOG_VALUE_MAX_LEN: usize = 512;

/// What the SLO day job needs from the daemon's configuration.
#[derive(Clone)]
pub(crate) struct SloJobs {
    pub db_path: PathBuf,
    /// How often the job looks whether a new UTC day is complete.
    pub day_check: Duration,
    /// The wall clock, in nanoseconds since the Unix epoch.
    pub now: fn() -> i64,
}

/// The days of one SLO version still to store.
type Pending = Vec<(SloDayKey, Vec<SloDay>)>;

/// Count every day of the window up to `last_day` of each SLO in use, and
/// keep the days the lake does not hold, or holds with fewer valid events.
fn count_new(db_path: &Path, last_day: i64) -> Result<Pending> {
    let reader = Store::at(db_path)
        .read_only()
        .context("open store read-only")?;
    let mut pending = Vec::new();
    for stored in reader.current_slos().context("read the SLOs")? {
        if stored.status == SloStatus::Retired {
            continue;
        }
        let key = SloDayKey::of(&stored);
        let first_day = last_day - i64::from(stored.definition.window_days()) + 1;
        let held: BTreeMap<i64, u64> = reader
            .slo_days(&key, first_day, last_day)
            .with_context(|| format!("read the days of {}", key.slo_id))?
            .iter()
            .map(|day| (day.day, day.counts.valid()))
            .collect();
        let days: Vec<SloDay> = reader
            .count_slo_days(&stored.definition, first_day, last_day)
            .with_context(|| format!("count the days of {}", key.slo_id))?
            .into_iter()
            .filter(|day| {
                held.get(&day.day)
                    .is_none_or(|valid| day.counts.valid() > *valid)
            })
            .collect();
        if days.is_empty() {
            continue;
        }
        pending.push((key, days));
    }
    Ok(pending)
}

/// Count the days of every SLO in use up to the last day complete at
/// `now_ns`, and store those the lake does not hold or that now have more
/// valid events. Returns how many days were stored.
async fn store_new_days(jobs: &SloJobs, ingest: &IngestWriter, now_ns: i64) -> Result<usize> {
    let db = jobs.db_path.clone();
    let last_day = last_complete_day(now_ns);
    let pending = tokio::task::spawn_blocking(move || count_new(&db, last_day))
        .await
        .context("count the SLO days")??;
    if pending.is_empty() {
        return Ok(0);
    }
    let stored = Arc::new(AtomicUsize::new(0));
    let total = Arc::clone(&stored);
    ingest
        .write(Batch::Store(Box::new(move |writer: &Writer| {
            for (key, days) in &pending {
                total.fetch_add(writer.store_slo_days(key, days, now_ns)?, Ordering::Relaxed);
            }
            Ok(())
        })))
        .await
        .context("store the SLO days")?;
    Ok(stored.load(Ordering::Relaxed))
}

/// One pass at `now_ns`. `false` when it failed and the days are still to
/// store.
async fn store_new_days_logged(jobs: &SloJobs, ingest: &IngestWriter, now_ns: i64) -> bool {
    match store_new_days(jobs, ingest, now_ns).await {
        Ok(days) => {
            tracing::info!(
                name: "slo.days.stored",
                { resilience.slo.days = days },
                "SLO days stored"
            );
            true
        }
        Err(e) => {
            tracing::warn!(
                name: "slo.days.failed",
                {
                    error.type = "slo_days_failed",
                    error.message = ?truncated(&err(&e).to_string(), LOG_VALUE_MAX_LEN),
                },
                "SLO days not stored; the next day check tries again"
            );
            false
        }
    }
}

/// The last pass that ended well: the last complete day it counted to, and
/// when it ran, in nanoseconds since the Unix epoch.
#[derive(Debug, Clone, Copy)]
struct Counted {
    to_day: i64,
    at_ns: i64,
}

/// Whether a pass is due at `now_ns`: no pass ended yet, a new UTC day is
/// complete since the last one, or [`RECOUNT`] went by since it ran.
fn pass_due(last: Option<Counted>, now_ns: i64) -> bool {
    let Some(last) = last else {
        return true;
    };
    let recount_ns = i64::try_from(RECOUNT.as_nanos()).unwrap_or(i64::MAX);
    last.to_day != last_complete_day(now_ns) || now_ns.saturating_sub(last.at_ns) >= recount_ns
}

/// Spawn the SLO day job: one pass at once, one each time the day check
/// finds a complete day that no pass ended for, and one when [`RECOUNT`]
/// went by since the last pass. A pass that failed is tried again on the
/// next day check. The task holds an `IngestWriter` clone, so it stops on
/// `shutdown`, giving up a running pass, and the returned handle is
/// awaited before the daemon drains the writer channel.
pub(crate) fn spawn_slo_jobs(
    jobs: SloJobs,
    ingest: IngestWriter,
    shutdown: CancellationToken,
) -> tokio::task::JoinHandle<()> {
    tracing::info!(
        name: "slo.days.enabled",
        { slo.days.check_s = jobs.day_check.as_secs() },
        "SLO day job enabled"
    );
    tokio::spawn(async move {
        let mut last: Option<Counted> = None;
        // The first tick is at once: the pass at start.
        let mut day_watch = tokio::time::interval(jobs.day_check);
        loop {
            let now = tokio::select! {
                _ = day_watch.tick() => (jobs.now)(),
                () = shutdown.cancelled() => break,
            };
            if !pass_due(last, now) {
                continue;
            }
            let Some(ended) =
                until_cancelled(store_new_days_logged(&jobs, &ingest, now), &shutdown).await
            else {
                break;
            };
            if ended {
                last = Some(Counted {
                    to_day: last_complete_day(now),
                    at_ns: now,
                });
            }
        }
        tracing::info!(name: "slo.days.stopping", "SLO day job stopping (shutdown)");
    })
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicI64;

    use tumult_core::slo::SloDefinition;
    use tumult_lake::{SpanRow, DAY_SETTLE};

    use super::*;

    const DAY_NS: i64 = 86_400 * 1_000_000_000;
    const HOUR_NS: i64 = 3_600 * 1_000_000_000;
    /// 2027-01-15, as days since the Unix epoch.
    const DAY: i64 = 20_833;

    /// An SLO of demo-app over the last 7 days.
    const ORDERS: &str = "\
id: orders-availability
name: Orders answer
service: demo-app
sli:
  kind: availability
  source: spans
objective:
  target: 0.99
  window_days: 7
";

    struct Daemon {
        _dir: tempfile::TempDir,
        store: Store,
        jobs: SloJobs,
        ingest: IngestWriter,
        writer_task: tokio::task::JoinHandle<()>,
    }

    impl Daemon {
        async fn stop(self) {
            drop(self.ingest);
            wait(self.writer_task, "writer").await;
        }

        /// Keep the SLO of the demo with `status`, as a new version.
        fn save(&self, status: SloStatus) {
            let slo = SloDefinition::from_yaml(ORDERS).unwrap();
            self.store
                .writer()
                .unwrap()
                .save_slo(&slo, status, "alice", 1_000)
                .unwrap();
        }

        /// The days the lake holds for version `version` of the SLO.
        fn days(&self, version: i64) -> Vec<(i64, u64, u64)> {
            let key = SloDayKey {
                slo_id: "orders-availability".into(),
                version,
                environment: None,
            };
            self.store
                .read_only()
                .unwrap()
                .slo_days(&key, DAY - 100, DAY + 100)
                .unwrap()
                .iter()
                .map(|day| (day.day, day.counts.good(), day.counts.valid()))
                .collect()
        }

        async fn pass(&self, now_ns: i64) -> usize {
            store_new_days(&self.jobs, &self.ingest, now_ns)
                .await
                .unwrap()
        }
    }

    fn daemon(now: fn() -> i64) -> Daemon {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("k.duckdb");
        let store = Store::open(&db_path).unwrap();
        let (ingest, writer_task) = IngestWriter::spawn(store.writer().unwrap(), 8);
        Daemon {
            _dir: dir,
            store,
            jobs: SloJobs {
                db_path,
                day_check: DAY_CHECK,
                now,
            },
            ingest,
            writer_task,
        }
    }

    /// A server span of demo-app, `hour` hours into the day `on`.
    fn span(id: &str, on: i64, hour: i64, failed: bool) -> SpanRow {
        SpanRow {
            ts_ns: on * DAY_NS + hour * HOUR_NS,
            trace_id: format!("trace-{id}"),
            span_id: id.into(),
            span_name: "GET /orders".into(),
            span_kind: "Server".into(),
            status_code: if failed { "Error" } else { "Ok" }.into(),
            service_name: "demo-app".into(),
            events: "[]".into(),
            ..SpanRow::default()
        }
    }

    /// Three good spans and one failed on `DAY`, one failed on `DAY - 3`,
    /// and one good on `DAY + 1`.
    fn seed(d: &Daemon) {
        let spans = [
            span("a", DAY, 1, false),
            span("b", DAY, 2, false),
            span("c", DAY, 3, true),
            span("d", DAY, 23, false),
            span("e", DAY - 3, 5, true),
            span("f", DAY + 1, 5, false),
        ];
        d.store.writer().unwrap().insert_spans(&spans).unwrap();
    }

    /// Just after the day `day` became complete.
    fn after(day: i64) -> i64 {
        (day + 1) * DAY_NS + i64::try_from(DAY_SETTLE.as_nanos()).unwrap() + 1
    }

    async fn wait(task: tokio::task::JoinHandle<()>, what: &str) {
        tokio::time::timeout(Duration::from_secs(10), task)
            .await
            .unwrap_or_else(|_| panic!("{what} did not finish"))
            .unwrap_or_else(|e| panic!("{what} panicked: {e}"));
    }

    /// Poll until `done` holds; panic with `what` after a minute.
    async fn eventually(what: &str, mut done: impl FnMut() -> bool) {
        let deadline = std::time::Instant::now() + Duration::from_secs(60);
        while !done() {
            assert!(std::time::Instant::now() < deadline, "{what}");
            // sleep: the interval of this bounded poll
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }

    #[tokio::test]
    async fn a_pass_stores_each_day_of_the_window_once() {
        let d = daemon(scope_clock);
        seed(&d);
        d.save(SloStatus::Active);

        assert_eq!(d.pass(after(DAY)).await, 7);

        let mut want: Vec<(i64, u64, u64)> = (DAY - 6..=DAY).map(|day| (day, 0, 0)).collect();
        want[3] = (DAY - 3, 0, 1);
        want[6] = (DAY, 3, 4);
        assert_eq!(d.days(1), want, "the spans of the next day wait for it");

        assert_eq!(
            d.pass(after(DAY) + HOUR_NS).await,
            0,
            "a second pass stores nothing"
        );
        assert_eq!(d.days(1), want);
        d.stop().await;
    }

    #[tokio::test]
    async fn a_day_that_has_not_settled_is_counted_on_a_later_pass() {
        let d = daemon(scope_clock);
        seed(&d);
        d.save(SloStatus::Active);
        let settling = (DAY + 1) * DAY_NS + HOUR_NS / 60;

        assert_eq!(d.pass(settling).await, 7);
        assert_eq!(d.days(1).last(), Some(&(DAY - 1, 0, 0)));

        assert_eq!(d.pass(after(DAY)).await, 1);
        assert_eq!(d.days(1).last(), Some(&(DAY, 3, 4)));
        d.stop().await;
    }

    #[tokio::test]
    async fn a_day_missing_from_the_lake_is_filled_on_the_next_pass() {
        let d = daemon(scope_clock);
        seed(&d);
        d.save(SloStatus::Active);
        d.pass(after(DAY)).await;
        let kept = d.days(1);
        d.store
            .writer()
            .unwrap()
            .execute(
                "DELETE FROM slo_daily WHERE as_of = DATE '1970-01-01' + CAST(? AS INTEGER)",
                [DAY - 3],
            )
            .unwrap();

        assert_eq!(d.pass(after(DAY)).await, 1);

        assert_eq!(d.days(1), kept);
        d.stop().await;
    }

    #[tokio::test]
    async fn a_draft_is_counted_and_a_retired_slo_is_not() {
        let d = daemon(scope_clock);
        seed(&d);
        d.save(SloStatus::Draft);
        assert_eq!(d.pass(after(DAY)).await, 7);

        d.save(SloStatus::Retired);
        assert_eq!(d.pass(after(DAY + 1)).await, 0);

        assert_eq!(d.days(2), []);
        assert_eq!(d.days(1).len(), 7, "the days of the draft stay");
        d.stop().await;
    }

    /// A new version is counted on its own: its window is filled again
    /// from the spans, and the days of the version before stay.
    #[tokio::test]
    async fn a_new_version_fills_its_own_window() {
        let d = daemon(scope_clock);
        seed(&d);
        d.save(SloStatus::Draft);
        d.pass(after(DAY)).await;

        d.save(SloStatus::Active);
        assert_eq!(d.pass(after(DAY)).await, 7);

        assert_eq!(d.days(2), d.days(1));
        d.stop().await;
    }

    /// Spans that arrive after their day was counted, such as a backlog of
    /// a collector or an import of old spans, enter the SLO on the next
    /// pass. A pass that finds nothing new stores nothing.
    #[tokio::test]
    async fn spans_that_arrive_after_their_day_was_counted_enter_on_the_next_pass() {
        let d = daemon(scope_clock);
        seed(&d);
        d.save(SloStatus::Active);
        d.pass(after(DAY)).await;
        let late = [span("g", DAY - 3, 6, false), span("h", DAY - 5, 1, true)];
        d.store.writer().unwrap().insert_spans(&late).unwrap();

        assert_eq!(d.pass(after(DAY) + HOUR_NS).await, 2);

        let days = d.days(1);
        assert_eq!(days[1], (DAY - 5, 0, 1));
        assert_eq!(days[3], (DAY - 3, 1, 2));
        assert_eq!(days[6], (DAY, 3, 4), "a day with no late span stays");
        assert_eq!(d.pass(after(DAY) + 2 * HOUR_NS).await, 0);
        d.stop().await;
    }

    /// A day whose spans are gone keeps the events it counted.
    #[tokio::test]
    async fn a_day_whose_spans_are_gone_keeps_its_count() {
        let d = daemon(scope_clock);
        seed(&d);
        d.save(SloStatus::Active);
        d.pass(after(DAY)).await;
        let kept = d.days(1);
        d.store
            .writer()
            .unwrap()
            .execute("DELETE FROM spans", [])
            .unwrap();

        assert_eq!(d.pass(after(DAY) + HOUR_NS).await, 0);

        assert_eq!(d.days(1), kept);
        d.stop().await;
    }

    /// A count that finds the days the lake holds sends no day to the
    /// writer.
    #[tokio::test]
    async fn a_count_of_a_window_the_lake_holds_has_no_day_to_store() {
        let d = daemon(scope_clock);
        seed(&d);
        d.save(SloStatus::Active);
        d.pass(after(DAY)).await;

        let pending = count_new(&d.jobs.db_path, DAY).unwrap();

        assert!(pending.is_empty(), "{pending:?}");
        d.stop().await;
    }

    #[test]
    fn a_pass_is_due_at_start_on_a_new_day_and_an_hour_after_the_last() {
        let hour = i64::try_from(RECOUNT.as_nanos()).unwrap();
        let at = after(DAY);
        let last = Some(Counted {
            to_day: DAY,
            at_ns: at,
        });
        let a_minute_before = Counted {
            to_day: DAY - 1,
            at_ns: at - 60 * 1_000_000_000,
        };

        assert!(pass_due(None, at), "the pass at start");
        assert!(!pass_due(last, at + hour - 1));
        assert!(pass_due(last, at + hour));
        assert!(pass_due(Some(a_minute_before), at), "a new day");
    }

    /// A pass that cannot read the lake ends as failed, so the job tries
    /// the day again on its next day check; a pass that stored ends well.
    #[tokio::test]
    async fn a_pass_that_cannot_read_the_lake_ends_as_failed() {
        let d = daemon(scope_clock);
        seed(&d);
        d.save(SloStatus::Active);
        let mut broken = d.jobs.clone();
        broken.db_path = d._dir.path().join("missing.duckdb");

        assert!(!store_new_days_logged(&broken, &d.ingest, after(DAY)).await);
        assert_eq!(d.days(1), []);

        assert!(store_new_days_logged(&d.jobs, &d.ingest, after(DAY)).await);
        assert_eq!(d.days(1).len(), 7);
        d.stop().await;
    }

    /// The clock of a test that spawns no job: each pass is given its time.
    fn scope_clock() -> i64 {
        crate::score_jobs::now_ns()
    }

    static CLOCK: AtomicI64 = AtomicI64::new(0);

    fn clock() -> i64 {
        CLOCK.load(Ordering::SeqCst)
    }

    #[tokio::test]
    async fn the_job_counts_at_start_and_again_when_a_new_day_is_complete() {
        CLOCK.store(after(DAY), Ordering::SeqCst);
        let mut d = daemon(clock);
        d.jobs.day_check = Duration::from_millis(20);
        seed(&d);
        d.save(SloStatus::Active);
        let shutdown = CancellationToken::new();

        let task = spawn_slo_jobs(d.jobs.clone(), d.ingest.clone(), shutdown.clone());

        eventually("the days are not counted at start", || d.days(1).len() == 7).await;
        CLOCK.store(after(DAY + 1), Ordering::SeqCst);
        eventually("the new day is not counted", || {
            d.days(1).last() == Some(&(DAY + 1, 1, 1))
        })
        .await;
        assert_eq!(d.days(1).len(), 8);

        shutdown.cancel();
        wait(task, "SLO day job").await;
        d.stop().await;
    }

    static LATE_CLOCK: AtomicI64 = AtomicI64::new(0);

    fn late_clock() -> i64 {
        LATE_CLOCK.load(Ordering::SeqCst)
    }

    /// The job counts the window again each hour, so spans that arrive
    /// late enter the SLO on the same day.
    #[tokio::test]
    async fn the_job_counts_the_window_again_each_hour() {
        LATE_CLOCK.store(after(DAY), Ordering::SeqCst);
        let mut d = daemon(late_clock);
        d.jobs.day_check = Duration::from_millis(20);
        seed(&d);
        d.save(SloStatus::Active);
        let shutdown = CancellationToken::new();

        let task = spawn_slo_jobs(d.jobs.clone(), d.ingest.clone(), shutdown.clone());

        eventually("the days are not counted at start", || d.days(1).len() == 7).await;
        let late = [span("g", DAY - 3, 6, false)];
        d.store.writer().unwrap().insert_spans(&late).unwrap();
        LATE_CLOCK.store(after(DAY) + HOUR_NS, Ordering::SeqCst);
        eventually("the late span is not counted", || {
            d.days(1).get(3) == Some(&(DAY - 3, 1, 2))
        })
        .await;
        assert_eq!(d.days(1).len(), 7, "no day is added");

        shutdown.cancel();
        wait(task, "SLO day job").await;
        d.stop().await;
    }
}

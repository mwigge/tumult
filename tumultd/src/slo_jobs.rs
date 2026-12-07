//! The SLO day job: for each SLO in use, count the good and the valid
//! events of each UTC day of its window that the lake does not hold yet,
//! and store them in `slo_daily`.
//!
//! The job runs at start, which fills the days missed while the daemon was
//! down, and again as soon as a new UTC day is complete. A day is complete
//! [`SETTLE`] after it ends, so the spans that exporters still held at
//! midnight are in. The counts are read on a read-only connection, beside
//! the writer; the writer only stores the counted days, in one short
//! transaction for each SLO. A day is stored once, so a pass that runs
//! again, or a restart, stores nothing twice.
//!
//! An SLO in use is the newest version of each SLO, a draft or active; a
//! retired SLO is no longer counted. A new version fills its window of
//! days from the telemetry still in the lake.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use tokio_util::sync::CancellationToken;
use tumult_core::compliance::truncated;
use tumult_ingest::{Batch, IngestWriter};
use tumult_lake::{SloDay, SloDayKey, SloStatus, Store, Writer};
use tumult_otel::logging::err;

use crate::score_jobs::until_cancelled;

/// A day is counted this long after it ends.
pub(crate) const SETTLE: Duration = Duration::from_secs(600);
/// A new complete day is noticed, and counted, within this time.
pub(crate) const DAY_CHECK: Duration = Duration::from_secs(60);

const DAY_NS: i64 = 86_400 * 1_000_000_000;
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

/// The last UTC day, as days since the Unix epoch, that is complete at
/// `now_ns`: it ended at least [`SETTLE`] ago.
fn last_complete_day(now_ns: i64) -> i64 {
    let settle_ns = i64::try_from(SETTLE.as_nanos()).unwrap_or(i64::MAX);
    now_ns.saturating_sub(settle_ns).div_euclid(DAY_NS) - 1
}

/// The days of one SLO version still to store.
type Pending = Vec<(SloDayKey, Vec<SloDay>)>;

/// Count the days up to `last_day` of every SLO in use that the lake does
/// not hold.
fn count_missing(db_path: &Path, last_day: i64) -> Result<Pending> {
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
        let held: BTreeSet<i64> = reader
            .slo_days(&key, first_day, last_day)
            .with_context(|| format!("read the days of {}", key.slo_id))?
            .iter()
            .map(|day| day.day)
            .collect();
        let missing: Vec<i64> = (first_day..=last_day)
            .filter(|day| !held.contains(day))
            .collect();
        let (Some(&from), Some(&to)) = (missing.first(), missing.last()) else {
            continue;
        };
        let days = reader
            .count_slo_days(&stored.definition, from, to)
            .with_context(|| format!("count the days of {}", key.slo_id))?
            .into_iter()
            .filter(|day| !held.contains(&day.day))
            .collect();
        pending.push((key, days));
    }
    Ok(pending)
}

/// Count the days of every SLO in use up to the last day complete at
/// `now_ns` that the lake does not hold, and store them. Returns how many
/// days were stored.
async fn store_missing_days(jobs: &SloJobs, ingest: &IngestWriter, now_ns: i64) -> Result<usize> {
    let db = jobs.db_path.clone();
    let last_day = last_complete_day(now_ns);
    let pending = tokio::task::spawn_blocking(move || count_missing(&db, last_day))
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
async fn store_missing_days_logged(jobs: &SloJobs, ingest: &IngestWriter, now_ns: i64) -> bool {
    match store_missing_days(jobs, ingest, now_ns).await {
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

/// Spawn the SLO day job: one pass at once, and one each time the day
/// check finds a complete day that no pass ended for. A pass that failed
/// is tried again on the next day check. The task holds an `IngestWriter`
/// clone, so it stops on `shutdown`, giving up a running pass, and the
/// returned handle is awaited before the daemon drains the writer channel.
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
        // The last complete day a pass ended for.
        let mut counted_to: Option<i64> = None;
        // The first tick is at once: the pass at start.
        let mut day_watch = tokio::time::interval(jobs.day_check);
        loop {
            let now = tokio::select! {
                _ = day_watch.tick() => (jobs.now)(),
                () = shutdown.cancelled() => break,
            };
            let last_day = last_complete_day(now);
            if counted_to == Some(last_day) {
                continue;
            }
            let Some(ended) =
                until_cancelled(store_missing_days_logged(&jobs, &ingest, now), &shutdown).await
            else {
                break;
            };
            if ended {
                counted_to = Some(last_day);
            }
        }
        tracing::info!(name: "slo.days.stopping", "SLO day job stopping (shutdown)");
    })
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicI64;

    use tumult_core::slo::SloDefinition;
    use tumult_lake::SpanRow;

    use super::*;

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
            store_missing_days(&self.jobs, &self.ingest, now_ns)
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
        (day + 1) * DAY_NS + i64::try_from(SETTLE.as_nanos()).unwrap() + 1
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

    #[test]
    fn a_day_is_complete_once_it_ended_and_settled() {
        let settle_ns = i64::try_from(SETTLE.as_nanos()).unwrap();
        assert_eq!(last_complete_day((DAY + 1) * DAY_NS + settle_ns), DAY);
        assert_eq!(
            last_complete_day((DAY + 1) * DAY_NS + settle_ns - 1),
            DAY - 1
        );
        assert_eq!(last_complete_day((DAY + 1) * DAY_NS), DAY - 1);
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

    /// A pass that cannot read the lake ends as failed, so the job tries
    /// the day again on its next day check; a pass that stored ends well.
    #[tokio::test]
    async fn a_pass_that_cannot_read_the_lake_ends_as_failed() {
        let d = daemon(scope_clock);
        seed(&d);
        d.save(SloStatus::Active);
        let mut broken = d.jobs.clone();
        broken.db_path = d._dir.path().join("missing.duckdb");

        assert!(!store_missing_days_logged(&broken, &d.ingest, after(DAY)).await);
        assert_eq!(d.days(1), []);

        assert!(store_missing_days_logged(&d.jobs, &d.ingest, after(DAY)).await);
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
}

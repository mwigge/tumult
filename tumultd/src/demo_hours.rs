//! The made-up hours of a demo, so the page Performance shows something on the
//! first day ([`tumult_api::made_up_hours`]). Only a daemon with the sign-in of
//! a demo starts this job. It writes at the start and once an hour, each time
//! all of them in the place of those before, so a second start adds none and
//! the hours never get old.

use std::time::Duration;

use anyhow::{Context, Result};
use tokio_util::sync::CancellationToken;
use tumult_ingest::{Batch, IngestWriter};
use tumult_lake::Writer;
use tumult_otel::logging::err;

use crate::score_jobs::until_cancelled;

/// A series is silent after three hours with no new one.
const EVERY: Duration = Duration::from_secs(3_600);

async fn write_hours(ingest: &IngestWriter, now_ns: i64) -> Result<()> {
    let hours = tumult_api::made_up_hours(now_ns);
    ingest
        .write(Batch::Store(Box::new(move |writer: &Writer| {
            writer.replace_hours(
                tumult_api::MADE_UP_SOURCE,
                crate::sign_in::DEMO,
                &hours,
                now_ns,
            )
        })))
        .await
        .context("store the made-up hours")
}

/// Spawn the job. It holds an `IngestWriter` clone, so it stops on `shutdown`,
/// and the daemon waits for it before it drains the writer channel.
pub(crate) fn spawn_demo_hours(
    ingest: IngestWriter,
    shutdown: CancellationToken,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut hourly = tokio::time::interval(EVERY);
        loop {
            tokio::select! {
                _ = hourly.tick() => {}
                () = shutdown.cancelled() => break,
            }
            let now_ns = crate::score_jobs::now_ns();
            let Some(written) = until_cancelled(write_hours(&ingest, now_ns), &shutdown).await
            else {
                break;
            };
            match written {
                Ok(()) => tracing::info!(
                    name: "demo.hours.written",
                    "the made-up hours of the demo are up to date"
                ),
                Err(e) => tracing::warn!(
                    name: "demo.hours.failed",
                    { error.type = "demo_hours_failed", error.message = %err(&e) },
                    "the made-up hours of the demo were not written; the next try is in an hour"
                ),
            }
        }
    })
}

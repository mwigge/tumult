//! What a daemon that is told to stop does about its runs.
//!
//! A run has a fault to undo, so the daemon waits until each one ended. That
//! can take as long as the run does, and Krönika is closed already. So the
//! daemon says which runs it waits for, and a second signal ends them: each
//! rolls back, as with Stop on its page.

use std::time::Duration;

use tokio_util::sync::CancellationToken;
use tumult_ingest::runs::StopError;
use tumult_ingest::RunQueue;

/// How often the daemon looks whether its runs ended.
const LOOK: Duration = Duration::from_millis(200);

/// Wait until every run of `queue` ended, once a signal told the daemon to
/// stop. It returns at once when `shutdown` comes with no signal: a listener
/// failed, and that end has a limit of its own.
pub(super) async fn wait_for_the_runs(queue: RunQueue, shutdown: CancellationToken) {
    let mut signals = Signals::listen();
    tokio::select! {
        biased;
        () = signals.next() => {}
        () = shutdown.cancelled() => return,
    }
    let mut said = Vec::new();
    let mut ends_them = false;
    loop {
        let runs = unfinished(&queue).await;
        if runs.is_empty() {
            return;
        }
        if !ends_them && runs != said {
            say_what_it_waits_for(&runs);
            said.clone_from(&runs);
        }
        tokio::select! {
            () = signals.next() => {
                ends_them = true;
                end(&queue, &runs).await;
            }
            // sleep: interval between two looks at the runs.
            () = tokio::time::sleep(LOOK) => {}
        }
    }
}

/// The runs that this daemon did not end yet. A lake that can not be read is
/// logged, and stops no stop.
async fn unfinished(queue: &RunQueue) -> Vec<String> {
    let queue = queue.clone();
    let read = tokio::task::spawn_blocking(move || queue.unfinished()).await;
    match read.map_err(|error| error.to_string()) {
        Ok(Ok(runs)) => runs,
        Ok(Err(error)) | Err(error) => {
            tracing::error!(
                name: "daemon.stop.runs_not_read",
                { error.message = %error },
                "the runs that still run can not be read, so the stop does not name them"
            );
            Vec::new()
        }
    }
}

fn say_what_it_waits_for(runs: &[String]) {
    tracing::warn!(
        name: "daemon.stop.waits_for_runs",
        {
            resilience.run.ids = runs.join(", ").as_str(),
            resilience.run.count = runs.len(),
            process.pid = std::process::id(),
        },
        "tumultd is told to stop, and waits until its runs end. To end them now, tell it once \
         more: press Ctrl+C again, or send the same signal to its process. The runs then roll \
         back their faults"
    );
}

/// Stop each of `runs`, as a person does on its page.
async fn end(queue: &RunQueue, runs: &[String]) {
    tracing::warn!(
        name: "daemon.stop.ends_runs",
        { resilience.run.ids = runs.join(", ").as_str() },
        "tumultd is told to stop once more: it ends its runs, and waits until each rolled back"
    );
    for id in runs {
        // Any other refusal is of a run that ended a moment ago.
        if let Err(StopError::Store(error)) = queue.stop(id, None).await {
            tracing::warn!(
                name: "daemon.stop.run_not_stopped",
                { resilience.run.id = %id, error.message = %error },
                "the stop of a run could not be stored; send the signal once more to try again"
            );
        }
    }
}

/// The signals that tell a daemon to stop, from the moment it listens: none
/// is lost between two.
struct Signals {
    #[cfg(unix)]
    term: tokio::signal::unix::Signal,
    #[cfg(unix)]
    interrupt: tokio::signal::unix::Signal,
}

#[cfg(unix)]
impl Signals {
    fn listen() -> Self {
        use tokio::signal::unix::{signal, SignalKind};
        Self {
            term: signal(SignalKind::terminate()).expect("install SIGTERM handler"),
            interrupt: signal(SignalKind::interrupt()).expect("install SIGINT handler"),
        }
    }

    async fn next(&mut self) {
        tokio::select! {
            _ = self.term.recv() => {}
            _ = self.interrupt.recv() => {}
        }
    }
}

#[cfg(not(unix))]
impl Signals {
    fn listen() -> Self {
        Self {}
    }

    async fn next(&mut self) {
        let _ = tokio::signal::ctrl_c().await;
    }
}

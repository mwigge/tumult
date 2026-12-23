//! Where the journal of a run goes. It is decided before the first step,
//! so a run never injects a fault whose evidence it then cannot store.

use std::path::{Path, PathBuf};
use std::time::Duration;

use tumult_core::types::{Experiment, Journal};
use tumult_otel::logging::{err_sources, sanitize_url};

use crate::error::ToolError;

/// Env var naming the daemon that takes the journal of each run, as for
/// `tumult run`.
const DAEMON_URL_ENV: &str = "TUMULT_DAEMON_URL";

/// Env var with the daemon API token (`kro_...`), sent with the journal.
const DAEMON_TOKEN_ENV: &str = "TUMULT_DAEMON_TOKEN";

/// How long the daemon has to store a journal. The run has happened, so
/// it gets more time than a question to the daemon.
const DAEMON_TIMEOUT: Duration = Duration::from_secs(30);

/// What a run beside a lake with another writer can do instead.
const LAKE_IN_USE_WAYS_OUT: &str = "The run did not start, and no step ran: set \
     TUMULT_DAEMON_URL on the server to send its journal to the daemon, or pass no_ingest: true \
     to run it without storing it";

/// Where the journal of a run goes, decided before its first step.
#[derive(Debug)]
pub(super) enum RunStore {
    /// Not stored: the call passed `no_ingest`.
    Skipped,
    /// This process writes the journal into the lake at the path. No other
    /// process holds it, and no daemon URL is set.
    Lake(PathBuf),
    /// The daemon at the URL of `TUMULT_DAEMON_URL` takes the journal. The
    /// lake of this process is not touched.
    Daemon(String),
}

impl RunStore {
    /// Where the journal of a run goes, unless `no_ingest`. With
    /// `TUMULT_DAEMON_URL` set it goes to that daemon first, as for
    /// `tumult run`. Without it, it goes into the lake at `store_path`.
    ///
    /// # Errors
    ///
    /// Returns [`ToolError::Store`] when no daemon URL is set and another
    /// process, such as a running tumultd, holds the lake: the run must not
    /// start.
    pub(super) fn decide(no_ingest: bool, store_path: &Path) -> Result<Self, ToolError> {
        if no_ingest {
            return Ok(Self::Skipped);
        }
        if let Some(daemon) = Self::daemon() {
            return Ok(daemon);
        }
        let Err(in_use) = tumult_lake::LakeLock::check(store_path) else {
            return Ok(Self::Lake(store_path.to_path_buf()));
        };
        Err(ToolError::Store(format!(
            "{in_use}. {LAKE_IN_USE_WAYS_OUT}"
        )))
    }

    /// The daemon of `TUMULT_DAEMON_URL`, or `None` when it is not set or
    /// empty, as for `tumult run`.
    pub(super) fn daemon() -> Option<Self> {
        std::env::var(DAEMON_URL_ENV)
            .ok()
            .filter(|url| !url.trim().is_empty())
            .map(Self::Daemon)
    }

    /// Store the `journal` of a run of `experiment` where it was decided to
    /// go. A store that fails is said in the outcome and not raised: the
    /// run has happened, and its journal file is written.
    pub(super) fn store(&self, journal: &Journal, experiment: &Experiment) -> IngestionStatus {
        let stored = match self {
            Self::Skipped => return IngestionStatus::Skipped,
            Self::Lake(path) => ingest_journal(journal, experiment, path),
            Self::Daemon(url) => send_to_daemon(url, journal, experiment),
        };
        match stored {
            Ok(true) => IngestionStatus::Ingested,
            Ok(false) => IngestionStatus::Duplicate,
            Err(e) => IngestionStatus::Failed(e.to_string()),
        }
    }
}

impl RunStore {
    /// What to tell the caller of a run whose journal at `journal` was not
    /// stored: why, where the journal is, and how to store it. `None` for a
    /// run that was stored, or that asked not to be.
    pub(super) fn how_to_store(&self, status: &IngestionStatus, journal: &Path) -> Option<String> {
        let IngestionStatus::Failed(reason) = status else {
            return None;
        };
        let name = journal
            .file_stem()
            .map_or_else(|| "journal".into(), |stem| stem.to_string_lossy());
        let as_json = shell_word(&format!("{name}.json"));
        let store = match self {
            Self::Lake(lake) => format!(
                "TUMULT_LAKE_PATH={} tumultd import {as_json}",
                shell_word(&lake.display().to_string())
            ),
            // Through a pipe: one argument holds 128 KiB at most.
            Self::Skipped | Self::Daemon(_) => format!(
                "{{ printf '{{\"journal\":'; cat {as_json}; printf '}}'; }} | curl -X POST \
                 \"$TUMULT_DAEMON_URL/api/import/journal\" -H \"Authorization: Bearer \
                 $TUMULT_DAEMON_TOKEN\" -H 'Content-Type: application/json' --data-binary @-"
            ),
        };
        // One line, whatever the reason holds.
        let reason = crate::facts::clean_text(reason);
        Some(format!(
            "The run was not stored: {reason}. The run itself is over, and its journal is at {}. \
             Stored by hand the run counts, but coverage does not count its fault: the journal \
             does not hold the definition of the experiment. To store it, run: tumult export {} \
             --format json && {store}",
            crate::facts::clean_text(&journal.display().to_string()),
            shell_word(&journal.display().to_string()),
        ))
    }
}

/// The path `text` as one word of a POSIX shell. One that starts with `-`
/// is written with its folder, so no program reads it as an option.
fn shell_word(text: &str) -> String {
    if text.starts_with('-') {
        return shell_word(&format!("./{text}"));
    }
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-+:@%".contains(c);
    if !text.is_empty() && text.chars().all(plain) {
        return text.to_string();
    }
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// The token of `TUMULT_DAEMON_TOKEN`, sent with every request to the
/// daemon; `None` when it is not set or empty.
pub(super) fn daemon_token() -> Option<String> {
    std::env::var(DAEMON_TOKEN_ENV)
        .ok()
        .filter(|token| !token.is_empty())
}

/// Outcome of the post-run ingestion step, reported to the client.
pub(super) enum IngestionStatus {
    Ingested,
    Duplicate,
    Skipped,
    Failed(String),
}

impl std::fmt::Display for IngestionStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Ingested => f.write_str("ingested"),
            Self::Duplicate => f.write_str("duplicate"),
            Self::Skipped => f.write_str("skipped"),
            Self::Failed(e) => write!(f, "failed: {e}"),
        }
    }
}

/// Ingest a journal into the persistent `DuckDB` analytics store, as the
/// CLI's auto-ingest does. Returns `Ok(false)` for duplicates.
///
/// The experiment definition is passed through so `ChaosGraph` records the full
/// `Fault = plugin::function` + `Service` model for this run.
fn ingest_journal(
    journal: &Journal,
    experiment: &Experiment,
    store_path: &Path,
) -> Result<bool, ToolError> {
    let store = tumult_lake::AnalyticsStore::open_for_one_write(store_path)
        .map_err(|e| ToolError::Store(e.to_string()))?;
    store
        .ingest_journal_with_experiment(journal, Some(experiment))
        .map_err(|e| ToolError::Store(e.to_string()))
}

/// Send `{journal, experiment}` to `{base}/api/import/journal`, as
/// `tumult run` does beside a daemon. Whether the daemon took the run as
/// new; it keeps one run of an id.
fn send_to_daemon(
    base: &str,
    journal: &Journal,
    experiment: &Experiment,
) -> Result<bool, ToolError> {
    let url = format!("{}/api/import/journal", base.trim_end_matches('/'));
    let body = serde_json::json!({ "journal": journal, "experiment": experiment });
    let token = daemon_token();
    // The caller may be on a thread of a runtime, where no runtime can
    // block: the request gets a thread and a runtime of its own.
    let answer =
        std::thread::scope(|scope| scope.spawn(|| post(&url, &body, token.as_deref())).join())
            .map_err(|_| ToolError::Store("the request to the daemon panicked".into()))?;
    answer.map_err(|reason| {
        ToolError::Store(format!(
            "the daemon at {} did not take the journal: {reason}",
            sanitize_url(base)
        ))
    })
}

/// POST `body` to `url`, with `token` as the bearer token. Whether the
/// answer says `ingested`, or why the daemon did not take the journal. A
/// reason never holds the URL, which may carry credentials.
fn post(url: &str, body: &serde_json::Value, token: Option<&str>) -> Result<bool, String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("no runtime for the request: {e}"))?;
    runtime.block_on(async {
        let client = reqwest::Client::builder()
            .timeout(DAEMON_TIMEOUT)
            .build()
            .map_err(|e| format!("no HTTP client: {}", err_sources(&e.without_url())))?;
        let mut request = client.post(url).json(body);
        if let Some(token) = token {
            request = request.bearer_auth(token);
        }
        let response = request
            .send()
            .await
            .map_err(|e| format!("no answer: {}", err_sources(&e.without_url())))?;
        let status = response.status();
        let answer: serde_json::Value = response.json().await.map_err(|e| {
            format!(
                "HTTP {status}, with an answer that is not JSON: {}",
                e.without_url()
            )
        })?;
        if !status.is_success() {
            let message = answer
                .get("error")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("no reason given");
            return Err(format!("HTTP {status}: {message}"));
        }
        Ok(answer
            .get("ingested")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_that_was_not_stored_is_told_with_the_commands_that_store_it() {
        let journal = Path::new("/work/my runs/it's.toon");
        let failed = IngestionStatus::Failed("the lake\nis held".into());
        let lake = RunStore::Lake("/data/lake.duckdb".into());
        assert_eq!(
            lake.how_to_store(&failed, journal).unwrap(),
            "The run was not stored: the lake is held. The run itself is over, and its journal \
             is at /work/my runs/it's.toon. Stored by hand the run counts, but coverage does \
             not count its fault: the journal does not hold the definition of the experiment. \
             To store it, run: tumult export \
             '/work/my runs/it'\\''s.toon' --format json && \
             TUMULT_LAKE_PATH=/data/lake.duckdb tumultd import 'it'\\''s.json'"
        );
        let daemon = RunStore::Daemon("http://user:secret@127.0.0.1:1".into());
        let told = daemon
            .how_to_store(&failed, Path::new("journal.toon"))
            .unwrap();
        assert!(
            told.ends_with(
                "tumult export journal.toon --format json && { printf '{\"journal\":'; \
                 cat journal.json; printf '}'; } | curl -X POST \
                 \"$TUMULT_DAEMON_URL/api/import/journal\" -H \"Authorization: Bearer \
                 $TUMULT_DAEMON_TOKEN\" -H 'Content-Type: application/json' --data-binary @-"
            ),
            "{told}"
        );
        assert!(!told.contains("secret"), "{told}");
        // A name that reads as an option, and one that would end the line.
        let odd = Path::new("-r\u{202E}\nf.toon");
        let told = lake.how_to_store(&failed, odd).unwrap();
        assert!(told.contains("its journal is at -r f.toon. "), "{told}");
        let dashed = lake.how_to_store(&failed, Path::new("-rf.toon")).unwrap();
        assert!(
            dashed.contains(
                "tumult export ./-rf.toon --format json && \
                 TUMULT_LAKE_PATH=/data/lake.duckdb tumultd import ./-rf.json"
            ),
            "{dashed}"
        );
        // What a stored journal leaves out is told.
        for told in [&dashed, &told] {
            assert!(told.contains("coverage does not count its fault"), "{told}");
        }
        for stored in [
            IngestionStatus::Ingested,
            IngestionStatus::Duplicate,
            IngestionStatus::Skipped,
        ] {
            assert_eq!(lake.how_to_store(&stored, journal), None);
        }
    }
}

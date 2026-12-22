//! Manual import: CSV files and tumult journal JSON into the store.
//!
//! A journal is stored the way `POST /api/import/journal` stores one, by
//! [`Writer::ingest_journal`]: the run with its outcome, its activities and
//! the target the journal records. A CSV file becomes span rows.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use tumult_core::types::Journal;
use tumult_lake::{ImportBatch, SpanRow, Writer};

use crate::error::IngestError;

static BATCH_COUNTER: AtomicU64 = AtomicU64::new(0);

/// What happened in one manual import.
#[derive(Debug)]
pub struct ImportSummary {
    pub batch_id: String,
    pub format: &'static str,
    /// The span rows of a CSV file, or the runs of a journal: one, or none
    /// when the lake holds the run already.
    pub rows: usize,
}

/// Imports local files into the store through a [`Writer`].
pub struct ManualImporter<'a> {
    writer: &'a Writer,
}

impl<'a> ManualImporter<'a> {
    #[must_use]
    pub fn new(writer: &'a Writer) -> Self {
        Self { writer }
    }

    /// Import `path`, sniffing the format: a leading `{` means a tumult
    /// journal JSON document; anything else is tried as CSV with a header row.
    ///
    /// # Errors
    /// Returns an error if the file cannot be read, parsed or written to the store.
    pub fn import_file(
        &self,
        path: &Path,
        label: Option<String>,
    ) -> Result<ImportSummary, IngestError> {
        let content = std::fs::read_to_string(path)?;
        let source = path.file_name().map_or_else(
            || path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );

        let trimmed = content.trim_start();
        if trimmed.starts_with('{') {
            let rows = self.import_journal(trimmed)?;
            let batch_id = self.record_batch(source, label, rows)?;
            return Ok(ImportSummary {
                batch_id,
                format: "json",
                rows,
            });
        }
        if !trimmed.lines().next().is_some_and(|l| l.contains(',')) {
            return Err(IngestError::UnknownFormat(source));
        }
        let rows = self.import_csv(trimmed)?;
        let batch_id = self.record_batch(source, label, rows.len())?;
        self.writer.insert_spans(&rows)?;
        Ok(ImportSummary {
            batch_id,
            format: "csv",
            rows: rows.len(),
        })
    }

    /// Record one import of `rows` rows from `source` in `import_batches`,
    /// and return the id of the batch.
    fn record_batch(
        &self,
        source: String,
        label: Option<String>,
        rows: usize,
    ) -> Result<String, IngestError> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as i64);
        let batch_id = format!(
            "import-{nanos}-{}",
            BATCH_COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        self.writer.record_import_batch(&ImportBatch {
            id: batch_id.clone(),
            source,
            imported_at_ns: nanos,
            rows: i32::try_from(rows).unwrap_or(i32::MAX),
            label,
        })?;
        Ok(batch_id)
    }

    /// Store a tumult journal JSON document as its run, the same way
    /// `POST /api/import/journal` stores a journal sent without its
    /// definition, so none of a run of the daemon and with no names of who asked for the run and who
    /// approved it. Returns the runs stored: none when the lake holds the
    /// run already.
    fn import_journal(&self, content: &str) -> Result<usize, IngestError> {
        let mut journal: Journal = serde_json::from_str(content)?;
        journal.people = None;
        let stored = self.writer.import_journal(&journal, None)?;
        Ok(usize::from(stored))
    }

    /// CSV with a header row → span rows. Known columns map onto the wide
    /// table; unknown columns land in `span_attrs` under their header name.
    fn import_csv(&self, content: &str) -> Result<Vec<SpanRow>, IngestError> {
        let mut reader = csv::Reader::from_reader(content.as_bytes());
        let headers: Vec<String> = reader.headers()?.iter().map(str::to_string).collect();
        let mut rows = Vec::new();
        for record in reader.records() {
            let record = record?;
            let mut row = SpanRow::default();
            for (header, value) in headers.iter().zip(record.iter()) {
                if value.is_empty() {
                    continue;
                }
                match header.as_str() {
                    "ts_ns" => row.ts_ns = value.parse().unwrap_or(0),
                    "trace_id" => row.trace_id = value.into(),
                    "span_id" => row.span_id = value.into(),
                    "parent_span_id" => row.parent_span_id = Some(value.into()),
                    "span_name" => row.span_name = value.into(),
                    "span_kind" => row.span_kind = value.into(),
                    "duration_ns" => row.duration_ns = value.parse().unwrap_or(0),
                    "status_code" => row.status_code = value.into(),
                    "status_message" => row.status_message = value.into(),
                    "service_name" => row.service_name = value.into(),
                    "service_version" => row.service_version = Some(value.into()),
                    "experiment_id" => row.experiment_id = Some(value.into()),
                    "experiment_name" => row.experiment_name = Some(value.into()),
                    "outcome_status" => row.outcome_status = Some(value.into()),
                    "fault_type" => row.fault_type = Some(value.into()),
                    "fault_subtype" => row.fault_subtype = Some(value.into()),
                    "fault_severity" => row.fault_severity = Some(value.into()),
                    "blast_radius" => row.blast_radius = Some(value.into()),
                    "target_system" => row.target_system = Some(value.into()),
                    "target_technology" => row.target_technology = Some(value.into()),
                    "target_environment" => row.target_environment = Some(value.into()),
                    "plugin_name" => row.plugin_name = Some(value.into()),
                    "hypothesis_met" => row.hypothesis_met = value.parse().ok(),
                    "recovery_time_s" => row.recovery_time_s = value.parse().ok(),
                    other => row.span_attrs.push((other.to_string(), value.into())),
                }
            }
            if row.span_name.is_empty() {
                row.span_name = "csv.import".into();
            }
            if row.span_kind.is_empty() {
                row.span_kind = "Internal".into();
            }
            if row.status_code.is_empty() {
                row.status_code = "Unset".into();
            }
            if row.events.is_empty() {
                row.events = "[]".into();
            }
            rows.push(row);
        }
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tumult_lake::Store;

    fn temp_store() -> (tempfile::TempDir, Store) {
        let d = tempfile::TempDir::new().unwrap();
        let store = Store::open(&d.path().join("kronika.duckdb")).unwrap();
        (d, store)
    }

    /// A completed run as `tumult export --format json` writes its
    /// journal, on `target` when it is given.
    fn journal_json(id: &str, target: Option<serde_json::Value>) -> String {
        let journal = tumult_lake::duckdb_store::sample_journal(
            id,
            tumult_core::types::ExperimentStatus::Completed,
        );
        let mut value = serde_json::to_value(journal).unwrap();
        if let Some(target) = target {
            value["target"] = target;
        }
        value.to_string()
    }

    fn import_text(store: &Store, text: &str) -> ImportSummary {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("journal.json");
        std::fs::write(&path, text).unwrap();
        let writer = store.writer().unwrap();
        ManualImporter::new(&writer)
            .import_file(&path, Some("manual".into()))
            .unwrap()
    }

    /// The runs of the lake as the pages read them: one row a run.
    fn run_roots(store: &Store) -> Vec<serde_json::Value> {
        store
            .read_only()
            .unwrap()
            .query_json_rows(
                "SELECT experiment_id, outcome_status, target_system, target_environment \
                 FROM run_roots",
            )
            .unwrap()
    }

    fn count(store: &Store, table: &str) -> u64 {
        let rows = store
            .read_only()
            .unwrap()
            .query_json_rows(&format!("SELECT count(*) AS c FROM {table}"))
            .unwrap();
        rows[0]["c"].as_u64().unwrap()
    }

    #[test]
    fn an_imported_journal_names_no_approver() {
        let (_d, store) = temp_store();
        let mut journal: serde_json::Value =
            serde_json::from_str(&journal_json("exp-1", None)).unwrap();
        journal["people"] = serde_json::json!({"requested_by": "olga", "approved_by": "root"});

        import_text(&store, &journal.to_string());

        let reader = store.read_only().unwrap();
        let rows = reader
            .query_json_rows("SELECT requested_by, approved_by FROM experiments")
            .unwrap();
        assert_eq!(
            rows,
            [serde_json::json!({"requested_by": null, "approved_by": null})]
        );
    }

    #[test]
    fn a_journal_import_keeps_the_target_environment_and_outcome_of_the_run() {
        let (_d, store) = temp_store();
        let target = serde_json::json!({"system": "echo-svc", "environment": "staging"});

        let summary = import_text(&store, &journal_json("exp-1", Some(target)));

        assert_eq!(summary.format, "json");
        assert_eq!(count(&store, "experiments"), 1);
        let runs = run_roots(&store);
        assert_eq!(runs.len(), 1, "{runs:?}");
        assert_eq!(runs[0]["experiment_id"], "exp-1");
        assert_eq!(runs[0]["outcome_status"], "completed");
        assert_eq!(runs[0]["target_system"], "echo-svc");
        assert_eq!(runs[0]["target_environment"], "staging");
    }

    #[test]
    fn a_journal_import_stores_the_run_and_its_activities_and_records_the_batch() {
        let (_d, store) = temp_store();

        let summary = import_text(&store, &journal_json("exp-1", None));

        assert_eq!(summary.rows, 1);
        assert_eq!(count(&store, "experiments"), 1);
        assert_eq!(count(&store, "activity_results"), 1);
        let batches = store
            .read_only()
            .unwrap()
            .query_json_rows("SELECT rows, label FROM import_batches")
            .unwrap();
        assert_eq!(batches[0]["rows"], serde_json::json!(1));
        assert_eq!(batches[0]["label"], "manual");
    }

    #[test]
    fn a_journal_without_a_target_imports_as_a_run_with_no_target() {
        let (_d, store) = temp_store();

        import_text(&store, &journal_json("exp-1", None));

        let runs = run_roots(&store);
        assert_eq!(runs.len(), 1, "{runs:?}");
        assert_eq!(runs[0]["outcome_status"], "completed");
        assert!(runs[0]["target_system"].is_null(), "{runs:?}");
    }

    #[test]
    fn a_journal_imported_twice_is_stored_once() {
        let (_d, store) = temp_store();
        let text = journal_json("exp-1", None);

        import_text(&store, &text);
        let again = import_text(&store, &text);

        assert_eq!(again.rows, 0);
        assert_eq!(count(&store, "experiments"), 1);
    }

    #[test]
    fn a_journal_written_before_targets_were_recorded_still_imports() {
        let (_d, store) = temp_store();
        let old = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../examples/recorded/postgres-failover.journal.toon");
        let journal = tumult_core::journal::read_journal(&old).unwrap();
        assert!(journal.target.is_none(), "the fixture is from before 3.0.2");

        let summary = import_text(&store, &serde_json::to_string(&journal).unwrap());

        assert_eq!(summary.rows, 1);
        let runs = run_roots(&store);
        assert_eq!(runs.len(), 1, "{runs:?}");
        assert_eq!(runs[0]["experiment_id"], journal.experiment_id.as_str());
        assert_eq!(runs[0]["outcome_status"], "completed");
    }

    #[test]
    fn csv_maps_known_columns_and_keeps_rest() {
        let (_d, store) = temp_store();
        let writer = store.writer().unwrap();
        let importer = ManualImporter::new(&writer);
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("spans.csv");
        std::fs::write(
            &path,
            "ts_ns,span_name,experiment_id,outcome_status,custom.note\n\
             1000000000,resilience.experiment,exp-2,deviated,hello\n",
        )
        .unwrap();

        let summary = importer.import_file(&path, None).unwrap();
        assert_eq!(summary.format, "csv");
        assert_eq!(summary.rows, 1);

        let reader = store.read_only().unwrap();
        let rows = reader
            .query_json_rows("SELECT outcome_status, span_attrs['custom.note'] AS note FROM spans")
            .unwrap();
        assert_eq!(rows[0]["outcome_status"], serde_json::json!("deviated"));
        assert_eq!(rows[0]["note"], serde_json::json!("hello"));
    }

    #[test]
    fn unreadable_file_surfaces_the_io_error() {
        let (_d, store) = temp_store();
        let writer = store.writer().unwrap();
        let importer = ManualImporter::new(&writer);
        let err = importer
            .import_file(Path::new("/nonexistent/nope.json"), None)
            .unwrap_err();
        assert!(matches!(err, IngestError::Io(_)), "{err:?}");
    }

    #[test]
    fn unrecognized_content_is_rejected_with_the_source_name() {
        let (_d, store) = temp_store();
        let writer = store.writer().unwrap();
        let importer = ManualImporter::new(&writer);
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("mystery.txt");
        std::fs::write(&path, "no commas in this file\njust prose\n").unwrap();
        let err = importer.import_file(&path, None).unwrap_err();
        assert!(
            matches!(&err, IngestError::UnknownFormat(src) if src == "mystery.txt"),
            "{err:?}"
        );
    }

    #[test]
    fn malformed_journal_json_is_rejected() {
        let (_d, store) = temp_store();
        let writer = store.writer().unwrap();
        let importer = ManualImporter::new(&writer);
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("broken.json");
        std::fs::write(&path, "{\"experiment_title\": 42}").unwrap();
        let err = importer.import_file(&path, None).unwrap_err();
        assert!(matches!(err, IngestError::Json(_)), "{err:?}");
    }

    #[test]
    fn csv_defaults_fill_span_identity_and_tolerate_bad_numbers() {
        let (_d, store) = temp_store();
        let writer = store.writer().unwrap();
        let importer = ManualImporter::new(&writer);
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("sparse.csv");
        std::fs::write(&path, "ts_ns,duration_ns\nnotanumber,alsobad\n").unwrap();

        let summary = importer.import_file(&path, None).unwrap();
        assert_eq!(summary.rows, 1);

        let reader = store.read_only().unwrap();
        let rows = reader
            .query_json_rows(
                "SELECT span_name, span_kind, status_code, ts_ns, duration_ns FROM spans",
            )
            .unwrap();
        assert_eq!(rows[0]["span_name"], serde_json::json!("csv.import"));
        assert_eq!(rows[0]["span_kind"], serde_json::json!("Internal"));
        assert_eq!(rows[0]["status_code"], serde_json::json!("Unset"));
        // Unparseable numerics degrade to 0 rather than failing the import.
        assert_eq!(rows[0]["ts_ns"], serde_json::json!(0));
        assert_eq!(rows[0]["duration_ns"], serde_json::json!(0));
    }
}

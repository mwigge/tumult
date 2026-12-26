//! The environment a reader with scopes sees a metric point or a log record
//! in, after ingest. The run counters of Tumult name the environment of the
//! target of the run on each point, so a run from a CI host in `dev`
//! against a `prod` target is in `prod`. A service that names its
//! environment in the `resilience.target.environment` of its resource has
//! its metrics and logs in that environment, as it has its spans.
//!
//! The runner records on the global meter, so this binary installs one
//! provider for all its runs, with the resource of a process in `dev`.
//! Each run reads only what it sent itself, one run at a time.

use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use opentelemetry::metrics::MeterProvider as _;
use opentelemetry::KeyValue;
use opentelemetry_proto::tonic::collector::logs::v1::ExportLogsServiceRequest;
use opentelemetry_proto::tonic::collector::metrics::v1::ExportMetricsServiceRequest;
use opentelemetry_proto::tonic::common::v1::{any_value, AnyValue};
use opentelemetry_proto::tonic::logs::v1::{LogRecord, ResourceLogs, ScopeLogs};
use opentelemetry_sdk::metrics::data::ResourceMetrics;
use opentelemetry_sdk::metrics::{
    InMemoryMetricExporter, InMemoryMetricExporterBuilder, SdkMeterProvider, Temporality,
};
use opentelemetry_sdk::Resource;
use tumult_core::controls::ControlRegistry;
use tumult_core::runner::{
    run_experiment_with_sampling, ActivityExecutor, ActivityOutcome, RunConfig, SamplingConfig,
};
use tumult_core::types::*;
use tumult_lake::bind::Binds;
use tumult_lake::{scope, Reader, Store};

/// The run counters of Tumult, each with the table it is stored in.
const RUN_COUNTERS: [(&str, &str); 3] = [
    ("metric_sums", "tumult.experiments.total"),
    ("metric_sums", "tumult.hypothesis.deviations.total"),
    ("metric_histograms", "tumult.experiment.duration"),
];

/// A target that is down after every fault: each probe prints `down`.
struct Down;

impl ActivityExecutor for Down {
    fn execute(&self, activity: &Activity) -> ActivityOutcome {
        let output = match activity.activity_type {
            ActivityType::Probe => "down",
            ActivityType::Action => "done",
        };
        ActivityOutcome {
            success: true,
            output: Some(output.into()),
            error: None,
            duration_ms: 1,
        }
    }
}

fn activity(name: &str, activity_type: ActivityType) -> Activity {
    Activity {
        name: name.into(),
        activity_type,
        provider: Provider::Native {
            plugin: "test".into(),
            function: "noop".into(),
            arguments: std::collections::HashMap::new(),
        },
        ..Default::default()
    }
}

/// A fault on the payments service in `environment`, then a probe that
/// wants `ok`. The target is down, so the run deviates and sends all
/// three run counters.
fn experiment(environment: Option<&str>) -> Experiment {
    Experiment {
        title: "payments survive a failover".into(),
        target: Some(ExperimentTarget {
            system: "payments".into(),
            technology: None,
            environment: environment.map(Into::into),
            criticality: None,
            namespace: None,
            version: None,
        }),
        method: vec![
            activity("failover", ActivityType::Action),
            Activity {
                tolerance: Some(Tolerance::Regex {
                    pattern: "^ok$".into(),
                }),
                ..activity("answers", ActivityType::Probe)
            },
        ],
        ..Experiment::default()
    }
}

/// The resource of a process with `attributes`.
fn resource(attributes: &[(&'static str, &'static str)]) -> Resource {
    Resource::builder_empty()
        .with_attributes(
            attributes
                .iter()
                .map(|(key, value)| KeyValue::new(*key, *value)),
        )
        .build()
}

/// The one provider of this binary: its process is in `dev`. Delta
/// points, as Tumult sends them, so an export holds only what was
/// recorded since the one before.
fn meter() -> (
    &'static SdkMeterProvider,
    &'static InMemoryMetricExporter,
    MutexGuard<'static, ()>,
) {
    static METER: OnceLock<(SdkMeterProvider, InMemoryMetricExporter)> = OnceLock::new();
    static ONE_RUN: Mutex<()> = Mutex::new(());
    let (provider, exporter) = METER.get_or_init(|| {
        let exporter = InMemoryMetricExporterBuilder::new()
            .with_temporality(Temporality::Delta)
            .build();
        let provider = SdkMeterProvider::builder()
            .with_resource(resource(&[
                ("service.name", "tumult"),
                ("deployment.environment.name", "dev"),
            ]))
            .with_periodic_exporter(exporter.clone())
            .build();
        opentelemetry::global::set_meter_provider(provider.clone());
        (provider, exporter)
    });
    let guard = ONE_RUN.lock().unwrap_or_else(PoisonError::into_inner);
    (provider, exporter, guard)
}

/// A new lake in a temp dir, with the metric exports `sent` and the log
/// requests `logs` stored the way the daemon stores them.
fn store(
    sent: &[ResourceMetrics],
    logs: &[ExportLogsServiceRequest],
) -> (tempfile::TempDir, Reader) {
    let dir = tempfile::tempdir().expect("a directory");
    let store = Store::open(&dir.path().join("lake.duckdb")).expect("a store");
    let writer = store.writer().expect("a writer");
    for export in sent {
        let rows = tumult_otlp::metrics_request_to_rows(&ExportMetricsServiceRequest::from(export));
        writer
            .insert_metrics(&rows.sums, &rows.gauges, &rows.histograms)
            .expect("the points are stored");
    }
    for request in logs {
        writer
            .insert_logs(&tumult_otlp::logs_request_to_rows(request, 1))
            .expect("the records are stored");
    }
    (dir, store.read_only().expect("a reader"))
}

/// Run against a target in `environment` from the process in `dev`, and
/// store what the process sent of the run.
fn stored_run(environment: Option<&str>) -> (tempfile::TempDir, Reader) {
    let (provider, exporter, _one_run) = meter();
    provider.force_flush().expect("flush");
    exporter.reset();
    let executor: Arc<dyn ActivityExecutor> = Arc::new(Down);
    let sampling = SamplingConfig {
        interval: Duration::from_millis(10),
        max_during_samples: 50,
        recovery_timeout: Duration::from_millis(80),
        recovery_interval: Duration::from_millis(10),
    };
    let journal = run_experiment_with_sampling(
        &experiment(environment),
        &executor,
        &Arc::new(ControlRegistry::new()),
        &RunConfig::without_policy_file(),
        &sampling,
    )
    .expect("run");
    assert_eq!(journal.status, ExperimentStatus::Deviated);
    provider.force_flush().expect("flush");
    let sent = exporter.get_finished_metrics().expect("the exports");
    store(&sent, &[])
}

/// How many rows of `table` a reader of the environments `envs` sees,
/// where the row names `name` in the column `column`. The scope is the one
/// the API puts on the read of that reader.
fn seen(reader: &Reader, table: &str, column: &str, name: &str, envs: &[&str]) -> i64 {
    let envs: Vec<String> = envs.iter().map(|env| (*env).to_string()).collect();
    let mut binds = Binds::new();
    let name = binds.text(name);
    let in_scope = if table == "logs" {
        scope::named_in(table, "log_attrs", &envs, &mut binds)
    } else {
        scope::table_predicate(table, &envs, &mut binds)
    };
    let sql = format!(
        "SELECT count(*) AS n FROM {table} WHERE {column} = {name}{}",
        scope::and(in_scope)
    );
    let rows = reader
        .query_json_rows_bound(&sql, binds.params())
        .expect("the query");
    rows[0]["n"].as_i64().expect("a count")
}

/// The run counters a reader of the environments `envs` sees.
fn counters_seen(reader: &Reader, envs: &[&str]) -> Vec<&'static str> {
    RUN_COUNTERS
        .iter()
        .filter(|(table, name)| seen(reader, table, "metric_name", name, envs) > 0)
        .map(|(_, name)| *name)
        .collect()
}

const EVERY_COUNTER: [&str; 3] = [
    "tumult.experiments.total",
    "tumult.hypothesis.deviations.total",
    "tumult.experiment.duration",
];

#[test]
fn the_counters_of_a_run_against_prod_from_a_process_in_dev_are_in_prod() {
    let (_dir, reader) = stored_run(Some("prod"));

    assert_eq!(counters_seen(&reader, &["prod"]), EVERY_COUNTER);
    assert_eq!(counters_seen(&reader, &["dev"]), Vec::<&str>::new());
    assert_eq!(counters_seen(&reader, &[]), EVERY_COUNTER);
}

#[test]
fn the_counters_of_a_run_with_no_target_environment_are_in_the_environment_of_the_process() {
    let (_dir, reader) = stored_run(None);

    assert_eq!(counters_seen(&reader, &["dev"]), EVERY_COUNTER);
    assert_eq!(counters_seen(&reader, &["prod"]), Vec::<&str>::new());
}

#[test]
fn a_service_has_its_metrics_and_logs_in_the_environment_its_resource_names() {
    // The resource names prod as the target environment, and dev as the
    // deployment environment. Its spans are in prod.
    let named = resource(&[
        ("service.name", "shop"),
        ("resilience.target.environment", "prod"),
        ("deployment.environment.name", "dev"),
    ]);
    let exporter = InMemoryMetricExporter::default();
    let provider = SdkMeterProvider::builder()
        .with_resource(named.clone())
        .with_periodic_exporter(exporter.clone())
        .build();
    let meter = provider.meter("shop");
    meter.u64_counter("orders.placed").build().add(1, &[]);
    meter.f64_gauge("cpu.usage").build().record(0.5, &[]);
    meter
        .f64_histogram("checkout.duration")
        .build()
        .record(0.2, &[]);
    provider.force_flush().expect("flush");
    let log = ExportLogsServiceRequest {
        resource_logs: vec![ResourceLogs {
            resource: Some((&named).into()),
            scope_logs: vec![ScopeLogs {
                log_records: vec![LogRecord {
                    time_unix_nano: 1_774_980_000_000_000_000,
                    body: Some(AnyValue {
                        value: Some(any_value::Value::StringValue("order placed".into())),
                    }),
                    ..LogRecord::default()
                }],
                ..ScopeLogs::default()
            }],
            ..ResourceLogs::default()
        }],
    };
    let (_dir, reader) = store(
        &exporter.get_finished_metrics().expect("the exports"),
        &[log],
    );

    let rows = [
        ("metric_sums", "metric_name", "orders.placed"),
        ("metric_gauges", "metric_name", "cpu.usage"),
        ("metric_histograms", "metric_name", "checkout.duration"),
        ("logs", "body", "order placed"),
    ];
    for (table, column, name) in rows {
        assert_eq!(
            (
                seen(&reader, table, column, name, &["prod"]),
                seen(&reader, table, column, name, &["dev"]),
            ),
            (1, 0),
            "{table}: {name}"
        );
    }
}

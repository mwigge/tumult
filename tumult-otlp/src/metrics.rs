//! `ExportMetricsServiceRequest` → metric row batches.

use opentelemetry_proto::tonic::collector::metrics::v1::ExportMetricsServiceRequest;
use opentelemetry_proto::tonic::common::v1::KeyValue;
use opentelemetry_proto::tonic::metrics::v1::{metric, number_data_point};
use tumult_lake::{MetricGaugeRow, MetricHistogramRow, MetricSumRow};

use crate::common::{self, keys, ResourceCtx};

/// Promoted low-cardinality metric dimensions (tumult metadata standard §6:
/// only bounded `resilience.*` keys are metric-safe). Covers both the
/// standard's names and the ones tumult's instruments actually emit.
const PROMOTED_METRIC_KEYS: &[&str] = &[
    keys::EXPERIMENT_NAME,
    keys::OUTCOME_STATUS,
    keys::FAULT_PLUGIN,
    keys::PLUGIN_NAME,
];

/// The three metric row batches produced from one export request.
#[derive(Debug, Default)]
pub struct MetricRows {
    pub sums: Vec<MetricSumRow>,
    pub gauges: Vec<MetricGaugeRow>,
    pub histograms: Vec<MetricHistogramRow>,
    /// Valid OTLP points whose types are not supported by the store.
    pub rejected_data_points: i64,
}

struct PromotedDims {
    experiment_name: Option<String>,
    outcome_status: Option<String>,
    plugin_name: Option<String>,
    attrs: Vec<(String, String)>,
}

fn promoted_dims(attrs: &[KeyValue]) -> PromotedDims {
    PromotedDims {
        experiment_name: common::attr_string(attrs, keys::EXPERIMENT_NAME),
        outcome_status: common::attr_string(attrs, keys::OUTCOME_STATUS),
        plugin_name: common::attr_string(attrs, keys::FAULT_PLUGIN)
            .or_else(|| common::attr_string(attrs, keys::PLUGIN_NAME)),
        attrs: common::unpromoted_attrs(attrs, PROMOTED_METRIC_KEYS),
    }
}

fn number_value(value: Option<&number_data_point::Value>) -> f64 {
    match value {
        Some(number_data_point::Value::AsDouble(d)) => *d,
        Some(number_data_point::Value::AsInt(i)) => *i as f64,
        None => 0.0,
    }
}

fn ts(ts_unix_nano: u64) -> i64 {
    i64::try_from(ts_unix_nano).unwrap_or(i64::MAX)
}

/// The resource attributes a metric point keeps: those of every point, and
/// the `service.name` of the resource, since the metric tables have no
/// service column.
fn point_resource_attrs(resource: &ResourceCtx) -> Vec<(String, String)> {
    let mut attrs = resource.point_resource_attrs.clone();
    if !resource.service_name.is_empty() {
        attrs.push((
            keys::SERVICE_NAME.to_string(),
            resource.service_name.clone(),
        ));
    }
    attrs
}

/// Convert an OTLP metrics export request into store rows (pure).
///
/// Sums and gauges go to their own tables; histograms keep their buckets.
/// Exponential histograms and summaries are not yet stored
/// // TODO(otel): map exponential-histogram + summary data points.
#[must_use]
pub fn metrics_request_to_rows(request: &ExportMetricsServiceRequest) -> MetricRows {
    let mut out = MetricRows::default();
    for resource_metrics in &request.resource_metrics {
        let resource = ResourceCtx::from_resource(resource_metrics.resource.as_ref());
        let resource_attrs = point_resource_attrs(&resource);
        for scope_metrics in &resource_metrics.scope_metrics {
            for metric in &scope_metrics.metrics {
                match metric.data.as_ref() {
                    Some(metric::Data::Sum(sum)) => {
                        for dp in &sum.data_points {
                            let dims = promoted_dims(&dp.attributes);
                            out.sums.push(MetricSumRow {
                                ts_ns: ts(dp.time_unix_nano),
                                metric_name: metric.name.clone(),
                                value: number_value(dp.value.as_ref()),
                                experiment_name: dims.experiment_name,
                                outcome_status: dims.outcome_status,
                                plugin_name: dims.plugin_name,
                                attrs: dims.attrs,
                                resource_attrs: resource_attrs.clone(),
                            });
                        }
                    }
                    Some(metric::Data::Gauge(gauge)) => {
                        for dp in &gauge.data_points {
                            let dims = promoted_dims(&dp.attributes);
                            out.gauges.push(MetricGaugeRow {
                                ts_ns: ts(dp.time_unix_nano),
                                metric_name: metric.name.clone(),
                                value: number_value(dp.value.as_ref()),
                                experiment_name: dims.experiment_name,
                                outcome_status: dims.outcome_status,
                                plugin_name: dims.plugin_name,
                                attrs: dims.attrs,
                                resource_attrs: resource_attrs.clone(),
                            });
                        }
                    }
                    Some(metric::Data::Histogram(histogram)) => {
                        for dp in &histogram.data_points {
                            let dims = promoted_dims(&dp.attributes);
                            out.histograms.push(MetricHistogramRow {
                                ts_ns: ts(dp.time_unix_nano),
                                metric_name: metric.name.clone(),
                                count: dp.count,
                                sum: dp.sum.unwrap_or(0.0),
                                min: dp.min,
                                max: dp.max,
                                bucket_counts: dp
                                    .bucket_counts
                                    .iter()
                                    .map(|c| i64::try_from(*c).unwrap_or(i64::MAX))
                                    .collect(),
                                explicit_bounds: dp.explicit_bounds.clone(),
                                experiment_name: dims.experiment_name,
                                outcome_status: dims.outcome_status,
                                plugin_name: dims.plugin_name,
                                attrs: dims.attrs,
                                resource_attrs: resource_attrs.clone(),
                            });
                        }
                    }
                    Some(metric::Data::ExponentialHistogram(value)) => {
                        out.rejected_data_points +=
                            i64::try_from(value.data_points.len()).unwrap_or(i64::MAX);
                    }
                    Some(metric::Data::Summary(value)) => {
                        out.rejected_data_points +=
                            i64::try_from(value.data_points.len()).unwrap_or(i64::MAX);
                    }
                    None => {}
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use opentelemetry_proto::tonic::common::v1::any_value::Value;
    use opentelemetry_proto::tonic::common::v1::AnyValue;
    use opentelemetry_proto::tonic::metrics::v1::{
        Gauge, Histogram, HistogramDataPoint, Metric, NumberDataPoint, ResourceMetrics,
        ScopeMetrics, Sum,
    };
    use opentelemetry_proto::tonic::resource::v1::Resource;

    fn kv(key: &str, value: Value) -> KeyValue {
        KeyValue {
            key: key.into(),
            value: Some(AnyValue { value: Some(value) }),
            key_strindex: 0,
        }
    }

    fn request_with(metrics: Vec<Metric>) -> ExportMetricsServiceRequest {
        ExportMetricsServiceRequest {
            resource_metrics: vec![ResourceMetrics {
                resource: Some(Resource {
                    attributes: vec![kv("service.name", Value::StringValue("tumult".into()))],
                    dropped_attributes_count: 0,
                    entity_refs: vec![],
                }),
                scope_metrics: vec![ScopeMetrics {
                    scope: None,
                    metrics,
                    schema_url: String::new(),
                }],
                schema_url: String::new(),
            }],
        }
    }

    #[test]
    fn sum_data_points_promote_dims() {
        let request = request_with(vec![Metric {
            name: "tumult.experiments.total".into(),
            description: String::new(),
            unit: "{experiment}".into(),
            data: Some(metric::Data::Sum(Sum {
                data_points: vec![NumberDataPoint {
                    attributes: vec![
                        kv(keys::OUTCOME_STATUS, Value::StringValue("completed".into())),
                        kv(
                            "resilience.target.system",
                            Value::StringValue("database".into()),
                        ),
                    ],
                    time_unix_nano: 1_774_980_000_000_000_000,
                    value: Some(number_data_point::Value::AsInt(3)),
                    ..NumberDataPoint::default()
                }],
                aggregation_temporality: 2,
                is_monotonic: true,
            })),
            metadata: vec![],
        }]);

        let rows = metrics_request_to_rows(&request);
        assert_eq!(rows.sums.len(), 1);
        let row = &rows.sums[0];
        assert_eq!(row.metric_name, "tumult.experiments.total");
        assert!((row.value - 3.0).abs() < f64::EPSILON);
        assert_eq!(row.outcome_status.as_deref(), Some("completed"));
        assert_eq!(
            row.attrs,
            vec![(
                "resilience.target.system".to_string(),
                "database".to_string()
            )]
        );
    }

    #[test]
    fn histogram_data_points_keep_buckets() {
        let request = request_with(vec![Metric {
            name: "tumult.experiment.duration".into(),
            description: String::new(),
            unit: "s".into(),
            data: Some(metric::Data::Histogram(Histogram {
                data_points: vec![HistogramDataPoint {
                    attributes: vec![],
                    start_time_unix_nano: 0,
                    time_unix_nano: 5,
                    count: 7,
                    sum: Some(42.5),
                    bucket_counts: vec![1, 2, 4],
                    explicit_bounds: vec![5.0, 10.0],
                    min: Some(1.0),
                    max: Some(9.0),
                    ..HistogramDataPoint::default()
                }],
                aggregation_temporality: 2,
            })),
            metadata: vec![],
        }]);

        let rows = metrics_request_to_rows(&request);
        assert_eq!(rows.histograms.len(), 1);
        let row = &rows.histograms[0];
        assert_eq!(row.count, 7);
        assert!((row.sum - 42.5).abs() < f64::EPSILON);
        assert_eq!(row.bucket_counts, vec![1, 2, 4]);
        assert_eq!(row.explicit_bounds, vec![5.0, 10.0]);
        assert_eq!(row.min, Some(1.0));
    }

    #[test]
    fn gauge_data_points() {
        let request = request_with(vec![Metric {
            name: "tumult.active_experiments".into(),
            description: String::new(),
            unit: String::new(),
            data: Some(metric::Data::Gauge(Gauge {
                data_points: vec![NumberDataPoint {
                    attributes: vec![],
                    time_unix_nano: 9,
                    value: Some(number_data_point::Value::AsDouble(1.0)),
                    ..NumberDataPoint::default()
                }],
            })),
            metadata: vec![],
        }]);
        let rows = metrics_request_to_rows(&request);
        assert_eq!(rows.gauges.len(), 1);
        assert_eq!(rows.gauges[0].ts_ns, 9);
    }

    fn bare_metric(name: &str, data: Option<metric::Data>) -> Metric {
        Metric {
            name: name.into(),
            description: String::new(),
            unit: String::new(),
            data,
            metadata: vec![],
        }
    }

    #[test]
    fn metrics_without_supported_data_are_skipped() {
        use opentelemetry_proto::tonic::metrics::v1::{ExponentialHistogram, Summary};

        let request = request_with(vec![
            bare_metric("tumult.no_data", None),
            bare_metric(
                "tumult.exp_histogram",
                Some(metric::Data::ExponentialHistogram(ExponentialHistogram {
                    data_points: vec![],
                    aggregation_temporality: 2,
                })),
            ),
            bare_metric(
                "tumult.summary",
                Some(metric::Data::Summary(Summary {
                    data_points: vec![],
                })),
            ),
        ]);

        let rows = metrics_request_to_rows(&request);
        assert!(rows.sums.is_empty());
        assert!(rows.gauges.is_empty());
        assert!(rows.histograms.is_empty());
    }

    #[test]
    fn missing_point_values_and_timestamps_fall_back_safely() {
        let request = request_with(vec![
            bare_metric(
                "tumult.unvalued_sum",
                Some(metric::Data::Sum(Sum {
                    data_points: vec![NumberDataPoint {
                        attributes: vec![],
                        // No value recorded: the row must default to zero.
                        value: None,
                        // Beyond i64 range: the timestamp must saturate, not wrap.
                        time_unix_nano: u64::MAX,
                        ..NumberDataPoint::default()
                    }],
                    aggregation_temporality: 2,
                    is_monotonic: true,
                })),
            ),
            bare_metric(
                "tumult.unsummed_histogram",
                Some(metric::Data::Histogram(Histogram {
                    data_points: vec![HistogramDataPoint {
                        attributes: vec![
                            kv(
                                keys::EXPERIMENT_NAME,
                                Value::StringValue("pg-failover".into()),
                            ),
                            kv(keys::FAULT_PLUGIN, Value::StringValue("pg".into())),
                        ],
                        time_unix_nano: 3,
                        count: 1,
                        // Sum/min/max absent: zero and None, respectively.
                        sum: None,
                        min: None,
                        max: None,
                        bucket_counts: vec![u64::MAX],
                        explicit_bounds: vec![],
                        ..HistogramDataPoint::default()
                    }],
                    aggregation_temporality: 2,
                })),
            ),
        ]);

        let rows = metrics_request_to_rows(&request);
        assert_eq!(rows.sums.len(), 1);
        assert!((rows.sums[0].value - 0.0).abs() < f64::EPSILON);
        assert_eq!(rows.sums[0].ts_ns, i64::MAX);

        assert_eq!(rows.histograms.len(), 1);
        let hist = &rows.histograms[0];
        assert!((hist.sum - 0.0).abs() < f64::EPSILON);
        assert_eq!(hist.min, None);
        assert_eq!(hist.max, None);
        assert_eq!(hist.bucket_counts, vec![i64::MAX]);
        assert_eq!(hist.experiment_name.as_deref(), Some("pg-failover"));
        assert_eq!(hist.plugin_name.as_deref(), Some("pg"));
    }

    /// One point of each kind: a sum, a gauge and a histogram.
    fn one_point_of_each_kind() -> Vec<Metric> {
        let number = NumberDataPoint {
            value: Some(number_data_point::Value::AsInt(1)),
            ..NumberDataPoint::default()
        };
        vec![
            bare_metric(
                "requests",
                Some(metric::Data::Sum(Sum {
                    data_points: vec![number.clone()],
                    aggregation_temporality: 2,
                    is_monotonic: true,
                })),
            ),
            bare_metric(
                "pool.size",
                Some(metric::Data::Gauge(Gauge {
                    data_points: vec![number],
                })),
            ),
            bare_metric(
                "http.server.request.duration",
                Some(metric::Data::Histogram(Histogram {
                    data_points: vec![HistogramDataPoint {
                        count: 1,
                        bucket_counts: vec![1, 0],
                        explicit_bounds: vec![0.25],
                        ..HistogramDataPoint::default()
                    }],
                    aggregation_temporality: 2,
                })),
            ),
        ]
    }

    /// The resource attributes of each point of `rows`.
    fn point_resources(rows: &MetricRows) -> Vec<&Vec<(String, String)>> {
        let sums = rows.sums.iter().map(|r| &r.resource_attrs);
        let gauges = rows.gauges.iter().map(|r| &r.resource_attrs);
        let histograms = rows.histograms.iter().map(|r| &r.resource_attrs);
        sums.chain(gauges).chain(histograms).collect()
    }

    #[test]
    fn a_metric_point_keeps_the_service_name_of_its_resource() {
        // The metric tables have no service column: a reader such as the
        // SLI proposer finds the service of a point in these attributes.
        let request = request_with(one_point_of_each_kind());

        let rows = metrics_request_to_rows(&request);

        let resources = point_resources(&rows);
        assert_eq!(resources.len(), 3);
        for attrs in resources {
            assert_eq!(attrs, &[("service.name".to_string(), "tumult".to_string())]);
        }
    }

    #[test]
    fn a_metric_point_of_a_resource_with_no_service_name_names_none() {
        let mut request = request_with(one_point_of_each_kind());
        request.resource_metrics[0].resource = None;

        let rows = metrics_request_to_rows(&request);

        let resources = point_resources(&rows);
        assert_eq!(resources.len(), 3);
        assert!(resources.iter().all(|attrs| attrs.is_empty()), "{rows:?}");
    }
}

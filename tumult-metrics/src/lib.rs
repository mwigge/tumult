// Imported from kronika (Apache-2.0, same author). Pedantic lints are
// scoped to tumult-native crates: this crate predates the pedantic gate and
// carries intentional patterns it flags (timestamp/score casts, f64
// comparisons). CI still applies -D warnings to it.
#![allow(clippy::pedantic)]

//! `tumult-metrics` — a YAML semantic metric layer (Rill-style metrics
//! views) compiled to SQL.
//!
//! A [`MetricDef`] names a source table, a measure and dimensions. [`to_sql`]
//! compiles a definition (plus caller-supplied group-bys and a time range)
//! into a single `SELECT`. **Every identifier is strictly validated**
//! (`[a-z0-9_.]` only) before it is interpolated, which makes SQL injection
//! through a metric definition impossible by construction. A string in an
//! equality condition is bound as a parameter, never written into the
//! statement.

use std::path::Path;

use serde::{Deserialize, Serialize};
use tumult_lake::bind::Binds;

/// Errors from loading, validating or compiling metric definitions.
#[derive(Debug, thiserror::Error)]
pub enum MetricsError {
    #[error(transparent)]
    Io(#[from] std::io::Error),

    #[error(transparent)]
    Yaml(#[from] serde_yaml::Error),

    #[error(
        "invalid identifier {0:?}: only lowercase [a-z0-9_.] is allowed \
         (this restriction exists to make SQL injection impossible)"
    )]
    InvalidIdentifier(String),

    #[error("invalid literal {0:?} in a condition: strings must not contain NUL")]
    InvalidLiteral(String),

    #[error("invalid quantile {0}: a quantile is a share from 0 to 1")]
    InvalidQuantile(f64),
}

/// One side of a [`Measure::Rate`]: a column to aggregate, optionally
/// restricted by equality conditions. The special column `"*"` counts rows.
/// `condition` and `conditions` are ANDed together (`conditions` exists so a
/// rate term can pin more than one column, e.g. a metric name plus a dim).
#[derive(Debug, Clone, Deserialize)]
pub struct Term {
    pub column: String,
    #[serde(default)]
    pub condition: Option<Condition>,
    #[serde(default)]
    pub conditions: Vec<Condition>,
}

/// A literal in an equality condition. A string is bound; a number or a
/// boolean is written as SQL.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum Literal {
    Bool(bool),
    Num(f64),
    Str(String),
}

/// `column = literal`, with a string literal bound.
#[derive(Debug, Clone, Deserialize)]
pub struct Condition {
    pub column: String,
    pub equals: Literal,
}

/// How a metric aggregates.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Measure {
    /// `COUNT(*)`
    Count,
    /// `SUM(column)`
    Sum { column: String },
    /// `AVG(column)`
    Avg { column: String },
    /// `COUNT(DISTINCT column)` — e.g. coverage of target systems.
    CountDistinct { column: String },
    /// `num / NULLIF(den, 0)` where each side is a [`Term`].
    Rate { num: Term, den: Term },
    /// `quantile_cont(column, quantile)` — e.g. the p95 of a duration is
    /// the quantile 0.95.
    Quantile { column: String, quantile: f64 },
    /// The rows of the time that is asked for, per second of it.
    PerSecond,
}

/// What the value of a metric measures. It says how to show the value: a
/// duration with its unit, a ratio as a percentage, a count as it is, a
/// rate as so many a second.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    Seconds,
    Nanoseconds,
    Ratio,
    Count,
    PerSecond,
}

/// A semantic metric definition, one per YAML file.
#[derive(Debug, Clone, Deserialize)]
pub struct MetricDef {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    /// What the value measures; a metric without a unit is a plain number.
    #[serde(default)]
    pub unit: Option<Unit>,
    pub source_table: String,
    pub measure: Measure,
    #[serde(default)]
    pub dimensions: Vec<String>,
    /// Time column used for range filtering (epoch nanoseconds).
    #[serde(default = "default_time_col")]
    pub time_col: String,
    /// Optional metric-level equality filter.
    #[serde(default)]
    pub condition: Option<Condition>,
    /// Rows to leave out: each one for which any of these holds.
    #[serde(default)]
    pub exclude: Vec<Condition>,
}

fn default_time_col() -> String {
    "ts_ns".to_string()
}

/// `true` if `s` is a non-empty identifier of `[a-z0-9_.]` characters only.
fn valid_ident(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '.')
}

fn check_ident(s: &str) -> Result<(), MetricsError> {
    if valid_ident(s) {
        Ok(())
    } else {
        Err(MetricsError::InvalidIdentifier(s.to_string()))
    }
}

fn render_literal(literal: &Literal, binds: &mut Binds) -> Result<String, MetricsError> {
    Ok(match literal {
        Literal::Bool(b) => b.to_string().to_uppercase(),
        Literal::Num(n) => n.to_string(),
        Literal::Str(s) => {
            if s.contains('\0') {
                return Err(MetricsError::InvalidLiteral(s.clone()));
            }
            binds.text(s)
        }
    })
}

fn render_condition(cond: &Condition, binds: &mut Binds) -> Result<String, MetricsError> {
    check_ident(&cond.column)?;
    Ok(format!(
        "{} = {}",
        cond.column,
        render_literal(&cond.equals, binds)?
    ))
}

fn render_term(term: &Term, binds: &mut Binds) -> Result<String, MetricsError> {
    let mut conds = Vec::new();
    if let Some(cond) = &term.condition {
        conds.push(render_condition(cond, binds)?);
    }
    for cond in &term.conditions {
        conds.push(render_condition(cond, binds)?);
    }
    let condition = if conds.is_empty() {
        None
    } else {
        Some(conds.join(" AND "))
    };
    if term.column == "*" {
        return Ok(match condition {
            Some(cond) => format!("COUNT(*) FILTER (WHERE {cond})"),
            None => "COUNT(*)".to_string(),
        });
    }
    check_ident(&term.column)?;
    Ok(match condition {
        Some(cond) => format!(
            "SUM(CASE WHEN {cond} THEN CAST({} AS DOUBLE) ELSE 0 END)",
            term.column
        ),
        None => format!("SUM(CAST({} AS DOUBLE))", term.column),
    })
}

/// The aggregate of `measure`. `length_ns` is the SQL of how many
/// nanoseconds one value covers.
fn render_measure(
    measure: &Measure,
    length_ns: &str,
    binds: &mut Binds,
) -> Result<String, MetricsError> {
    Ok(match measure {
        Measure::Count => "COUNT(*)".to_string(),
        Measure::PerSecond => format!("COUNT(*) * 1e9 / NULLIF({length_ns}, 0)"),
        Measure::Sum { column } => {
            check_ident(column)?;
            format!("SUM({column})")
        }
        Measure::Avg { column } => {
            check_ident(column)?;
            format!("AVG({column})")
        }
        Measure::CountDistinct { column } => {
            check_ident(column)?;
            format!("COUNT(DISTINCT {column})")
        }
        Measure::Rate { num, den } => {
            let num = render_term(num, binds)?;
            format!("{num} / NULLIF({}, 0)", render_term(den, binds)?)
        }
        Measure::Quantile { column, quantile } => {
            check_ident(column)?;
            if !(0.0..=1.0).contains(quantile) {
                return Err(MetricsError::InvalidQuantile(*quantile));
            }
            format!("quantile_cont(CAST({column} AS DOUBLE), {quantile})")
        }
    })
}

/// The predicates of the rows of `def` in `time_range`.
fn render_rows(
    def: &MetricDef,
    time_range: Option<(i64, i64)>,
    binds: &mut Binds,
) -> Result<Vec<String>, MetricsError> {
    let mut wheres = Vec::new();
    if let Some(cond) = &def.condition {
        wheres.push(render_condition(cond, binds)?);
    }
    for left_out in &def.exclude {
        check_ident(&left_out.column)?;
        let literal = render_literal(&left_out.equals, binds)?;
        wheres.push(format!("{} IS DISTINCT FROM {literal}", left_out.column));
    }
    if let Some((start, end)) = time_range {
        wheres.push(format!("{} >= {start}", def.time_col));
        wheres.push(format!("{} < {end}", def.time_col));
    }
    Ok(wheres)
}

/// Validate every identifier in a definition (also called by `load_dir`).
pub fn validate(def: &MetricDef) -> Result<(), MetricsError> {
    check_ident(&def.name)?;
    check_ident(&def.source_table)?;
    check_ident(&def.time_col)?;
    for dim in &def.dimensions {
        check_ident(dim)?;
    }
    let mut binds = Binds::new();
    render_measure(&def.measure, "1", &mut binds)?; // validates measure internals
    render_rows(def, None, &mut binds)?;
    Ok(())
}

/// Compile a definition into SQL. `group_by` dimensions are caller-supplied
/// (and equally validated); `time_range` is `[start_ns, end_ns)` on
/// `def.time_col`. The strings of the conditions are bound in `binds`,
/// the values to run the statement with.
///
/// # Errors
/// Returns [`MetricsError::InvalidIdentifier`] if any identifier (including
/// caller-supplied group-bys) contains characters outside `[a-z0-9_.]`.
pub fn to_sql(
    def: &MetricDef,
    group_by: &[&str],
    time_range: Option<(i64, i64)>,
    binds: &mut Binds,
) -> Result<String, MetricsError> {
    validate(def)?;

    let mut dims: Vec<String> = def.dimensions.clone();
    for dim in group_by {
        check_ident(dim)?;
        dims.push((*dim).to_string());
    }

    // With no time range the rows cover the time from the first to the last.
    let length_ns = time_range.map_or_else(
        || format!("(MAX({0}) - MIN({0}))", def.time_col),
        |(start, end)| (end - start).to_string(),
    );
    let measure_sql = render_measure(&def.measure, &length_ns, binds)?;
    let select_dims = if dims.is_empty() {
        String::new()
    } else {
        format!("{}, ", dims.join(", "))
    };

    let wheres = render_rows(def, time_range, binds)?;
    let where_sql = if wheres.is_empty() {
        String::new()
    } else {
        format!("\nWHERE {}", wheres.join("\n  AND "))
    };

    let group_sql = if dims.is_empty() {
        String::new()
    } else {
        format!(
            "\nGROUP BY {}\nORDER BY {}",
            dims.join(", "),
            dims.join(", ")
        )
    };

    Ok(format!(
        "SELECT {select_dims}{measure_sql} AS value\nFROM {}{where_sql}{group_sql}",
        def.source_table
    ))
}

/// `ns` nanoseconds, bound in `binds`.
fn bound_ns(ns: i64, binds: &mut Binds) -> String {
    format!("CAST({} AS BIGINT)", binds.text(&ns.to_string()))
}

/// Compile a definition into a **time-bucketed series** SQL: the same measure
/// as [`to_sql`], aggregated per `bucket_ns`-wide bucket of `def.time_col`,
/// plus the caller-supplied `group_by` dimensions. Each row carries
/// `bucket_s` (bucket start, epoch seconds) and `value`.
///
/// The bucket expression is derived inside a subquery so the definition's own
/// `time_col` filter still applies to raw rows; everything interpolated is
/// validated by [`validate`]. The strings of the conditions and the width
/// of a bucket are bound in `binds`, so a series of any width has one
/// statement text.
///
/// # Errors
/// Same as [`to_sql`].
pub fn to_sql_bucketed(
    def: &MetricDef,
    bucket_ns: i64,
    group_by: &[&str],
    time_range: Option<(i64, i64)>,
    binds: &mut Binds,
) -> Result<String, MetricsError> {
    validate(def)?;
    if bucket_ns <= 0 {
        return Err(MetricsError::InvalidIdentifier(format!(
            "bucket_ns must be positive, got {bucket_ns}"
        )));
    }
    let mut dims: Vec<String> = Vec::new();
    for dim in group_by {
        check_ident(dim)?;
        dims.push((*dim).to_string());
    }
    let length_ns = match def.measure {
        Measure::PerSecond => bound_ns(bucket_ns, binds),
        _ => String::new(),
    };
    let measure_sql = render_measure(&def.measure, &length_ns, binds)?;
    let select_dims = if dims.is_empty() {
        String::new()
    } else {
        format!(", {}", dims.join(", "))
    };
    let wheres = render_rows(def, time_range, binds)?;
    let where_sql = if wheres.is_empty() {
        String::new()
    } else {
        format!("\nWHERE {}", wheres.join("\n  AND "))
    };
    let group_sql = if dims.is_empty() {
        "\nGROUP BY bucket_s\nORDER BY bucket_s".to_string()
    } else {
        format!(
            "\nGROUP BY bucket_s, {}\nORDER BY bucket_s, {}",
            dims.join(", "),
            dims.join(", ")
        )
    };
    let width = bound_ns(bucket_ns, binds);
    Ok(format!(
        "SELECT ({} // {width}) * {width} // 1000000000 AS bucket_s{select_dims}, \
         {measure_sql} AS value\nFROM {}{where_sql}{group_sql}",
        def.time_col, def.source_table
    ))
}

/// Load every `*.yaml`/`*.yml` metric definition in a directory (sorted by
/// file name) and validate them.
///
/// # Errors
/// Returns an error if the directory cannot be read, a file fails to parse,
/// or a definition fails validation.
pub fn load_dir(path: &Path) -> Result<Vec<MetricDef>, MetricsError> {
    let mut files: Vec<_> = std::fs::read_dir(path)?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "yaml" || e == "yml"))
        .collect();
    files.sort();
    let mut defs = Vec::with_capacity(files.len());
    for file in files {
        let def: MetricDef = serde_yaml::from_str(&std::fs::read_to_string(&file)?)?;
        validate(&def)?;
        defs.push(def);
    }
    Ok(defs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pass_rate_def() -> MetricDef {
        serde_yaml::from_str(
            r#"
name: hypothesis_pass_rate
description: Fraction of experiment runs whose hypothesis held
source_table: spans
time_col: ts_ns
measure:
  type: rate
  num:
    column: hypothesis_met
    condition: { column: span_name, equals: "resilience.experiment" }
  den:
    column: "*"
    condition: { column: span_name, equals: "resilience.experiment" }
dimensions: []
"#,
        )
        .unwrap()
    }

    #[test]
    fn rate_compiles_with_filters() {
        let mut binds = Binds::new();
        let sql = to_sql(&pass_rate_def(), &[], None, &mut binds).unwrap();
        assert!(sql.contains("SUM(CASE WHEN span_name = $1 THEN"));
        assert!(sql.contains("COUNT(*) FILTER (WHERE span_name = $2)"));
        assert!(sql.contains("NULLIF"));
        assert!(sql.contains("FROM spans"));
        assert_eq!(
            binds.params(),
            ["resilience.experiment", "resilience.experiment"]
        );
    }

    #[test]
    fn group_by_and_time_range_compile() {
        let def: MetricDef = serde_yaml::from_str(
            r#"
name: experiment_count
source_table: spans
measure: { type: count }
dimensions: [target_system]
condition: { column: span_name, equals: "resilience.experiment" }
"#,
        )
        .unwrap();
        let mut binds = Binds::new();
        let sql = to_sql(&def, &["target_environment"], Some((10, 20)), &mut binds).unwrap();
        assert!(sql.contains("SELECT target_system, target_environment, COUNT(*) AS value"));
        assert!(sql.contains("WHERE span_name = $1"));
        assert_eq!(binds.params(), ["resilience.experiment"]);
        assert!(sql.contains("ts_ns >= 10"));
        assert!(sql.contains("ts_ns < 20"));
        assert!(sql.contains("GROUP BY target_system, target_environment"));
    }

    #[test]
    fn rate_term_and_lists_conditions() {
        let def: MetricDef = serde_yaml::from_str(
            r#"
name: deviation_rate
source_table: metric_sums
measure:
  type: rate
  num:
    column: "*"
    conditions:
      - { column: metric_name, equals: "tumult.hypothesis.deviations.total" }
  den:
    column: "*"
    condition: { column: metric_name, equals: "tumult.experiments.total" }
    conditions:
      - { column: outcome_status, equals: "success" }
"#,
        )
        .unwrap();
        let mut binds = Binds::new();
        let sql = to_sql(&def, &[], None, &mut binds).unwrap();
        assert!(sql.contains("COUNT(*) FILTER (WHERE metric_name = $1)"));
        assert!(sql.contains("metric_name = $2 AND outcome_status = $3"));
        assert_eq!(
            binds.params(),
            [
                "tumult.hypothesis.deviations.total",
                "tumult.experiments.total",
                "success"
            ]
        );
    }

    #[test]
    fn injection_in_table_name_is_rejected() {
        let def: MetricDef = serde_yaml::from_str(
            r#"
name: evil
source_table: "spans; DROP TABLE spans"
measure: { type: count }
"#,
        )
        .unwrap();
        assert!(matches!(
            to_sql(&def, &[], None, &mut Binds::new()),
            Err(MetricsError::InvalidIdentifier(_))
        ));
    }

    #[test]
    fn injection_in_group_by_is_rejected() {
        let def = pass_rate_def();
        assert!(matches!(
            to_sql(&def, &["x' OR '1'='1"], None, &mut Binds::new()),
            Err(MetricsError::InvalidIdentifier(_))
        ));
    }

    #[test]
    fn a_string_literal_is_bound_and_never_written_into_the_statement() {
        let cond = Condition {
            column: "outcome_status".into(),
            equals: Literal::Str("it's".into()),
        };
        let mut binds = Binds::new();
        assert_eq!(
            render_condition(&cond, &mut binds).unwrap(),
            "outcome_status = $1"
        );
        assert_eq!(binds.params(), ["it's"]);
    }

    #[test]
    fn bucketed_series_compiles() {
        let mut binds = Binds::new();
        let sql = to_sql_bucketed(
            &pass_rate_def(),
            3_600_000_000_000,
            &[],
            Some((10, 20)),
            &mut binds,
        )
        .unwrap();
        let width = format!("CAST(${} AS BIGINT)", binds.params().len());
        assert!(sql.contains(&format!(
            "SELECT (ts_ns // {width}) * {width} // 1000000000 AS bucket_s"
        )));
        assert!(sql.contains("AS value\nFROM spans"));
        assert!(sql.contains("ts_ns >= 10"));
        assert!(sql.contains("GROUP BY bucket_s\nORDER BY bucket_s"));
    }

    #[test]
    fn the_width_of_a_bucket_is_bound_and_never_written_into_the_statement() {
        let series = |bucket_ns: i64| {
            let mut binds = Binds::new();
            let sql = to_sql_bucketed(&pass_rate_def(), bucket_ns, &[], None, &mut binds).unwrap();
            (sql, binds.params().to_vec())
        };

        let (seconds, seconds_binds) = series(15_000_000_000);
        let (days, days_binds) = series(86_400_000_000_000);

        assert_eq!(seconds, days);
        assert!(!seconds.contains("15000000000"), "{seconds}");
        assert_eq!(seconds_binds.last().unwrap(), "15000000000");
        assert_eq!(days_binds.last().unwrap(), "86400000000000");
    }

    #[test]
    fn bucketed_series_with_dimension() {
        let def: MetricDef = serde_yaml::from_str(
            r#"
name: experiment_count
source_table: spans
measure: { type: count }
condition: { column: span_name, equals: "resilience.experiment" }
"#,
        )
        .unwrap();
        let sql = to_sql_bucketed(
            &def,
            86_400_000_000_000,
            &["target_system"],
            None,
            &mut Binds::new(),
        )
        .unwrap();
        assert!(sql.contains("AS bucket_s, target_system, COUNT(*) AS value"));
        assert!(sql.contains("GROUP BY bucket_s, target_system"));
    }

    #[test]
    fn load_dir_reads_yaml_definitions() {
        let dir = tempfile::TempDir::new().unwrap();
        std::fs::write(
            dir.path().join("mttr.yaml"),
            r#"
name: mttr
source_table: spans
measure: { type: avg, column: recovery_time_s }
condition: { column: span_name, equals: "resilience.experiment" }
"#,
        )
        .unwrap();
        let defs = load_dir(dir.path()).unwrap();
        assert_eq!(defs.len(), 1);
        assert_eq!(defs[0].name, "mttr");
        assert_eq!(defs[0].time_col, "ts_ns");
    }

    #[test]
    fn sum_avg_and_count_distinct_render_their_aggregates() {
        let def: MetricDef = serde_yaml::from_str(
            r#"
name: action_duration_s
source_table: spans
measure: { type: sum, column: duration_s }
"#,
        )
        .unwrap();
        assert!(to_sql(&def, &[], None, &mut Binds::new())
            .unwrap()
            .contains("SUM(duration_s) AS value"));

        let def: MetricDef = serde_yaml::from_str(
            r#"
name: avg_duration
source_table: spans
measure: { type: avg, column: duration_s }
"#,
        )
        .unwrap();
        assert!(to_sql(&def, &[], None, &mut Binds::new())
            .unwrap()
            .contains("AVG(duration_s) AS value"));

        let def: MetricDef = serde_yaml::from_str(
            r#"
name: experiment_coverage
source_table: spans
measure: { type: count_distinct, column: target_system }
"#,
        )
        .unwrap();
        assert!(to_sql(&def, &[], None, &mut Binds::new())
            .unwrap()
            .contains("COUNT(DISTINCT target_system) AS value"));
    }

    #[test]
    fn boolean_and_numeric_literals_render_unquoted() {
        let bool_cond = Condition {
            column: "hypothesis_met".into(),
            equals: Literal::Bool(true),
        };
        assert_eq!(
            render_condition(&bool_cond, &mut Binds::new()).unwrap(),
            "hypothesis_met = TRUE"
        );

        let num_cond = Condition {
            column: "status_code".into(),
            equals: Literal::Num(2.5),
        };
        assert_eq!(
            render_condition(&num_cond, &mut Binds::new()).unwrap(),
            "status_code = 2.5"
        );
    }

    #[test]
    fn nul_in_string_literal_is_rejected() {
        let cond = Condition {
            column: "outcome_status".into(),
            equals: Literal::Str("ok\0evil".into()),
        };
        assert!(matches!(
            render_condition(&cond, &mut Binds::new()),
            Err(MetricsError::InvalidLiteral(_))
        ));
    }

    #[test]
    fn bucketed_series_rejects_non_positive_bucket() {
        let def = pass_rate_def();
        for bucket_ns in [0, -1] {
            let err = to_sql_bucketed(&def, bucket_ns, &[], None, &mut Binds::new()).unwrap_err();
            assert!(
                matches!(err, MetricsError::InvalidIdentifier(_)),
                "bucket_ns {bucket_ns}: got: {err:?}"
            );
            assert!(err.to_string().contains("bucket_ns must be positive"));
        }
    }

    fn quantile_def(quantile: f64) -> MetricDef {
        MetricDef {
            name: "action_duration_p95".into(),
            description: None,
            unit: Some(Unit::Nanoseconds),
            source_table: "spans".into(),
            measure: Measure::Quantile {
                column: "duration_ns".into(),
                quantile,
            },
            dimensions: Vec::new(),
            time_col: "ts_ns".into(),
            condition: None,
            exclude: Vec::new(),
        }
    }

    #[test]
    fn a_quantile_measure_compiles_to_the_quantile_of_its_column() {
        let sql = to_sql(&quantile_def(0.95), &[], None, &mut Binds::new()).unwrap();

        assert_eq!(
            sql,
            "SELECT quantile_cont(CAST(duration_ns AS DOUBLE), 0.95) AS value\nFROM spans"
        );
    }

    #[test]
    fn a_quantile_measure_is_read_from_yaml() {
        let def: MetricDef = serde_yaml::from_str(
            r"
name: action_duration_p95
source_table: spans
measure: { type: quantile, column: duration_ns, quantile: 0.95 }
",
        )
        .unwrap();

        assert!(to_sql(&def, &[], None, &mut Binds::new())
            .unwrap()
            .contains("quantile_cont(CAST(duration_ns AS DOUBLE), 0.95)"));
    }

    #[test]
    fn a_quantile_is_a_share_from_zero_to_one() {
        for inside in [0.0, 0.5, 1.0] {
            assert!(validate(&quantile_def(inside)).is_ok(), "{inside}");
        }
        for outside in [-0.001, 1.001, f64::NAN, f64::INFINITY] {
            let refused = validate(&quantile_def(outside)).unwrap_err();
            assert!(
                matches!(refused, MetricsError::InvalidQuantile(_)),
                "{outside}: {refused:?}"
            );
            assert!(refused.to_string().contains("from 0 to 1"), "{refused}");
        }
    }

    #[test]
    fn the_column_of_a_quantile_is_checked_like_every_identifier() {
        let mut def = quantile_def(0.5);
        def.measure = Measure::Quantile {
            column: "duration_ns; DROP TABLE spans".into(),
            quantile: 0.5,
        };

        assert!(matches!(
            validate(&def),
            Err(MetricsError::InvalidIdentifier(_))
        ));
    }

    #[test]
    fn a_metric_says_the_unit_of_its_value() {
        let unit_of = |line: &str| {
            serde_yaml::from_str::<MetricDef>(&format!(
                "name: m\nsource_table: spans\nmeasure: {{ type: count }}\n{line}\n"
            ))
            .map(|def| def.unit)
        };

        assert_eq!(unit_of("unit: seconds").unwrap(), Some(Unit::Seconds));
        assert_eq!(
            unit_of("unit: nanoseconds").unwrap(),
            Some(Unit::Nanoseconds)
        );
        assert_eq!(unit_of("unit: ratio").unwrap(), Some(Unit::Ratio));
        assert_eq!(unit_of("unit: count").unwrap(), Some(Unit::Count));
        // A metric without a unit is a plain number.
        assert_eq!(unit_of("").unwrap(), None);
        // A unit nobody knows is a mistake in the file, not a plain number.
        assert!(unit_of("unit: furlongs").is_err());
    }

    #[test]
    fn every_metric_shipped_with_tumult_says_its_unit() {
        let shipped = Path::new(env!("CARGO_MANIFEST_DIR")).join("../metrics");

        let metrics = load_dir(&shipped).unwrap();

        let mut units: Vec<(&str, Option<Unit>)> = metrics
            .iter()
            .map(|metric| (metric.name.as_str(), metric.unit))
            .collect();
        units.sort_by_key(|(name, _)| *name);
        assert_eq!(
            units,
            [
                ("action_duration_p95", Some(Unit::Nanoseconds)),
                ("action_duration_s", Some(Unit::Seconds)),
                ("coverage", Some(Unit::Count)),
                ("deviation_rate", Some(Unit::Ratio)),
                ("experiment_count", Some(Unit::Count)),
                ("experiment_coverage", Some(Unit::Count)),
                ("experiment_duration_s", Some(Unit::Seconds)),
                ("hypothesis_pass_rate", Some(Unit::Ratio)),
                ("mttr", Some(Unit::Seconds)),
                ("service_answer_time_p95", Some(Unit::Nanoseconds)),
                ("service_error_share", Some(Unit::Ratio)),
                ("service_requests_per_second", Some(Unit::PerSecond)),
            ]
        );
        for metric in &metrics {
            assert!(metric.description.is_some(), "{} says nothing", metric.name);
        }
    }

    #[test]
    fn the_shipped_p95_of_the_action_duration_is_a_p95() {
        let shipped = Path::new(env!("CARGO_MANIFEST_DIR")).join("../metrics");
        let metrics = load_dir(&shipped).unwrap();
        let p95 = metrics
            .iter()
            .find(|metric| metric.name == "action_duration_p95")
            .expect("the metric");

        let sql = to_sql(p95, &[], None, &mut Binds::new()).unwrap();

        assert!(
            sql.contains("quantile_cont(CAST(duration_ns AS DOUBLE), 0.95)"),
            "{sql}"
        );
        assert_eq!(p95.unit, Some(Unit::Nanoseconds));
    }

    fn rate_def() -> MetricDef {
        serde_yaml::from_str(
            r#"
name: requests
source_table: spans
measure: { type: per_second }
condition: { column: span_kind, equals: "Server" }
exclude:
  - { column: service_name, equals: "tumult" }
  - { column: service_name, equals: "tumultd" }
"#,
        )
        .unwrap()
    }

    #[test]
    fn a_rate_is_the_rows_over_the_time_that_is_asked_for() {
        let mut binds = Binds::new();
        let sql = to_sql(&rate_def(), &[], Some((10, 30)), &mut binds).unwrap();
        assert_eq!(
            sql,
            "SELECT COUNT(*) * 1e9 / NULLIF(20, 0) AS value\nFROM spans\n\
             WHERE span_kind = $1\n  \
             AND service_name IS DISTINCT FROM $2\n  \
             AND service_name IS DISTINCT FROM $3\n  \
             AND ts_ns >= 10\n  AND ts_ns < 30"
        );
        assert_eq!(binds.params(), ["Server", "tumult", "tumultd"]);

        let sql = to_sql(&rate_def(), &[], None, &mut Binds::new()).unwrap();
        assert!(
            sql.contains("NULLIF((MAX(ts_ns) - MIN(ts_ns)), 0)"),
            "{sql}"
        );
    }

    #[test]
    fn a_rate_in_buckets_is_over_the_width_of_a_bucket() {
        let mut binds = Binds::new();
        let sql = to_sql_bucketed(&rate_def(), 60, &[], None, &mut binds).unwrap();
        assert!(
            sql.contains("COUNT(*) * 1e9 / NULLIF(CAST($1 AS BIGINT), 0) AS value"),
            "{sql}"
        );
        assert_eq!(binds.params()[0], "60");
    }

    #[test]
    fn the_columns_that_are_left_out_are_checked_like_every_identifier() {
        let def: MetricDef = serde_yaml::from_str(
            r#"
name: evil
source_table: spans
measure: { type: per_second }
exclude: [{ column: "1; DROP TABLE spans", equals: "x" }]
"#,
        )
        .unwrap();

        assert!(matches!(
            validate(&def),
            Err(MetricsError::InvalidIdentifier(_))
        ));
    }

    #[test]
    fn load_dir_on_missing_directory_is_io_error() {
        let missing = Path::new("/nonexistent/tumult-metrics-no-such-dir");
        assert!(matches!(load_dir(missing), Err(MetricsError::Io(_))));
    }

    #[test]
    fn load_dir_with_malformed_yaml_is_yaml_error() {
        let dir = tempfile::TempDir::new().unwrap();
        std::fs::write(dir.path().join("broken.yaml"), "name: [unclosed").unwrap();
        assert!(matches!(load_dir(dir.path()), Err(MetricsError::Yaml(_))));
    }

    #[test]
    fn validate_rejects_empty_and_uppercase_identifiers() {
        let empty_name: MetricDef = serde_yaml::from_str(
            r#"
name: ""
source_table: spans
measure: { type: count }
"#,
        )
        .unwrap();
        assert!(matches!(
            validate(&empty_name),
            Err(MetricsError::InvalidIdentifier(_))
        ));

        let uppercase_name: MetricDef = serde_yaml::from_str(
            r#"
name: PassRate
source_table: spans
measure: { type: count }
"#,
        )
        .unwrap();
        let err = validate(&uppercase_name).unwrap_err();
        assert!(matches!(err, MetricsError::InvalidIdentifier(_)));
        assert!(err.to_string().contains("PassRate"));

        let uppercase_dim: MetricDef = serde_yaml::from_str(
            r#"
name: pass_rate
source_table: spans
measure: { type: count }
dimensions: [TargetSystem]
"#,
        )
        .unwrap();
        assert!(matches!(
            validate(&uppercase_dim),
            Err(MetricsError::InvalidIdentifier(_))
        ));
    }
}

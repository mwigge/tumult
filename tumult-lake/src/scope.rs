//! The environment scope of a read: the one rule that confines a query to
//! the environments a reader may see. An empty list is every environment,
//! so there is no predicate. Otherwise a row is in scope when its
//! environment is in the list; a row with no environment is in no list,
//! so a scoped reader never sees it. Each name is a bound value, never
//! part of the statement text.

use crate::bind::Binds;

/// `column IN ($1, $2)`: `column` holds one of `envs`, each bound in
/// `binds`. `None` when `envs` is empty (every environment).
#[must_use]
pub fn in_list(column: &str, envs: &[String], binds: &mut Binds) -> Option<String> {
    if envs.is_empty() {
        return None;
    }
    let list = envs
        .iter()
        .map(|env| binds.text(env))
        .collect::<Vec<_>>()
        .join(", ");
    Some(format!("{column} IN ({list})"))
}

/// `" AND <predicate>"`, to append to a WHERE clause, or nothing when there
/// is no predicate (every environment).
#[must_use]
pub fn and(predicate: Option<String>) -> String {
    predicate.map_or_else(String::new, |p| format!(" AND {p}"))
}

/// The key a metric point or a log record names its target environment
/// with, in its own attributes or in those of its resource.
const TARGET_ENVIRONMENT_KEY: &str = "resilience.target.environment";

/// The other keys the resource of a metric point or a log record names its
/// environment with: the OTel key, then its older name.
const RESOURCE_ENVIRONMENT_KEYS: [&str; 2] =
    ["deployment.environment.name", "deployment.environment"];

/// The scope of the rows of `table`, one of `spans`, `run_roots` and the
/// `metric_*` tables. `spans` binds its own `target_environment` (it lives
/// on the root span), and so does `run_roots`, where a run stored only as a
/// journal has no span. A metric point names its environment in its
/// attributes `attrs` (see [`named_in`]). `table` is a name from that fixed
/// list, written into the statement; the names in `envs` are bound in
/// `binds`. `None` when `envs` is empty.
#[must_use]
pub fn table_predicate(table: &str, envs: &[String], binds: &mut Binds) -> Option<String> {
    if table == "spans" || table == "run_roots" {
        return in_list("target_environment", envs, binds);
    }
    named_in(table, "attrs", envs, binds)
}

/// The rows of `table` that name one of `envs` as their environment, for a
/// metric point or a log record. Its environment is the first one it
/// stores: its own `resilience.target.environment`, in the map `own`, then
/// the `resilience.target.environment` of its resource, then the
/// `deployment.environment.name` of its resource, then the older
/// `deployment.environment`. This is the order a span takes its
/// environment in at ingest. A row that names none is in no list. `table`
/// and `own` are names from the code; the keys and the names in `envs` are
/// bound in `binds`. `None` when `envs` is empty.
#[must_use]
pub fn named_in(table: &str, own: &str, envs: &[String], binds: &mut Binds) -> Option<String> {
    if envs.is_empty() {
        return None;
    }
    let environment = environment_of(table, own, binds);
    in_list(&environment, envs, binds)
}

/// The environment of a row of `table` that [`named_in`] reads: the first
/// of the keys it names, or NULL. `table` and `own` are names from the
/// code; the keys are bound in `binds`.
#[must_use]
pub fn environment_of(table: &str, own: &str, binds: &mut Binds) -> String {
    let target = binds.text(TARGET_ENVIRONMENT_KEY);
    let mut keys = vec![
        format!("map_extract_value({table}.{own}, {target})"),
        format!("map_extract_value({table}.resource_attrs, {target})"),
    ];
    keys.extend(RESOURCE_ENVIRONMENT_KEYS.iter().map(|key| {
        format!(
            "map_extract_value({table}.resource_attrs, {})",
            binds.text(key)
        )
    }));
    format!("COALESCE({})", keys.join(", "))
}

/// The predicates of a scope in the statements that read them, for the SQL
/// corpus.
#[cfg(all(test, feature = "duckdb"))]
pub(crate) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    use tumult_test_utils::sql_fragment;
    let envs = vec!["prod".to_string(), "o'hare".to_string()];
    vec![
        sql_fragment!(
            "SELECT count(*) AS n FROM run_roots WHERE TRUE{}",
            and(in_list("target_environment", &envs, &mut Binds::new()))
        ),
        sql_fragment!(
            "SELECT count(*) AS n FROM metric_sums WHERE TRUE{}",
            and(table_predicate("metric_sums", &envs, &mut Binds::new()))
        ),
        sql_fragment!(
            "SELECT count(*) AS n FROM logs WHERE TRUE{}",
            and(named_in("logs", "log_attrs", &envs, &mut Binds::new()))
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn envs(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_string()).collect()
    }

    #[test]
    fn an_empty_list_is_every_environment_and_no_predicate() {
        let mut binds = Binds::new();
        assert_eq!(in_list("target_environment", &[], &mut binds), None);
        assert_eq!(table_predicate("spans", &[], &mut binds), None);
        assert_eq!(table_predicate("metric_sums", &[], &mut binds), None);
        assert_eq!(named_in("logs", "log_attrs", &[], &mut binds), None);
        assert!(binds.params().is_empty());
    }

    #[test]
    fn a_list_keeps_the_column_inside_its_bound_names() {
        let mut binds = Binds::new();
        assert_eq!(
            in_list("s.target_environment", &envs(&["prod"]), &mut binds).as_deref(),
            Some("s.target_environment IN ($1)")
        );
        assert_eq!(
            in_list("target_environment", &envs(&["dev", "staging"]), &mut binds).as_deref(),
            Some("target_environment IN ($2, $3)")
        );
        assert_eq!(binds.params(), ["prod", "dev", "staging"]);
    }

    #[test]
    fn a_name_with_a_quote_is_bound_as_it_is() {
        let mut binds = Binds::new();
        assert_eq!(
            in_list("env", &envs(&["it's", "dev"]), &mut binds).as_deref(),
            Some("env IN ($1, $2)")
        );
        assert_eq!(binds.params(), ["it's", "dev"]);
    }

    #[test]
    fn spans_bind_their_own_environment() {
        let mut binds = Binds::new();
        assert_eq!(
            table_predicate("spans", &envs(&["dev"]), &mut binds).as_deref(),
            Some("target_environment IN ($1)")
        );
        assert_eq!(binds.params(), ["dev"]);
    }

    #[test]
    fn the_roots_of_the_runs_bind_their_own_environment() {
        // A run stored only as a journal has no span to reach it through.
        let mut binds = Binds::new();
        assert_eq!(
            table_predicate("run_roots", &envs(&["dev"]), &mut binds).as_deref(),
            Some("target_environment IN ($1)")
        );
        assert_eq!(table_predicate("run_roots", &[], &mut binds), None);
    }

    #[test]
    fn a_metric_point_names_its_environment_itself_then_through_its_resource() {
        let mut binds = Binds::new();
        assert_eq!(
            table_predicate("metric_sums", &envs(&["dev", "staging"]), &mut binds).as_deref(),
            Some(
                "COALESCE(map_extract_value(metric_sums.attrs, $1), \
                 map_extract_value(metric_sums.resource_attrs, $1), \
                 map_extract_value(metric_sums.resource_attrs, $2), \
                 map_extract_value(metric_sums.resource_attrs, $3)) IN ($4, $5)"
            )
        );
        assert_eq!(
            binds.params(),
            [
                "resilience.target.environment",
                "deployment.environment.name",
                "deployment.environment",
                "dev",
                "staging"
            ]
        );
    }

    #[test]
    fn a_log_record_names_its_environment_in_its_own_attributes_first() {
        let mut binds = Binds::new();
        assert_eq!(
            named_in("logs", "log_attrs", &envs(&["prod"]), &mut binds).as_deref(),
            Some(
                "COALESCE(map_extract_value(logs.log_attrs, $1), \
                 map_extract_value(logs.resource_attrs, $1), \
                 map_extract_value(logs.resource_attrs, $2), \
                 map_extract_value(logs.resource_attrs, $3)) IN ($4)"
            )
        );
        assert_eq!(binds.params()[3], "prod");
        assert_eq!(named_in("logs", "log_attrs", &[], &mut binds), None);
        assert_eq!(binds.params().len(), 4);
    }

    #[test]
    fn the_suffix_joins_a_predicate_and_is_empty_without_one() {
        let mut binds = Binds::new();
        assert_eq!(and(Some("x = 1".to_string())), " AND x = 1");
        assert_eq!(and(None), "");
        assert_eq!(
            and(in_list("env", &envs(&["dev"]), &mut binds)),
            " AND env IN ($1)"
        );
        assert_eq!(and(in_list("env", &[], &mut binds)), "");
    }
}

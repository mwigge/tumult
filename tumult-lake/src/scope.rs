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

/// The scope of the rows of `table`, one of `spans`, `run_roots` and the
/// `metric_*` tables. `spans` binds its own `target_environment` (it lives
/// on the root span), and so does `run_roots`, where a run stored only as a
/// journal has no span; a metric point has no environment, so it reaches
/// the one of the root spans of its experiment through `experiment_name`.
/// `table` is a name from that fixed list, written into the statement;
/// the names in `envs` are bound in `binds`. `None` when `envs` is empty.
#[must_use]
pub fn table_predicate(table: &str, envs: &[String], binds: &mut Binds) -> Option<String> {
    if table == "spans" || table == "run_roots" {
        return in_list("target_environment", envs, binds);
    }
    in_list("se.target_environment", envs, binds).map(|env| {
        format!(
            "EXISTS (SELECT 1 FROM spans se WHERE se.experiment_name = {table}.experiment_name AND {env})"
        )
    })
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
    fn a_metric_table_reaches_the_environment_through_the_root_spans() {
        let mut binds = Binds::new();
        assert_eq!(
            table_predicate("metric_sums", &envs(&["dev", "staging"]), &mut binds).as_deref(),
            Some(
                "EXISTS (SELECT 1 FROM spans se \
                 WHERE se.experiment_name = metric_sums.experiment_name \
                 AND se.target_environment IN ($1, $2))"
            )
        );
        assert_eq!(binds.params(), ["dev", "staging"]);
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

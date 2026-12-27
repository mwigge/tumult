//! The SQL statements of the API that hold no value chosen at run time,
//! as named consts. A handler takes its statement from here, so that the
//! SQL corpus test can collect it. A statement built from a request is a
//! builder function next to its handler instead.

/// The registered gameday definitions, newest first, without their source.
pub(crate) const GAMEDAYS: &str = "SELECT id, name, content_hash, registered_at_ns, registered_by \
    FROM run_registry WHERE kind = 'gameday' \
    ORDER BY registered_at_ns DESC LIMIT 500";

/// The sum and gauge points of the experiment `$1` from `$2` to `$3`.
pub(crate) const METRIC_POINTS: &str =
    "SELECT 'sum' AS kind, ts_ns, metric_name, value, outcome_status, plugin_name \
    FROM metric_sums \
    WHERE experiment_name = $1 AND ts_ns BETWEEN $2 AND $3 \
    UNION ALL \
    SELECT 'gauge', ts_ns, metric_name, value, outcome_status, plugin_name \
    FROM metric_gauges \
    WHERE experiment_name = $1 AND ts_ns BETWEEN $2 AND $3 \
    ORDER BY 2 LIMIT 1000";

/// The ids of what the run queue can run: the experiment definitions and the
/// drafts.
pub(crate) const RUNNABLE: &str =
    "SELECT rg.id FROM run_registry rg WHERE rg.kind IS DISTINCT FROM 'gameday'";

/// The experiment definitions, but for gamedays and drafts, with their
/// number of runs. A draft is no test that a person planned, so one that
/// never ran is no gap.
pub(crate) const DEFINITIONS: &str = "SELECT rg.id, rg.name, \
    (SELECT COUNT(*) FROM runs r WHERE r.registry_id = rg.id) AS runs \
    FROM run_registry rg WHERE rg.kind IS NULL ORDER BY rg.name";

/// The edges from experiments to the compliance articles they evidence or map to.
pub(crate) const EVIDENCE_EDGES: &str = "SELECT DISTINCT src, rel, dst FROM graph_edges \
    WHERE rel IN ('evidences', 'maps_to_compliance')";

/// The declared dependencies between services.
pub(crate) const DEPENDS_ON_EDGES: &str =
    "SELECT DISTINCT src, dst FROM graph_edges WHERE rel = 'depends_on'";

/// The services that a source declares, by the id of their node. An
/// import marks each with `declared`, and takes the mark back from a
/// service that no source declares any more.
pub(crate) const DECLARED_SERVICES: &str = "SELECT id FROM graph_nodes \
    WHERE kind = 'service' AND json_extract_string(attrs, '$.declared') = 'true'";

/// What each source of the declared topology says of a service.
pub(crate) const SERVICE_DECLARATIONS: &str =
    "SELECT service, source, owner, tier, imported_at_ns FROM topology_services";

/// The dependencies that each source of the declared topology declares.
pub(crate) const DEPENDENCY_DECLARATIONS: &str =
    "SELECT service, depends_on, source, imported_at_ns FROM topology_dependencies";

/// The statements of this module, for the SQL corpus.
#[cfg(test)]
pub(crate) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    tumult_test_utils::sql_statements![
        GAMEDAYS,
        METRIC_POINTS,
        RUNNABLE,
        DEFINITIONS,
        EVIDENCE_EDGES,
        DEPENDS_ON_EDGES,
        DECLARED_SERVICES,
        SERVICE_DECLARATIONS,
        DEPENDENCY_DECLARATIONS,
    ]
}

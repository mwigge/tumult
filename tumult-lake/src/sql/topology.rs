//! The statements of the declared topology by source
//! (`duckdb_store/topology.rs`).

/// The services each source declares, in the order its file had them.
pub(crate) const SERVICES: &str = "SELECT source, service, owner, tier, imported_at_ns \
    FROM topology_services ORDER BY source, position";

/// The dependencies each source declares, in the order its file had them.
pub(crate) const DEPENDENCIES: &str = "SELECT source, service, depends_on, imported_at_ns \
    FROM topology_dependencies ORDER BY source, position";

/// Whether the lake has the tables of the sources. A lake that only a
/// release before 3.1.3 opened for writing has none.
pub(crate) const HAS_SOURCES: &str = "SELECT count(*) > 0 FROM duckdb_tables() \
    WHERE database_name = current_database() AND schema_name = 'main' \
        AND table_name = 'topology_services'";

/// What the source `?` declared, taken away.
pub(crate) const DELETE_SERVICES: &str = "DELETE FROM topology_services WHERE source = ?";
pub(crate) const DELETE_DEPENDENCIES: &str = "DELETE FROM topology_dependencies WHERE source = ?";

/// What the graph of the database `prefix` (such as `legacy.`, or nothing
/// for this lake) says of the declared services, in the columns of
/// `topology_services`. Step 39 of `migrate` reads the graph in the same
/// way: the source is `file`, and the time is not known.
pub(crate) fn graph_services(prefix: &str) -> String {
    format!(
        "WITH named AS ( \
            SELECT id FROM {prefix}graph_nodes \
            WHERE kind = 'service' AND json_extract_string(attrs, '$.declared') = 'true' \
            UNION \
            SELECT src FROM {prefix}graph_edges \
            WHERE run_id = '__topology__' AND rel = 'depends_on' \
            UNION \
            SELECT dst FROM {prefix}graph_edges \
            WHERE run_id = '__topology__' AND rel = 'depends_on' \
        ) \
        SELECT 'file' AS source, substr(named.id, 5) AS service, \
            json_extract_string(n.attrs, '$.owner') AS owner, \
            json_extract_string(n.attrs, '$.tier') AS tier, \
            row_number() OVER (ORDER BY named.id) AS position, \
            CAST(NULL AS BIGINT) AS imported_at_ns \
        FROM named LEFT JOIN {prefix}graph_nodes AS n ON named.id = n.id \
        WHERE starts_with(named.id, 'svc:')"
    )
}

/// [`graph_services`] for the declared dependencies.
pub(crate) fn graph_dependencies(prefix: &str) -> String {
    format!(
        "SELECT 'file' AS source, substr(src, 5) AS service, substr(dst, 5) AS depends_on, \
            row_number() OVER (ORDER BY min(rowid)) AS position, \
            CAST(NULL AS BIGINT) AS imported_at_ns \
        FROM {prefix}graph_edges \
        WHERE run_id = '__topology__' AND rel = 'depends_on' \
            AND starts_with(src, 'svc:') AND starts_with(dst, 'svc:') \
        GROUP BY src, dst"
    )
}

/// The services that the graph of this lake declares, for a lake with no
/// tables of the sources: the columns and the order of [`SERVICES`].
pub(crate) fn services_of_the_graph() -> String {
    format!(
        "SELECT source, service, owner, tier, imported_at_ns FROM ({}) ORDER BY position",
        graph_services("")
    )
}

/// [`services_of_the_graph`] for the dependencies.
pub(crate) fn dependencies_of_the_graph() -> String {
    format!(
        "SELECT source, service, depends_on, imported_at_ns FROM ({}) ORDER BY position",
        graph_dependencies("")
    )
}

/// Give the services that the graph of the database `prefix` declares to
/// the source `file`, but for those it declares already.
pub(crate) fn adopt_services(prefix: &str) -> String {
    format!(
        "INSERT INTO topology_services (source, service, owner, tier, position, imported_at_ns) \
        SELECT f.* FROM ({}) AS f \
        WHERE NOT EXISTS ( \
            SELECT 1 FROM topology_services AS s \
            WHERE s.source = 'file' AND s.service = f.service \
        )",
        graph_services(prefix)
    )
}

/// [`adopt_services`] for the dependencies.
pub(crate) fn adopt_dependencies(prefix: &str) -> String {
    format!(
        "INSERT INTO topology_dependencies (source, service, depends_on, position, imported_at_ns) \
        SELECT f.* FROM ({}) AS f \
        WHERE NOT EXISTS ( \
            SELECT 1 FROM topology_dependencies AS d \
            WHERE d.source = 'file' AND d.service = f.service AND d.depends_on = f.depends_on \
        )",
        graph_dependencies(prefix)
    )
}

/// The statements of this module, for the SQL corpus.
#[cfg(test)]
pub(super) fn sql_corpus() -> Vec<tumult_test_utils::sql_corpus::Statement> {
    tumult_test_utils::sql_statements![
        SERVICES,
        DEPENDENCIES,
        HAS_SOURCES,
        DELETE_SERVICES,
        DELETE_DEPENDENCIES,
        graph_services(""),
        graph_dependencies(""),
        services_of_the_graph(),
        dependencies_of_the_graph(),
        adopt_services(""),
        adopt_dependencies(""),
    ]
}

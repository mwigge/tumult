//! Declared-topology persistence. Executor only: the model, the merge of
//! the sources and the derivations live in `tumult-graph`, and the
//! edge/node readbacks that feed lineage and recommendation computation
//! live in `tumult-query`.
//!
//! `topology_services` and `topology_dependencies` hold what each source
//! declared, in rows of its own. The declared nodes and edges of the graph
//! are made from all of them, so a reader finds one node for a service that
//! two sources declare.

use duckdb::{params, Connection};
use tumult_graph::topology::{
    Declarations, DependencyDeclaration, ServiceDeclaration, SourceSummary, TopologySource,
};
use tumult_graph::{sql, topology_delta, GraphDelta, Node, NodeKind, TopologyDoc, TOPOLOGY_RUN_ID};

use crate::error::AnalyticsError;
use crate::sql::topology as sources;

use super::AnalyticsStore;

impl AnalyticsStore {
    /// Put `doc` in place of what `source` declared, in one transaction, as
    /// the free function `import_topology` of this module does on any
    /// connection.
    ///
    /// # Errors
    ///
    /// Returns an error if a read, delete or insert fails, or the attrs of a
    /// stored service node are not JSON. Nothing is changed then.
    pub fn import_topology(
        &self,
        source: &TopologySource,
        doc: &TopologyDoc,
    ) -> Result<(), AnalyticsError> {
        import_topology(&self.conn, source, doc, crate::lake::now_ns())
    }

    /// Take away everything `source` declared, in one transaction. Gives
    /// what that was, or `None` when the source declares nothing.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Self::import_topology`].
    pub fn remove_topology(
        &self,
        source: &TopologySource,
    ) -> Result<Option<SourceSummary>, AnalyticsError> {
        remove_topology(&self.conn, source)
    }

    /// What each source declares.
    ///
    /// # Errors
    ///
    /// Returns an error if a table cannot be read.
    pub fn topology_declarations(&self) -> Result<Declarations, AnalyticsError> {
        Ok(read_declarations(&self.conn)?)
    }
}

/// Put `doc` in place of what `source` declared, in one transaction on
/// `conn`: the connection of a store the CLI opened, or the one of the
/// daemon's writer. What the other sources declared stays as it is.
///
/// The declared part of the graph is then made again from every source.
/// Its `depends_on` edges live under the sentinel [`TOPOLOGY_RUN_ID`] and
/// are cleared before insert. Service nodes are upserted with full attr
/// replacement: the declarations are the authority on `owner`, `tier` and
/// `declared`, so they win over whatever attrs accumulated. A service that
/// no source declares any more is taken back: its node is deleted when no
/// edge links it, and else keeps its links without those attrs (a run may
/// target it). Run-derived service nodes that no source declared are left
/// untouched (they may carry run history).
///
/// # Errors
///
/// Returns an error if a read, delete or insert fails, or the attrs of a
/// stored service node are not JSON. Nothing is changed then.
pub(crate) fn import_topology(
    conn: &Connection,
    source: &TopologySource,
    doc: &TopologyDoc,
    now_ns: i64,
) -> Result<(), AnalyticsError> {
    let declared = Declarations::of_doc(source, doc, now_ns);
    in_transaction(conn, || {
        delete_source(conn, source)?;
        insert_declarations(conn, &declared)?;
        make_graph_again(conn)
    })
}

/// Take away everything `source` declared, in one transaction on `conn`:
/// see [`import_topology`]. Gives what that was, or `None` when the source
/// declares nothing.
///
/// # Errors
///
/// Returns the errors of [`import_topology`].
pub(crate) fn remove_topology(
    conn: &Connection,
    source: &TopologySource,
) -> Result<Option<SourceSummary>, AnalyticsError> {
    in_transaction(conn, || {
        let found = read_declarations(conn)?
            .sources()
            .into_iter()
            .find(|summary| summary.source == source.as_str());
        if found.is_some() {
            delete_source(conn, source)?;
            make_graph_again(conn)?;
        }
        Ok(found)
    })
}

/// Run `body` in one transaction on `conn`, and roll back when it fails.
fn in_transaction<T>(
    conn: &Connection,
    body: impl FnOnce() -> Result<T, AnalyticsError>,
) -> Result<T, AnalyticsError> {
    conn.execute_batch(crate::sql::tx::BEGIN)?;
    match body() {
        Ok(done) => {
            conn.execute_batch(crate::sql::tx::COMMIT)?;
            Ok(done)
        }
        Err(e) => {
            if let Err(rollback) = conn.execute_batch(crate::sql::tx::ROLLBACK) {
                tracing::warn!(error.message = %rollback, "lake.topology.rollback_failed");
            }
            Err(e)
        }
    }
}

/// What each source declares. A lake with no tables of the sources, which a
/// release before 3.1.4 wrote and no writer has opened since, declares what
/// its graph does, all of it by the source `file`.
///
/// # Errors
///
/// Returns an error if a table cannot be read.
pub(crate) fn read_declarations(conn: &Connection) -> duckdb::Result<Declarations> {
    let has_sources: bool = conn.query_row(sources::HAS_SOURCES, [], |row| row.get(0))?;
    if !has_sources {
        return declarations_of(
            conn,
            &sources::services_of_the_graph(),
            &sources::dependencies_of_the_graph(),
        );
    }
    declarations_of(conn, sources::SERVICES, sources::DEPENDENCIES)
}

/// The rows of the two statements.
fn declarations_of(
    conn: &Connection,
    services: &str,
    dependencies: &str,
) -> duckdb::Result<Declarations> {
    let services = conn
        .prepare(services)?
        .query_map([], |row| {
            Ok(ServiceDeclaration {
                source: row.get(0)?,
                service: row.get(1)?,
                owner: row.get(2)?,
                tier: row.get(3)?,
                imported_at_ns: row.get(4)?,
            })
        })?
        .collect::<duckdb::Result<_>>()?;
    let dependencies = conn
        .prepare(dependencies)?
        .query_map([], |row| {
            Ok(DependencyDeclaration {
                source: row.get(0)?,
                service: row.get(1)?,
                depends_on: row.get(2)?,
                imported_at_ns: row.get(3)?,
            })
        })?
        .collect::<duckdb::Result<_>>()?;
    Ok(Declarations {
        services,
        dependencies,
    })
}

/// Delete the rows of `source`.
fn delete_source(conn: &Connection, source: &TopologySource) -> Result<(), AnalyticsError> {
    conn.execute(sources::DELETE_SERVICES, params![source.as_str()])?;
    conn.execute(sources::DELETE_DEPENDENCIES, params![source.as_str()])?;
    Ok(())
}

/// Append the rows of `declared`, in their order.
fn insert_declarations(conn: &Connection, declared: &Declarations) -> Result<(), AnalyticsError> {
    let mut services = conn.appender("topology_services")?;
    for (position, row) in (0_i64..).zip(&declared.services) {
        services.append_row(params![
            row.source,
            row.service,
            row.owner,
            row.tier,
            position,
            row.imported_at_ns
        ])?;
    }
    services.flush()?;
    let mut dependencies = conn.appender("topology_dependencies")?;
    for (position, row) in (0_i64..).zip(&declared.dependencies) {
        dependencies.append_row(params![
            row.source,
            row.service,
            row.depends_on,
            position,
            row.imported_at_ns
        ])?;
    }
    dependencies.flush()?;
    Ok(())
}

/// Make the declared nodes and edges of the graph again from what every
/// source declares, inside the transaction of the caller.
fn make_graph_again(conn: &Connection) -> Result<(), AnalyticsError> {
    let merged = read_declarations(conn)?.merged();
    replace_declared_graph(conn, &topology_delta(&merged))
}

/// Make the declared part of the graph again, in one transaction.
pub(super) fn make_declared_graph(conn: &Connection) -> Result<(), AnalyticsError> {
    in_transaction(conn, || make_graph_again(conn))
}

/// Give the topology that the graph of the attached database `legacy`
/// declares to the source `file`, but for what that source declares
/// already, and make the declared part of the graph again.
pub(super) fn adopt_topology(conn: &Connection, legacy: &str) -> Result<(), AnalyticsError> {
    let prefix = format!("{legacy}.");
    in_transaction(conn, || {
        conn.execute(&sources::adopt_services(&prefix), [])?;
        conn.execute(&sources::adopt_dependencies(&prefix), [])?;
        make_graph_again(conn)
    })
}

/// Put `delta` in place of the declared part of the graph.
fn replace_declared_graph(conn: &Connection, delta: &GraphDelta) -> Result<(), AnalyticsError> {
    conn.execute(sql::DELETE_EDGES_FOR_RUN, params![TOPOLOGY_RUN_ID])?;
    take_back_left_out_services(conn, delta)?;
    for node in &delta.nodes {
        conn.execute(
            sql::UPSERT_NODE,
            params![
                node.id,
                node.kind.as_str(),
                node.label,
                node.attrs.to_string()
            ],
        )?;
    }
    for edge in &delta.edges {
        conn.execute(
            sql::INSERT_EDGE,
            params![
                edge.src,
                edge.rel.as_str(),
                edge.dst,
                TOPOLOGY_RUN_ID,
                0_i64,
                edge.attrs.to_string()
            ],
        )?;
    }
    Ok(())
}

/// Take back the services that some source declared and `delta`, what every
/// source declares now, leaves out. The declared edges are deleted by now, so an edge left
/// on such a node comes from a run or another source: the node stays
/// with it, and goes when there is none.
fn take_back_left_out_services(
    conn: &Connection,
    delta: &GraphDelta,
) -> Result<(), AnalyticsError> {
    let stored = stored_service_nodes(conn)?;
    for node in tumult_graph::topology::left_out_services(stored, delta) {
        if node_has_edges(conn, &node.id)? {
            conn.execute(
                sql::UPSERT_NODE,
                params![
                    node.id,
                    node.kind.as_str(),
                    node.label,
                    node.attrs.to_string()
                ],
            )?;
            continue;
        }
        conn.execute(sql::DELETE_NODE, params![node.id])?;
    }
    Ok(())
}

/// Every `service` node of the graph, with its attrs.
fn stored_service_nodes(conn: &Connection) -> Result<Vec<Node>, AnalyticsError> {
    let kind = NodeKind::Service;
    let mut stmt = conn.prepare(sql::NODE_ATTRS_BY_KIND)?;
    let rows = stmt.query_map(params![kind.as_str()], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
        ))
    })?;
    let mut nodes = Vec::new();
    for row in rows {
        let (id, label, attrs) = row?;
        let attrs = serde_json::from_str(&attrs).map_err(|e| {
            AnalyticsError::Internal(format!("the attrs of graph node {id} are not JSON: {e}"))
        })?;
        nodes.push(Node {
            id,
            kind,
            label,
            attrs,
        });
    }
    Ok(nodes)
}

/// Whether an edge links the node `id`, from it or to it.
fn node_has_edges(conn: &Connection, id: &str) -> Result<bool, AnalyticsError> {
    let edges: i64 = conn.query_row(sql::NODE_EDGE_COUNT, params![id, id], |row| row.get(0))?;
    Ok(edges > 0)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use serde_json::{json, Value};
    use tumult_core::types::{
        Activity, ActivityType, Experiment, ExperimentStatus, Provider, RegulatoryMapping,
        RegulatoryRequirement,
    };
    use tumult_graph::{coverage_gap_delta, AvailableAction, TestedFaults};

    use super::super::{sample_journal, AnalyticsStore};
    use crate::error::AnalyticsError;

    /// The first import: `a` depends on `b` and `c`, and `c` is the data
    /// service of a team.
    const FIRST: &str = "[[service]]\nname = \"a\"\ndepends_on = [\"b\", \"c\"]\n\n\
         [[service]]\nname = \"b\"\n\n\
         [[service]]\nname = \"c\"\ntier = \"data\"\nowner = \"team-data\"\n";

    /// The next import leaves `c` out.
    const NEXT: &str =
        "[[service]]\nname = \"a\"\ndepends_on = [\"b\"]\n\n[[service]]\nname = \"b\"\n";

    /// This lake's edge table refuses an edge to `svc:refused`, so an
    /// import of such an edge fails after it has taken the services back.
    const REFUSE_AN_EDGE_TO_REFUSED: &str = "\
        CREATE TABLE kept_edges AS SELECT * FROM graph_edges;
        DROP TABLE graph_edges;
        CREATE TABLE graph_edges (
            src TEXT NOT NULL,
            rel TEXT NOT NULL,
            dst TEXT NOT NULL CHECK (dst <> 'svc:refused'),
            run_id TEXT NOT NULL,
            ts BIGINT NOT NULL,
            attrs JSON
        );
        INSERT INTO graph_edges SELECT * FROM kept_edges;";

    fn lake() -> (tempfile::TempDir, AnalyticsStore) {
        let dir = tempfile::tempdir().unwrap();
        let store = AnalyticsStore::open(&dir.path().join("lake.duckdb")).unwrap();
        (dir, store)
    }

    fn import(store: &AnalyticsStore, toml: &str) -> Result<(), AnalyticsError> {
        import_as(store, "file", toml)
    }

    fn import_as(store: &AnalyticsStore, source: &str, toml: &str) -> Result<(), AnalyticsError> {
        let doc = tumult_graph::parse_topology(toml).unwrap();
        store.import_topology(&source.parse().unwrap(), &doc)
    }

    /// Each row of `sql`, its columns joined by a space.
    fn rows(store: &AnalyticsStore, sql: &str) -> Vec<String> {
        store
            .query(sql)
            .unwrap()
            .iter()
            .map(|row| row.join(" "))
            .collect()
    }

    /// The attrs of each `service` node, by id.
    fn services(store: &AnalyticsStore) -> Vec<(String, Value)> {
        store
            .query("SELECT id, CAST(attrs AS VARCHAR) FROM graph_nodes WHERE kind = 'service' ORDER BY id")
            .unwrap()
            .iter()
            .map(|row| (row[0].clone(), serde_json::from_str(&row[1]).unwrap()))
            .collect()
    }

    /// Each `depends_on` edge as `src -> dst`.
    fn depends_on(store: &AnalyticsStore) -> Vec<String> {
        rows(
            store,
            "SELECT src || ' -> ' || dst FROM graph_edges WHERE rel = 'depends_on' ORDER BY ALL",
        )
    }

    /// Every node that is not a service.
    fn other_nodes(store: &AnalyticsStore) -> Vec<String> {
        rows(
            store,
            "SELECT id, kind, label, CAST(attrs AS VARCHAR) FROM graph_nodes \
             WHERE kind <> 'service' ORDER BY id",
        )
    }

    /// Every edge that no import wrote.
    fn other_edges(store: &AnalyticsStore) -> Vec<String> {
        rows(
            store,
            "SELECT src, rel, dst, run_id, ts, CAST(attrs AS VARCHAR) FROM graph_edges \
             WHERE run_id <> '__topology__' ORDER BY ALL",
        )
    }

    /// An experiment that adds latency in front of `upstream` and gives
    /// evidence for DORA Art. 25.
    fn latency_on(upstream: &str) -> Experiment {
        Experiment {
            title: "latency on c".into(),
            method: vec![Activity {
                name: "inject-latency".into(),
                activity_type: ActivityType::Action,
                provider: Provider::Native {
                    plugin: "tumult-net".into(),
                    function: "inject_latency".into(),
                    arguments: HashMap::from([("upstream".into(), json!(upstream))]),
                },
                ..Default::default()
            }],
            regulatory: Some(RegulatoryMapping {
                frameworks: vec!["DORA".into()],
                requirements: vec![RegulatoryRequirement {
                    id: "Art. 25".into(),
                    description: "testing of ICT tools".into(),
                    evidence: "a latency run".into(),
                }],
                tester: None,
                scenarios: Vec::new(),
            }),
            ..Default::default()
        }
    }

    #[test]
    fn a_service_the_next_import_leaves_out_is_no_longer_declared() {
        let (_dir, store) = lake();
        import(&store, FIRST).unwrap();

        import(&store, NEXT).unwrap();

        assert_eq!(
            services(&store),
            [
                ("svc:a".to_string(), json!({"declared": true})),
                ("svc:b".to_string(), json!({"declared": true})),
            ]
        );
        assert_eq!(depends_on(&store), ["svc:a -> svc:b"]);
    }

    #[test]
    fn a_service_a_run_targets_keeps_its_node_and_links_but_not_what_the_import_declared() {
        let (_dir, store) = lake();
        import(&store, FIRST).unwrap();
        store
            .ingest_journal_with_experiment(
                &sample_journal("run-c", ExperimentStatus::Completed),
                Some(&latency_on("c:8080")),
            )
            .unwrap();
        let untested = [AvailableAction::new("tumult-net", "inject_loss")];
        store
            .refresh_coverage_gaps(&coverage_gap_delta(&untested, &TestedFaults::default()))
            .unwrap();
        let (nodes_before, edges_before) = (other_nodes(&store), other_edges(&store));

        import(&store, NEXT).unwrap();

        let services = services(&store);
        assert_eq!(
            services.iter().find(|(id, _)| id == "svc:c"),
            Some(&("svc:c".to_string(), json!({}))),
            "the run keeps c, as a run made it: {services:?}"
        );
        assert_eq!(other_nodes(&store), nodes_before);
        assert_eq!(other_edges(&store), edges_before);
        for kept in [
            " targets svc:c ",
            " observed_on svc:c ",
            " evidences ",
            " gap_in ",
        ] {
            assert!(
                edges_before.iter().any(|edge| edge.contains(kept)),
                "{kept} is among the kept edges: {edges_before:?}"
            );
        }
    }

    #[test]
    fn a_failed_import_leaves_the_declared_topology_as_it_was() {
        let (_dir, store) = lake();
        import(&store, FIRST).unwrap();
        let (services_before, edges_before) = (services(&store), depends_on(&store));
        store.conn.execute_batch(REFUSE_AN_EDGE_TO_REFUSED).unwrap();

        let failed = import(
            &store,
            "[[service]]\nname = \"a\"\ndepends_on = [\"refused\"]\n\n\
             [[service]]\nname = \"refused\"\n",
        );

        assert!(failed.is_err(), "the edge to refused is refused");
        assert_eq!(services(&store), services_before);
        assert_eq!(depends_on(&store), edges_before);
    }

    /// Each row of the two tables of the sources, without the times.
    fn declared_rows(store: &AnalyticsStore) -> Vec<String> {
        let mut found = rows(
            store,
            "SELECT source, service, coalesce(owner, '-'), coalesce(tier, '-') \
             FROM topology_services ORDER BY source, position",
        );
        found.extend(rows(
            store,
            "SELECT source, service || ' -> ' || depends_on FROM topology_dependencies \
             ORDER BY source, position",
        ));
        found
    }

    #[test]
    fn an_import_leaves_what_another_source_declared() {
        let (_dir, store) = lake();
        import_as(&store, "catalog", FIRST).unwrap();
        import(&store, FIRST).unwrap();

        import(&store, "[[service]]\nname = \"d\"\n").unwrap();

        assert_eq!(
            declared_rows(&store),
            [
                "catalog a - -",
                "catalog b - -",
                "catalog c team-data data",
                "file d - -",
                "catalog a -> b",
                "catalog a -> c",
            ]
        );
        assert_eq!(depends_on(&store), ["svc:a -> svc:b", "svc:a -> svc:c"]);
        let ids: Vec<String> = services(&store).into_iter().map(|(id, _)| id).collect();
        assert_eq!(ids, ["svc:a", "svc:b", "svc:c", "svc:d"]);
    }

    /// Two sources of one dependency are one edge: a second one would count
    /// twice in what the recommender ranks by.
    #[test]
    fn a_node_and_an_edge_of_two_sources_are_there_once_with_the_owner_that_counts() {
        let (_dir, store) = lake();
        import_as(&store, "catalog", FIRST).unwrap();
        import(
            &store,
            "[[service]]\nname = \"a\"\ndepends_on = [\"c\"]\n\n\
             [[service]]\nname = \"c\"\nowner = \"team-file\"\n",
        )
        .unwrap();

        assert_eq!(depends_on(&store), ["svc:a -> svc:b", "svc:a -> svc:c"]);
        assert_eq!(
            services(&store)[2],
            (
                "svc:c".to_string(),
                json!({"declared": true, "owner": "team-file", "tier": "data"})
            )
        );
    }

    #[test]
    fn a_source_taken_away_takes_only_what_no_other_declares() {
        let (_dir, store) = lake();
        import_as(&store, "catalog", FIRST).unwrap();
        import(&store, NEXT).unwrap();
        let catalog = "catalog".parse().unwrap();

        let removed = store.remove_topology(&catalog).unwrap().expect("a source");

        assert_eq!((removed.services, removed.dependencies), (3, 2));
        assert_eq!(depends_on(&store), ["svc:a -> svc:b"]);
        assert_eq!(services(&store).len(), 2);
        assert_eq!(
            declared_rows(&store),
            ["file a - -", "file b - -", "file a -> b"]
        );
        assert_eq!(store.remove_topology(&catalog).unwrap(), None);
        assert_eq!(services(&store).len(), 2);
    }

    #[test]
    fn a_second_import_of_one_file_changes_only_its_time() {
        let (_dir, store) = lake();
        import(&store, FIRST).unwrap();
        let before = store.topology_declarations().unwrap();
        let graph = (services(&store), depends_on(&store));

        import(&store, FIRST).unwrap();

        let mut after = store.topology_declarations().unwrap();
        assert!(after.services[0].imported_at_ns > before.services[0].imported_at_ns);
        for (new, old) in after.services.iter_mut().zip(&before.services) {
            new.imported_at_ns = old.imported_at_ns;
        }
        for (new, old) in after.dependencies.iter_mut().zip(&before.dependencies) {
            new.imported_at_ns = old.imported_at_ns;
        }
        assert_eq!(after, before);
        assert_eq!((services(&store), depends_on(&store)), graph);
    }

    /// A command that only reads does not upgrade a lake, so it may meet one
    /// of a release before 3.1.4.
    #[test]
    fn a_lake_with_no_tables_of_the_sources_reads_its_graph_as_the_source_file() {
        let (_dir, store) = lake();
        import(&store, FIRST).unwrap();
        let mut expected = store.topology_declarations().unwrap();
        for row in &mut expected.services {
            row.imported_at_ns = None;
        }
        for row in &mut expected.dependencies {
            row.imported_at_ns = None;
        }
        store
            .conn
            .execute_batch("DROP TABLE topology_services; DROP TABLE topology_dependencies;")
            .unwrap();

        assert_eq!(store.topology_declarations().unwrap(), expected);
    }

    #[test]
    fn the_writer_of_the_daemon_imports_lists_and_removes_with_its_own_clock() {
        let dir = tempfile::tempdir().unwrap();
        let store = crate::Store::open(&dir.path().join("lake.duckdb")).unwrap();
        let mut writer = store.writer().unwrap();
        writer.set_clock(|| 42);
        let shop = "team-shop".parse().unwrap();
        let doc = tumult_graph::parse_topology(FIRST).unwrap();

        writer.import_topology(&shop, &doc).unwrap();

        let declared = writer.topology_declarations().unwrap();
        assert_eq!(declared.services.len(), 3);
        assert!(declared
            .services
            .iter()
            .all(|s| s.imported_at_ns == Some(42)));
        assert_eq!(
            store.read_only().unwrap().topology_declarations().unwrap(),
            declared
        );
        let removed = writer.remove_topology(&shop).unwrap().expect("a source");
        assert_eq!(removed.imported_at_ns, Some(42));
        assert_eq!(writer.topology_declarations().unwrap().services, []);
    }
}

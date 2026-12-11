//! Declared-topology persistence. Executor only — the model, SQL and
//! derivations live in `tumult-graph`, and the edge/node readbacks that feed
//! lineage and recommendation computation live in `tumult-query`.

use duckdb::{params, Connection};
use tumult_graph::{sql, GraphDelta, Node, NodeKind, TOPOLOGY_RUN_ID};

use crate::error::AnalyticsError;

use super::AnalyticsStore;

impl AnalyticsStore {
    /// Replace the declared-topology sub-graph with a freshly parsed delta,
    /// in one transaction, as the free function `refresh_topology` of this
    /// module does on any connection.
    ///
    /// # Errors
    ///
    /// Returns an error if a read, delete or insert fails, or the attrs of a
    /// stored service node are not JSON. Nothing is changed then.
    pub fn refresh_topology(&self, delta: &GraphDelta) -> Result<(), AnalyticsError> {
        refresh_topology(&self.conn, delta)
    }
}

/// Replace the declared-topology sub-graph with a freshly parsed delta,
/// in one transaction on `conn`: the connection of a store the CLI opened,
/// or the one of the daemon's writer.
///
/// `depends_on` edges live under the sentinel [`TOPOLOGY_RUN_ID`] and are
/// cleared before insert, so re-import is idempotent. Service nodes are
/// upserted with full attr replacement — the topology document is the
/// authority on `owner`/`tier`/`declared`, so import wins over whatever
/// attrs accumulated. A service an earlier import declared and the
/// document leaves out is no longer declared: its node is deleted when
/// no edge links it, and else keeps its links without those attrs (a run
/// may target it). Run-derived service nodes that no import declared are
/// left untouched (they may carry run history).
///
/// # Errors
///
/// Returns an error if a read, delete or insert fails, or the attrs of a
/// stored service node are not JSON. Nothing is changed then.
pub(crate) fn refresh_topology(
    conn: &Connection,
    delta: &GraphDelta,
) -> Result<(), AnalyticsError> {
    conn.execute_batch(crate::sql::tx::BEGIN)?;
    match replace_topology(conn, delta) {
        Ok(()) => {
            conn.execute_batch(crate::sql::tx::COMMIT)?;
            Ok(())
        }
        Err(e) => {
            if let Err(rollback) = conn.execute_batch(crate::sql::tx::ROLLBACK) {
                tracing::warn!(error.message = %rollback, "lake.topology.rollback_failed");
            }
            Err(e)
        }
    }
}

/// The statements of [`refresh_topology`], inside its transaction.
fn replace_topology(conn: &Connection, delta: &GraphDelta) -> Result<(), AnalyticsError> {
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

/// Take back the services an earlier import declared and `delta`
/// leaves out. The declared edges are deleted by now, so an edge left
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
        let doc = tumult_graph::parse_topology(toml).unwrap();
        store.refresh_topology(&tumult_graph::topology_delta(&doc))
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
}

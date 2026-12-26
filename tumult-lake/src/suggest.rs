//! The proposal of `tumult topology suggest`, read from the lake: the
//! declared topology in the `ChaosGraph` tables and the calls between
//! services in a window, merged by
//! `tumult_graph::topology::suggest_topology`. The daemon serves it at
//! `GET /api/topology/suggest`, and the CLI reads a stopped lake with the
//! same reader, so both give the same text. Nothing is written.

use duckdb::{params, params_from_iter, Connection};
use serde_json::Value;
use tumult_graph::starmap::CallRow;
use tumult_graph::{sql, topology};

use crate::error::StoreError;
use crate::Reader;

impl Reader {
    /// The topology TOML that `tumult topology suggest` proposes: the
    /// declared topology, with each call between services from `from_ns`
    /// to `to_ns` that it does not declare. With `envs`, only calls in
    /// those environments count. `window` names that time in the comments
    /// of the file, such as `7d`.
    ///
    /// # Errors
    /// Returns an error if a table cannot be read, or the attrs of a graph
    /// node are not JSON.
    pub fn suggest_topology(
        &self,
        window: &str,
        from_ns: i64,
        to_ns: i64,
        envs: &[String],
    ) -> Result<String, StoreError> {
        let declared = topology::declared_topology(
            &service_nodes(&self.conn)?,
            &depends_on_edges(&self.conn)?,
        );
        let calls = service_calls(&self.conn, from_ns, to_ns, envs)?;
        Ok(topology::suggest_topology(&declared, &calls, window))
    }
}

/// `(id, attrs)` of every `service` node of the graph.
fn service_nodes(conn: &Connection) -> Result<Vec<(String, Value)>, StoreError> {
    let mut stmt = conn.prepare(sql::NODE_ATTRS_BY_KIND)?;
    let rows = stmt.query_map(params!["service"], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(2)?))
    })?;
    let mut nodes = Vec::new();
    for row in rows {
        let (id, attrs) = row?;
        nodes.push((id, serde_json::from_str(&attrs)?));
    }
    Ok(nodes)
}

/// `(src, dst)` of every `depends_on` edge, in the order they were written.
fn depends_on_edges(conn: &Connection) -> Result<Vec<(String, String)>, StoreError> {
    let mut stmt = conn.prepare(&sql::edges_by_rels(1))?;
    let rows = stmt.query_map(params!["depends_on"], |row| Ok((row.get(0)?, row.get(2)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The calls between services from `from_ns` to `to_ns` in `envs`.
fn service_calls(
    conn: &Connection,
    from_ns: i64,
    to_ns: i64,
    envs: &[String],
) -> Result<Vec<CallRow>, StoreError> {
    let calls = crate::calls::service_calls_sql(from_ns, to_ns, envs);
    let mut stmt = conn.prepare(&calls.sql)?;
    let rows = stmt.query_map(params_from_iter(calls.binds.params()), |row| {
        Ok(CallRow {
            client: row.get(0)?,
            server: row.get(1)?,
            calls: row.get(2)?,
            errors: row.get(3)?,
            avg_duration_ns: row.get::<_, Option<f64>>(4)?.unwrap_or_default(),
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

#[cfg(test)]
mod tests {
    use crate::{SpanRow, Store};

    const NS: i64 = 1_000_000_000;

    /// A span of `service`, `age_s` seconds ago, under the span `parent`.
    fn span(id: &str, service: &str, age_s: i64, parent: Option<&str>) -> SpanRow {
        SpanRow {
            ts_ns: crate::lake::now_ns() - age_s * NS,
            trace_id: format!("trace-{id}"),
            span_id: id.into(),
            parent_span_id: parent.map(str::to_string),
            span_name: "GET /".into(),
            span_kind: "Server".into(),
            status_code: "Ok".into(),
            service_name: service.into(),
            events: "[]".into(),
            ..SpanRow::default()
        }
    }

    /// A lake that declares `gateway` (an edge tier) depending on `auth`,
    /// and `ledger` with no dependency, and whose spans show `gateway`
    /// calling `api` once.
    fn lake() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("lake.duckdb")).unwrap();
        let writer = store.writer().unwrap();
        let seed = "INSERT INTO graph_nodes (id, kind, label, attrs) VALUES \
             ('svc:gateway', 'service', 'gateway', '{\"declared\": true, \"tier\": \"edge\"}'), \
             ('svc:auth', 'service', 'auth', '{\"declared\": true}'), \
             ('svc:ledger', 'service', 'ledger', '{\"declared\": true}'), \
             ('svc:api', 'service', 'api', '{}'); \
             INSERT INTO graph_edges (src, rel, dst, run_id, ts) VALUES \
             ('svc:gateway', 'depends_on', 'svc:auth', '__topology__', 0);";
        for statement in seed.split(';').filter(|s| !s.trim().is_empty()) {
            writer.execute(statement, ()).unwrap();
        }
        writer
            .insert_spans(&[
                span("g", "gateway", 600, None),
                span("a", "api", 599, Some("g")),
            ])
            .unwrap();
        drop(writer);
        (dir, store)
    }

    #[test]
    fn the_suggestion_keeps_the_declared_topology_and_adds_the_calls_it_lacks() {
        let (_dir, store) = lake();
        let to_ns = crate::lake::now_ns();

        let text = store
            .read_only()
            .unwrap()
            .suggest_topology("7d", to_ns - 7 * 86_400 * NS, to_ns, &[])
            .unwrap();

        let suggested = tumult_graph::parse_topology(&text).expect("the suggestion parses");
        let names: Vec<&str> = suggested.services.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["api", "auth", "gateway", "ledger"], "{text}");
        let gateway = &suggested.services[2];
        assert_eq!(gateway.depends_on, ["auth", "api"], "{text}");
        assert_eq!(gateway.tier.as_deref(), Some("edge"), "{text}");
        assert!(
            text.contains("\"api\", # observed: 1 call in 7d, 0 errors\n"),
            "{text}"
        );
    }

    /// A lake filled by 3.1.1 may hold a name with a hidden character.
    #[test]
    fn a_stored_name_an_import_refuses_now_stays_in_the_suggestion_with_a_word_on_it() {
        let (_dir, store) = lake();
        let writer = store.writer().unwrap();
        for statement in [
            "INSERT INTO graph_nodes (id, kind, label, attrs) VALUES \
             ('svc:db\u{200b}', 'service', 'db\u{200b}', '{\"declared\": true}')",
            "INSERT INTO graph_edges (src, rel, dst, run_id, ts) VALUES \
             ('svc:ledger', 'depends_on', 'svc:db\u{200b}', '__topology__', 0)",
        ] {
            writer.execute(statement, ()).unwrap();
        }
        drop(writer);
        let to_ns = crate::lake::now_ns();

        let text = store
            .read_only()
            .unwrap()
            .suggest_topology("7d", to_ns - 7 * 86_400 * NS, to_ns, &[])
            .unwrap();

        assert!(text.contains("name = \"db\u{200b}\"\n"), "{text}");
        assert!(
            text.contains("\n# - the name \"db<U+200B>\" holds a hidden character\n"),
            "{text}"
        );
        // What the comment names is what the import refuses.
        assert!(tumult_graph::parse_topology(&text).is_err());
        let corrected = text.replace('\u{200b}', "");
        let suggested = tumult_graph::parse_topology(&corrected).expect("parses once corrected");
        assert_eq!(suggested.services.len(), 5, "{text}");
    }

    #[test]
    fn calls_outside_the_environments_asked_for_suggest_nothing() {
        let (_dir, store) = lake();
        let to_ns = crate::lake::now_ns();

        let text = store
            .read_only()
            .unwrap()
            .suggest_topology("7d", to_ns - 7 * 86_400 * NS, to_ns, &["prod".into()])
            .unwrap();

        assert!(!text.contains("# observed"), "{text}");
        assert!(!text.contains("\"api\""), "{text}");
    }
}

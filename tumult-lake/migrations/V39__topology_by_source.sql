-- Step 39: the declared topology by source. Each source of it, a file or an
-- importer, says what it knows in rows of its own, and an import replaces the
-- rows of its own source only. The service nodes and the depends_on edges of
-- the run_id '__topology__' in graph_nodes and graph_edges are made from
-- these rows: one node for each service, whatever the number of its sources.
-- What the lake holds came from a file that a person imported, so it goes to
-- the source 'file'. No time was kept, so imported_at_ns is NULL. A service
-- that only an edge names is declared too. position keeps the order of the
-- file. No key and no index, like the other tables that receive writes.
CREATE TABLE IF NOT EXISTS topology_services (
    source VARCHAR NOT NULL,
    service VARCHAR NOT NULL,
    owner VARCHAR,
    tier VARCHAR,
    position BIGINT NOT NULL,
    imported_at_ns BIGINT
);
CREATE TABLE IF NOT EXISTS topology_dependencies (
    source VARCHAR NOT NULL,
    service VARCHAR NOT NULL,
    depends_on VARCHAR NOT NULL,
    position BIGINT NOT NULL,
    imported_at_ns BIGINT
);
INSERT INTO topology_services (source, service, owner, tier, position, imported_at_ns)
WITH named AS (
    SELECT id FROM graph_nodes
    WHERE kind = 'service' AND json_extract_string(attrs, '$.declared') = 'true'
    UNION
    SELECT src FROM graph_edges
    WHERE run_id = '__topology__' AND rel = 'depends_on'
    UNION
    SELECT dst FROM graph_edges
    WHERE run_id = '__topology__' AND rel = 'depends_on'
)

SELECT
    'file' AS source,
    substr(named.id, 5) AS service,
    json_extract_string(n.attrs, '$.owner') AS owner,
    json_extract_string(n.attrs, '$.tier') AS tier,
    row_number() OVER (ORDER BY named.id) AS position,
    NULL AS imported_at_ns
FROM named
LEFT JOIN graph_nodes AS n ON named.id = n.id
WHERE starts_with(named.id, 'svc:');
INSERT INTO topology_dependencies (source, service, depends_on, position, imported_at_ns)
SELECT
    'file' AS source,
    substr(src, 5) AS service,
    substr(dst, 5) AS depends_on,
    row_number() OVER (ORDER BY min(rowid)) AS position,
    NULL AS imported_at_ns
FROM graph_edges
WHERE
    run_id = '__topology__' AND rel = 'depends_on'
    AND starts_with(src, 'svc:') AND starts_with(dst, 'svc:')
GROUP BY src, dst;

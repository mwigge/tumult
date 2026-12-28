//! v30 incident view: `incident_latest`, the newest version of each
//! incident. The tables are in the step `V30__incidents.sql`.

use tumult_core::compliance::incidents::Stage;

/// The rank of the stage in `column`, as `Stage::rank` gives it: a later
/// stage ranks higher. A stage this build does not know ranks 0.
fn stage_rank_sql(column: &str) -> String {
    let arms: String = Stage::ALL
        .iter()
        .map(|stage| format!(" WHEN '{}' THEN {}", stage.as_str(), stage.rank()))
        .collect();
    format!("CASE {column}{arms} ELSE 0 END")
}

/// One row per incident, a pair of LEI and reference. A version is newer
/// when its stage ranks higher, then when it was submitted later, then
/// when it was stored later. Each field comes from the newest version that
/// has it, and the records from the newest version that has any. The
/// stage, the time and `major` are those of the newest version: an
/// incident reclassified as non-major is not major. An incident that a
/// connector read from a tool is no report, so it is not in the view.
pub(super) fn latest_view() -> String {
    format!(
        "
CREATE OR REPLACE VIEW incident_latest AS
WITH ranked AS (
    SELECT
        lei,
        incident_ref,
        stage,
        submitted_at_ns,
        fields_json,
        records_json,
        row_number() OVER (
            PARTITION BY lei, incident_ref
            ORDER BY
                {rank} DESC,
                submitted_at_ns DESC,
                recorded_at_ns DESC,
                rowid DESC
        ) AS newness
    FROM incident_versions
    WHERE source = 'dora-its'
),

newest_fields AS (
    SELECT
        r.lei,
        r.incident_ref,
        f.key,
        f.value
    FROM ranked AS r, json_each(r.fields_json) AS f
    QUALIFY
        row_number() OVER (
            PARTITION BY r.lei, r.incident_ref, f.key
            ORDER BY r.newness
        ) = 1
),

merged AS (
    SELECT
        lei,
        incident_ref,
        json_group_object(key, value) AS fields_json
    FROM newest_fields
    GROUP BY lei, incident_ref
)

SELECT
    r.lei,
    r.incident_ref,
    arg_min(r.stage, r.newness) AS stage,
    arg_min(r.stage, r.newness) != '{reclassified}' AS major,
    arg_min(r.submitted_at_ns, r.newness) AS submitted_at_ns,
    count(*) AS versions,
    coalesce(any_value(m.fields_json), '{{}}') AS fields_json,
    coalesce(
        arg_min(r.records_json, r.newness) FILTER (WHERE r.records_json != '[]'),
        '[]'
    ) AS records_json
FROM ranked AS r
LEFT JOIN merged AS m ON r.lei = m.lei AND r.incident_ref = m.incident_ref
GROUP BY r.lei, r.incident_ref
",
        rank = stage_rank_sql("stage"),
        reclassified = Stage::Reclassified.as_str(),
    )
}

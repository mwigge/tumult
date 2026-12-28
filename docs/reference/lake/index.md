---
title: Lake column reference
parent: Reference
nav_order: 6.5
has_children: true
summary: "Every column of every table and view of the lake: type, whether it can be empty, meaning and an example"
---

# Lake column reference

Every column of the lake, with its type, what it means and an example
value. Read it when you write a query, an export job or a report.

![The six views and the tables each one reads](../../images/3.0/diagrams/erd-lake-views.svg)

What one row of each table is, and a run traced through them:
[What the lake holds](../../operate/lake-tables.md). Worked queries:
[SQL analytics](../../guides/analytics-guide.md).

## The pages

| Page | Tables and views |
|---|---|
| [A run and its evidence](runs.md) | `experiments`, `activity_results`, `probe_samples`, `nfr_verdicts`, `load_results`, `graph_nodes`, `graph_edges`, `topology_services`, `topology_dependencies`, the four `agentic_*` tables |
| [Runs the daemon starts](daemon.md) | `run_registry`, `experiment_drafts`, `runs`, `run_audit`, `approval_requests`, `approval_decisions`, `run_schedules`, `run_recovery_plans`, `run_execution_pins`, the three `webhook*` tables |
| [Telemetry](telemetry.md) | `spans`, `logs`, the three `metric_*` tables, `service_version_sightings`, `sightings_backfill`, `service_changes`, `entity_versions`, `alert_events`, the three `outside_*` tables, `connector_feeds`, `connector_runs` |
| [SLOs](slos.md) | `slo_definitions`, `slo_daily`, `run_slo_impacts` |
| [The register, incidents and DORA](dora.md) | the four `ict_*` tables, `house_params_history`, `requirement_status_daily`, `maturity_daily`, the three `incident_*` tables, the five `roi_*` tables |
| [Manual records](manual.md) | the eight `manual_*` tables, `evidence_attachments`, `import_batches` |
| [Analysis, access and the schema](other.md) | `perf_verdicts`, `forecasts`, the three `autopilot_*` tables, `risk_suppressions`, `users`, `user_env_scopes`, `tokens`, `sessions`, `schema_meta`, `schema_ledger` |
| [The views](views.md) | `run_roots`, `run_completions`, `experiment_runs`, `dr_tests`, `entities_current`, `incident_latest` |

## Ask the lake

The lake answers the same question itself:

```bash
tumult analyze --query "SELECT column_name, data_type, is_nullable FROM information_schema.columns WHERE table_name = 'schema_ledger' ORDER BY ordinal_position"
```

```text
Reading the store: 7 run(s)

column_name     data_type  is_nullable
-----------     ---------  -----------
step            BIGINT     NO
name            VARCHAR    NO
checksum        VARCHAR    NO
applied_at_ns   BIGINT     NO
tumult_version  VARCHAR    NO

5 row(s)
```

## How these pages stay true

The tables of these pages are made from the schema, so they cannot go
stale.

| Part | Where | What it does |
|---|---|---|
| The schema | `tumult-lake/tests/golden/catalog.txt` | Every table, view and column of a new lake. A test of `tumult-lake` fails when a new lake differs from it |
| Meanings and examples | `scripts/lake-docs/columns.toml` | One line for each column |
| The pages | `python3 scripts/check-lake-docs.py --write` | Makes the tables of each page from the two files above |
| The check | `python3 scripts/check-lake-docs.py` | Fails in CI when a table, view or column is missing from a page, when a page names one the schema lacks, when a type differs, or when a page is not what `--write` makes |

A change that adds a column writes the catalog again, adds a line to
`columns.toml`, and runs the script with `--write`.

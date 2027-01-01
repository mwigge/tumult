---
title: The lake and its upgrades
parent: Operate
nav_order: 2.5
summary: "The lake file, its schema version, how an upgrade runs and what to do when it fails, and one writer per lake"
---

# The lake and its upgrades

The lake is one DuckDB file with all the evidence. This page says how a
new build upgrades it, and why only one process writes it.

## The files

| File | Where |
|---|---|
| The lake | `TUMULT_LAKE_PATH`, by default `~/.tumult/lake.duckdb` |
| The writer lock | The lake path with `.lock` added: `lake.duckdb.lock` |
| The turn of a writer | The lake path with `.turn` added. It is there once a writer had to wait for a reader. It holds no data |
| The copy before an upgrade | The lake path with both versions added: `lake.duckdb.v43-to-v44.bak` |
| Files of manual records | The `attachments` folder next to the lake |

Only the owner can read the folder of the lake. DuckDB does not encrypt
the file, so keep it on an encrypted disk.

## What is in the file

![The tables of a run and how they link by experiment_id](../images/3.0/diagrams/erd-lake-runs.svg)

Every table, what one row is, and a run traced through them:
[What the lake holds](lake-tables.md). Every column:
[Lake column reference](../reference/lake/index.md).

## How data gets in and out

![Data enters the lake from telemetry, runs, bulk imports and the files a team sends. It leaves by query, full backup, the portable archive and the Parquet export of runs](../images/3.0/diagrams/flow-lake-in-out.svg)

| Way | Command or endpoint | What moves | Page |
|---|---|---|---|
| In: telemetry | OTLP to `tumultd`: gRPC on `:4317`, HTTP `POST /v1/traces`, `/v1/metrics`, `/v1/logs` on `:4318` | `spans`, `logs`, `metric_*`, then `service_version_sightings` and `entity_versions` | [Send your services to the daemon](../guides/observability-setup.md#send-your-services-to-the-daemon) |
| In: a run | `tumult run`, or `POST /api/import/journal` when `TUMULT_DAEMON_URL` is set | `experiments`, `activity_results`, `probe_samples`, `nfr_verdicts`, `load_results`, the graph | [tumult run](../guides/cli-reference.md#tumult-run) |
| In: bulk import | `tumult import <folder>`, the folder `tumult store export` wrote | Runs, steps, load samples and version history. A row the lake has is skipped | [Move runs to another store](../guides/data-portability.md#move-runs-to-another-store) |
| In: incidents | `tumult incident import <file>`, `POST /api/incidents/import` | `incident_imports`, `incident_versions`, `incident_links` | [Incident rows](../guides/dora-incidents.md#incident-rows) |
| In: register of information | `tumult roi import <path>`, `POST /api/roi/imports` | `roi_imports` and the four `roi_*` tables | [Import the register of information](../guides/dora-register.md#import-the-register-of-information) |
| In: manual records | `tumult manual create`, `POST /api/manual/import` | `manual_experiments` and its child tables | [DR exercise by hand](../guides/dr-exercise-by-hand.md) |
| In: alerts | [Alertmanager or Grafana](../guides/receive-alerts.md) | `alert_events` | [Receive alerts](../guides/receive-alerts.md) |
| In: connectors | [SigNoz, Grafana, Dynatrace, PagerDuty and incident.io](connect-your-tools.md), read by `tumultd` | `outside_services`, `outside_calls`, `outside_series_hourly`, `alert_events`, and the four `incident_*` tables | [What Tumult reads](what-connectors-read.md#what-tumult-reads) |
| In: changes | `tumult change record` | `service_changes` | [Record each deploy](../guides/retest-after-change.md#2-record-each-deploy) |
| Out: query | `tumult analyze --query "<SELECT>"`, read-only | Any table or view | [SQL analytics](../guides/analytics-guide.md) |
| Out: full backup | `tumult store backup --output <dir>`, then `tumult store restore` | The whole lake, with credentials and attachment files | [Full backup and restore](../guides/data-portability.md#full-backup-and-restore) |
| Out: portable archive | `POST /api/lake/export`, or the lake job every `KRONIKA_LAKE_INTERVAL` | Parquet a table, no credentials | [Portable archive](../guides/data-portability.md#portable-archive) |
| Out: runs as Parquet | `tumult store export --output <dir>` | Runs, steps, load results, probe samples, run roots, version history | [Move runs to another store](../guides/data-portability.md#move-runs-to-another-store) |
| Out: DORA files | `tumult dora export`, `GET /api/dora/export/<export>` | Files for auditors and authorities | [Exports for auditors and authorities](../guides/dora-exports.md) |

## The schema version

Tumult 3.2.0 writes schema v44.

| Tumult | Schema |
|---|---|
| 2.19.0 | v8 |
| 2.20.0 | v9 |
| 2.21.0 | v13 |
| 2.22.0 | v15 |
| 3.0.0 to 3.0.3 | v21 |
| 3.0.4 to 3.0.6 | v26 |
| 3.0.7 to 3.0.9 | v28 |
| 3.0.10 to 3.1.0 | v33 |
| 3.1.1 | v34 |
| 3.1.2 and 3.1.3 | v37 |
| 3.1.4 | v43 |
| 3.2.0 | v44 |

`GET /readyz` shows it as `schema`, and each open logs it in
`lake.store.opened`. Two tables keep it:

| Table | Holds |
|---|---|
| `schema_meta` | The version, as one number. Every build reads it, older builds too. |
| `schema_ledger` | One row for each schema step that ran: `step`, `name`, `checksum` (the SHA-256 of its SQL), `applied_at_ns` and `tumult_version`, the Tumult that ran it. |

```bash
tumult analyze --query "SELECT step, name, tumult_version FROM schema_ledger ORDER BY step"
```

The last rows, on a lake that Tumult 3.1.2 made:

```text
step  name               tumult_version
35    token kind         3.1.2
36    approval binding   3.1.2
37    experiment drafts  3.1.2
```

## How an upgrade runs

An open to write (`tumultd` at start, or a CLI command that writes) runs
each step the ledger does not list, in order.

| Step | Name | What it does |
|---|---|---|
| 26 | converge to v26 | The open of 3.0.5, frozen. It brings a lake of any older version to v26. |
| 27 | break glass default | Writes the default of `approval_requests.break_glass` again, so an old lake has the same schema as a new one. |
| 28 | score input history | Keeps each version of the function register and of the house parameters, for the DORA score. |
| 29 | service level objectives | Keeps every version of each SLO, the good and the valid events of each SLO a day, and what each run did to an SLO. A verdict on an objective can name its SLO. |
| 30 | incidents | Keeps each import of an incident file, each report of an incident and what an incident touches. Nothing is changed or deleted. |
| 31 | service changes | Keeps each change of a service that a person or a CI job records. Nothing is changed or deleted. |
| 32 | roi imports | Keeps each import of a register of information, with the rows of the templates B_06.01, B_05.01, B_02.02 and B_07.01, and each time a file was sent again. No row is changed. An operator can remove an import with each of its rows. |
| 33 | incident submission time | Keeps whether the file of an incident report gives the time it was sent. A report stored before reads as given. |
| 34 | slo band at start | Keeps the band of the test advice that each SLO a run names had when the run started. A row stored before has none. |
| 35 | token kind | Keeps whether a token is for the API or for MCP. A token stored before is a token for the API. |
| 36 | approval binding | Keeps the tools of the plan that an approval binds, each with its digest, and how many times a change bound the request again. A run of the daemon keeps who asked for it, who approved it and who broke the glass. A row stored before has none. |
| 37 | experiment drafts | Keeps each version of a draft of an experiment: who asked for it, through which client, for which environment and why. No row is changed or deleted. |
| 38 | alert events | Adds `alert_events`: one row for each [alert](../guides/receive-alerts.md) of another tool, from its start to its end. A token can be for the alerts of one environment. |
| 39 | topology by source | Keeps what each source of the declared topology declares: its services, their owners and tiers, their dependencies and when it was imported. What an older lake declared goes to the source `file`, with no time. The Star Map stays as it was. |
| 40 | outside facts | Adds the tables of what a [connector](connect-your-tools.md) reads from a tool of yours: `outside_services`, `outside_calls`, `outside_series_hourly`, `connector_feeds` and `connector_runs`. `alert_events` gets the columns `connector` and `confirmed_ns`, NULL on the alerts of before. |
| 41 | incident causes | Adds `incident_causes`: the causes of an incident that a person confirmed from a [post-mortem](../guides/odd-behaviour.md#read-the-cause-from-a-post-mortem). The text itself is not kept. |
| 42 | tool incidents | Keeps the incidents of a [connected incident tool](incidents-of-your-tools.md#from-an-incident-to-a-test) in `incident_versions` too, with the columns `environment`, `tool_json` and `text_asked_ns`, NULL on a report to an authority. Their titles and post-mortems are in `incident_texts`. The view `incident_latest` reads the reports only. |
| 43 | planned outages | Keeps what each guard with [`back_within_s`](../guides/experiment-format.md#guards-and-controls) measured, in `experiments.planned_outages`: when the target went down and when it was back. NULL on a run stored before. |
| 44 | looks | Keeps [where each check of a run looked from](../guides/read-the-evidence.md#what-the-test-looked-at), in `experiments.looks`. NULL on a run stored before. |

A new lake runs the same steps from 26 on, so it cannot differ from an
upgraded one.

```mermaid
flowchart TD
  accTitle: How Tumult opens a lake to write it
  accDescr: An open first takes the writer lock next to the lake, and stops when another process holds it. Then it opens the one database of the lake in this process, or shares the one that is open. A lake of a newer schema is refused. A ledger with a step this build does not know, or with changed SQL, is refused. When steps are missing on a lake that has a version, the lake file is copied next to it first. Each step then runs in one transaction with its ledger row and the new version. Last, the views are made again and the lake is open.
  start["tumultd starts,<br/>or a CLI command writes"] --> lock{"Writer lock<br/>lake.duckdb.lock"}
  lock -->|"another process holds it"| inuse["Stop: the lake is in use"]
  lock -->|"taken"| db["One database of the lake<br/>in this process"]
  db --> newer{"Schema version"}
  newer -->|"newer than this build"| toonew["Stop: the schema is newer"]
  newer -->|"this build's or older"| ledger{"Ledger fits<br/>this build?"}
  ledger -->|"no"| refused["Stop: the error names the step"]
  ledger -->|"yes"| missing{"Steps missing?"}
  missing -->|"none"| refresh["Make the views again"]
  missing -->|"yes, on a new lake"| steps
  missing -->|"yes, on an older lake"| copy["Copy the file:<br/>lake.duckdb.v43-to-v44.bak"]
  copy --> steps["Run each step in one transaction,<br/>with its ledger row and version"]
  steps --> refresh
  refresh --> open(["Lake open"])
```

| Rule | Detail |
|---|---|
| The copy | Made before the first step, logged as `lake.upgrade_copy.made`. Only the copy before the last upgrade is kept. See [a copy before an upgrade](../guides/data-portability.md#a-copy-before-an-upgrade) |
| One transaction a step | The step, its ledger row and the version commit together. A failed step leaves the lake at the step before |
| Every open | Makes the views again, gives the sightings backfill its time, and writes the article nodes of the regulations |

Before you start a new build on a lake you keep:

1. Stop `tumultd`.
2. Back up: `tumult store backup --output <dir>`. The copy is on the same
   disk, so it is no backup.
3. Start the new build. Its first open copies the lake, then upgrades it.
4. Check `GET /readyz`: `"schema": 44`.

## When an upgrade fails

The daemon and the CLI log the error and exit `1`.

| The error says | Why | What to do |
|---|---|---|
| `lake schema v45 is newer than this build supports (v44)` | A later build upgraded the lake. | Start that build. Or go back to the copy or a backup made before the upgrade. |
| `lake schema step 28 (score input history) failed, and the lake stays as it was before the step` | The step met an error. Its transaction rolled back. The steps before it are kept. | Read the cause at the end of the message, fix it, and start again. To run the older build, go back to the copy. |
| `could not copy the lake to ... before the upgrade` | No disk space, or the folder is not writable. | Free space or fix the folder, then start again. No step ran. |
| `lake schema step 40 (...) is in the ledger, but this build does not know it` | A later build ran a step that this build lacks. | Start the build that upgraded the lake, or restore a backup made before it. |
| `lake schema step 27 (break glass default) was applied from other SQL than this build holds` | The build is not a release, or the lake was changed by hand. | Start a released build. A step never changes once it shipped. |
| `the lake at ... is in use by another Tumult process` | Another process holds the writer lock. | See [one writer per lake](#one-writer-per-lake). |

To go back: stop Tumult, copy the `.bak` file to a new name, point
`TUMULT_LAKE_PATH` at it, and start the older build. `tumult store restore`
refuses a backup of a newer schema too.

## One writer per lake

The writer holds `lake.duckdb.lock` as long as it runs. A reader does not
take it.

```mermaid
flowchart LR
  accTitle: One writer and many readers of one lake
  accDescr: tumultd holds the writer lock and has the lake open. Inside tumultd, the writer and every reader of the API share one database of the lake. A CLI command that writes does not get the lock and stops with an error. A CLI command that only reads opens the lake read-only beside the daemon.
  subgraph daemon["tumultd"]
    writer["Writer"] --> shared[("One database<br/>of the lake")]
    api["API readers"] --> shared
  end
  shared --> file[("lake.duckdb")]
  daemon -->|"holds"| lockfile["lake.duckdb.lock"]
  write["tumult import"] -.->|"lock held: stops"| lockfile
  read["tumult store stats"] -->|"opens read-only"| file
```

| Beside a running `tumultd` | What happens |
|---|---|
| A command that writes: `run` with a local lake, `import`, `topology import`, `store backup`, the write tools of `tumult mcp serve` and others | Stops at once, before it changes anything. Send the change through the daemon, or stop the daemon first. |
| A command that only reads: `store stats`, `store export`, `analyze`, `tui`, `tumultd report` and others | Works. It opens the lake read-only and sees the lake as it was when it opened. |
| A second `tumultd` on the same lake | Stops at start. |

The error names the lake:

```text
the lake at ~/.tumult/lake.duckdb is in use by another Tumult process, most often a running tumultd: a lake has one writer. Stop that process, or send the change through the daemon
```

- The lock drops when the process ends, also after a crash. A lock file
  left behind blocks nothing.
- A command that opens the lake for one write puts the word `short` in the
  lock file and takes it out again. Another command that writes one
  thing waits up to a minute for it, and up to 40 seconds for readers. The word decides nothing else: an older version
  ignores it.
- In one process, all readers share one database and see each commit. Only
  `/api/ask` opens its own, read-only, with no file access.
- A shared volume does not make two writers safe.

Every command that writes: [CLI reference](../guides/cli-reference.md#one-writer-per-lake).

## Next

- [Data portability and recovery](../guides/data-portability.md): back up,
  restore and export the lake.
- [Daemon settings and health](daemon-settings.md): `/readyz` and the
  other health checks.
- [SQL guide](../reference/sql-guide.md): for contributors, how code reads
  and writes the lake and how to add a schema step.

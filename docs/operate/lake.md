---
title: The lake and its upgrades
parent: Operate
nav_order: 2.5
summary: "The lake file, its schema version, how an upgrade runs and what to do when it fails, and one writer per lake"
---

# The lake and its upgrades

The lake is one DuckDB file. It holds all the evidence: runs, telemetry,
manual records, scores, users and tokens. This page says how Tumult opens
it, how a new build upgrades it, and why only one process writes it.

## The files

| File | Where |
|---|---|
| The lake | `TUMULT_LAKE_PATH`, by default `~/.tumult/lake.duckdb` |
| The writer lock | The lake path with `.lock` added: `lake.duckdb.lock` |
| The copy before an upgrade | The lake path with both versions added: `lake.duckdb.v33-to-v34.bak` |
| Files of manual records | The `attachments` folder next to the lake |

Only the owner can read the folder of the lake. DuckDB does not encrypt
the file, so keep it on an encrypted disk.

## What is in the file

71 tables and 6 views. A run is the centre: its `experiment_id` ties its
steps, samples, verdicts and spans together.

![The tables of a run and how they link by experiment_id](../images/3.0/diagrams/erd-lake-runs.svg)

Every table, what one row is, and a run traced through them:
[What the lake holds](lake-tables.md).

## The schema version

The tables of the lake have a version. Tumult 3.1.1 writes schema v34.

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

`GET /readyz` shows the version as `schema`. Each open logs it in the event
`lake.store.opened`. Two tables keep it:

| Table | Holds |
|---|---|
| `schema_meta` | The version, as one number. Every build reads it, older builds too. |
| `schema_ledger` | One row for each schema step that ran: `step`, `name`, `checksum` (the SHA-256 of its SQL), `applied_at_ns` and `tumult_version`, the Tumult that ran it. |

```bash
tumult analyze --query "SELECT step, name, tumult_version FROM schema_ledger ORDER BY step"
```

## How an upgrade runs

A build upgrades an older lake when it opens it to write: `tumultd` at
start, or a CLI command that writes. It runs each schema step that the
ledger does not list, in the order of their numbers.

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

A new lake runs the same steps, from step 26 on. So a new lake and an
upgraded lake cannot differ.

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
  missing -->|"yes, on an older lake"| copy["Copy the file:<br/>lake.duckdb.v33-to-v34.bak"]
  copy --> steps["Run each step in one transaction,<br/>with its ledger row and version"]
  steps --> refresh
  refresh --> open(["Lake open"])
```

- **The copy.** Before the first step on a lake that has a version, Tumult
  writes every change into the file and copies it. The log has the event
  `lake.upgrade_copy.made`. Tumult keeps one copy: the one before the last
  upgrade. See [a copy before an upgrade](../guides/data-portability.md#a-copy-before-an-upgrade).
- **One transaction a step.** A step, its ledger row and the new version in
  `schema_meta` commit together. A step that fails leaves nothing behind:
  the lake stays at the step before it.
- **The ledger is checked.** An open refuses a lake whose ledger has a step
  this build does not know, or a step whose SQL has changed since it ran.
- **Every open.** After the steps, each open makes the views again, gives
  the sightings backfill of an older lake its time, and writes the article
  nodes of the regulations.

Before you start a new build on a lake you keep:

1. Stop `tumultd`.
2. Back up: `tumult store backup --output <dir>`. The copy is on the same
   disk as the lake, so it does not replace a backup.
3. Start the new build. Its first open copies the lake, then upgrades it.
4. Check `GET /readyz`: `"schema": 34`.

## When an upgrade fails

The daemon and the CLI log the error and stop with exit code `1`.

| The error says | Why | What to do |
|---|---|---|
| `lake schema v35 is newer than this build supports (v34)` | A later build upgraded the lake. | Start that build. Or go back to the copy or a backup made before the upgrade. |
| `lake schema step 28 (score input history) failed, and the lake stays as it was before the step` | The step met an error. Its transaction rolled back. The steps before it are kept. | Read the cause at the end of the message, fix it, and start again. To run the older build, go back to the copy. |
| `could not copy the lake to ... before the upgrade` | No disk space, or the folder is not writable. | Free space or fix the folder, then start again. No step ran. |
| `lake schema step 35 (...) is in the ledger, but this build does not know it` | A later build ran a step that this build lacks. | Start the build that upgraded the lake, or restore a backup made before it. |
| `lake schema step 27 (break glass default) was applied from other SQL than this build holds` | The build is not a release, or the lake was changed by hand. | Start a released build. A step never changes once it shipped. |
| `the lake at ... is in use by another Tumult process` | Another process holds the writer lock. | See [one writer per lake](#one-writer-per-lake). |

To go back to the build before the upgrade, stop Tumult, copy the `.bak`
file to a new name in the same folder, point `TUMULT_LAKE_PATH` at it, and
start the older build. `tumult store restore` also refuses a backup of a
newer schema than the build knows.

## One writer per lake

A lake has one writer at a time. The process that writes it holds a lock
on the file next to it, `lake.duckdb.lock`. A running `tumultd` holds the
lock as long as it runs. A reader does not take it.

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

- The system drops the lock when the process ends, also after a crash or
  a kill. A lock file left behind blocks nothing, so leave it in place.
- Inside one process, every writer and reader of a lake shares one DuckDB
  database, so a reader sees each write once it is committed. Only the
  reader of `/api/ask` opens one of its own, read-only and with no access
  to files.
- A shared volume does not make two writers safe. Run one `tumultd` for a
  lake.

The full list of commands that write is in the
[CLI reference](../guides/cli-reference.md#one-writer-per-lake).

## Next

- [Data portability and recovery](../guides/data-portability.md): back up,
  restore and export the lake.
- [Daemon settings and health](daemon-settings.md): `/readyz` and the
  other health checks.
- [SQL guide](../reference/sql-guide.md): for contributors, how code reads
  and writes the lake and how to add a schema step.

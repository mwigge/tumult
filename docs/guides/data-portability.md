---
title: Data portability and recovery
parent: Operate
nav_order: 4
summary: "Back up, restore, export and move the lake"
---

# Data portability and recovery

Tumult can copy its data out in three ways. Only the full backup brings back a
working installation; the other two are for reading and moving evidence. A
build that upgrades the lake also copies it first, so you can go back.

```mermaid
flowchart TD
  accTitle: Three ways to copy data out of the lake
  accDescr: tumult store backup copies the whole lake with credentials, and tumult store restore writes it to a new database file. The lake export writes a portable Parquet archive without credentials. tumult store export writes runs and their evidence as Parquet, and tumult import reads them into another store. A build that upgrades the schema copies the lake file next to it first.
  lake[("Live lake<br/>lake.duckdb")]
  lake -->|"an open that upgrades the schema"| copy["Upgrade copy<br/>lake.duckdb.v28-to-v33.bak"]
  lake -->|"tumult store backup<br/>writers stopped"| backup["Full backup<br/>store.duckdb, manifest.json<br/>with credentials"]
  backup -->|"tumult store restore"| restored[("New database file")]
  lake -->|"POST /api/lake/export<br/>or the daily lake job"| archive["Portable archive<br/>Parquet per table, _meta.json<br/>no credentials"]
  lake -->|"tumult store export"| runs["Parquet of runs and their evidence"]
  runs -->|"tumult import"| other[("Another store")]
```

| You want to | Use |
|---|---|
| Recover the installation after a loss | Full backup and restore |
| Give the evidence to another tool or keep it long term | Portable archive |
| Move runs and their load and probe evidence to another store | `tumult store export` and `tumult import` |
| Go back to the build you ran before an upgrade | The copy before an upgrade |

## Full backup and restore

1. Stop `tumultd` and every other process that writes the database. A
   lake has one writer: while another process holds it, the backup stops
   with an error that says the lake is in use.
2. Back up to a new folder. Its parent must exist; the folder must not:

   ```bash
   TUMULT_LAKE_PATH=/srv/tumult/lake.duckdb tumult store backup --output /secure-backups/tumult-20261008
   ```

   The folder gets `store.duckdb` and `manifest.json` (format, schema
   version, credential policy, SHA-256), and the files attached to manual
   records in `attachments/`, each checked against its SHA-256. On Unix
   only the owner can read it.
3. Restore into a new file:

   ```bash
   tumult store restore --input /secure-backups/tumult-20261008 --output /srv/tumult/restored.duckdb
   ```

   Restore checks the manifest and the checksum, and refuses a changed or
   incomplete backup. It never overwrites a database or its WAL file. It
   brings the attachment files back into the `attachments` folder next to
   the new file, each checked against its SHA-256, and never writes over a
   file that is there. A backup made before 3.0.4 restores with no files.
   Restore refuses a backup of a newer schema than this build knows, and
   restores nothing: restore it with the build that made it, or a later one.
   An older backup restores, and the first open upgrades it.
4. Point `TUMULT_LAKE_PATH` at the restored file, review its schedules and
   webhooks, then start the daemon.

A backup holds password hashes, token hashes and signing secrets: keep it on
an encrypted volume and guard it like the live database. Back up separately
what is not in the database: secrets in the environment, TLS keys, plugins,
attachment files outside Tumult, and the portable archive. Test a restore on
an isolated installation before you trust your backups.

## A copy before an upgrade

When a build opens a lake of an older schema, it first copies the lake file
next to it, and then upgrades the lake. The name of the copy holds both
schema versions, such as `lake.duckdb.v28-to-v33.bak`. A new lake, and a lake
that is up to date, get no copy. The log has the event
`lake.upgrade_copy.made` with the path of the copy.

- The copy is the lake file as the older build left it, so that build opens
  it. To go back, stop Tumult and copy the file to a new name in the same
  folder. Point `TUMULT_LAKE_PATH` at it and start the older build.
- Tumult keeps one copy: the one before the last upgrade. A new copy removes
  the older one, because an older copy also misses every write since, and a
  lake can be large.
- The copy needs as much free disk as the lake. When the copy fails, the open
  stops and changes nothing:

  ```text
  could not copy the lake to /srv/tumult/lake.duckdb.v28-to-v33.bak before the upgrade from schema v28 to v33, so no schema step ran and the lake stays as it was: No space left on device (os error 28)
  ```

  Free space or fix the folder of the lake, then start Tumult again.
- The copy holds credentials, like a backup, and only its owner can read it.
  It is on the same disk as the lake and holds no attachment files, so it
  does not replace a backup.

## Portable archive

`POST /api/lake/export` and the lake job (`KRONIKA_LAKE_INTERVAL`, default
`24h`, `0` or `off` turns it off) write Parquet snapshots to `KRONIKA_LAKE_DIR`
(default: a `lake` folder next to the database).

- Read `_meta.json` and only the files its `snapshots` map names. The folder
  also keeps older versions and the leftovers of an interrupted export.
- Check each file against `file_checksums` before you load it. Tumult's own
  reader refuses a damaged file, and the next export rebuilds it.
- `last_export_ns` in `_meta.json` is when the last export ran. Its
  `tables` map gives, for each table, when its snapshot was written; a
  table that did not change keeps the time of its older snapshot. The
  answer of `POST /api/lake/export` calls that time `watermark_ns`, and
  `GET /api/lake/status` calls the map `watermarks`. It is when the
  snapshot was written. It does not prove that every earlier event had
  arrived.

It holds telemetry, runs and their steps, load results, probe samples,
verdicts, forecasts, manual evidence, approvals, audit trails, schedules, the
graph and the function register. It leaves out users, sessions, tokens,
environment scopes, webhook settings, recovery plans and execution pins; the
manifest lists them. The files attached to manual records travel with it,
in its `attachments` folder, each named by its SHA-256 in the `attachments`
map of `_meta.json`. Links to evidence elsewhere are only referenced.

Your own data can still be sensitive: telemetry and definitions may hold
application data. The archive is not redacted, so share it only with people
who may see it. An archive in the old format 1 is refused: keep its files and
point `KRONIKA_LAKE_DIR` at a new, empty folder.

## Move runs to another store

`tumult store export --output <folder>` writes the experiments, steps, load
results, probe samples, run roots and version history as Parquet.
`tumult import <folder>` reads them into another store and adds each row once,
so a performance verdict works there too. It moves no spans, credentials or
schedules: it is not a backup.

## Keep retention at zero

Keep `KRONIKA_RETENTION_DAYS=0` and `TUMULTD_RUN_RETENTION_DAYS=0`, the
defaults. Any other value stops the daemon at start, because reports read
only the live database and would lose history. `tumult store purge` deletes
runs for good; it is not an archive policy.

---
title: Data portability and recovery
parent: Operate
nav_order: 4
summary: "Back up, restore, export and move the lake"
---

# Data portability and recovery

Tumult copies its data out in four ways. Only the full backup brings back a
working installation. The others are for going back one upgrade, for
reading the evidence in other tools, and for moving runs.

![Four ways to copy data out of the lake: tumult store backup writes a backup folder with credentials that tumult store restore brings back; an open by a newer build makes an upgrade copy an older build opens; the lake export writes a portable archive with no credentials; tumult store export writes Parquet of runs that tumult import reads into another store](../images/3.0/diagrams/model-data-portability.svg)

| You want to | Use | What you get | Credentials? | Brings back a working install? |
|---|---|---|---|---|
| Recover after a loss | `tumult store backup`, then `tumult store restore` | A backup folder | Yes | Yes |
| Go back to the build before an upgrade | The copy before an upgrade | `lake.duckdb.v43-to-v44.bak` | Yes | Yes, with the older build |
| Read the evidence in other tools, or keep it long term | The portable archive | Parquet per table and `_meta.json` | No | No |
| Move runs and their evidence to another store | `tumult store export`, then `tumult import` | 6 Parquet files | No | No |

## Full backup and restore

1. Stop `tumultd` and every other process that writes the lake. A lake has
   one writer: while another process holds it, the backup stops with an
   error that says the lake is in use.
2. Back up into a new folder. Its parent must exist, and the folder must
   not:

   ```console
   $ TUMULT_LAKE_PATH=/srv/tumult/lake.duckdb tumult store backup --output /secure-backups/tumult-20261008
   Complete operational backup: /secure-backups/tumult-20261008 (includes credentials)
   Attachment files: <count>
   ```

3. Restore into a new file:

   ```console
   $ tumult store restore --input /secure-backups/tumult-20261008 --output /srv/tumult/restored.duckdb
   Restored database: /srv/tumult/restored.duckdb
   Attachment files restored: <count>
   ```

4. Point `TUMULT_LAKE_PATH` at the restored file, review its schedules and
   webhooks, then start the daemon.

![tumult store backup and tumult store restore in a terminal, with the folder the backup wrote](../images/3.1.2/screenshots/terminal-store-backup-restore.png)

### The backup folder

| File | What it is |
|---|---|
| `store.duckdb` | A copy of the whole lake, credentials too |
| `manifest.json` | What restore checks before it writes anything |
| `attachments/<first 2 hex>/<sha256>` | Each file attached to a manual record, named by its SHA-256 |

On Unix only the owner can read the folder and its files.

| Field of `manifest.json` | Type | Meaning | Example |
|---|---|---|---|
| `format_version` | number | The format of the backup | `1` |
| `sha256` | text | The SHA-256 of `store.duckdb` | 64 hex characters |
| `schema_version` | number | The schema of the lake that was backed up | `34` |
| `credential_policy` | text | What the backup holds | `complete-installation-including-credentials` |
| `attachments` | map | Each SHA-256 and its path in the folder. Left out when there are none | `{"3f9a...": "attachments/3f/3f9a..."}` |

What restore does with it:

| Case | Restore |
|---|---|
| The checksum or the manifest does not match | Refuses, and writes nothing |
| `--output` or its WAL file exists | Refuses: it never writes over a database |
| `schema_version` is newer than this build knows | Refuses. Restore with the build that made it, or a later one |
| `schema_version` is older | Restores. The first open upgrades it |
| A backup made before 3.0.4, with no `attachments` | Restores, with no files |
| An attachment file is already in place | Keeps it: restore never writes over a file |

A backup holds password hashes, token hashes and signing secrets. Keep it
on an encrypted volume, as you would the live lake. Back up on your own
what is not in the lake: secrets in the environment, TLS keys, plugins,
files outside Tumult, and the portable archive. Test a restore on an
isolated install before you trust your backups.

## A copy before an upgrade

When a build opens a lake of an older schema, it first copies the lake file
next to it, then upgrades the lake. The log has the event
`lake.upgrade_copy.made` with the path of the copy.

| Lake | Copy |
|---|---|
| `/srv/tumult/lake.duckdb` at schema 43, opened by a build of schema 44 | `/srv/tumult/lake.duckdb.v43-to-v44.bak` |
| A new lake, or one that is up to date | No copy |
| The next upgrade of the same lake | A copy named for that upgrade, and the copy `v43-to-v44` is removed |

To go back, stop Tumult and copy the `.bak` file to a new name in the same
folder. Point `TUMULT_LAKE_PATH` at it and start the older build. Tumult
keeps only the copy of the last upgrade: an older copy misses every write
since, and a lake can be large.

The copy needs as much free disk as the lake. When the copy fails, the open
stops and changes nothing:

```text
could not copy the lake to /srv/tumult/lake.duckdb.v43-to-v44.bak before the upgrade from schema v43 to v44, so no schema step ran and the lake stays as it was: No space left on device (os error 28)
```

Free space or fix the folder of the lake, then start Tumult again. The copy
holds credentials and only its owner can read it. It is on the same disk
as the lake and holds no attachment files, so it does not replace a backup.

## Portable archive

`POST /api/lake/export` (Operator role) and the lake job write Parquet
snapshots of the evidence. They leave out every credential.

| Setting | Default | Meaning |
|---|---|---|
| `KRONIKA_LAKE_DIR` | a `lake` folder next to the database | Where the archive goes |
| `KRONIKA_LAKE_INTERVAL` | `24h` | How often the lake job runs. `0` or `off` turns it off |

The folder:

| Path | What it is |
|---|---|
| `_meta.json` | The manifest. Read it first |
| `snapshots/<table>/<fingerprint>.parquet` | One snapshot of one table. A table that did not change keeps its file |
| `attachments/<first 2 hex>/<sha256>` | Each file attached to a manual record |

| Field of `_meta.json` | Type | Meaning |
|---|---|---|
| `format_version` | number | `2`. An archive of format 1 is refused: keep its files and point `KRONIKA_LAKE_DIR` at a new, empty folder |
| `last_export_ns` | number | When the last export ran, in nanoseconds since 1970 |
| `snapshots` | map | Each table and the one file to read for it |
| `file_checksums` | map | Each table and the SHA-256 of that file |
| `fingerprints` | map | Each table and the fingerprint of its columns and rows |
| `tables` | map | Each table and when its snapshot was written |
| `excluded_tables` | list | The tables left out on purpose |
| `attachments` | map | Each SHA-256 and its path in the folder |

An example, cut to one table:

```json
{
  "format_version": 2,
  "last_export_ns": 1765843200000000000,
  "tables": { "experiments": 1765843200000000000 },
  "fingerprints": { "experiments": "<fingerprint>" },
  "snapshots": { "experiments": "snapshots/experiments/<fingerprint>.parquet" },
  "file_checksums": { "experiments": "<sha256 of the file>" },
  "excluded_tables": ["users", "sessions", "tokens", "user_env_scopes", "webhooks", "run_recovery_plans", "run_execution_pins", "incident_texts", "sightings_backfill", "schema_meta", "schema_ledger"],
  "attachments": {}
}
```

Read only the files `snapshots` names, and check each against
`file_checksums` before you load it. The folder also keeps older snapshots
and the leftovers of an export that stopped. The time in `tables` is when
the snapshot was written, not proof that every earlier event had arrived.
The answer of `POST /api/lake/export` calls it `watermark_ns`, and
`GET /api/lake/status` calls the map `watermarks`.

What the archive holds (71 tables) and leaves out (11):

| Holds | Leaves out |
|---|---|
| Telemetry: spans, logs, metrics, alerts, and what the connectors read | Users, sessions, tokens, environment scopes |
| Runs, their steps, load results, probe samples, verdicts, forecasts | Webhook settings |
| Manual records, their audit trails, plans, sign-offs and files | Recovery plans and execution pins of runs |
| Approvals, schedules, drafts of experiments, the graph, the declared topology by source, autopilot and agentic runs | The schema tables and the sightings backfill cursor |
| The function register, daily DORA history, SLOs, incidents, imported registers | The titles and post-mortems of the incidents of your [incident tools](../operate/incidents-of-your-tools.md#who-reads-the-text) |

![The folder of a portable archive after POST /api/lake/export on the demo: _meta.json, snapshots and attachments](../images/3.1.2/screenshots/lake-archive-folder.png)

The archive is not redacted. Telemetry and definitions can hold
application data, so share it only with people who may see it.

## Move runs to another store

`tumult store export --output <folder>` (default `tumult-export`) writes
the runs and the evidence a performance verdict needs.
`tumult import <folder>` reads them into another store and adds each row
once.

| File | What it holds | Needed by `tumult import` |
|---|---|---|
| `experiments.parquet` | The runs | Yes |
| `activities.parquet` | The steps of each run | Yes |
| `load_results.parquet` | Load test results | Only with `probe_samples.parquet` |
| `probe_samples.parquet` | Probe samples | Only with `load_results.parquet` |
| `run_roots.parquet` | The roots of each run | Only with `version_sightings.parquet` |
| `version_sightings.parquet` | The version history of services | Only with `run_roots.parquet` |

```console
$ tumult store export --output runs-2026-12
Exported to: runs-2026-12
<count> experiments, <count> steps, with load results, probe samples, run roots and version history
```

It moves no spans, credentials or schedules, so it is not a backup.

## Keep retention at zero

| Setting | Must be | Why |
|---|---|---|
| `KRONIKA_RETENTION_DAYS` | `0`, the default | Reports read only the live lake. Any other value stops the daemon at start |
| `TUMULTD_RUN_RETENTION_DAYS` | `0`, the default | The same |

`tumult store purge --older-than-days <N>` deletes old runs for good. It is
not an archive policy.

## Next

- [The lake and its upgrades](../operate/lake.md): one writer per lake,
  and what to do when an upgrade fails.
- [Disaster recovery](disaster-recovery.md): test the recovery of your own
  systems.
- [HTTP API](../reference/http-api.md): `/api/lake/export` and
  `/api/lake/status`.

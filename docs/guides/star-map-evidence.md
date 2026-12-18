---
title: Star Map from runs and records
parent: Read the evidence
grand_parent: Guides
nav_order: 1.8
summary: "How runs, manual records and risk suppressions put evidence on the Star Map"
---

# Star Map from runs and records

Runs and manual records are the evidence on the [Star Map](star-map.md).
They give the edges `tested_by` and `broke`, the counts in the drawer of a
system, and the rings of risks and gaps. Each such edge has the source
`evidence`.

| Source | Adds | Arrives | Shows |
|---|---|---|---|
| Runs | `tested_by`, `broke`, run counts, coverage | The spans of a run, or a journal sent to the daemon. Batch: a journal or a backup import | within 30 s; an import at once |
| Manual records | manual counts, coverage | `tumult manual`, after the last sign-off | at once |
| Risk suppressions | the faded, dotted ring | The Resilience page or the API | at once |
| DR tests and plans | a risk when a DR test is late | As runs and manual records; plans with `tumult manual plans create` | with their source |

## A worked example: two runs on one system

Two runs test the system `database` in `demo`. The org file assigns the
experiments `pg-*` to the team `db-team`:

| Run | Experiment | Outcome |
|---|---|---|
| `exp-pass` | `pg-failover` | completed |
| `exp-fail` | `cache-stampede` | failed |

The map then holds:

| Node or edge | What it says |
|---|---|
| `sys:demo/database` | `evidence.runs` 2, `evidence.failed` 1; parent `org:data/db-team`, by the `pg-*` assignment |
| `def:name/pg-failover`, `def:name/cache-stampede` | The two experiments. A definition the registry does not know is named by its title |
| `sys:demo/database\|tested_by\|def:name/pg-failover` | The system was tested by the experiment |
| `def:name/cache-stampede\|broke\|sys:demo/database` | The latest run of that experiment failed |

A passing run breaks nothing, so there is no `broke` edge from
`pg-failover`. Add `include=runs` to the request to get each run in the
range as a node of its own. The edges then go through the run:

| Edge with `include=runs` |
|---|
| `sys:demo/database\|tested_by\|run:exp-fail` |
| `run:exp-fail\|tested_by\|def:name/cache-stampede` |
| `run:exp-fail\|broke\|sys:demo/database` |

A manual record is a node `man:<id>` in the same way.

```sh
curl -s -H "Authorization: Bearer $TOKEN" \
  "$TUMULT_DAEMON_URL/api/starmap?focus=sys:demo/database&depth=1" \
  | jq '.edges[] | {from, rel, to, source}'
```

<!-- Screenshot to come: docs/images/3.1.2/screenshots/starmap-broke-edge.png, the Star Map focused on a system with one tested_by edge and one red broke edge, and the drawer with its runs and failed count. -->

## Runs

With `TUMULT_DAEMON_URL` set, `tumult run` sends the journal to
`POST /api/import/journal`, and the map shows the run at once:

```sh
export TUMULT_DAEMON_URL=http://tumultd.internal:4318
export TUMULT_DAEMON_TOKEN=<operator-token>
tumult run message-queue-restart.toon
```

With tumultd stopped, two commands load older runs into the lake file:

| Command | Reads |
|---|---|
| `tumult import <dir>` | A Parquet backup that `tumult store export` wrote |
| `tumultd import <file>` | A journal as JSON, or spans as CSV |

While tumultd runs, both stop at once with an error that says the lake is
in use.

An imported journal keeps the run, its outcome, its activities and the
target system and environment the journal records. The map shows the run
under that system. When the definition is sent too and names another
target, the journal wins, as it records what ran. A journal written before
3.0.2 names no target. It imports as a run with no system; send it with
its definition to `POST /api/import/journal` to place it on the map.

## Manual records

A record counts once it is verified, after its last sign-off. Someone
other than the one who entered it signs it off:

```sh
tumult manual create --file restore-drill.toon
tumult manual submit <id>
tumult manual sign-off <id> --approve
```

`POST /api/manual/import` loads many drafts at once. Each one still needs
its sign-offs.

## Risk suppressions

Suppress a risk on the Resilience page, or with an Operator token:

```sh
curl -X POST -H "Authorization: Bearer $TOKEN" \
  -H 'Content-Type: application/json' \
  -d '{"reason": "accepted until the move", "expires_in_days": 30}' \
  "$TUMULT_DAEMON_URL/api/risks/<risk-id>/suppress"
```

The node keeps the risk, counted under `risks.suppressed`, with the
reason, who suppressed it and when it ends. Suppressed is never the same
as absent.

## What the drawer reads

For a system, the drawer lists the rows behind it: runs, the gate verdict,
objective verdicts, manual records and risks. It reads them from
`GET /api/experiments`, `GET /api/gate/{target}`, `GET /api/posture`,
`GET /api/manual/experiments` and `GET /api/risks`. The numbers of an
objective verdict have four digits that count, as on the run page.

![The drawer of a system, scrolled to its runs, gate verdict, objective verdicts, manual records and risks](../images/3.0/screenshots/starmap-data-drawer.png)

## Next

- [Star Map from files](star-map-files.md): teams, functions, workloads and
  dependencies.
- [Star Map from telemetry](star-map-telemetry.md): services, peers,
  workloads and hosts.

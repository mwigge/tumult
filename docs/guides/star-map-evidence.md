---
title: Star Map from runs and records
parent: Read the evidence
grand_parent: Guides
nav_order: 1.8
summary: "How runs, manual records and risk suppressions put evidence on the Star Map"
---

# Star Map from runs and records

Runs and manual records are the evidence on the [Star Map](star-map.md).
Their edges have the source `evidence`.

![The Star Map: node kinds and how they link, with a system tested_by an experiment definition, and a run with include=runs](../images/3.0/diagrams/erd-star-map.svg)

| Source | Adds | Arrives | Shows |
|---|---|---|---|
| Runs | `tested_by`, `broke`, run counts, coverage | The spans of a run, or a journal sent to the daemon. Batch: a journal or a backup import | within 30 s; an import at once |
| Manual records | manual counts, coverage | `tumult manual`, after the last sign-off | at once |
| Risk suppressions | the faded, dotted ring | The Resilience page or the API | at once |
| DR tests and plans | a risk when a DR test is late | As runs and manual records; plans with `tumult manual plans create` | with their source |

## A worked example: two runs on one system

Two runs test `database` in `demo`. The org file assigns `pg-*` to
`db-team`:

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

A passing run breaks nothing. With `include=runs`, each run is a node and
the edges go through it:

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
`POST /api/import/journal`:

```sh
export TUMULT_DAEMON_URL=http://tumultd.internal:4318
export TUMULT_DAEMON_TOKEN=<operator-token>
tumult run message-queue-restart.toon
```

With tumultd stopped ([one writer](../operate/lake.md#one-writer-per-lake)),
two commands load older runs:

| Command | Reads |
|---|---|
| `tumult import <dir>` | A Parquet backup that `tumult store export` wrote |
| `tumultd import <file>` | A journal as JSON, or spans as CSV |

A run shows under the target its journal records; the journal wins over a
definition sent with it. A journal from before 3.0.2 names no target: send
it with its definition to `POST /api/import/journal` to place it.

## Manual records

A record counts once verified, after its last sign-off by someone other
than the one who entered it:

```sh
tumult manual create --file restore-drill.toon
tumult manual submit <id>
tumult manual sign-off <id> --approve
```

`POST /api/manual/import` loads many drafts; each still needs its sign-offs.

## Risk suppressions

Suppress a risk on the Resilience page, or with an Operator token:

```sh
curl -X POST -H "Authorization: Bearer $TOKEN" \
  -H 'Content-Type: application/json' \
  -d '{"reason": "accepted until the move", "expires_in_days": 30}' \
  "$TUMULT_DAEMON_URL/api/risks/<risk-id>/suppress"
```

The node keeps the risk under `risks.suppressed`, with the reason, who and
until when. Suppressed is never absent.

## What the drawer reads

| Drawer row | Read from |
|---|---|
| Runs | `GET /api/experiments` |
| Gate verdict | `GET /api/gate/{target}` |
| Objective verdicts, four significant digits | `GET /api/posture` |
| Manual records | `GET /api/manual/experiments` |
| Risks | `GET /api/risks` |

![The drawer of a system, scrolled to its runs, gate verdict, objective verdicts, manual records and risks](../images/3.0/screenshots/starmap-data-drawer.png)

## Next

- [Star Map from files](star-map-files.md): teams, functions, workloads and
  dependencies.
- [Star Map from telemetry](star-map-telemetry.md): services, peers,
  workloads and hosts.

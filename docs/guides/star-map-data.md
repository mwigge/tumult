---
title: Star Map data
parent: Read the evidence
grand_parent: Guides
nav_order: 1.5
summary: "Where the Star Map gets its data, and how to update it"
---

# Star Map data

The [Star Map](star-map.md) keeps nothing of its own. Each request builds
it again from the lake, `org.yaml` and your Kubernetes manifests. This page
shows where each part comes from, and how to update it in batch or in real
time.

## Where the map gets its data

![C4 container view: your services, the CLI and your files feed tumultd, which writes the lake; GET /api/starmap reads the lake and the files and serves the Star Map page](../images/3.0/diagrams/c4-2-star-map-data.svg)

| Source | Adds | Arrives | Shows |
|---|---|---|---|
| Spans of your services | services, systems, components, entities, `IMPLEMENTS`, `CALLS`, tier, owner | Real time: OTLP on port 4317 or 4318 | within 30 s |
| Runs | `TESTED_BY`, `BROKE`, run counts, coverage | Real time: the spans of a run, or a run the daemon starts. Batch: a journal or a backup import | within 30 s, an import at once |
| Manual records | manual counts, coverage | Batch: `tumult manual`, after the last sign-off | at once |
| Risk suppressions | the faded, dotted ring | Batch: the Resilience page or the API | at once |
| DR tests and plans | a risk when a DR test is late | As runs and manual records; plans with `tumult manual plans create` | with their source |
| `org.yaml` units and assignments | org units, `OWNS` | Batch: edit the file | within 60 s |
| `org.yaml` functions | how often a DR test is due | Batch: edit the file | within 90 s |
| Kubernetes manifests | workloads, `RUNS_ON`, declared systems and entities | Batch: files in `KRONIKA_MANIFESTS_DIR` | within 30 s |
| Topology file | `DEPENDS_ON` | Batch: `tumult topology import`, tumultd stopped | when tumultd is back |
| Coverage gaps | gap nodes | Batch: `tumult chaosgraph coverage-gaps --refresh`, tumultd stopped | when tumultd is back |

Risks are worked out again on each build, from the other sources.

The daemon keeps a built map for 30 seconds. A write through the API (a
journal import, a manual record, a suppression) clears it, so the next
load shows the change. So does a changed `org.yaml` once the daemon has
read it. The page does not reload itself: reload it, or change the range.

### Inside the build

![C4 component view: readers for org.yaml, spans, runs, the risk scan and the graph tables feed the build, then owners, overlays, scope and budget, then the 30 second cache](../images/3.0/diagrams/c4-3c-star-map-build.svg)

The span and run readers take the range (7 days by default). The risk
scan takes the latest evidence of each system, also from before the range.
The build makes the nodes and edges, then gives each entity its owner:
`ict.entity.owner` on telemetry first, then `org.yaml`, then the owner of
its experiments. Last, it adds risks and gaps, keeps your environments and
folds what is over the budget into clusters.

## Update in batch

### Org units and owners

The file is `KRONIKA_ORG_FILE`, or `org.yaml` next to the lake file.

```yaml
nodes:
  - {name: platform, kind: domain}
  - {name: data-team, parent: platform}
assignments:
  - team: data-team
    targets: ["message-queue*"]   # experiment names
    entities: ["cif-0002"]        # ict.entity.id values
```

1. Edit the file.
2. Wait a minute. The daemon reads the file again every minute
   (`KRONIKA_REGISTER_RELOAD_INTERVAL`; `off` reads it at start only),
   and the next map shows the new units and owners. No restart.

A file with an error is refused as a whole, and the log says
`org file refused` with the reason. The units, owners and functions of
the last valid file stay in force. When there is none, as at start, the
units of the refused file are used if they are valid on their own, else
the tree is empty.

### Check a file and load it at once

Check a file before you put it in place. `tumult org check` reads it with
the two parsers of the daemon, the org tree and the function register. It
opens no lake, so it works next to a running daemon.

```text
$ tumult org check org.yaml
org.yaml is valid: 3 units, 2 assignments, 2 functions
```

A file with an error exits `1` with the reason, such as
`function 'cif-0042': org unit 'platform/x' is not in the hierarchy`.

To skip the wait, an admin sends the file to the daemon:

```bash
curl -X POST --data-binary @org.yaml \
  -H "Authorization: Bearer $TUMULT_DAEMON_TOKEN" \
  "$TUMULT_DAEMON_URL/api/org"
```

The daemon checks the file the same way. A valid file takes the place of
its org file, and the next map shows the new units and owners. The answer
has the counts. The functions reach the lake at the next reload.

| Answer | When | What changes |
|---|---|---|
| `200` | The file is valid and the org file can be written | The org file, at once |
| `400` | The file is not valid. The answer has the reason | Nothing |
| `403` | The caller is not an admin, or is an admin with environment scopes | Nothing |
| `409` | The org file is read-only, as in the demo, or is not there | Nothing |

### DR test intervals

The functions in the same file are read again every minute
(`KRONIKA_REGISTER_RELOAD_INTERVAL`), so they need no restart. A test plan
says how often the systems that `services` names need a DR test. A late
test is a risk on the map. The rest of a function is in
[DORA score](dora-score.md#declare-your-functions).

```yaml
functions:
  - id: cif-0002
    tier: critical
    services: ["message-queue*"]
    test_plan:
      - {kind: dr, interval_days: 90}
```

### Workloads

Put the manifests under `KRONIKA_MANIFESTS_DIR`. Each build reads every
`.yaml` and `.yml` file there: a Deployment, StatefulSet or DaemonSet is a
workload. The labels name its system, environment and entity:

```yaml
apiVersion: apps/v1
kind: StatefulSet
metadata:
  name: message-queue
  namespace: shop
  labels:
    resilience.target.system: message-queue
    resilience.target.environment: prod
    ict.entity.id: cif-0002
```

### Runs

With `TUMULT_DAEMON_URL` set, `tumult run` sends the journal to
`POST /api/import/journal`, and the map shows the run at once:

```sh
export TUMULT_DAEMON_URL=http://tumultd.internal:4318
export TUMULT_DAEMON_TOKEN=<operator-token>
tumult run message-queue-restart.toon
```

With tumultd stopped, two commands load older runs into the lake file:
`tumult import <dir>` reads a Parquet backup that `tumult store export`
wrote, and `tumultd import <file>` reads a journal as JSON or spans as CSV.
While tumultd runs, both stop at once with an error that says the lake is
in use.

### Manual records

A record counts once it is verified, after its last sign-off. Someone
other than the one who entered it signs it off:

```sh
tumult manual create --file restore-drill.toon
tumult manual submit <id>
tumult manual sign-off <id> --approve
```

`POST /api/manual/import` loads many drafts at once. Each one still needs
its sign-offs.

### Risk suppressions

Suppress a risk on the Resilience page, or with an Operator token:

```sh
curl -X POST -H "Authorization: Bearer $TOKEN" \
  -H 'Content-Type: application/json' \
  -d '{"reason": "accepted until the move", "expires_in_days": 30}' \
  http://tumultd.internal:4318/api/risks/<risk-id>/suppress
```

### Topology and coverage gaps

These two commands write the lake file themselves, not through tumultd.
A lake has one writer: while tumultd runs, both stop at once with an error
that says the lake is in use. Stop tumultd first, then start it again:

```sh
tumult topology import topology.toml
tumult chaosgraph coverage-gaps --refresh
```

Both write `TUMULT_LAKE_PATH`, or `~/.tumult/lake.duckdb`. Add `--store`
when tumultd keeps its lake somewhere else.

## Update in real time

Your services send spans over OTLP, straight or through a Collector. Set
the resource attributes once, at deploy time:

```sh
OTEL_SERVICE_NAME=message-queue
OTEL_RESOURCE_ATTRIBUTES="deployment.environment.name=prod,\
resilience.target.system=message-queue,\
resilience.target.component=broker,\
ict.entity.id=cif-0002,\
ict.entity.tier=critical,\
ict.entity.owner=data-team"
OTEL_EXPORTER_OTLP_ENDPOINT=http://tumultd.internal:4317
OTEL_EXPORTER_OTLP_HEADERS="authorization=Bearer <ingest-token>"
```

| Resource attribute | On the map |
|---|---|
| `service.name` | a service, `svc:<name>` |
| `resilience.target.system`, with `resilience.target.environment` or `deployment.environment.name` | a system, `sys:<env>/<system>` |
| `resilience.target.component` | a component of that system |
| `ict.entity.id`, `ict.entity.tier` | an entity, linked by `IMPLEMENTS` to the service, component and system |
| `ict.entity.owner` | the org unit that owns the entity, by path or name |
| `k8s.namespace.name`, `k8s.deployment.name` | the workload the service runs on |
| A span whose parent is in another service | `CALLS`, with the calls, errors and mean time |

The daemon answers an export only after it stored the spans. The map shows
them within 30 seconds, when the kept map runs out. A request with
`Cache-Control: no-cache` gets a map at most 2 seconds old. A service
that sent no span in the range is not on the map, unless a topology file
names it.

![The Star Map with the tooltip of a CALLS edge: 1204 calls, 3 errors, source observed](../images/3.0/screenshots/starmap-data-edge.png)

With [entity events](entity-events.md) on, each Kubernetes deployment they
report is a workload, `wl:<namespace>/deployment/<name>`. The services whose
spans name its `k8s.namespace.name` and `k8s.deployment.name` run on it.
Its `liveness` is `live`, `expired` (no report in three report intervals)
or `gone` (deleted). The map draws an expired or a gone workload dimmed,
and the drawer says which. With the flag off the map reads no entities,
also none stored before. Hosts are not on the map yet.

## Check what the map knows

In the page, hover an edge: its tooltip ends with its source. Click a
node that only a manifest or a topology file names: its drawer says "Known
from a declaration only; not seen in telemetry."

![The drawer of a system that only a manifest names](../images/3.0/screenshots/starmap-data-declared.png)

For a system, the drawer lists the rows behind it: runs, the gate verdict,
objective verdicts, manual records and risks. It reads them from
`GET /api/experiments`, `GET /api/gate/{target}`, `GET /api/posture`,
`GET /api/manual/experiments` and `GET /api/risks`.

![The drawer of a system, scrolled to its runs, gate verdict, objective verdicts, manual records and risks](../images/3.0/screenshots/starmap-data-drawer.png)

In the API, every edge of `GET /api/starmap` has a `source`. When two
sources give the same edge, the first one in this table wins:

| `source` | Learned from |
|---|---|
| `telemetry` | resource attributes on spans |
| `observed` | a parent and a child span in two services |
| `evidence` | runs and manual records |
| `declared` | `org.yaml`, manifests or a topology file |

```sh
curl -s -H "Authorization: Bearer $TOKEN" \
  "http://tumultd.internal:4318/api/starmap?focus=sys:prod/message-queue&depth=1" \
  | jq '.edges[] | {from, rel, to, source}'
```

A node has `declared: true` when only a declaration names it. The
`last_seen_ns` of a service or system is the time of its last span.

## Next

- [Star Map](star-map.md): read the map and its lenses.
- [Star Map mapping](../reference/star-map-mapping.md): each kind and
  relation next to OpenTelemetry, Backstage, Dynatrace and the DORA register.
- [Auto-instrumentation](otel-autoinstrumentation.md): set the attributes in your services.
- [DORA score](dora-score.md): the function register in `org.yaml`.

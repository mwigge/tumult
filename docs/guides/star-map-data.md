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

![C4 container view: your services and a Collector send spans and entity events to tumultd, the CLI and the write API send journals, records, org files and topology files, the CLI also writes a topology into the lake while the daemon is stopped, and the org file reload reads org.yaml every 60 s; tumultd writes the lake; GET /api/starmap reads the lake, the org tree and the manifests and serves the Star Map page](../images/3.0/diagrams/c4-2-star-map-data.svg)

| Source | Adds | Arrives | Shows |
|---|---|---|---|
| Spans of your services | services with their version, hosts and addresses, systems, components, entities, `IMPLEMENTS`, `CALLS`, tier, owner | Real time: OTLP on port 4317 or 4318 | within 30 s |
| Client spans of your services | external peers, `CALLS` to them, technology, address and port, database and instance | Real time: OTLP, with the other spans | within 30 s |
| Runs | `TESTED_BY`, `BROKE`, run counts, coverage | Real time: the spans of a run, or a run the daemon starts. Batch: a journal or a backup import | within 30 s, an import at once |
| Manual records | manual counts, coverage | Batch: `tumult manual`, after the last sign-off | at once |
| Risk suppressions | the faded, dotted ring | Batch: the Resilience page or the API | at once |
| DR tests and plans | a risk when a DR test is late | As runs and manual records; plans with `tumult manual plans create` | with their source |
| `org.yaml` units and assignments | org units, `OWNS` | Batch: edit the file, or send it with `POST /api/org` | within 60 s; at once with the API |
| `org.yaml` functions | entities with their tier, `IMPLEMENTS`, `OWNS`, how often a DR test is due | Batch: edit the file, or send it with `POST /api/org` | within 90 s |
| Entity events, when they are on | deployments as workloads, hosts with their addresses and operating system, `RUNS_ON`, liveness | Real time: OTLP logs from a Collector | within 30 s |
| Kubernetes manifests | workloads, `RUNS_ON`, declared systems and entities | Batch: files in `KRONIKA_MANIFESTS_DIR` | within 30 s |
| Topology file | `DEPENDS_ON` | Batch: `tumult topology import`, tumultd stopped, or `POST /api/topology` while it runs | when tumultd is back; at once with the API |
| Coverage gaps | gap nodes | Batch: `tumult chaosgraph coverage-gaps --refresh`, tumultd stopped | when tumultd is back |

Each build also works out these from the sources above, so they change
when their sources do:

| Worked out | From | Shows |
|---|---|---|
| Risks and gaps | every source above | the rings, and the risk lens |
| Concentration | the functions of the register, `IMPLEMENTS`, and `CALLS` to external peers | the `dora` block of an external peer |
| Possibly the same | the names, Kubernetes deployments and call neighbours of services and external peers | a list in the drawer, and `possibly_same` |

`tumult topology suggest` only suggests: it writes a file and changes
nothing on the map. See [Suggest a topology](#suggest-a-topology).

The daemon keeps a built map for 30 seconds. A write through the API (a
journal import, a manual record, a suppression) clears it, so the next
load shows the change. So does a changed `org.yaml` once the daemon has
read it. The page loads the map again every 30 seconds while you can see
it, and at once when you press **Refresh**. So a change shows on an open
page within a minute.

### Inside the build

![C4 component view: readers of spans and peers with their details, runs, the risk scan, the graph tables with the declared topology, the register and every entity of entity events feed the build; the org tree, read again every 60 s, gives the owner rules; then owners, overlays, scope, reach and pairs, focus and budget, and the 30 second cache](../images/3.0/diagrams/c4-3c-star-map-build.svg)

The readers of spans, client spans, runs and entity events take the range
(7 days by default). The risk scan takes the latest evidence of each
system, also from before the range. The build makes the nodes and edges,
then gives each entity its owner: `ict.entity.owner` on telemetry first,
then the `org.yaml` assignment, then the `org_unit` of the function in the
register, then the owner of its experiments. Then it adds risks and gaps
and keeps your environments. Last, it counts the critical or important
functions that reach each external peer, lists the nodes that are possibly
the same, and folds what is over the budget into clusters.

## Update in batch

### The org file

The file is `KRONIKA_ORG_FILE`, or `org.yaml` next to the lake file. The
map reads three parts of it:

| Part | On the map |
|---|---|
| `nodes` | org units |
| `assignments` | `OWNS`: the unit that owns an entity |
| `functions` | the register: see [Functions](#functions) |

```yaml
nodes:
  - {name: platform, kind: domain}
  - {name: data-team, parent: platform}
assignments:
  - team: data-team
    targets: ["message-queue*"]   # experiment names
    entities: ["cif-0002"]        # ict.entity.id values
```

To change it:

1. Check the new file with `tumult org check`.
2. Put it in place. The daemon reads the file again every minute
   (`KRONIKA_REGISTER_RELOAD_INTERVAL`; `off` reads it at start only),
   and the next map shows the new units and owners. No restart.
3. Or skip the wait: an admin sends the file with `POST /api/org`.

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
A warning goes to stderr, and the file is still valid. The
[DORA score](dora-score.md#fields-for-the-register-of-information) lists
the fields the register of information checks.

To skip the wait, an admin sends the file to the daemon:

```bash
curl -X POST --data-binary @org.yaml \
  -H "Authorization: Bearer $TUMULT_DAEMON_TOKEN" \
  "$TUMULT_DAEMON_URL/api/org"
```

The daemon checks the file the same way. A valid file takes the place of
its org file, and the next map shows the new units and owners. The answer
has the counts and the `warnings`. The functions reach the lake at the
next reload.

| Answer | When | What changes |
|---|---|---|
| `200` | The file is valid and the org file can be written | The org file, at once |
| `400` | The file is not valid. The answer has the reason | Nothing |
| `403` | The caller is not an admin, or is an admin with environment scopes | Nothing |
| `409` | The org file is read-only, as in the demo, or is not there | Nothing |

### Functions

The `functions` of the same file are the register of the
[DORA score](dora-score.md#declare-your-functions). Each active function
is an entity on the map with its tier, also when it sends no telemetry.
It shows as declared, and as a gap when nothing tests it.

A function belongs to a legal entity, and its `org_unit` must be one of
the `nodes`. So a file with functions also needs `legal_entities`, and
the units the functions name. This file passes `tumult org check` and
`POST /api/org`:

```yaml
legal_entities:
  - lei: 529900T8BM49AURSDO55
    name: Demo Firm
    profile: simplified
nodes:
  - {name: platform, kind: domain}
  - {name: data-team, parent: platform}
functions:
  - id: cif-0002
    tier: critical
    org_unit: platform/data-team
    services: ["message-queue*", queue-archive]
    test_plan:
      - {kind: dr, interval_days: 90}
```

| Key | On the map |
|---|---|
| `id`, `tier` | an entity, `ent:cif-0002`, with its tier |
| `services` | `IMPLEMENTS` from each service on the map that a pattern matches. A name with no `*` is a declared service when it sends no spans |
| `org_unit` | `OWNS`, after telemetry and the assignments |
| `test_plan` | how often the systems that `services` names need a DR test. A late test is a risk |
| `retired: true` | none: the function leaves the map and the score, and keeps its id in the register |

The daemon writes the functions to the lake at each reload, so a change
shows within 90 seconds.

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

An imported journal keeps the same things on both paths: the run, its
outcome, its activities and the target system and environment the journal
records. The map shows the run under that system. When the definition is
sent too and names another target, the journal wins, as it records what
ran. A journal written before 3.0.2 names no target. It imports as a run
with no system; send it with its definition to `POST /api/import/journal`
to place it on the map.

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

To load a topology while tumultd runs, an admin sends the file to the
daemon. It checks the file as the command does and replaces the whole
declared topology, and the next map shows it:

```bash
curl -X POST --data-binary @topology.toml \
  -H "Authorization: Bearer $TUMULT_DAEMON_TOKEN" \
  "$TUMULT_DAEMON_URL/api/topology"
```

The answer has the counts of `services` and `dependencies`. A file with
an error is `400` with the reason, and nothing changes. The caller needs
the Admin role and no environment scopes.

The demo of the web UI loads `demo/kronika/topology.toml` this way: each
system a demo experiment tests is a service there, with its dependencies.

### Suggest a topology

To start a topology file from what the spans show, ask for a suggestion.
It keeps the declared topology and adds each call between services that
it does not declare, with a comment that counts the calls:

```sh
tumult topology suggest --output suggested.toml   # asks the daemon at TUMULT_DAEMON_URL
```

Read the file, keep what is true, then import it as above. Until then the
map shows none of it. Calls to external peers are left out, since an
import would make each one a service. More in
[ChaosGraph and topology](chaosgraph.md#suggest-it-from-the-calls).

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
| `host.id` | the host the service runs on, when entity events report that host |
| A span whose parent is in another service | `CALLS`, with the calls, errors and mean time |

The daemon answers an export only after it stored the spans. The map shows
them within 30 seconds, when the kept map runs out. A request with
`Cache-Control: no-cache` gets a map at most 2 seconds old. A service
that sent no span in the range is not on the map, unless a topology file
or a function of the register names it.

![The Star Map with the tooltip of a CALLS edge: 1204 calls, 3 errors, source observed](../images/3.0/screenshots/starmap-data-edge.png)

### Calls to databases and other peers

A client span with no child span is a call to a peer that sends no spans
of its own: a database, a broker or a vendor API. Most instrumentation
libraries set these span attributes for you:

| Span attribute | On the map |
|---|---|
| The first of `server.service.name`, `service.peer.name`, `peer.service`, `db.namespace` and `server.address` | an external peer, `ext:<name>`, with a `CALLS` edge from the service, source `observed`. An address is in lower case, with no port |
| `db.system.name` | the technology of the peer, such as `postgresql`. Never its name, so two databases stay two nodes |

- The client spans of the runner (`tumult`, and `tumult-mcp` in the demo)
  name no peer: they are probes of what Tumult tests.
- A map with more than 5,000 pairs of caller and peer says `truncated`.
- The status of each key, and the keys Tumult does not read, are in
  [Star Map mapping](../reference/star-map-mapping.md#ext-peers).

### Deployments and hosts from entity events

With [entity events](entity-events.md) on, each Kubernetes deployment they
report is a workload, `wl:<namespace>/deployment/<name>`. The services whose
spans name its `k8s.namespace.name` and `k8s.deployment.name` run on it.
Its `liveness` is `live`, `expired` (no report in three report intervals)
or `gone` (deleted). The map draws an expired or a gone workload dimmed,
and the drawer says which.

Each host they report is a node of its own, `host:<host.id>`, on the ring
of workloads. Its name is its `host.name`, else its `host.id`. It has a
liveness too, drawn the same way. A service runs on a host when the
resource of its spans has the same `host.id`, as the `resourcedetection`
processor of the Collector writes it. Tumult never guesses this link from
a name. A host that no span names hangs from the unassigned unit, with no
edge. A map with more than 5,000 hosts says `truncated`.

Every other entity they report is a node too, whatever its type:

| Entity type | On the map |
|---|---|
| `k8s.node` | a host, named by its `k8s.node.name` |
| `host` with no `host.id` | a host, named by what identifies it |
| `k8s.statefulset`, `k8s.daemonset`, `k8s.replicaset`, `k8s.replicationcontroller`, `k8s.job`, `k8s.cronjob` | the workload `wl:<namespace>/<kind>/<name>`, joined to the manifest workload of that name or made new |
| `k8s.pod`, `container`, `k8s.namespace` and any other type | a node of its own on the ring of workloads, named by `<type>.name`, else by what identifies it |

A pod hangs from the workload that owns it: the one that
`k8s.workload.kind` and `k8s.workload.name` name, else its deployment,
stateful set, daemon set, cron job, job or replica set, the first of
them that is on the map. It runs on the
node its `k8s.node.name` names, when entity events report that node. A
container hangs from the pod with its `k8s.pod.uid`. An entity with no
owner on the map hangs from the unassigned unit. The drawer lists the
entity type, the namespace, the node of a pod, the phase and the image of
a container. A map with more than 5,000 such entities says `truncated`.
A cluster reports a pod for every replica: narrow the map with `env`, or
leave pods out of the Collector pipeline, when they are too many.

![The Star Map with a stateful set, its pod message-queue-0, the container broker of that pod and the node worker-1 the pod runs on](../images/3.0/screenshots/starmap-entities.png)

With the flag off the map reads no entities, also none stored before.

### What a host, a service and a peer say about themselves

The drawer of a host, a service or an external peer lists what telemetry
says it is. In the answer of the API these are the `details` of the node.
Nothing checks them: they are what the senders said. Each detail lists at
most ten values, and says when there were more.

A host, from the description of its entity:

| Detail | Read from |
|---|---|
| `host_id`, `host_name` | `host.id`, `host.name` |
| `ip`, `mac` | `host.ip`, `host.mac` |
| `arch`, `host_type` | `host.arch`, `host.type` |
| `os`, `os_version` | the first of `os.description`, `os.name` and `os.type`; `os.version` |
| `cloud`, `region`, `zone` | `cloud.provider`, `cloud.region`, `cloud.availability_zone` |

![The drawer of the host node-a: its host id, IP and MAC addresses, architecture, type, operating system, cloud, region and zone](../images/3.0/screenshots/starmap-details-host.png)

The `host_metrics` receiver of the Collector sends a host with no
description. The daemon fills it from the resource that gives the host
its `host.id`, so turn on what you want to see in `resourcedetection`.
See [Describe a host](entity-events.md#describe-a-host).

A service, from its spans:

| Detail | Read from |
|---|---|
| `version` | `service.version` |
| `host_name` | `host.name` on the resource |
| `ip` | `k8s.pod.ip` on the resource |
| `endpoint` | `server.address` and `server.port` of its server spans |

![The drawer of the service checkout: it runs on node-a and node-b, has two IP addresses and two versions, and was reached at checkout.shop.svc:8080](../images/3.0/screenshots/starmap-details-service.png)

An external peer, from the client spans that call it:

| Detail | Read from |
|---|---|
| `endpoint` | `server.address` and `server.port`, as `db-1:5432` |
| `network_peer` | `network.peer.address` and `network.peer.port` |
| `transport`, `protocol` | `network.transport`; `network.protocol.name` and `network.protocol.version` |
| `database` | the first of `db.namespace` and `db.name` |
| `db_instance` | the first of `db.instance.id`, `oracle.db.instance.name`, `db.mssql.instance_name`, `elasticsearch.node.name`, `db.elasticsearch.node.name`, `cassandra.coordinator.id` and `db.cassandra.coordinator.id` |

![The drawer of the external peer payments-db: address payments-db.internal:5432, network peer 10.0.3.17:5432, transport tcp, protocol postgresql/3.0, database payments and database instance pg-payments-eu-1](../images/3.0/screenshots/starmap-details-database.png)

The semantic conventions have no single attribute for the instance of a
database. To show an identifier of your own, such as the DBID of an Oracle
database, set `db.instance.id` on the client spans of the service that
calls it.

A detail never names a node or joins two: a peer keeps the name of
[Calls to databases and other peers](#calls-to-databases-and-other-peers),
and two addresses of one database stay one node with two values.

## Check what the map knows

In the page, hover an edge: its tooltip ends with its source. Click a
node that only a manifest, a topology file or the register names: its
drawer says "Known from a declaration only; not seen in telemetry."

![The drawer of a system that only a manifest names](../images/3.0/screenshots/starmap-data-declared.png)

For a system, the drawer lists the rows behind it: runs, the gate verdict,
objective verdicts, manual records and risks. It reads them from
`GET /api/experiments`, `GET /api/gate/{target}`, `GET /api/posture`,
`GET /api/manual/experiments` and `GET /api/risks`. The numbers of an
objective verdict have four digits that count, as on the run page.

![The drawer of a system, scrolled to its runs, gate verdict, objective verdicts, manual records and risks](../images/3.0/screenshots/starmap-data-drawer.png)

In the API, every edge of `GET /api/starmap` has a `source`. When two
sources give the same edge, the first one in this table wins:

| `source` | Learned from |
|---|---|
| `telemetry` | resource attributes on spans, and entity events |
| `observed` | a parent and a child span in two services, or a client span to an external peer |
| `evidence` | runs and manual records |
| `declared` | `org.yaml` (units, assignments and functions), manifests or a topology file |

There is no source for a suggestion: nothing suggested is on the map.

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

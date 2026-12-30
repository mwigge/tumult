---
title: Star Map from files
parent: Read the evidence
grand_parent: Guides
nav_order: 1.7
summary: "Put teams, functions, workloads and dependencies on the Star Map with org.yaml, manifests and a topology file"
---

# Star Map from files

Some parts of the [Star Map](star-map.md) come from files you keep. Each
edge they give has the source `declared`.

![C4 container view: org.yaml and the manifests on disk, the org file reload every 60 s, the write API for org and topology files, and the lake the Star Map reads](../images/3.0/diagrams/c4-2-star-map-data.svg)

| File | Adds | Load it | Shows |
|---|---|---|---|
| `org.yaml`: `nodes`, `assignments` | org units, `owns` | Edit it, or `POST /api/org` | within 60 s; at once with the API |
| `org.yaml`: `functions` | entities with their tier, `implements`, `owns`, how often a DR test is due | Edit it, or `POST /api/org` | within 90 s |
| Kubernetes manifests | workloads, `runs_on`, declared systems and entities | Files in `KRONIKA_MANIFESTS_DIR` | within 30 s |
| Topology file | `depends_on` | `POST /api/topology`, or `tumult topology import` with tumultd stopped | at once with the API |
| Coverage gaps | gap nodes | `tumult chaosgraph coverage-gaps --refresh`, tumultd stopped | when tumultd is back |

## The org file

The file is `KRONIKA_ORG_FILE`, or `org.yaml` next to the lake file.

| Part | On the map |
|---|---|
| `nodes` | org units, `org:<path>` |
| `assignments` | `owns`: the unit that owns an entity |
| `functions` | the register: see [Functions](#functions) |

```yaml
nodes:
  - {name: platform, kind: domain}
  - {name: data, kind: unit, parent: platform}
  - {name: data-team, kind: team, parent: data}
assignments:
  - team: data-team
    targets: ["message-queue*", "config corruption*"]   # experiment names
    entities: ["cif-0002", "cif-0004"]                   # ict.entity.id values
```

The owner of an entity is the first that names one: `ict.entity.owner` on
telemetry, the `assignments`, the `org_unit` of the function, the owner of
its experiments.

### Check a file and load it at once

`tumult org check` reads a file with the parsers of the daemon. It opens
no lake, so it works next to a running daemon.

```text
$ tumult org check demo/kronika/org.yaml
demo/kronika/org.yaml is valid: 9 units, 4 assignments, 6 functions
```

An error exits `1` with the reason, such as
`function 'cif-0042': org unit 'platform/x' is not in the hierarchy`. A
warning goes to stderr. The fields the register checks are in the
[DORA score](dora-register.md).

The daemon reads the file again every minute
(`KRONIKA_REGISTER_RELOAD_INTERVAL`; `off` reads it at start only). To skip
the wait, an admin sends it:

```bash
curl -X POST --data-binary @org.yaml \
  -H "Authorization: Bearer $TUMULT_DAEMON_TOKEN" \
  "$TUMULT_DAEMON_URL/api/org"
```

| Answer | When | What changes |
|---|---|---|
| `200` | The file is valid and the org file can be written | The org file, at once. The answer has the counts and the `warnings`. The functions reach the lake at the next reload |
| `400` | The file is not valid. The answer has the reason | Nothing |
| `403` | The caller is not an admin, or is an admin with environment scopes | Nothing |
| `409` | The org file is read-only, as in the demo, or is not there | Nothing |

A refused file changes nothing: the log says `org file refused`, and the
last valid file stays in force. With none, as at start, the units of the
refused file are used if they are valid alone, else the tree is empty.

![tumult org check demo/kronika/org.yaml and its one line of output](../images/3.1.2/screenshots/terminal-org-check.png)

### Functions

The `functions` are the register of the
[DORA score](dora-register.md#declare-your-functions). Each active function
is an entity on the map, also with no telemetry, and a gap when nothing
tests it. It needs its legal entity in `legal_entities`, and an `org_unit`
that is a path of the `nodes`.

![The Star Map with the function cif-0005 open: tier critical, no evidence, known from a declaration only](../images/3.0/screenshots/starmap-register.png)

This file passes `tumult org check` and `POST /api/org`:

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

| Key | Example | On the map |
|---|---|---|
| `id`, `tier` | `cif-0002`, `important` | the entity `ent:cif-0002` with its tier |
| `services` | `["message-queue*", "config-service*"]` | `implements` from each service that a pattern matches: a service of the spans or of the topology file. A name with no `*` is a declared service when it sends no spans |
| `org_unit` | `platform/data` | `owns`, after telemetry and the assignments |
| `test_plan` | `[{kind: dr, interval_days: 90}]` | how often the systems of `services` need a DR test. A late test is a risk |
| `retired: true` | | none: the function leaves the map and the score, and keeps its id in the register |

The demo function `cif-0002` (Messaging) gives these edges:

| Edge | Why |
|---|---|
| `org:platform/data/data-team\|owns\|ent:cif-0002` | The assignment of `data-team` names `cif-0002`. It wins over the `org_unit` `platform/data` |
| `svc:message-queue\|implements\|ent:cif-0002` | `message-queue*` matches a service of the demo topology |
| `svc:config-service\|implements\|ent:cif-0002` | `config-service*` matches a service of the demo topology |

`cif-0005` is in no assignment, so it shows under the unassigned unit.

## Workloads

Each build reads every `.yaml` and `.yml` file under
`KRONIKA_MANIFESTS_DIR`. A Deployment, StatefulSet or DaemonSet is a
workload, `wl:<namespace>/<kind>/<name>`. From
`demo/kronika/manifests/workloads.yaml`:

```yaml
apiVersion: apps/v1
kind: Deployment
metadata:
  name: api-worker
  namespace: demo
  labels:
    app: api-worker
    resilience.target.system: api-worker
    resilience.target.component: api
    resilience.target.environment: demo
    ict.entity.id: cif-0001
```

| Label | Gives |
|---|---|
| `resilience.target.system`, `resilience.target.environment` | the system `sys:demo/api-worker` |
| `resilience.target.component` | the component `cmp:demo/api-worker/api` |
| `app`, or `app.kubernetes.io/name` | `runs_on` from `svc:api-worker` to `wl:demo/deployment/api-worker`, when that service is on the map. Else `runs_on` comes from the component, else from the system |
| `ict.entity.id` | `ent:cif-0001`, which the system, the component and the service implement |

A service whose spans carry `k8s.namespace.name` and `k8s.deployment.name`
runs on the workload too, with the source `telemetry`.

![The drawer of a system that only a manifest names](../images/3.0/screenshots/starmap-data-declared.png)

## Topology and coverage gaps

A topology file gives the `depends_on` edges. From
`demo/kronika/topology.toml`:

```toml
[[service]]
name = "checkout"
depends_on = ["api-worker", "session-cache"]
tier = "service"
owner = "runtime-team"
```

While tumultd runs, an admin with no environment scopes sends it. It
replaces what its source declared, and answers with the `source` and the
counts of `services` and `dependencies`. An error is `400`, or `413` for a
file over 2 MiB, and changes nothing.

```bash
curl -X POST --data-binary @topology.toml \
  -H "Authorization: Bearer $TUMULT_DAEMON_TOKEN" \
  "$TUMULT_DAEMON_URL/api/topology?source=team-shop"
```

Without `?source=` the source is `file`. Two teams can keep a file each:

| Ask | Answer |
|---|---|
| `GET /api/topology/sources` | Each source with its time, and who declares each service and dependency |
| `DELETE /api/topology/sources/team-shop` | What that source declared is gone. A service that another source declares stays |

The drawer of a service, and the tooltip of a `depends_on` edge, name each
source that declares it and when. Two sources can name another owner or tier
for one service. The drawer then lists both, with the flag `sources_differ`.
Which one counts: [Who declared what](chaosgraph.md#who-declared-what).

These two commands write the lake themselves, so stop tumultd first: a
lake has [one writer](../operate/lake.md#one-writer-per-lake).

```sh
tumult topology import topology.toml
tumult chaosgraph coverage-gaps --refresh
```

Add `--store` when the lake is not at `TUMULT_LAKE_PATH`. The keys of a
topology file are on
[ChaosGraph and topology](chaosgraph.md#declare-your-topology).

### Suggest a topology

A suggestion keeps what the source `file` declares and adds each call
between services that the spans show and no source declares, with a count. Calls to external peers are left
out.

```sh
tumult topology suggest --output suggested.toml   # asks the daemon at TUMULT_DAEMON_URL
```

Keep what is true, then import it. Nothing suggested is on the map until
then. More in
[ChaosGraph and topology](chaosgraph.md#suggest-it-from-the-calls).

## Next

- [Star Map from runs and records](star-map-evidence.md): the evidence on
  the map.
- [Star Map from telemetry](star-map-telemetry.md): services, peers,
  workloads and hosts from spans and entity events.
- [DORA score](dora-score.md): the function register in `org.yaml`.

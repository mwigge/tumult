---
title: Star Map data
parent: Read the evidence
grand_parent: Guides
nav_order: 1.5
summary: "Where the Star Map gets its data, what a node and an edge hold, and how to update it"
---

# Star Map data

The [Star Map](star-map.md) keeps nothing of its own. Each request builds
it from the lake, `org.yaml` and your Kubernetes manifests.

## The data model

![The Star Map: twelve node kinds, from org unit to run, and the relations owns, implements, calls, runs_on, measures, tested_by and covers between them](../images/3.0/diagrams/erd-star-map.svg)

A node id is `kind:segment`, such as `sys:demo/shop`; an edge id is
`from|rel|to`. Ids stay the same from one answer to the next. Each kind
next to other vocabularies is in
[Star Map mapping](../reference/star-map-mapping.md).

## Where each part comes from

![C4 container view: your services and a Collector send spans and entity events to tumultd, the CLI and the write API send journals, records, org files and topology files, the CLI also writes a topology into the lake while the daemon is stopped, and the org file reload reads org.yaml every 60 s; tumultd writes the lake; GET /api/starmap reads the lake, the org tree and the manifests and serves the Star Map page](../images/3.0/diagrams/c4-2-star-map-data.svg)

| Source | Adds | How to update it |
|---|---|---|
| Spans and client spans of your services | services, systems, components, entities, external peers, `implements`, `calls`, tier, owner | [Star Map from telemetry](star-map-telemetry.md) |
| Entity events, when they are on | workloads, hosts, pods and other entities with their liveness, `runs_on` | [Star Map from telemetry](star-map-telemetry.md#deployments-and-hosts-from-entity-events) |
| `org.yaml`, manifests, a topology file | org units, functions, workloads, `owns`, `depends_on` | [Star Map from files](star-map-files.md) |
| Runs, manual records, risk suppressions | `tested_by`, `broke`, evidence counts, risks | [Star Map from runs and records](star-map-evidence.md) |
| The SLOs of the lake | `slo` nodes and `measures` | [SLIs and SLOs](slis-and-slos.md) |

Each build also works out:

| Worked out | From | Shows |
|---|---|---|
| Risks and gaps | every source above | the rings, and the risk lens |
| Concentration | the functions of the register, `implements`, and `calls` to external peers | the `dora` block of an external peer |
| Possibly the same | the names, Kubernetes deployments and call neighbours of services and external peers | a list in the drawer, and `possibly_same` |

A suggestion, such as `tumult topology suggest`, changes nothing on the map.

## What a node holds

Every node has every field. A field that does not apply is `null`, `0` or
empty.

| Field | Type | What it means | Example |
|---|---|---|---|
| `id` | text | The node id | `sys:demo/shop` |
| `kind` | text | One of the kinds of the diagram, or `cluster` | `system` |
| `label` | text | The name to show | `shop` |
| `parent` | text | The node above it on the layout | `ent:cif-0042` |
| `env` | text | Its environment | `demo` |
| `tier` | text | The tier of an entity | `critical` |
| `gap` | text | `missing`: no evidence; `stale`: none of it is fresh | `missing` |
| `evidence` | object | `runs`, `failed`, `manual`, `last_run_ns`, and `by_discipline` | `{"runs": 2, "failed": 1}` |
| `risks` | object | `open`, `suppressed`, `worst`, the suppression and `recommended` | `{"open": 1}` |
| `rollup` | object | Of an entity or an org unit: the systems below, the untested ones, failed runs, risks, gaps | `{"systems": 1, "untested_systems": 1}` |
| `declared` | bool | Known only from a declaration: a manifest, the topology or the register | `false` |
| `declared_by` | list | Of a service in the declared topology: each source, what it says and when it was imported. `imported_at_ns` is `null` for an import before 3.1.3 | `[{"source": "file", "owner": "team-shop", "tier": null, "imported_at_ns": 1798383845000000000}]` |
| `last_seen_ns` | int | The last span of a service or a system | |
| `liveness` | text | Of a workload or a host that entity events report: `live`, `expired`, `gone` | `live` |
| `technology` | text | What an external peer is | `postgresql` |
| `details` | list | What telemetry says a host, a service or a peer is | see [details](star-map-telemetry.md#what-a-host-a-service-and-a-peer-say-about-themselves) |
| `slo`, `slo_count` | object, int | How an SLO node stands; the SLOs of a service | |
| `dora` | object | Of an external peer: the critical or important functions that reach it | `{"critical_functions": 1}` |
| `flags` | list | `malformed_id`, `multiple_owners`, `owner_conflict`, `sources_differ` | `["malformed_id"]` |
| `conflict` | bool | Two entity ids were reported for this service | `false` |

## What an edge holds

| Field | Type | What it means | Example |
|---|---|---|---|
| `id` | text | `from\|rel\|to` | `svc:checkout\|calls\|svc:ledger` |
| `from`, `to` | text | Node ids | `svc:checkout`, `svc:ledger` |
| `rel` | text | `owns`, `implements`, `calls`, `runs_on`, `depends_on`, `tested_by`, `broke`, `covers`, `measures` | `calls` |
| `source` | text | Where it was learned, see below | `observed` |
| `declared_by` | list | Of `depends_on` only: each source that declares it, and when | `[{"source": "file", "imported_at_ns": 1798383845000000000}]` |
| `weight`, `errors`, `avg_duration_ns` | numbers | Of `calls` only: the calls, the errors and the mean time | `1`, `0` |

When two sources give the same edge, the first one in this table wins:

| `source` | Learned from |
|---|---|
| `telemetry` | resource attributes on spans, and entity events |
| `observed` | a parent and a child span in two services, or a client span to an external peer |
| `evidence` | runs and manual records |
| `declared` | `org.yaml` (units, assignments and functions), manifests or a topology file |

In the page, the tooltip of an edge ends with its source, and for a
`depends_on` edge with who declared it. The drawer of a
node only a declaration names says "Known from a declaration only; not
seen in telemetry."

## Ask the API

```sh
curl -s -H "Authorization: Bearer $TOKEN" \
  "$TUMULT_DAEMON_URL/api/starmap?focus=svc:checkout&depth=1" \
  | jq '.edges[] | {from, rel, to, source}'
```

| Parameter | Default | Meaning |
|---|---|---|
| `range` | `7d` | How far back spans and runs count |
| `env` | all you may see | One environment |
| `focus`, `depth` | none, `2` | Only the nodes within `depth` steps of `focus`. `depth` is at most 4 |
| `kinds` | all | Only these kinds, such as `system,service` |
| `budget` | 1500 | The most nodes before the rest fold into clusters. At most 5000 |
| `include` | none | `runs`: each run in the range as a node |

![The curl call above on the demo with focus svc:checkout and the edges jq prints](../images/3.1.2/screenshots/terminal-starmap-edges.png)

## How fresh it is

| What | When |
|---|---|
| The daemon keeps a built map | 30 seconds |
| A write through the API, or a changed `org.yaml` once read | clears it at once |
| An open page loads the map again | every 30 seconds, or on **Refresh** |

## Inside the build

![C4 component view: readers of spans and peers with their details, runs, the risk scan, the graph tables with the declared topology, the register and every entity of entity events feed the build; the org tree, read again every 60 s, gives the owner rules; then owners, overlays, scope, reach and pairs, focus and budget, and the 30 second cache](../images/3.0/diagrams/c4-3c-star-map-build.svg)

The readers take the range. The risk scan takes the latest evidence of
each system, also from before the range.

## Next

- [Star Map](star-map.md): read the map and its lenses.
- [Star Map mapping](../reference/star-map-mapping.md): each kind and
  relation next to OpenTelemetry, Backstage, Dynatrace and the DORA register.
- [DORA score](dora-score.md): the function register in `org.yaml`.

---
title: Star Map
parent: Read the evidence
grand_parent: Guides
nav_order: 1
summary: "One graph from organisation to workload"
---

# Star Map

The Star Map shows everything Tumult knows as one graph: your
organisation in the middle, then ICT entities, systems, components,
services, external peers and workloads, with experiments around them. A
ring on each node tells you if it has evidence, risks or good telemetry.

![The Star Map with the risk lens on](../images/3.0/screenshots/starmap-risk.png)

## New in 3.1.0

The map now shows what each thing is, and more things.

- **Details.** A host, a service and a database list what telemetry said
  about them: addresses, ports, versions, the database and its instance.
  Click a node: the drawer lists them.
- **Every entity.** With [entity events](entity-events.md) on, the map
  shows every entity they report: nodes, workloads, pods, containers and
  namespaces, each with its liveness.
- **A topology while the daemon runs.** An admin sends a topology file to
  `POST /api/topology`, and the next map shows its services and what they
  depend on. See [Topology and coverage gaps](star-map-files.md#topology-and-coverage-gaps).

![The drawer of the service checkout: it runs on node-a and node-b, has two IP addresses and two versions, and was reached at checkout.shop.svc:8080](../images/3.0/screenshots/starmap-details-service.png)

## Where the map comes from

Nothing is stored for the map. Each request builds it from the lake, the
org file and your Kubernetes manifests.

![How the Star Map is built: the page asks GET /api/starmap, and a 30 second cache answers a hit; on a miss the build reads the org file, the manifests and the lake, which POST /api/topology also writes, makes the nodes, the links and the details, attaches the risks of the risk scan, and replies with an ETag](../images/3.0/diagrams/flow-star-map.svg)

| Node | Comes from |
|---|---|
| Organisation unit | `nodes` in `org.yaml` |
| ICT entity | `ict.entity.id` on telemetry or on a workload label, and each active function of the register in `org.yaml` |
| System, component | `resilience.target.system` and `resilience.target.component` on telemetry, runs and manual records |
| Service | `service.name` on spans in the time range, and each name with no `*` in the `services` of a register function |
| External peer | a database, a broker or a vendor API that a service calls in a client span, and that sends no spans of its own |
| Workload | the manifests in `KRONIKA_MANIFESTS_DIR`, and the Kubernetes deployments, stateful sets, pods, containers and every other entity that [entity events](entity-events.md) report, when they are on |
| Host | the hosts and the Kubernetes nodes that [entity events](entity-events.md) report, when they are on. A service runs on a host when its spans carry that `host.id` |
| Experiment | registered definitions and the experiments that ran |

![A host selected on the Star Map: the drawer lists its addresses, its operating system and its cloud](../images/3.0/screenshots/starmap-host.png)

A host, a service and an external peer say what they are in the drawer:
addresses, ports, versions and identifiers. Read
[What a host, a service and a peer say about themselves](star-map-telemetry.md#what-a-host-a-service-and-a-peer-say-about-themselves).

A workload joins the map without telemetry when its manifest has the
naming labels (`resilience.target.system`, `resilience.target.component`,
`resilience.target.environment`, `ict.entity.id`). Without them it is
matched to a system by its name or its `app` label.

How each source gets there, how fast the map shows it, and how to update
it in batch or in real time: [Star Map data](star-map-data.md).

> **A suggestion is never evidence.** The map draws only what telemetry,
> runs, manual records and your own files say. Two things only suggest:
> the [possibly the same](#possibly-the-same) list, and the file that
> `tumult topology suggest` writes. They change no node, edge, gap or
> score. A person reads them and decides. Why Tumult works this way:
> [Ideas from auto-ontology](../concepts/auto-ontology.md).

## Who owns an entity

Tumult places an entity under the first owner it finds:

1. `ict.entity.owner` on its telemetry or workload, when it names a unit
   in `org.yaml`.
2. An `entities` pattern in an `org.yaml` assignment.
3. The `org_unit` of the function in the register.
4. The `targets` pattern that matches the experiments run against it.
5. Otherwise the `(unassigned)` unit.

```yaml
assignments:
  - team: data-team
    targets: ["message-queue*"]
    entities: ["cif-0002", "cif-01*"]
```

Patterns ignore case, and the first assignment that matches wins. An
entity gets a flag when its owner is unclear: `multiple_owners`,
`owner_conflict` (telemetry and `org.yaml` disagree, or either names a
unit outside the register's `org_unit`) or `malformed_id`.

## Read the map

Each node is a circle in the colour of its kind. Each arrow is a relation
with its own colour and dash: `OWNS`, `IMPLEMENTS`, `RUNS_ON`,
`TESTED_BY`, `BROKE` (thick and red), `CALLS`, `DEPENDS_ON`, `COVERS`,
`MEASURES` and a thin grey `PART_OF`. Click a chip under the map to hide a
kind or a relation.

Pick a lens at the top. A lens changes the ring and the mark, never the
colour:

| Lens | Ring and mark |
|---|---|
| Evidence (default) | Green ring and a check: every run in the range passed. Red ring and a cross: a run failed. Dashed and hollow: no evidence. Amber dash: the evidence is stale. |
| Risk | Amber ring: an open finding, or an external peer that two or more critical or important functions reach. Thick red ring: a high or critical finding. Faded with a dotted ring: all findings are suppressed. |
| Conformance | The telemetry level of a service: `spine`, `target` or `none`. |

An aborted or interrupted run proves nothing, so it does not count.

A system with no evidence, or only stale evidence, is a gap. An entity or
unit shows what sits below it, for example "5 of 6 systems untested".

Click a node to open its [drawer](#the-drawer). Double-click, or press
**Focus here**, to see only its neighbours.

![The Star Map focused on one system, with its evidence open](../images/3.0/screenshots/starmap-focus.png)

The range, environment, lens and focus are in the URL, so you can share a
view as a link. The list next to the map opens the same panel from the
keyboard. The old `/topology` page now opens the Star Map.

## Keep the map up to date

The map reloads every 30 seconds while the page is open and in view. It
stops while the tab is hidden. When you come back after 30 seconds or
more, it reloads at once. Press **Refresh** to reload it at any time. The
time next to the button says when the map on the screen was loaded.

- A node stays where it was. Only a new node gets a new place, next to
  the nodes it links to. A node that is gone leaves the map.
- The node you selected stays selected, and its drawer stays open, while
  the node is on the map.
- When a reload fails, the page keeps the last map and says "reload
  failed" next to the time.

## The drawer

The drawer of a node shows its kind, environment, tier, evidence and
risks. An SLO has no runs or risks of its own, so its drawer shows how it
stands instead. Some rows show only on some nodes:

| Row | On | Says |
|---|---|---|
| technology | an external peer | what it is, such as `postgresql` |
| critical functions | an external peer | how many critical or important functions reach it, and which |
| host id, host name, IP address, MAC address, architecture, machine type, operating system, OS version, cloud, region, zone | a host | what the description of its entity says. See [what a host says about itself](star-map-telemetry.md#what-a-host-a-service-and-a-peer-say-about-themselves) |
| version, runs on, IP address, reached at | a service | its `service.version`, the `host.name` and `k8s.pod.ip` on the resource of its spans, and the address and port of its server spans |
| address, network peer, transport, protocol, database, database instance | an external peer | where its callers reached it, and the database and instance they name |
| liveness | a workload or a host that entity events report | `live`, `expired` (no report in three report intervals) or `gone` (deleted). The map draws an expired or a gone node dimmed, with a dashed ring |
| Possibly the same | a service or an external peer in a pair | the other node, and why |
| status, objective, attainment, error budget | an SLO | how the SLO stands over its window, as on its [page](slis-and-slos.md#follow-an-slo). Its numbers come from the telemetry of its service |
| Known from a declaration only | a node that only a file names | it was not seen in telemetry. An SLO never says this: it is saved in Krönika |

For a system, the drawer also lists its runs, the gate verdict, objective
verdicts, manual records and findings.

## External peers

A database, a broker or a vendor API that your services call, but that
sends no spans of its own, is an external peer: `ext:<name>`. It sits on
the ring of workloads, under the service that calls it most.
[Star Map data](star-map-telemetry.md#calls-to-databases-and-other-peers) says
which span keys name it.

![An external peer selected: its drawer shows the technology postgresql and two critical functions that reach it](../images/3.0/screenshots/starmap-ext-peer.png)

- A peer is a gap until a system of the same name has evidence. The risk
  scan lists it too: "payments-db is called by 2 service(s) but never
  tested". A run against a system of that name clears both.
- A peer counts the critical or important functions of the register that
  reach it. A function reaches a peer when one of its services calls the
  peer, directly or through other services, in at most four calls. The
  count is in the `dora` block of the node, and the risk lens rings a peer
  that two or more functions reach.
- A scoped user counts only the services and calls in their environments.

The count supports a concentration review. It is not a count of ICT
third-party providers: a provider is a company you have a contract with.
See [an ext node is not a provider](../reference/star-map-mapping.md#an-ext-node-is-not-a-provider).

## Possibly the same

Two nodes may be one thing under two names. The drawer of such a node
lists the other node and why, under **Possibly the same**. The API lists
the pairs in `possibly_same`.

![The drawer of checkout: checkout-svc is possibly the same, since both report one Kubernetes deployment and their names match](../images/3.0/screenshots/starmap-possibly-same.png)

A pair needs one of these reasons:

| Reason | Example |
|---|---|
| Two services report the same Kubernetes namespace and deployment | `checkout` and `checkout-svc`, both on `shop/checkout` |
| Two services, or two external peers, have the same name | `checkout` and `Checkout_Service` |
| A service and an external peer have the same name | `svc:payments-db` and `ext:payments-db` |

- Names match when they are the same in lower case once the separators
  (`-`, `_`, `.` and a space) are left out and at most one of the
  suffixes `-svc`, `-service`, `-api`, `-app` and `-server` is cut off.
  So `api` and `api-gw` do not match.
- Shared call neighbours support a pair, but never make one alone: at
  least two shared, and four in five of all the call neighbours of the
  two.
- A scoped user sees only pairs of nodes in their environments.
- The list holds at most 100 pairs, the most reasons first, and says
  `truncated` when there are more.

A pair is a suggestion, never evidence. It changes no node, edge, gap or
score, and nothing is merged. A person decides.

## The API

`GET /api/starmap` needs the Viewer role.

| Parameter | Values | Default |
|---|---|---|
| `range` | `15m`, `1h`, `6h`, `24h`, `7d`, `14d`, `30d`; the page offers `24h` and longer | `7d` |
| `env` | one environment; `403` outside your scopes | your scopes |
| `focus` | a node id, such as `sys:demo/message-queue` | none |
| `depth` | `1` to `4`, with `focus` | `2` |
| `kinds` | node kinds to keep, comma-separated | all |
| `budget` | `1` to `5000` nodes; deeper rings fold into `cluster:` nodes | `1500` |
| `include` | `runs` adds one node per run | none |

The answer has `nodes`, `edges`, `clusters`, `counts` and
`possibly_same`. Node ids look like `org:platform/data`, `ent:cif-0002`,
`sys:demo/message-queue`, `cmp:demo/api/checkout`, `svc:checkout`,
`ext:payments-db`, `wl:default/deployment/api` and `host:4c4c4544004d`:
`sys:` and `cmp:` start with the environment. A node has `technology` and `dora` when it is an
external peer, and `liveness` when entity events report it; else they are
`null`. A host, a service and an external peer have `details`: a list of
`{key, values, more}` with what telemetry says they are, such as
`{"key": "ip", "values": ["10.0.0.4"], "more": false}`. Each lists at
most ten values, sorted, and `more` says that there were more. On every
other node the list is empty.

The daemon keeps each map for 30 seconds and sends an `ETag`. A write
that changes the map (a suppressed risk, a manual record, an imported
journal, a stored verdict) shows at once. New telemetry shows within 30
seconds. When a graph table is too large to read whole, the answer says
`truncated: true` and the page says the map is incomplete.

## Next

- [Star Map data](star-map-data.md): where the data comes from, and how to update it.
- [Ideas from auto-ontology](../concepts/auto-ontology.md): why the map
  grows by rules, and a suggestion is never evidence.
- [DORA score](dora-score.md): the score for the same organisation.
- [Krönika pages](../reference/kronika-pages.md): every page of the web UI.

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
services and workloads, with experiments around them. A ring on each node
tells you if it has evidence, risks or good telemetry.

![The Star Map with the risk lens on](../images/3.0/screenshots/starmap-risk.png)

## Where the map comes from

Nothing is stored for the map. Each request builds it from the lake, the
org file and your Kubernetes manifests.

![How the Star Map is built](../images/3.0/diagrams/flow-star-map.svg)

| Node | Comes from |
|---|---|
| Organisation unit | `nodes` in `org.yaml` |
| ICT entity | `ict.entity.id` on telemetry or on a workload label, and each active function of the register in `org.yaml` |
| System, component | `resilience.target.system` and `resilience.target.component` on telemetry, runs and manual records |
| Service | `service.name` on spans in the time range, and each name with no `*` in the `services` of a register function |
| Workload | the manifests in `KRONIKA_MANIFESTS_DIR` |
| Experiment | registered definitions and the experiments that ran |

A workload joins the map without telemetry when its manifest has the
naming labels (`resilience.target.system`, `resilience.target.component`,
`resilience.target.environment`, `ict.entity.id`). Without them it is
matched to a system by its name or its `app` label.

How each source gets there, how fast the map shows it, and how to update
it in batch or in real time: [Star Map data](star-map-data.md).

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
| Risk | Amber ring: an open finding, or a shared dependency (see below). Thick red ring: a high or critical finding. Faded with a dotted ring: all findings are suppressed. |
| Conformance | The telemetry level of a service: `spine`, `target` or `none`. |

An aborted or interrupted run proves nothing, so it does not count.

A system with no evidence, or only stale evidence, is a gap. An entity or
unit shows what sits below it, for example "5 of 6 systems untested".

An external peer, such as a database, counts the critical or important
functions of the register that reach it. A function reaches a peer when
one of its services calls the peer, directly or through other services,
in at most four calls. A scoped user counts only the services and calls
in their environments. The count is in the `dora` block of the node, and
the risk lens rings a peer that two or more functions reach. It supports
a concentration review. It is not a count of ICT third-party providers: a
provider is a company you have a contract with.

Two nodes may be one thing under two names. The drawer of such a node
lists the other node and why, under **Possibly the same**, and the API
lists the pairs in `possibly_same`. A pair needs one of these reasons:
two services report the same Kubernetes namespace and deployment, two
services or two external peers have the same name, or a service and an
external peer have the same name. Names match when they are the same in
lower case once the separators (`-`, `_`, `.` and a space) are left
out and at most one of the suffixes `-svc`, `-service`, `-api`, `-app`
and `-server` is cut off. So `checkout` and `Checkout_Service` match,
and `api` and `api-gw` do not. When the two also share at least two
call neighbours, and four in five of the call neighbours of either, that
supports the pair; alone it makes none. A pair is a suggestion, never
evidence. It changes no node, edge, gap or score, nothing is merged, and
a person decides. A scoped user sees only pairs of nodes in their
environments. The list holds at most 100 pairs, the most reasons first,
and says `truncated` when there are more.

Click a node to open its evidence: runs, verdicts, manual records and
findings. Double-click, or press **Focus here**, to see only its
neighbours.

![The Star Map focused on one system, with its evidence open](../images/3.0/screenshots/starmap-focus.png)

The range, environment, lens and focus are in the URL, so you can share a
view as a link. The list next to the map opens the same panel from the
keyboard. The old `/topology` page now opens the Star Map.

## The API

`GET /api/starmap` needs the Viewer role.

| Parameter | Values | Default |
|---|---|---|
| `range` | `24h`, `7d`, `14d`, `30d` | `7d` |
| `env` | one environment; `403` outside your scopes | your scopes |
| `focus` | a node id, such as `sys:demo/message-queue` | none |
| `depth` | `1` to `4`, with `focus` | `2` |
| `kinds` | node kinds to keep, comma-separated | all |
| `budget` | `1` to `5000` nodes; deeper rings fold into `cluster:` nodes | `1500` |
| `include` | `runs` adds one node per run | none |

The answer has `nodes`, `edges`, `clusters`, `counts` and
`possibly_same`. Node ids look like `org:platform/data`, `ent:cif-0002`,
`sys:demo/message-queue`, `cmp:demo/api/checkout`, `svc:checkout` and
`wl:default/deployment/api`: `sys:` and `cmp:` start with the
environment.

The daemon keeps each map for 30 seconds and sends an `ETag`. A write
that changes the map (a suppressed risk, a manual record, an imported
journal, a stored verdict) shows at once. New telemetry shows within 30
seconds. When a graph table is too large to read whole, the answer says
`truncated: true` and the page says the map is incomplete.

## Next

- [Star Map data](star-map-data.md): where the data comes from, and how to update it.
- [DORA score](dora-score.md): the score for the same organisation.
- [Krönika pages](../reference/kronika-pages.md): every page of the web UI.

---
title: Star Map
parent: Read the evidence
grand_parent: Guides
nav_order: 1
summary: "One graph from organisation to workload"
---

# Star Map

The Star Map shows everything Tumult knows as one graph: your organisation
in the middle, then ICT entities, systems, components, services, external
peers and workloads, with experiments around them. A ring on each node
tells you if it has evidence, risks or good telemetry.

![The Star Map with the risk lens on](../images/3.0/screenshots/starmap-risk.png)

## The data model

A node is one thing of a kind. An edge is one relation between two nodes.
Nothing is stored for the map: each request builds it from the lake, the
org file and your Kubernetes manifests.

![The Star Map: node kinds and how they link](../images/3.0/diagrams/erd-star-map.svg)

| Node kind | Id | Comes from |
|---|---|---|
| `org` | `org:platform/data` | `nodes` in `org.yaml` |
| `entity` | `ent:cif-0002` | `ict.entity.id` on telemetry or on a workload label, and each active function of the register in `org.yaml` |
| `system`, `component` | `sys:demo/message-queue`, `cmp:demo/api/checkout` | `resilience.target.system` and `resilience.target.component` on telemetry, runs and manual records. The id starts with the environment |
| `service` | `svc:checkout` | `service.name` on spans in the range, and each name with no `*` in the `services` of a register function |
| `ext` | `ext:payments-db` | A database, a broker or a vendor API that a service calls in a client span, and that sends no spans of its own |
| `workload` | `wl:default/deployment/api` | The manifests in `KRONIKA_MANIFESTS_DIR`, and the entities that [entity events](entity-events.md) report, when they are on |
| `host` | `host:4c4c4544004d` | The hosts and Kubernetes nodes that entity events report. A service runs on a host when its spans carry that `host.id` |
| `def`, `run` | `def:<registry id>`, `run:<id>` | Registered definitions and the experiments that ran; a `run` node only with `include=runs` |
| `slo` | `slo:<id>` | A draft or active SLO saved in Krönika |

The main fields of a node in the answer of `GET /api/starmap`:

| Field | Type | What it means | Example |
|---|---|---|---|
| `id`, `kind`, `label` | text | Who the node is | `ext:payments-db`, `ext`, `payments-db` |
| `env` | text or `null` | Its environment | `demo` |
| `parent` | node id or `null` | The node it hangs under in the layout | `svc:ledger` |
| `tier` | text or `null` | The tier of an entity | `critical` |
| `evidence` | object | `runs`, `failed`, `manual`, `last_run_ns`, and each discipline as `covered`, `stale` or `missing` | `{"runs": 3, "failed": 1, ...}` |
| `gap` | `stale`, `missing` or `null` | No fresh evidence, or none at all | `missing` |
| `risks` | object | `open`, `suppressed`, `worst`, and who suppressed a risk until when | `{"open": 1, "worst": "high", ...}` |
| `conformance` | text or `null` | The telemetry level of a service | `spine` |
| `technology` | text or `null` | What an external peer is | `postgresql` |
| `dora` | object or `null` | On an external peer: `critical_functions` and up to ten `functions` that reach it | `{"critical_functions": 2, ...}` |
| `slo` | object or `null` | On an SLO: how it stands, with `attainment` and `budget_left` | |
| `liveness` | text or `null` | `live`, `expired` or `gone`, when entity events report the node | `live` |
| `details` | list | On a host, a service or an external peer: what telemetry says it is and who told it, as `{key, source, values, more}` | `{"key": "ip", "source": "own_spans", "values": ["10.1.2.3"], "more": false}` |
| `declared` | true or false | Known only from a manifest or a topology file | `false` |
| `declared_by` | list | On a service of the declared topology: each source with its `owner`, `tier` and `imported_at_ns` | `[{"source": "file", "owner": "team-shop", ...}]` |
| `flags` | list | Warnings about the node, such as `owner_conflict` | `[]` |

An edge has `id`, `from`, `to`, `rel` and `source`, and on a call also
`weight` (calls), `errors` and `avg_duration_ns`. A `depends_on` edge has
`declared_by`, the sources that declare it. A `calls` edge has `seen_by`, the
[connected tools](../operate/connect-your-tools.md) that saw it:

| `rel` | Links | `source` |
|---|---|---|
| `owns` | An org unit to an entity | `telemetry` when `ict.entity.owner` names the unit, else `declared` |
| `implements` | A service or a component to an entity, an entity to a system | `telemetry`, or `declared` for a service of a register function |
| `runs_on` | A service to a workload or a host | `telemetry` |
| `calls` | A service to a service or an external peer | `observed` (parent and child spans), else `reported` (only a connected tool saw it) |
| `depends_on` | A service to what a topology file says it needs | `declared` |
| `tested_by` | A system to a definition or a run, a run to its definition | `evidence` |
| `broke` | A definition or a run that failed, to its system | `evidence` |
| `covers` | A definition or a manual record to an article of a regulation | `evidence` when it holds evidence, else `declared` |
| `measures` | An SLO to its service | `declared` |

The page also draws a thin grey `part_of` arrow from a node to its
`parent`. It is not an edge of the API.

![The drawer of a service on the Star Map: which tool saw it, when, and what it measured](../images/3.1.4/screenshots/starmap-seen-by.png)

### A worked example: two services call a database

The API tests send these client spans, with `peer.service` set to
`payments-db`, and no span of `payments-db` answers them:

| Service | Spans | Failed |
|---|---|---|
| `checkout` | 2 | 1 |
| `ledger` | 3 | 0 |

`GET /api/starmap?range=24h` then holds one external peer and two edges:

```json
{"nodes": [{"id": "ext:payments-db", "kind": "ext", "label": "payments-db",
            "env": "demo", "parent": "svc:ledger", "declared": false, ...}],
 "edges": [{"id": "svc:checkout|calls|ext:payments-db", "rel": "calls",
            "source": "observed", "weight": 2, "errors": 1, ...},
           {"id": "svc:ledger|calls|ext:payments-db", "rel": "calls",
            "source": "observed", "weight": 3, "errors": 0, ...}]}
```

- The peer takes the environment of its callers, `demo`.
- Its parent is `svc:ledger`: three calls beat two.
- An edge id is `<from>|<rel>|<to>`.

## Where the map comes from

![How the Star Map is built: the page asks GET /api/starmap, and a 30 second cache answers a hit; on a miss the build reads the org file, the manifests and the lake, which POST /api/topology also writes, makes the nodes, the links and the details, attaches the risks of the risk scan, and replies with an ETag](../images/3.0/diagrams/flow-star-map.svg)

- A workload joins the map without telemetry when its manifest has the
  naming labels (`resilience.target.system`,
  `resilience.target.component`, `resilience.target.environment`,
  `ict.entity.id`). Without them it is matched to a system by its name or
  its `app` label.
- A tool that Tumult reads, SigNoz or Grafana, adds the services and the calls it
  saw in the range of the map. `seen_by` on the node or the edge says which
  tool, when it saw it first and last, and what it measured. These numbers
  stand beside those of your telemetry and are never added to them. Nothing
  such a tool says is a declaration, and it changes none.
- An admin can send a topology file to `POST /api/topology` while the
  daemon runs. The next map shows its services and what they depend on.
  See [Topology and coverage gaps](star-map-files.md#topology-and-coverage-gaps).
- How each source gets there, how fast the map shows it, and how to update
  it in batch or in real time: [Star Map data](star-map-data.md).

> **A suggestion is never evidence.** The map draws only what telemetry,
> runs, manual records and your own files say. Two things only suggest:
> the [possibly the same](#possibly-the-same) list, and the file that
> `tumult topology suggest` writes. They change no node, edge, gap or
> score. A person reads them and decides. Why Tumult works this way:
> [Ideas from auto-ontology](../concepts/auto-ontology.md).

## Who owns an entity

Tumult places an entity under the first owner it finds, in this order:

| Order | Owner | Example |
|---|---|---|
| 1 | `ict.entity.owner` on its telemetry or workload, when it names a unit in `org.yaml` | `ict.entity.owner=data-team` |
| 2 | An `entities` pattern in an `org.yaml` assignment | `entities: ["cif-01*"]` |
| 3 | The `org_unit` of the function in the register | `org_unit: platform` |
| 4 | The `targets` pattern that matches the experiments run against it | `targets: ["message-queue*"]` |
| 5 | Otherwise | `(unassigned)` |

```yaml
assignments:
  - team: data-team
    targets: ["message-queue*"]
    entities: ["cif-0002", "cif-01*"]
```

Patterns ignore case, and the first assignment that matches wins. An entity
gets a flag when its owner is unclear:

| Flag | When |
|---|---|
| `multiple_owners` | Telemetry reports more than one owner for the entity |
| `owner_conflict` | Telemetry and `org.yaml` disagree, or either names a unit outside the `org_unit` of the register |
| `sources_differ` | Two sources of the declared topology name another owner or tier for the service. See [Who declared what](chaosgraph.md#who-declared-what) |
| `malformed_id` | The id is not of the agreed form, such as `cif-0001`: lower case, words joined by `-`, at most 63 characters. It is shown as reported |

## Read the map

Each node is a circle in the colour of its kind. Each arrow is a relation
with its own colour and dash; `broke` is thick and red. Click a chip under
the map to hide a kind or a relation. Pick a lens at the top. A lens
changes the ring and the mark, never the colour:

| Lens | Ring and mark |
|---|---|
| Evidence (default) | Green ring and a check: every run in the range passed. Red ring and a cross: a run failed. Dashed and hollow: no evidence. Amber dash: the evidence is stale. |
| Risk | Amber ring: an open finding, or an external peer that two or more critical or important functions reach. Thick red ring: a high or critical finding. Faded with a dotted ring: all findings are suppressed. |
| Conformance | The telemetry level of a service: `spine`, `target` or `none`. |
| Layers | [Letters under the name of a service](#from-where-a-service-was-seen): `O` outside, `T` told, `I` inside. Thick red ring and `×`: a gap. |

- An aborted or interrupted run proves nothing, so it does not count.
- A system with no evidence, or only stale evidence, is a gap. An entity or
  unit shows what sits below it, for example "5 of 6 systems untested".
- Click a node to open its [drawer](#the-drawer). Double-click, or press
  **Focus here**, to see only its neighbours.
- The range, environment, lens and focus are in the URL, so you can share
  a view as a link. The list next to the map opens the same panel from
  the keyboard. The old `/topology` page now opens the Star Map.

![The Star Map focused on one system, with its evidence open](../images/3.0/screenshots/starmap-focus.png)

### From where a service was seen

Pick the lens **Layers**, or open a service and read **How we see it**. Both say
what the table [By layer](read-the-evidence.md#from-where-each-service-was-looked-at)
on Resilience says of that service.
[Where did the test look from?](../concepts/where-the-test-looked-from.md)
explains the three places.

<!-- Screenshot to come: docs/images/3.2.0/screenshots/starmap-layers.png, the Star Map with the lens Layers: the letters O, T and I under the name of each service, and a red ring at a gap. -->

| Under the name | Means |
|---|---|
| `OTI` | Seen from outside, by what it says about itself (told), and from inside. A check read it, or Tumult recorded it: the drawer says which |
| `T` | Told only. The places with no letter are "none", which is often fine |
| `O×T` | A gap: no test used it as a user does. The drawer says what to add |
| `O▲` | Stale: the last check is older than 30 days |
| `O?T?` | Not said, or not recorded until the test runs again. It is no gap |
| `–` | None from anywhere |

- It counts the last 30 days, whatever range the map shows.
- Systems, services and external peers have letters. A pod, a host or a team has none.
- A service that runs in two environments is one node. The drawer names the
  environment it speaks of. Pick another one at the top to see that.
- What a caller says of a peer is not in the letters. It stands in the drawer,
  under **Seen by its callers**.
- A check counts for [the target of its run](../concepts/where-the-test-looked-from.md#one-limit),
  also when it asks another service.
- The list under the map says the same in words, also for a node whose name has
  no room on the map.

<!-- Screenshot to come: docs/images/3.2.0/screenshots/starmap-layer-gap.png, the drawer of a service on the Star Map: How we see it, with a gap at Outside and what to do about it. -->

## Keep the map up to date

| When | The map |
|---|---|
| Every 30 seconds while the page is open and in view | Reloads |
| The tab is hidden | Stops reloading |
| You come back after 30 seconds or more | Reloads at once |
| You press **Refresh** | Reloads. The time next to the button says when the map on screen was loaded |
| A reload fails | Keeps the last map, and says "reload failed" next to the time |

A node stays where it was. Only a new node gets a new place, next to the
nodes it links to. A node that is gone leaves the map. The node you
selected stays selected, with its drawer open, while it is on the map.

## The drawer

The drawer of a node shows its kind, environment, tier, evidence and
risks. An SLO has no runs or risks of its own, so its drawer shows how it
stands instead. For a system, the drawer also lists its runs, the gate
verdict, objective verdicts, manual records and findings.

A pod, a container and a Kubernetes node say what they are, here and in the
list under the map. You can search the list for these words. What telemetry
says about a node stands under who told it: **Told by entity events**,
**From its own traces** or **Seen by its callers**.

Some rows show only on some nodes:

![The drawer of the service checkout: it runs on node-a and node-b, has two IP addresses and two versions, and was reached at checkout.shop.svc:8080](../images/3.0/screenshots/starmap-details-service.png)

| Row | On | Says |
|---|---|---|
| technology | an external peer | what it is, such as `postgresql` |
| critical functions | an external peer | how many critical or important functions reach it, and which |
| host id, host name, IP address, MAC address, architecture, machine type, operating system, OS version, cloud, region, zone | a host | what the description of its entity says. See [what a host says about itself](star-map-telemetry.md#what-a-host-a-service-and-a-peer-say-about-themselves) |
| version, runs on, IP address, reached at | a service | its `service.version`, the `host.name` and `k8s.pod.ip` on the resource of its spans, and the address and port of its server spans |
| address, network peer, transport, protocol, database, database instance | an external peer | where its callers reached it, and the database and instance they name |
| liveness | a workload or a host that entity events report | `live`, `expired` (no report in three report intervals) or `gone` (deleted). The map draws an expired or a gone node dimmed, with a dashed ring |
| Possibly the same | a service or an external peer in a pair | the other node, and why |
| status, objective, attainment, error budget | an SLO | how the SLO stands over its window, as on its [page](slo-define.md#follow-an-slo). Its numbers come from the telemetry of its service |
| Known from a declaration only | a node that only a file names | it was not seen in telemetry. An SLO never says this: it is saved in Krönika |

![A host selected on the Star Map: the drawer lists its addresses, its operating system and its cloud](../images/3.2.0/screenshots/starmap-host-sources.png)

Each detail lists at most ten values, sorted, and `more` says there were
more. On every other kind the list is empty.

## External peers

A database, a broker or a vendor API that your services call, but that
sends no spans of its own, is an external peer: `ext:<name>`. It sits on
the ring of workloads, under the service that calls it most.
[Star Map data](star-map-telemetry.md#calls-to-databases-and-other-peers)
says which span keys name it.

![An external peer selected: its drawer shows the technology postgresql and two critical functions that reach it](../images/3.0/screenshots/starmap-ext-peer.png)

| Question | Answer |
|---|---|
| When is it a gap? | Until a system of the same name has evidence. The risk scan lists it too: "payments-db is called by 2 service(s) but never tested". A run against a system of that name clears both |
| Which functions reach it? | A critical or important function of the register reaches a peer when one of its services calls the peer, directly or through other services, in at most four calls. The count is in the `dora` block of the node |
| When does the risk lens ring it? | When two or more such functions reach it |
| What does a scoped user count? | Only the services and calls in their environments |

The count supports a concentration review. It is not a count of ICT
third-party providers: a provider is a company you have a contract with.
See [an ext node is not a provider](../reference/star-map-mapping.md#an-ext-node-is-not-a-provider).

## Possibly the same

Two nodes may be one thing under two names. The drawer of such a node
lists the other node and why, under **Possibly the same**. The API lists
the pairs in `possibly_same`.

![The drawer of checkout: checkout-svc is possibly the same, since both report one Kubernetes deployment and their names match](../images/3.0/screenshots/starmap-possibly-same.png)

| Reason for a pair | Example |
|---|---|
| Two services report the same Kubernetes namespace and deployment | `checkout` and `checkout-svc`, both on `shop/checkout` |
| Two services, or two external peers, have the same name | `checkout` and `Checkout_Service` |
| A service and an external peer have the same name | `svc:payments-db` and `ext:payments-db` |

- Names match when they are the same in lower case once the separators
  (`-`, `_`, `.` and a space) are left out and at most one of the suffixes
  `-svc`, `-service`, `-api`, `-app` and `-server` is cut off. So `api`
  and `api-gw` do not match.
- Shared call neighbours support a pair, but never make one alone: at
  least two shared, and four in five of all the call neighbours of the two.
- A scoped user sees only pairs of nodes in their environments.
- The list holds at most 100 pairs, the most reasons first, and says
  `truncated` when there are more.

A pair is a suggestion, never evidence. It changes no node, edge, gap or
score, and nothing is merged. A person decides.

## What depends on a target

The page of a run asks the map what depends on the target of its plan. The
map finds the target by name, with the rule of
[possibly the same](#possibly-the-same), and follows `depends_on`, `calls`
and `runs_on` back from it.

One target can be more than one node. On the demo, `demo-postgres` is
`sys:demo/demo-postgres`, the system that experiments test, and
`svc:demo-postgres`, the service that others depend on. Nothing joins them,
so the page says that they are possibly the same.

`GET /api/starmap/dependants` needs the Viewer role. It takes `target`, up
to 10 times, with `env` and `range` as for the map. Each node of a target
has:

| Field | What it says |
|---|---|
| `id`, `kind`, `label` | Which node it is |
| `total`, `direct` | How many nodes depend on it, and how many of them directly |
| `dependants` | The 10 nearest, each with its `hops` and the node it goes `through` |
| `depth`, `map_env` | The depth and the environment with which a map of everything around the node shows them. `map_env` is `null` when one of them names no environment |

- A target that is not on the map has no nodes.
- No dependant means that the map knows of none, not that there is none.
- A user with scopes gets what the map shows them: no name and no count of
  another environment, and no node that names none.

### The view of a blast radius

The link on the page of a run opens the map with `view=blast`. It draws the
target and what depends on it, and nothing else, so the answer to "what may
feel it" stands alone.

| On the map | What it is |
|---|---|
| A large diamond, `the target` | The node in focus |
| `directly` | It depends on the target itself |
| `2 steps away` and more | It depends on the target through others. Each step is one place further from the target: to the right, or down on a phone |
| `possibly the same` | Another node of the same name, beside the target. It has no line that no one reported or declared |
| `a part of the target` | A service of the system in focus that others depend on |
| The arrows | `DEPENDS_ON`, `CALLS` and `RUNS_ON` from what depends to what it depends on |

- The nodes and the count are those of the page of the run: both come from
  one walk over the map.
- With `env`, the view also keeps what names no environment, such as a
  service that only a topology file declares. A user with scopes does not
  see those.
- **show everything around it** opens the usual focus, and **show the whole
  map** leaves it.
- The list below the map has the same words, nearest first.

![The blast radius of demo-postgres on the Star Map: the target, and what depends on it with the steps away](../images/3.1.2/screenshots/starmap-blast-radius.png)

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
| `view` | `blast`, with `focus`: only what depends on it. The answer then has `blast`, with the `steps` of each node | none |

The answer has `nodes`, `edges`, `clusters`, `counts`, `possibly_same` and
`layers`. `layers.nodes` has, by node id, how each service was seen, as a row of
[`GET /api/coverage/layers`](../reference/http-api.md#from-where-a-service-was-looked-at),
and `layers.days` is the days it counts.

| Change | Shows on the map |
|---|---|
| A suppressed risk, a manual record, an imported journal, a stored verdict | At once: the write clears the cache |
| New telemetry | Within 30 seconds: the daemon keeps each map for 30 seconds and sends an `ETag` |
| A graph table too large to read whole | The answer says `truncated: true`, and the page says the map is incomplete |

## Next

- [Star Map data](star-map-data.md): where the data comes from, and how to update it.
- [Ideas from auto-ontology](../concepts/auto-ontology.md): why the map
  grows by rules, and a suggestion is never evidence.
- [DORA score](dora-score.md): the score for the same organisation.
- [Star Map in Krönika](../reference/kronika-evidence.md#star-map): its parts and the API calls of the page.

---
title: ChaosGraph and topology
parent: Read the evidence
grand_parent: Guides
nav_order: 6
summary: "The knowledge graph for agents, your service map and where to inject next"
redirect_from:
  - /guides/topology.html
---

# ChaosGraph and topology

ChaosGraph is a small graph of what your experiments did: which fault each
one injects, which service it hits, how each run ended and which control
it gives evidence for. Tumult adds to it as runs land in the lake. Agents
read it over MCP, and you read it with `tumult chaosgraph` and
`tumult topology`.

A graph answer stays small. "Which fault does this experiment inject?"
costs the same few lines after ten runs or after a thousand, where reading
the journals grows with every run.

## The model

![ChaosGraph: an experiment injects faults, targets services and yields one journal a run; a journal that did not complete exhibits a deviation caused by a fault; an experiment evidences compliance articles; a recommendation enacted a journal; a coverage gap is in a fault domain; a service depends on another](../images/3.0/diagrams/erd-chaosgraph.svg)

| Node | Id | What it is | Example |
|---|---|---|---|
| `experiment` | `exp:<title>` | One experiment, the same node for all its runs | `exp:Container pause ...` |
| `journal` | `run:<experiment_id>` | One run, labelled with how it ended | `run:87a48a0d-...`, `completed` |
| `deviation` | `dev:<experiment_id>` | A run that did not complete | `dev:<id>`, `failed` |
| `fault` | `fault:<plugin>::<function>` | A fault. A `process` step has no plugin: its fault is `fault:<step name>` | `fault:tumult-net::inject_latency`, `fault:pause-container` |
| `service` | `svc:<host>` | A service a step acts on | `svc:docker-redis-1` |
| `compliance_article` | `compliance:<framework>/<control>` | A control | `compliance:DORA/Art.25` |
| `coverage_gap` | `gap:<plugin>::<action>` | A fault that no stored run injected | |
| `fault_domain` | `domain:<plugin>` | The plugin a gap belongs to | `domain:tumult-net` |
| `recommendation` | `rec:<decision id>` | A decision of the [autopilot](autopilot.md), with its verdict | |

| Edge | From, to | What it says |
|---|---|---|
| `yielded` | experiment, journal | A run of the experiment |
| `injects` | experiment, fault | The experiment injects the fault |
| `targets` | experiment, service | The experiment acts on the service |
| `observed_on` | fault, service | The fault was injected on the service |
| `exhibited` | journal, deviation | The run did not complete |
| `caused_by` | deviation, fault | The fault behind the deviation: each failed action, or the one fault of a run a guard halted. Else none |
| `maps_to_compliance` | experiment, compliance_article | The file names the control in its `regulatory` block. A claim, not evidence |
| `evidences` | experiment, compliance_article | A run that completed gives evidence for the control. The edge has the `strength` of the citation |
| `enacted` | recommendation, journal | The autopilot decision that started the run |
| `gap_in` | coverage_gap, fault_domain | The gap is in the plugin |
| `depends_on` | service, service | A declared call, from the [topology file](#declare-your-topology) |

### Where it is stored

Two tables of the lake hold the graph. The [Star Map](star-map.md) reads
the same tables, with your organisation.

| Table | Columns |
|---|---|
| `graph_nodes` | `id` (the key), `kind`, `label`, `attrs` (JSON) |
| `graph_edges` | `src`, `rel`, `dst`, `run_id` (the run that added it), `ts` (the start of that run), `attrs` (JSON) |

A new run of an experiment adds one `run:` node and its edges, and shares
the `exp:`, `fault:` and `svc:` nodes. Sending a journal again replaces
the edges of that run, so nothing is counted twice.

## A worked example: one run in the graph

`examples/container-pause-recovery.toon` pauses and unpauses the Redis
container. Its two actions run `sh -c "docker pause docker-redis-1"` and
`sh -c "docker unpause docker-redis-1"`. Its recorded run,
`examples/recorded/container-pause-recovery.journal.toon`, completed.
Sent with its definition, it adds these rows:

| `graph_nodes.id` | `kind` | `label` | `attrs` |
|---|---|---|---|
| `exp:Container pause ...` | experiment | the title | `{}` |
| `run:87a48a0d-b7c4-48d6-8b72-b5d5fd911b8a` | journal | `completed` | `status`, `started_at_ns`, `duration_ms` 200, `target_system` `redis`, `target_technology` `redis`, `target_environment` `lab` |
| `fault:pause-container` | fault | `pause-container` | `{"process": "sh"}` |
| `fault:unpause-container` | fault | `unpause-container` | `{"process": "sh"}` |
| `svc:docker-redis-1` | service | `docker-redis-1` | `{}` |

| `src` | `rel` | `dst` |
|---|---|---|
| `exp:Container pause ...` | `yielded` | `run:87a48a0d-...` |
| `exp:Container pause ...` | `injects` | `fault:pause-container` |
| `exp:Container pause ...` | `injects` | `fault:unpause-container` |
| `exp:Container pause ...` | `targets` | `svc:docker-redis-1` |
| `fault:pause-container` | `observed_on` | `svc:docker-redis-1` |
| `fault:unpause-container` | `observed_on` | `svc:docker-redis-1` |

Every edge has the `run_id` `87a48a0d-b7c4-48d6-8b72-b5d5fd911b8a`. The
run completed, so it adds no deviation. It has no `regulatory` block, so
it adds no compliance edge.

A run that fails adds more. The seeded demo run of
`demo/kronika/experiments/queue-dependency-loss.toon` ends `failed`: its
one action exits `1`. It adds `dev:<id>` with
`{"status": "failed", "failing_actions": ["lose-and-restart-dependency"]}`,
the edge `exhibited` to it, and `caused_by` from it to
`fault:lose-and-restart-dependency`. Its action runs `rm` in a shell, which
names no container, URL or host, so it adds no service.

### How a step names its service

A native or script step names a service with the first of its arguments
`upstream`, `target`, `host`, `service`, `endpoint`, `address`, `url` or
`pod`, without scheme, path or port. So `upstream = "api:8080"` is
`svc:api`.

A `process` step names one when its command, or the script of
`sh -c`, has one of these:

| In the command | Service |
|---|---|
| `docker` or `podman` with `exec`, `pause`, `unpause`, `restart`, `kill`, `stop`, `start` and others | the container |
| an `http://` or `https://` URL | its host |
| `ssh` | its host |

Two `process` steps with the same name share one fault node, also in two
experiments that have nothing else in common. So a fault such as
`fault:restart` can show on the services of both. Give such steps names
that say what they break.

## Ask the graph

```bash
tumult chaosgraph query --kind fault --filter pause
tumult chaosgraph neighbors --node "exp:My experiment" --depth 1
tumult chaosgraph coverage-gaps --framework dora
```

Add `--format json` for structured output. Over MCP the same questions are
`tumult_chaosgraph_query`, `tumult_chaosgraph_neighbors` and
`tumult_chaosgraph_coverage_gaps`. `tumult_chaosgraph_cypher` runs any
read-only openCypher query, up to 500 rows by default. A relation is the
type of a relationship, and `run_id` and `ts` are its properties:

```text
MATCH (e:experiment)-[:injects]->(f:fault)-[:observed_on]->(s:service)
RETURN e.id, f.id, s.id
```

On a lake that holds only the run above, it returns two rows: `fault:pause-container` and
`fault:unpause-container`, each with `svc:docker-redis-1`.

<!-- Screenshot to come: docs/images/3.1.2/screenshots/terminal-chaosgraph-neighbors.png, tumult chaosgraph neighbors on the experiment node of a demo run, depth 1, with its faults, services and runs. -->

### The fault catalog

`coverage-gaps` and the recommender read the fault catalog: every action a
run can call, of the script plugins and the native plugins. It is the list
`tumult discover` shows under `Actions`. Probes only read, so they are not
in it. Script plugins are looked for in `./plugins`, `~/.tumult/plugins`
and the folders in `TUMULT_PLUGIN_PATH`. When none is found there, the
answer ends with a `hint:` line that names those folders (`hint` in JSON).

## Declare your topology

Services and their dependencies come from a file you review, never from a
guess:

```toml
# topology.toml
[[service]]
name = "gateway"
depends_on = ["api"]
tier = "edge"
owner = "team-platform"

[[service]]
name = "api"
depends_on = ["db"]

[[service]]
name = "db"
tier = "data"
```

```bash
tumult topology import topology.toml
```

| Key | Required | Meaning |
|---|---|---|
| `name` | yes | The service. Name it as your experiments do |
| `depends_on` | no | The services it calls. Each must be declared in the same file |
| `tier` | no | Such as `edge` or `data`. The recommender reads it |
| `owner` | no | The team |

- Any other key, such as `depend_on`, stops the import with an error that
  names the key, its line and the keys allowed. The topology in the lake
  stays as it was.
- An import replaces the whole topology. A service the new file leaves out
  is no longer declared. Its runs and their evidence stay, and so does the
  service when a run targets it.
- `tumult topology discover-k8s` proposes a file from the Services of a
  cluster, for you to review.
- To load a file while `tumultd` runs, see
  [Star Map from files](star-map-files.md#topology-and-coverage-gaps).

### Suggest it from the calls

Your services already show who calls whom: a span whose parent belongs to
another service is a call. `tumult topology suggest` writes a topology
file from those calls for you to review:

```bash
tumult topology suggest --output suggested.toml   # asks the daemon at TUMULT_DAEMON_URL
tumult topology import suggested.toml             # after you have read it
```

The file keeps every declared service and dependency as it is, because an
import replaces the whole topology. Each call that the topology does not
declare is added to `depends_on`, with a comment that counts it:

```toml
[[service]]
name = "checkout"
depends_on = [
    "ledger", # observed: 120 calls in 7d, 2 errors
]
```

- A suggestion is never evidence. Nothing is stored, and the Star Map
  shows an edge as declared only after a person imports the file.
- Calls to external peers, such as a database, are left out: an import
  would make each one a service.
- The daemon serves the same file at `GET /api/topology/suggest`
  (Operator). With no daemon set, the command reads a stopped lake.
- `--range` takes `15m`, `1h`, `6h`, `24h`, `7d` (the default), `14d` or
  `30d`.

## See where compliance breaks

For each control and service, the lineage gives one state:

| State | Meaning |
|---|---|
| evidenced | The latest run of every experiment for this pair completed |
| broken | The latest run declared the control but gave no evidence, and deviated. The cell names the cause when it is clear |
| untested | No experiment connects the control to the service |

One broken experiment makes the pair broken, even if another gives
evidence.

```bash
tumult topology lineage --framework dora
tumult topology map --framework dora                  # text with recommendations
tumult topology map --framework dora --format mermaid # paste into a mermaid view
tumult topology recommend --framework dora --limit 3
```

The map colours services green (evidenced), red (broken) or amber
(untested).

### How the recommender ranks

The recommender ranks the next faults to inject. The same lake always
gives the same ranking, and each recommendation lists its reasons. Each
score is a product of five factors:

`score = state × strength × centrality × proximity × novelty`

| Factor | Value |
|---|---|
| state | broken 1.0, untested 0.6 |
| strength | the citation strength of the control: direct 1.0, supporting 0.7, indirect 0.4. An unknown one counts as indirect |
| centrality | `1 + in_degree / max_in_degree`: a service more others depend on counts more |
| proximity | `1 / (1 + d)`, with `d` the `depends_on` steps to the nearest broken service. `d` is 0 for the broken service itself, 0 for every service when nothing is broken, and 5 when no broken service can be reached |
| novelty | 1.25 when no stored run injected the action, else 1 |

Two services worked out, in a topology where the most depended on service
has two services that depend on it:

| | `api`: broken, direct control, 1 service depends on it, a new fault | `gateway`: untested, supporting control, nothing depends on it, 1 step from `api`, a new fault |
|---|---|---|
| state | 1.0 | 0.6 |
| strength | 1.0 | 0.7 |
| centrality | 1 + 1/2 = 1.5 | 1 + 0/2 = 1.0 |
| proximity | 1 / (1 + 0) = 1.0 | 1 / (1 + 1) = 0.5 |
| novelty | 1.25 | 1.25 |
| score | **1.875** | **0.2625** |

Each recommendation names a fault that fits its service. A plugin of the
catalog fits by the first of these rules that any plugin meets:

| Rule | The plugin fits when |
|---|---|
| Used | A stored run used the plugin on the service |
| Name | The service name and the plugin name share a word, such as `orders-postgres` and `tumult-db-postgres`. The most shared words win |
| Tier | The tier is `data` and the plugin name has `db`, `postgres`, `mysql` or `redis`, or the tier is `edge` and the plugin name has `net` or `network` |
| Link | The service has a `depends_on` link and the plugin name has `net` or `network` |

From the plugins that fit, the pick is the first action that no stored run
used, in the order the plugin lists its actions. The reason that starts
with `fits:` says which rule matched. When no plugin fits a service, it
gets no recommendation. The answer lists it under `no fault in the catalog
fits` (`no_fit` in JSON) with what was checked.

Over MCP: `tumult_topology_import` (Admin), `tumult_topology_map`,
`tumult_compliance_lineage` and `tumult_recommend_injection` (Viewer).

`make demo-topology` runs the whole loop on the demo stack: a green
lineage, a break with its cause, then recommend, run and improve.

<!-- Screenshot to come: docs/images/3.1.2/screenshots/terminal-topology-map.png, tumult topology map --framework dora after make demo-topology, with one broken, one evidenced and one untested service and the recommendations. -->

## Next

- [MCP guide](mcp-guide.md): connect an agent.
- [SQL analytics](analytics-guide.md): the lake the graph lives in.

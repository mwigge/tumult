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

ChaosGraph is a small graph of what your experiments did: which fault
each one injects, which service it hits, how each run ended and which
control it gives evidence for. Tumult builds it as runs land in the lake.
Agents read it over MCP, and you read it with `tumult chaosgraph` and
`tumult topology`.

A graph answer stays small. "Which fault does this experiment inject?"
costs the same few lines after ten runs or after a thousand, where reading
the journals grows with every run.

## The model

```mermaid
flowchart TD
    accTitle: The ChaosGraph model
    accDescr: An experiment injects a fault, targets a service and yields one journal per run. The fault is observed on the service. A run that did not complete exhibits a deviation, which can be caused by the fault. An experiment maps to a compliance article and gives evidence for it. An autopilot recommendation enacted a run. A coverage gap is in a fault domain. Services depend on other services.
    E[experiment] -- injects --> F[fault]
    E -- targets --> S[service]
    E -- yielded --> J[journal]
    F -- observed_on --> S
    J -- exhibited --> D[deviation]
    D -- caused_by --> F
    E -- maps_to_compliance --> C[compliance_article]
    E -- evidences --> C
    R[recommendation] -- enacted --> J
    G[coverage_gap] -- gap_in --> FD[fault_domain]
    S -- depends_on --> S2[service]
```

| Node | Id | What it is |
|---|---|---|
| `experiment` | `exp:<title>` | One experiment, the same node for all its runs |
| `fault` | `fault:<plugin>::<function>` | A fault, such as `fault:tumult-net::inject_latency`. A `process` step has no plugin: its fault is `fault:<step name>` |
| `service` | `svc:<host>` | A service a run acts on, such as `svc:demo-app` |
| `journal` | `run:<experiment_id>` | One run, labelled with how it ended |
| `deviation` | `dev:<experiment_id>` | A run that did not complete |
| `compliance_article` | `compliance:<framework>/<control>` | A control, such as `compliance:DORA/Art.25` |
| `coverage_gap` | `gap:<plugin>::<action>` | A fault that no stored run injected |
| `fault_domain` | `domain:<plugin>` | The plugin a gap belongs to |
| `recommendation` | `rec:<decision id>` | A decision of the [autopilot](autopilot.md), with its verdict |

| Edge | From, to | What it says |
|---|---|---|
| `injects` | experiment, fault | The experiment injects the fault |
| `targets` | experiment, service | The experiment acts on the service |
| `yielded` | experiment, journal | A run of the experiment |
| `observed_on` | fault, service | The fault was injected on the service |
| `exhibited` | journal, deviation | The run did not complete |
| `caused_by` | deviation, fault | The fault that caused the deviation, when only one can have |
| `maps_to_compliance` | experiment, compliance_article | The file names the control in its `regulatory` block. A claim, not evidence |
| `evidences` | experiment, compliance_article | A run that passed gives evidence for the control |
| `enacted` | recommendation, journal | The autopilot decision that started the run |
| `gap_in` | coverage_gap, fault_domain | The gap is in the plugin |
| `depends_on` | service, service | A declared call, from the [topology file](#declare-your-topology) |

A hundred runs of one experiment share one `exp:` node and one `fault:`
node, and add a hundred `run:` nodes. Two `process` steps with the same
name share one fault node, also in two experiments that have nothing else
in common. So a fault such as `fault:restart` can show on services of
both. Give such steps names that say what they break. Two DuckDB tables hold the graph:
`graph_nodes` and `graph_edges`. The [Star Map](star-map.md) draws the
same tables together with your organisation.

A service comes from the step that injects the fault: the first of
`upstream`, `target`, `host`, `service`, `endpoint`, `address`, `url` or
`pod`, without scheme, path or port. A process step gets one from its
`docker` or `podman` container, an `http(s)` URL or an `ssh` host. Other
steps give a fault but no service.

## Ask the graph

```bash
tumult chaosgraph query --kind fault --filter latency
tumult chaosgraph neighbors --node "exp:My experiment" --depth 1
tumult chaosgraph coverage-gaps --framework dora
```

Add `--format json` for structured output. Over MCP the same questions
are `tumult_chaosgraph_query`, `tumult_chaosgraph_neighbors` and
`tumult_chaosgraph_coverage_gaps`. `tumult_chaosgraph_cypher` runs any
read-only openCypher query, up to 500 rows by default. It reads every node
and edge above but `recommendation` and `enacted`:

```text
MATCH (e:experiment)-[:injects]->(f:fault)-[:observed_on]->(s:service)
RETURN e.id, f.id, s.id
```

### The fault catalog

`coverage-gaps` and the recommender read the fault catalog: every fault a
run can call. It holds the actions of the script plugins and of the native
plugins, the same list `tumult discover` shows under `Actions`. Probes only
read, so they are not in it. Script
plugins are looked for in `./plugins`, `~/.tumult/plugins` and the folders
in `TUMULT_PLUGIN_PATH`. When none is found there, the answer ends with a
`hint:` line that names those folders. With `--format json` the hint is the
`hint` field.

## Declare your topology

Services and their dependencies come from a file you review, never from
a guess:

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

Every `depends_on` name must be declared in the same file. A service takes
four keys: `name`, `depends_on`, `owner` and `tier`. Any other key, such
as `depend_on`, stops the import with an error that names the key, its
line and the keys allowed, and the topology in the lake stays as it was.
Name services the way your experiments do (`upstream = "api:8080"`
becomes `svc:api`).
Import again to replace the whole topology: the declared services and
their edges. A service that the new file leaves out is no longer declared.
Its runs and their evidence stay, and so does the service when a run
targets it. `tumult topology discover-k8s` proposes a file from the
Services of a cluster for you to review.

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

A suggestion is never evidence. Nothing is stored, and the Star Map shows
an edge as declared only after a person imports the file. Calls to
external peers, such as a database, are left out: an import would make
each one a service. The daemon serves the same file at
`GET /api/topology/suggest` (Operator). With no daemon set, the command
reads a stopped lake. `--range` takes `15m`, `1h`, `6h`, `24h`, `7d` (the
default), `14d` or `30d`.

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
(untested). The recommender ranks the next faults to inject. Each score
is broken 1.0 or untested 0.6, times the citation strength, how many
services depend on this one, how close it is to a broken service, and a
bonus for a fault never run. Every recommendation lists its reasons, and
the same lake always gives the same ranking.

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

Over MCP: `tumult_topology_import` (Operator), `tumult_topology_map`,
`tumult_compliance_lineage` and `tumult_recommend_injection` (Viewer).

`make demo-topology` runs the whole loop on the demo stack: a green
lineage, a break with its cause, then recommend, run and improve.

## Next

- [MCP guide](mcp-guide.md): connect an agent.
- [SQL analytics](analytics-guide.md): the lake the graph lives in.

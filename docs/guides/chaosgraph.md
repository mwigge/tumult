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

ChaosGraph is a graph of what your experiments did: faults, services,
runs and controls. Agents read it over MCP; you read it with
`tumult chaosgraph` and `tumult topology`. An answer stays a few lines
after a thousand runs.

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

The same table holds seven more kinds, which the [Star Map](star-map.md)
draws. `--kind` takes all sixteen.

| Node | Id | What it is | Example |
|---|---|---|---|
| `org_unit` | `org:<path>` | A unit or team of the org file | `org:platform/data` |
| `ict_entity` | `ent:<id of the register>` | A critical or important function, or an ICT asset that supports one | `ent:cif-0002` |
| `system` | `sys:<environment>/<system>` | A system under test in one environment | `sys:demo/config-service` |
| `component` | `cmp:<environment>/<system>/<component>` | A component of a system | |
| `workload` | `wl:<namespace>/<kind>/<name>` | A deployed workload | `wl:shop/deployment/checkout-v1` |
| `external` | `ext:<id>` | A peer that sends no telemetry, or a provider | |
| `slo` | `slo:<id>` | A service level objective | |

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

The [Star Map](star-map.md) reads the same two tables.

| Table | Columns |
|---|---|
| `graph_nodes` | `id` (the key), `kind`, `label`, `attrs` (JSON) |
| `graph_edges` | `src`, `rel`, `dst`, `run_id` (the run that added it), `ts` (the start of that run), `attrs` (JSON) |

A new run adds one `run:` node and its edges. Sending a journal again
replaces the edges of that run.

## A worked example: one run in the graph

The recorded run of `examples/container-pause-recovery.toon` completed.
It was recorded before the example moved to the `tumult-containers`
plugin, so its actions are `sh -c "docker pause docker-redis-1"` and
`... unpause ...`. It adds:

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

No deviation (it completed), no compliance edge (no `regulatory` block).

The demo run of `demo/kronika/experiments/queue-dependency-loss.toon`
ends `failed`. It also adds:

| Row | Value |
|---|---|
| Node `dev:<id>` | `{"status": "failed", "failing_actions": ["lose-and-restart-dependency"]}` |
| Edge `exhibited` | `run:<id>` to `dev:<id>` |
| Edge `caused_by` | `dev:<id>` to `fault:tumult-rehearsal::remove` |
| Service | none: its step names no container, URL or host |

### How a step names its service

| Step | Service |
|---|---|
| Native or script, on a container | `container_id`, `container` or `target_container`: `container_id = "orders-db"` is `svc:orders-db` |
| Native or script, on a server | The first of `upstream`, `target`, `host`, `pg_host`, `mysql_host`, `redis_host`, `kafka_bootstrap`, `remote_host`, `target_host`, `service`, `endpoint`, `address`, `url`, `pod`, without scheme, path or port: `upstream = "api:8080"` is `svc:api` |
| `process`: `docker` or `podman` with `exec`, `pause`, `unpause`, `restart`, `kill`, `stop`, `start` and others | the container |
| `process`: an `http://` or `https://` URL, or `ssh` | its host |

A database, Kafka or SSH server on `localhost`, or a list of servers,
names no service.

Two `process` steps with the same name share one fault node, across
experiments. Name steps by what they break.

## Ask the graph

```bash
tumult chaosgraph query --kind fault --filter pause
tumult chaosgraph neighbors --node "exp:My experiment" --depth 1
tumult chaosgraph coverage-gaps --framework dora
```

`--format json` gives JSON. Over MCP: `tumult_chaosgraph_query`,
`_neighbors`, `_coverage_gaps`, and `tumult_chaosgraph_cypher`, a
read-only openCypher query (500 rows by default; `run_id` and `ts` are
edge properties):

```text
MATCH (e:experiment)-[:injects]->(f:fault)-[:observed_on]->(s:service)
RETURN e.id, f.id, s.id
```

On the run above: two rows, `fault:pause-container` and
`fault:unpause-container`, each with `svc:docker-redis-1`.

![tumult chaosgraph neighbors on the experiment node of a demo run, depth 1, with its fault and its runs](../images/3.1.2/screenshots/terminal-chaosgraph-neighbors.png)

### The fault catalog

`coverage-gaps` and the recommender read the actions that
`tumult discover` lists (probes are not faults): the bundled script
plugins, the plugins an admin allowed with `tumult tools allow-plugin`,
and the native plugins.

## Declare your topology

Services and their dependencies come from a file you review:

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

- An unknown key, such as `depend_on`, stops the import and names it.
- A file is at most 2 MiB, with at most 5000 services and 20000
  dependencies. A text is at most 255 characters. An empty name and a hidden
  character are refused: a line break, a mark that turns the text around, a
  character that shows nothing, and any space but the plain one. The command, the API and the MCP tool have the same rules.
- An import replaces what its own source declared, and nothing else. See
  [Who declared what](#who-declared-what). Runs and evidence stay.
- `tumult topology discover-k8s` proposes a file from a cluster.
- With `tumultd` running, see
  [Star Map from files](star-map-files.md#topology-and-coverage-gaps).

### Who declared what

A platform team keeps one file, and a shop team keeps another. Give each a
source of its own:

```bash
tumult topology import platform.toml                 # the source `file`
tumult topology import shop.toml --source team-shop
tumult topology list
```

```text
source     services  dependencies  imported
---------  --------  ------------  --------------------
file       2         1             2026-12-27T15:04:05Z
team-shop  2         1             2026-12-27T15:06:30Z

service    declared by  owner      tier
---------  -----------  ---------  -------
checkout   file         team-core  service
checkout   team-shop    team-shop  -
ledger     file         -          data
ledger     team-shop    -          -

The sources differ on checkout. The first one listed counts: file, then the others by name.
```

| You do | What happens |
|---|---|
| Import a file with no `--source` | It replaces what the source `file` declared |
| Import a file with `--source team-shop` | It replaces what `team-shop` declared. The other sources stay as they are |
| Declare one service in two sources | The graph has one node. Each source keeps its own row with its owner, tier and time |
| Name another owner or tier in the second source | Both stay, and the Star Map flags the service. The first source that names one counts: `file`, then the others by name, whichever came last |
| `tumult topology remove team-shop` | A service goes only when no other source declares it, and no run links to it |

A source is named with 1 to 63 lower-case letters, digits, `-`, `_` and
`.`, with a letter or a digit first. A lake of an earlier release keeps its
topology: it becomes the source `file`, with no time.

### Suggest it from the calls

`tumult topology suggest` writes a topology file from the calls in your
spans, for you to review:

```bash
tumult topology suggest --output suggested.toml   # asks the daemon at TUMULT_DAEMON_URL
tumult topology import suggested.toml             # after you have read it
```

It keeps what the source `file` declares, and adds each call that no source
declares, with a count. For another source, use `--source` with both commands:

```toml
[[service]]
name = "checkout"
depends_on = [
    "ledger", # observed: 120 calls in 7d, 2 errors
]
```

| Point | Detail |
|---|---|
| Stored | Nothing, until a person imports the file |
| Left out | Calls to external peers, such as a database, calls whose names an import refuses, and what only other sources declare |
| A file that an import refuses | A comment at the top names each limit it is over and each declared text to correct. A declared service is never left out, since an import would delete it |
| API | `GET /api/topology/suggest` (Operator). With no daemon, a stopped lake is read |
| `--range` | `15m`, `1h`, `6h`, `24h`, `7d` (default), `14d`, `30d` |

## See where compliance breaks

Each control and service pair gets one state:

| State | Meaning |
|---|---|
| evidenced | The latest run of every experiment for this pair completed |
| broken | The latest run declared the control but gave no evidence, and deviated. The cell names the cause when it is clear |
| untested | No experiment connects the control to the service |

One broken experiment makes the pair broken.

```bash
tumult topology lineage --framework dora
tumult topology map --framework dora                  # text with recommendations
tumult topology map --framework dora --format mermaid # paste into a mermaid view
tumult topology recommend --framework dora --limit 3
```

The map is green, red or amber for the three states.

### How the recommender ranks

The same lake always gives the same ranking, with reasons:

`score = state × strength × centrality × proximity × novelty`

| Factor | Value |
|---|---|
| state | broken 1.0, untested 0.6 |
| strength | the citation strength of the control: direct 1.0, supporting 0.7, indirect 0.4. An unknown one counts as indirect |
| centrality | `1 + in_degree / max_in_degree`: a service more others depend on counts more |
| proximity | `1 / (1 + d)`, with `d` the `depends_on` steps to the nearest broken service. `d` is 0 for the broken service itself, 0 for every service when nothing is broken, and 5 when no broken service can be reached |
| novelty | 1.25 when no stored run injected the action, else 1 |

Worked out, where the most depended-on service has 2 dependants:

| | `api`: broken, direct control, 1 service depends on it, a new fault | `gateway`: untested, supporting control, nothing depends on it, 1 step from `api`, a new fault |
|---|---|---|
| state | 1.0 | 0.6 |
| strength | 1.0 | 0.7 |
| centrality | 1 + 1/2 = 1.5 | 1 + 0/2 = 1.0 |
| proximity | 1 / (1 + 0) = 1.0 | 1 / (1 + 1) = 0.5 |
| novelty | 1.25 | 1.25 |
| score | **1.875** | **0.2625** |

A plugin fits a service by the first rule any plugin meets:

| Rule | The plugin fits when |
|---|---|
| Used | A stored run used the plugin on the service |
| Name | The service name and the plugin name share a word, such as `orders-postgres` and `tumult-db-postgres`. The most shared words win |
| Tier | The tier is `data` and the plugin name has `db`, `postgres`, `mysql` or `redis`, or the tier is `edge` and the plugin name has `net` or `network` |
| Link | The service has a `depends_on` link and the plugin name has `net` or `network` |

The pick is the first action of a fitting plugin that no stored run used;
the reason `fits:` names the rule. A service with no fit is listed under
`no fault in the catalog fits` (`no_fit`). Over MCP:
`tumult_topology_import` (Admin), `tumult_topology_map`,
`tumult_compliance_lineage`, `tumult_recommend_injection` (Viewer).
`make demo-topology` runs the whole loop on the demo stack.

![tumult topology map --framework dora after make demo-topology, with one broken, one evidenced and one untested service and the recommendations](../images/3.1.2/screenshots/terminal-topology-map.png)

## Next

- [MCP guide](mcp-guide.md): connect an agent.
- [SQL analytics](analytics-guide.md): the lake the graph lives in.

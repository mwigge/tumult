---
title: How Tumult suggests an experiment
parent: Concepts
nav_order: 7
summary: "How the generator picks a fault for a target, says why, and writes a draft that passes every check"
---

# How Tumult suggests an experiment

`tumult recommend` suggests experiments. Each suggestion names a target, a
fault, why it is worth a run, and a draft you can run. No model takes part.
The same lake and the same plugins give the same suggestions, byte for
byte.

```mermaid
flowchart LR
    accTitle: From a target to a draft
    accDescr: The generator reads the targets of the registered definitions and what the lake knows. The fit table gives the faults of each target. The rules say why. Each draft must pass every check, or it is not offered and the reason is kept.
    defs[Registered definitions] --> targets[Targets with their values]
    targets --> fit{Fit table}
    fit --> faults[Faults that fit]
    lake[(Lake: runs, SLOs, dependencies)] --> rules{Rules}
    faults --> rules
    rules --> draft[Draft]
    draft --> checks{validate, argument checks, tool policy}
    checks -->|pass| offered[Suggestion]
    checks -->|fail| kept[Not offered, with the reason]
```

## Where the targets come from

The generator reads the newest version of each registered definition. A
definition names its system, technology and environment. Its steps name
the values a fault can aim at, such as a container, a host or a URL. Each
value keeps its source, such as `the registered definition redis-chaos`.

## Which faults fit a target

Each plugin manifest says which kind of target each of its functions fits.
A fault is offered only on a target of a kind it fits. A Redis node gets
Redis faults, and container faults when it names its container. It never
gets a fault of another database.

Some functions are never offered, each with a reason: an undo, a load
test, a step of a drill, or a step that needs a value no node records.

This table is made from the manifests. A test fails when they differ.

<!-- fit-table:start -->
| Kind of target | Faults | Probe of health |
|---|---|---|
| postgres-replica | none | `tumult-db-postgres::replication-lag` |
| postgres | `tumult-db-postgres::exhaust-connections`, `tumult-db-postgres::inject-latency`, `tumult-db-postgres::kill-connections`, `tumult-db-postgres::stop-primary` | `tumult-db-postgres::connection-count`, `tumult-db-postgres::ready` |
| mysql | `tumult-db-mysql::kill-connections` | `tumult-db-mysql::connection-count` |
| redis | `tumult-db-redis::block-clients`, `tumult-db-redis::simulate-hang` | `tumult-db-redis::redis-ping` |
| kafka-broker | `tumult-kafka::partition-broker` | `tumult-kafka::broker-count`, `tumult-kafka::under-replicated` |
| k8s-workload | `tumult-kubernetes::scale_deployment` | `tumult-kubernetes::deployment_is_ready` |
| http-service | none | `tumult-http::check` |
| container | `tumult-containers::kill-container`, `tumult-containers::limit-cpu`, `tumult-containers::limit-memory`, `tumult-containers::pause-container`, `tumult-containers::restart-container`, `tumult-containers::stop-container`, `tumult-pumba::iptables-loss`, `tumult-pumba::kill-container`, `tumult-pumba::netem-corrupt`, `tumult-pumba::netem-delay`, `tumult-pumba::netem-duplicate`, `tumult-pumba::netem-loss`, `tumult-pumba::netem-rate`, `tumult-pumba::pause-container`, `tumult-pumba::stop-container`, `tumult-pumba::stress-container` | `tumult-containers::container-status`, `tumult-pumba::container-running` |
| host | `tumult-network::add-corruption`, `tumult-network::add-latency`, `tumult-network::add-packet-loss`, `tumult-network::partition-host`, `tumult-stress::combined-stress`, `tumult-stress::cpu-stress`, `tumult-stress::io-stress`, `tumult-stress::memory-stress`, `tumult-timewarp::entropy-drain`, `tumult-timewarp::rng-pressure`, `tumult-timewarp::skew-clock` | `tumult-network::ping-latency`, `tumult-stress::cpu-utilization`, `tumult-stress::memory-utilization`, `tumult-timewarp::clock-offset`, `tumult-timewarp::entropy-available` |
<!-- fit-table:end -->

## Why a fault is worth a run

Five rules read the lake and the graph. A suggestion lists each rule that
fired, with its inputs. The most urgent rule comes first.

| Rule | It fires when | Inputs it shows |
|---|---|---|
| `finding-without-retest` | The last judged run of the fault on the target failed, and no run passed since. | `last_status`, `last_started_at_ns` |
| `slo-without-experiment` | The target has an SLO in use that no run has measured. | `slos` |
| `dependency-without-fallback` | Other services depend on the target, and no run on it has passed. | `dependents` |
| `never-tested` | No run injected the fault on the target. | `runs` |
| `tested-long-ago` | The last run of the fault is more than 30 days older than the newest run in the lake. | `days`, `last_started_at_ns`, `as_of_ns` |

No rule reads a clock. "Long ago" counts from the newest run in the lake.

## What a draft holds

| Part | What the generator puts in |
|---|---|
| Fault | One step of the function, with only the arguments it declares |
| Steady state | A probe that fits the target, with the answer of a healthy target |
| Guard | The same probe; two misses in a row stop the run |
| Rollback | The undo of the fault, when it has one |
| Target | The system, technology and environment of the node |
| Blast radius | One sentence on what the fault touches |
| Timeouts | 120 seconds for the fault, 10 for a probe |

A draft is offered only when it passes `tumult validate`, the argument
checks before a run, and the tool policy of the CLI with no policy file. A
draft never holds a `process` step or a secret. A run of a draft is T3
until an admin binds it to an environment.

## A worked example

A definition registers a PostgreSQL server in a container:

| Value | Where it came from |
|---|---|
| system `orders-db` | the definition target |
| technology `postgresql` | the definition target |
| environment `staging` | the definition target |
| container `orders-db-1` | a step of the definition |

No run has paused it, so `never-tested` fires for
`tumult-containers::pause-container`. The suggestion says:

```json
{
  "function": "tumult-containers::pause-container",
  "why": [{ "rule": "never-tested", "inputs": { "runs": "0" },
            "says": "No run injected tumult-containers::pause-container on orders-db." }],
  "probe": { "function": "tumult-db-postgres::ready" },
  "rollback": { "function": "tumult-containers::unpause-container" },
  "tier": { "now": "T3", "bound": "T2" }
}
```

The probe checks that the server accepts connections, from inside its
container. The draft it holds, in short (a test keeps the whole draft):

```yaml
title: "pause-container on orders-db"
tags[2]: container,generated
target:
  system: "orders-db"
  technology: postgresql
  environment: staging
blast_radius: "One container, orders-db, in staging: tumult-containers::pause-container acts on it alone and ends by itself or by its rollback."
method[1]:
  - name: "pause-container"
    provider:
      type: script
      plugin: "tumult-containers"
      function: "pause-container"
      arguments:
        container_id: "orders-db-1"
      timeout_s: 120
rollbacks[1]:
  - name: "unpause-container"
```

The same node gets no `inject-latency`. It needs a database name, and the
node records none, so the reason says so.

## How good the suggestions are

A test builds a node for each shipped example with one fault, asks the
generator, and checks that one suggestion has the same function, aims at
the same target and probes with the same plugin. Today 15 of 29 match.
Each miss has a kept reason, and the score can not drop.

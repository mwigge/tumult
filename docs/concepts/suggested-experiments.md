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
byte. The plugins are those in the binary and the plugin folders the tool
policy allows. Nothing else installed on the host counts.

The other items of `tumult recommend` read the clock. "No run for 40
days" counts the days to today, so the same lake gives a higher count
tomorrow.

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

![The page of a suggested test: when it passes, the button Start this test, why, and what it does step by step](../images/3.1.4/screenshots/suggested-test.png)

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
  "summary": { "does": "Freeze orders-db for 4 seconds",
               "passes": "It must be back within 10 seconds." },
  "function": "tumult-containers::pause-container",
  "why": [{ "rule": "never-tested", "inputs": { "runs": "0" },
            "says": "No test of this kind ran on orders-db yet." }],
  "probe": { "function": "tumult-db-postgres::ready" },
  "rollback": { "function": "tumult-containers::unpause-container" },
  "tier": { "now": "T3", "bound": "T2" }
}
```

The probe checks that the server accepts connections, from inside its
container. The draft it holds, in short (a test keeps the whole draft):

```yaml
title: Freeze orders-db for 4 seconds
tags[2]: container,generated
target:
  system: "orders-db"
  technology: postgresql
  environment: staging
guards[1]:
  - name: "orders-db-guard"
    min_breaches: 10
blast_radius: "One container, orders-db (the container orders-db-1), in staging. Freeze orders-db for 4 seconds. The run stops when it is not back within 10 seconds, and a run that stops undoes the change."
method[2]:
  - name: "pause-container"
    provider:
      function: "pause-container"
      arguments:
        container_id: "orders-db-1"
    pause_after_s: 4
  - name: "unpause-container"
    provider:
      function: "unpause-container"
      arguments:
        container_id: "orders-db-1"
        if_not: "not-paused"
    pause_after_s: 11
rollbacks[1]:
  - name: "ensure-unpause-container"
rollbacks_only_after_method: true
```

The same node gets no `inject-latency`. It needs a database name, and the
node records none, so the reason says so.

## Where the targets come from

The generator reads the newest version of each registered definition, in
each environment it was registered for. A
definition names its system, technology and environment. Its steps name
the values a fault can aim at, such as a container, a host or a URL. Each
value keeps its source, such as `the registered definition redis-chaos`.

## Which faults fit a target

Each plugin manifest says which kind of target each of its functions fits.
A fault is offered only on a target of a kind it fits. A Redis node gets
Redis faults, and container faults when it names its container. It never
gets a fault of another database.

A fault is offered only when an argument of the tool aims it at the node,
such as its container or its database host. A fault that acts on the
machine that runs Tumult is never offered. Neither is a fault with no way
back. The probe of a draft aims at the same thing as its fault.

`lock-table` needs a step of the definition that names the table and its
database. The faults of a pod need one that names its labels, `label_selector`.

Some functions are never offered, each with a reason: an undo, a load
test, a step of a drill, a step that needs a value no node records, or a
step that a person must decide on.

This table is made from the manifests. A test fails when they differ.

<!-- fit-table:start -->
| Kind of target | Faults | Probe of health |
|---|---|---|
| postgres | `tumult-db-postgres::exhaust-connections`, `tumult-db-postgres::inject-latency`, `tumult-db-postgres::kill-connections`, `tumult-db-postgres::lock-table` | `tumult-db-postgres::connection-count`, `tumult-db-postgres::query-scalar` |
| mysql | `tumult-db-mysql::kill-connections`, `tumult-db-mysql::lock-table` | `tumult-db-mysql::connection-count` |
| redis | `tumult-db-redis::block-clients`, `tumult-db-redis::simulate-hang` | `tumult-db-redis::redis-ping` |
| kafka-broker | none | `tumult-kafka::broker-count`, `tumult-kafka::under-replicated` |
| k8s-workload | `tumult-kubernetes::pod_network_latency`, `tumult-kubernetes::pod_stress` | `tumult-kubernetes::all_pods_ready`, `tumult-kubernetes::deployment_is_ready` |
| http-service | none | `tumult-http::check` |
| container | `tumult-containers::kill-container`, `tumult-containers::pause-container` | `tumult-containers::container-status`, `tumult-pumba::container-running` |
| host | none | `tumult-network::ping-latency`, `tumult-timewarp::clock-offset`, `tumult-timewarp::entropy-available` |
<!-- fit-table:end -->

## How each fault ends

A fault is offered only when it ends by itself, or when the draft holds a
rollback that puts the target back. The blast radius of a draft says
which. A fault that ends by itself must also end when its step is
killed midway, and the table says why it does. A Pumba fault stays in
place when its step is killed, so it is never offered. A container stop
or restart is never offered either: it may finish after its step was
killed, and the undo cannot tell.

A draft runs its rollbacks only once its method started. When the steady
state fails before the fault, the target was down already, and the run
leaves it as it was. This holds for `tumult run` and for the daemon, also
for a stop after the run and for a run found after a crash. The dry run
shows it under the rollbacks.

<!-- ends-table:start -->
| Fault | How it ends | If its step is killed |
|---|---|---|
| `tumult-containers::kill-container` | by the undo of the method and the rollback, `start-container` | the rollback undoes it after a halt or a stop, by the default strategy |
| `tumult-containers::pause-container` | by the undo of the method and the rollback, `unpause-container` | the rollback undoes it after a halt or a stop, by the default strategy |
| `tumult-db-mysql::kill-connections` | by itself, at once: the server ends the connections, and clients connect again | one shot: each KILL ends a connection at once, so nothing is left to undo |
| `tumult-db-mysql::lock-table` | by itself, after its duration, 10 s by default | the server ends the SLEEP after the duration, and the lock ends with the connection |
| `tumult-db-postgres::exhaust-connections` | by itself, after its duration, 30 s by default | the server ends each pg_sleep after the duration |
| `tumult-db-postgres::inject-latency` | by itself, when its one slow query ends, after latency_ms, 100 ms by default | the server ends the one pg_sleep after latency_ms |
| `tumult-db-postgres::kill-connections` | by itself, at once: the server ends the connections, and clients connect again | one shot: pg_terminate_backend ends a connection at once, so nothing is left to undo |
| `tumult-db-postgres::lock-table` | by itself, after its duration, 10 s by default | the server ends the pg_sleep after the duration, and the lock ends with its transaction |
| `tumult-db-redis::block-clients` | by itself, after its duration, 5000 ms by default | the server lifts CLIENT PAUSE on its own timer |
| `tumult-db-redis::simulate-hang` | by itself, after its duration, 5 s by default | the server ends DEBUG SLEEP on its own timer |
| `tumult-kubernetes::pod_network_latency` | by itself, after 30 s. It slows one pod of the selector | a container in the pod holds the fault, and ends it on its own timer |
| `tumult-kubernetes::pod_stress` | by itself, after 30 s. It keeps the CPU of one pod of the selector busy | a container in the pod holds the fault, and ends it on its own timer |
<!-- ends-table:end -->

## A fault that takes the target down

Some faults make the probe of the target fail by design. Such a draft does not
say that the target stays healthy. It says that the target is back in time:

| Fault | The target is down | It has to be back within |
|---|---|---|
| `pause-container` | 4 s, then the method runs `unpause-container` | 10 s |
| `kill-container` | 2 s, then the method runs `start-container` | 10 s |
| `simulate-hang`, `block-clients` | As long as `duration` says | `duration` and 10 s |

| Question | Answer |
|---|---|
| Who ends the fault when a run stops early? | The same undo is in the rollbacks. When the method did it already, it does nothing |
| What happens at the limit? | The guard, which has it as [`back_within_s`](../guides/experiment-format.md#guards-and-controls), looks once more. A target that is not healthy then halts the run |
| When is the outage over? | With the first healthy look. After that, two failed looks in a row halt the run, and one does not |
| How long is the shortest hang? | 4 s. A look waits 2 s for an answer, so a shorter one could not be seen |
| What if no look saw the outage? | The run ends `failed`, and its first step says so. The step did nothing, or the target was back before the next look. The fault is offered again |
| What if my database needs longer to start? | The run halts, and the rollback starts it. That is a finding: it was not back in time. For a larger database, a person writes the test with the time it needs |
| Is it a DR test? | No. The limit is of the guard, not a recovery target, so the run does not count for the DR tests that are due |

Two faults go on after their step: `pod_network_latency` and `pod_stress` hold
one pod of a Kubernetes workload for 30 s. Their draft waits for 35 s before it
checks the workload once more.

Redis 7 refuses `DEBUG` unless its configuration has `enable-debug-command`.
Then the step of `simulate-hang` fails and says so. `block-clients` works
without it.

For any other fault, such as latency or a connection kill, two failed looks in
a row stop the run.

## What a draft checks

A draft says that the target is healthy only when something looks at that:

| The target | The check of the draft |
|---|---|
| A database or a cache | A probe of its plugin that logs in or asks for an answer |
| An application, and the steady state of its definition has a `tumult-http::check` of the application itself | That check, with its own rules for a good answer. In the guard it waits for 2 s at most |
| An application without one | Only whether the container runs. The text says so, and that the health of the application was not looked at |

"Itself" is by the name of the host, as in the table below. A check in the
method is not used: it can wait for a failure. On the daemon, the tool policy
has to list the host of the check.

A check that can hold a secret is not used either. That is one that sends a
header or a body, has a user, a query or a fragment in its address, waits for a
text with `password`, `secret` or `token` in it, or holds 16 or more letters and
digits in a row. A short password in the text that a check waits for looks like
any other word, so no rule finds it: the draft then holds it. Do not put one
there.

## A database with a password

Your own experiment gives the password by the name of a secret. A suggested test
reuses that name:

```toon
title: orders-db takes new connections
target:
  system: orders-db
  technology: postgresql
  environment: staging
secrets:
  db:
    password:
      type: env
      key: ORDERS_DB_PASSWORD
method[1]:
  - name: kill-connections
    activity_type: action
    provider:
      type: script
      plugin: tumult-db-postgres
      function: kill-connections
      arguments:
        pg_host: orders-db.internal
        pg_user: app
        pg_database: orders
        pg_password: "${secrets.db.password}"
```

| Step | What you do | Why |
|---|---|---|
| 1 | Set `ORDERS_DB_PASSWORD` where the daemon starts | The daemon reads it when a run starts |
| 2 | `tumult tools allow-env ORDERS_DB_PASSWORD --policy <file>` | The daemon reads only what its tool policy lists |
| 3 | Register the experiment | Its database now gets suggested tests |

<!-- Screenshot to come: docs/images/3.2.0/screenshots/suggested-test-secret.png, the page of a suggested test for a database with a password: the button Start this test, and which variable it reads. -->

Without step 2 the page says so, and has the command:

<!-- Screenshot to come: docs/images/3.2.0/screenshots/suggested-test-not-listed.png, the page of a suggested test that cannot start yet: the tool policy does not list its variable, and the page has the command that allows it. -->

| Rule | What it means |
|---|---|
| Only a name | Tumult keeps the name of the variable or the path of the file. No draft, page or log holds the value |
| One step | The address, the port, the user, the database and the secret come from the same step. A secret never goes to another server |
| Only the whole reference | `${secrets.db.password}` alone, and declared. A password that is written out gets no draft |
| Told before the start | The page of the test says what it reads. When the tool policy does not list it, the page has the command, and the test does not start |
| The same for all | MySQL and Redis work the same way, and so does a [secret file](../guides/variables-and-secrets.md) |

## Why a fault is worth a run

Seven rules read the lake and the graph. A suggestion lists each rule that
fired, with its inputs. The most urgent rule comes first.

| Rule | It fires when | Inputs it shows |
|---|---|---|
| `finding-without-retest` | The last judged run of the fault on the target failed, and no run passed since. | `last_status`, `last_started_at_ns` |
| `alerted-without-test` | [Alerts or incidents of another tool](../guides/alert-to-test.md) showed a symptom on the target that this fault repeats, and no such run passed since. | `symptom`, `alerts`, `open`, `first_started_at_ns`, `last_started_at_ns`, `alert_names_from_outside`, and `incidents` and `open_incidents` when there are some |
| `slo-without-experiment` | The target has an SLO in use that no run has measured. | `slos` |
| `dependency-without-fallback` | Other services depend on the target, and no run on it has passed. | `dependents` |
| `peak-without-load-test` | The telemetry shows a busy minute of an HTTP service, 60 requests or more, and no run put a load on it. | `requests_in_a_minute`, `minute_at_ns`, `latency_p95_ms` |
| `never-tested` | No run tested the fault on the target. | `runs` |
| `tested-long-ago` | The last run of the fault is more than 30 days older than the newest run in the lake. | `days`, `last_started_at_ns`, `as_of_ns` |

No rule reads a clock. "Long ago" counts from the newest run in the lake. A run
that ended before its fault, or was broken off, tested nothing. It answers no
rule: the fault is offered as before.

## What a draft holds

| Part | What the generator puts in |
|---|---|
| Fault | One step of the function, with only the arguments it declares |
| Steady state | A probe that fits the target, with the answer of a healthy target. For PostgreSQL it logs in as the user of the fault |
| Guard | The same probe; two misses in a row stop the run. For an [outage by design](#a-fault-that-takes-the-target-down) it waits until the target has to be back |
| Rollback | The undo of a fault that lasts until it runs, once more after the one in the method, run only once the method started |
| Target | The system, technology and environment of the node |
| Title | What the test does, in the words of the suggestion |
| Blast radius | What the test acts on, what it does, and how that ends |
| Timeouts | 120 seconds for a script fault, 10 for a script probe; a native step uses the timeout of its tool |

A draft is offered only when all of these hold:

| Check | What it means |
|---|---|
| Valid | It passes `tumult validate` |
| Arguments | It passes the argument checks before a run |
| Tool policy | It passes the tool policy of the CLI with no policy file |
| No shell, no secret value | It holds no `process` step. It names a secret, and never holds its value |
| Not this machine | The node's recorded host is not the machine that runs Tumult, such as `localhost` or a loopback address. A fault aimed at a named container still fits |

A run of a draft is T3 until an admin binds it to an environment. The
environment and the tier come from the definition, and the suggestion
says so.

A draft of `pause-container` or `kill-container` stays T3 when it is bound:
the undo in its method is a second kind of action, and the tier counts kinds.

## Make a draft of a suggestion

Each suggestion has a `summary`: what the test does, when it passes, and its
steps. The API, the pages, `tumult recommend` and the tools for agents show the
same words, made from the values of the test.

On the daemon, a person reads a suggested test on its page, and nothing is kept.
**Start this test** makes the draft and asks for its run. An agent makes the draft
first, so that a person can read it. The page of a draft shows the same, and
further down who asked for it.

The title of a draft is what the test does, such as "Freeze orders-db for 4
seconds". Its description and its blast radius are in plain words too. Only the
steps have the names of their functions.

| Question | Answer |
|---|---|
| Two drafts have one title | They stay two. A draft has its own id, and a run belongs to a draft by its text and its environment. The page of a draft names its environment |
| What still goes by the title | The scores and the finding of a failed run, the ChaosGraph, `tumult recommend` and the link of an incident to a test. Runs with one title count there as runs of one test, and a score is also for one target and one environment |
| Another value, such as 20 seconds | Another title, so another test in these places |
| A draft that an older version made | It keeps its text, its title and its runs. Ask for the test again, and the next version has the plain title |

A caller may set how hard or how long a fault acts, and nothing else:

| Fault | Value | Range |
|---|---|---|
| `tumult-db-postgres::exhaust-connections` | `connection_count` | 1 to 500 |
| `tumult-db-postgres::exhaust-connections` | `duration` | 1 to 60 s |
| `tumult-db-postgres::inject-latency` | `latency_ms` | 1 to 60000 ms |
| `lock-table` of PostgreSQL and MySQL | `duration` | 1 to 60 s |
| `tumult-db-redis::block-clients` | `duration` | 4000 to 20000 ms |
| `tumult-db-redis::simulate-hang` | `duration` | 4 to 20 s |
| `kill-connections` of PostgreSQL and MySQL | `only_idle` | `true` or `false` |

## How many suggestions you get

`tumult recommend` shows the 10 most urgent suggestions. The generator
ranks every fault first, then writes drafts until the limit is full.

| Name | Where | What it is |
|---|---|---|
| `--limit` | The command line | How many suggestions to show, 1 to 50 |
| `limit` | The MCP tool | The same |
| `candidates_total` | The JSON output | The count of faults a rule fired for |
| `not_offered` | The JSON output | The faults met before the limit filled, at most 50, each with its reason |

## How good the suggestions are

A test builds a node for each shipped example with one fault, asks the
generator, and checks that one suggestion has the same function, aims at
the same target and probes with the same plugin. Today 6 of 36 match.
Each miss has a kept reason, and the score cannot drop below its floor.

## Next

- [Suggested experiments in depth](suggested-experiments-in-depth.md): how a draft
  finds its target, the size of a load, and who sees what
- [From an alert to a passed test](../guides/alert-to-passed-test.md): one of them
  in six pictures

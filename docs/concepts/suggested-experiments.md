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
killed, and the undo can not tell.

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

- **The same undo is in the rollbacks too.** A run that stops early undoes the
  fault there. When the method did it already, it does nothing.
- **The text of the draft names the limit.** The guard has it as
  [`back_within_s`](../guides/experiment-format.md#guards-and-controls). At the
  limit the guard looks once more. A target that is not healthy then halts the
  run, however long one look takes.
- **The outage is over with the first healthy look.** After that, two failed
  looks in a row halt the run, and one does not.
- **A hang is long enough to be seen.** A look waits 2 s for an answer, so the
  shortest hang that a caller may set is 4 s.
- **An outage that no look saw is no pass.** The run ends `failed`, and its
  first step says that the outage was not seen. The step did nothing, or the
  target was back before the next look. The run shows nothing, and the fault
  is offered again.
- **A target that needs longer to start halts the run.** That is a finding: the
  target was not back in time, and the rollback starts it. For a larger
  database, a person writes the test with the time it needs.
- **It is no DR test.** The limit is of the guard, not a recovery target, so
  the run does not count for the DR tests that are due.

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

## How a draft reaches the target

A draft reaches the target as the registered steps do: by the same container or
host, port and database, as the same user, with the same container runtime. The
manifests of the plugins say which arguments these are: every function that
aims by the same argument takes them, a probe among them.

| The registered steps | What you get |
|---|---|
| One definition names no user, another of the same server does | The user of the other one, and the draft names its source |
| Two definitions name another user each | Each draft has the user of its own definition, and says who names another |
| A definition names none, and the others disagree | No draft of a fault that needs it, with the reason |
| They get in with a password | No draft of a fault that needs it: a person writes the file |
| They take the value from the configuration or a secret | The same |

### Whose a server is

A definition can act on another system than its own. The one of an application
can pause its database, and the drill of a database can look at a client. So a
draft takes a container or a host only when it is known to be the target:

| What the registered definitions say | What you get |
|---|---|
| It has the name of the system, also with the number of a replica: `app`, `app-1` or `app_1` for `app`. The name of a host ends at its first dot: `app.lab` | A draft |
| A Docker Compose project is in front of that name, and a number behind: `shop-app-1` for `app` | A draft, when nothing else can be meant |
| Two projects have that name: `shop-app-1` and `pay-app-1` | No draft: it is not clear which one is `app` |
| Two replicas of one service: `shop-app-1` and `shop-app-2` | A draft for the first one that the experiment names |
| Another name is in front and no number behind: `payments-app` | It can be another service. No draft for `app` |
| The name has anything else behind it: `app-db-1` or `app-replica` | It is another service. No draft for `app` |
| A tool made for the technology of the system works in it, as a query does in a database | A draft, unless the experiment also names a server with the name of the system: then that one |
| Another system of the same environment has its name or works in it | No draft here. The reason names the other system |
| Two systems work in it | No draft for either: it is not clear whose it is |
| A step only acts on it or looks at it, and the name says nothing | No draft. Register an experiment whose target it is |

A container and a host are one server only when they have the same name. Two
ports of one host are two servers, and a step that names no port reaches the
default one.

What it takes to connect comes from one step: the server, the port, the
database and the user. When another step gives the same values and more, the
draft takes all of that step, also from another definition. It never puts the
values of two steps together.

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

## A load from the busiest minute

An HTTP service gets a load, not a fault. The generator reads the server
spans of the 30 days before its newest request and takes the busiest minute.
A minute in which a run of Tumult put a load on something does not count.

| Part of the load | Where it comes from |
|---|---|
| Address | The URL a registered definition puts a load on, else the one of the service that a step checks. No draft when it holds a user, a query, a fragment or a part that looks like a key: these can be a secret |
| Rate | The requests a second of that minute, rounded up: `max_rps`. The load tool never sends more |
| Users | The requests a second times the time one took on average, rounded up. 1 to 200 |
| Length | 120 s, or what the caller sets with `duration_s`: 60 to 600 s |
| Rise | 30 s, from one user |
| Objectives | At most 1 % errors, and a 95th percentile of at most twice that of the minute |

An example: 1200 requests in a minute are 20 a second. Each took 0.3 s, so six
users give about the same traffic, and never more than 20 requests a second.
One address gets all of it. In the minute itself the requests went to every
address of the service, so the load is no copy of it, and the blast radius says
so. The tool is `oha`, and the file passes the checks of any load profile.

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
| No shell, no secret | It holds no `process` step and no secret |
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

## What a user with environments gets

A user who sees only some environments gets an answer that nothing else
changes:

| What the generator reads | What counts for this user |
|---|---|
| Runs, SLOs, busy minutes and loads | Those that name one of these environments |
| Definitions | The newest version for each of these environments |
| Declared dependencies | None. The declared topology names no environment, and the Star Map hides it from this user too |

Everyone who sees the environment of a draft may read it. So a draft is the one
that a user with this environment alone would get, with one exception. "Long ago"
compares the last run of the fault with the newest run in all the environments
its maker sees. The draft does not say when or where that newest run was. See
[From a question to a lesson](../guides/ai-agents.md#from-a-question-to-a-lesson).

## How many suggestions you get

`tumult recommend` shows the 10 most urgent suggestions. The generator
ranks every fault first, then writes drafts until the limit is full.

| Name | Where | What it is |
|---|---|---|
| `--limit` | The command line | How many suggestions to show, 1 to 50 |
| `limit` | The MCP tool | The same |
| `candidates_total` | The JSON output | The count of faults a rule fired for |
| `not_offered` | The JSON output | The faults met before the limit filled, at most 50, each with its reason |

## Text from the lake is data

A name in a definition or a run title, such as a system or a container,
is data. Where Tumult reads it, it removes escape sequences and every
hidden character: controls, format marks such as bidi and zero width,
line and paragraph separators, private and unassigned code points, and
variation selectors. It cuts each
name to 128 characters. A draft never carries a name that needed this, or
one with `${`, which a run would fill in.
The agent prompt puts the suggestions in a block marked as data. Each
value there is a quoted JSON string, one per line with its field name, so
no name can end the block.

## Who sees the suggestions

Suggestions read every registered definition in the lake. On the command
line, the person at the lake sees them all. Over MCP, `tumult_recommend`
needs the operator role, and an operator sees the suggestions for every
environment in the lake. `tumult_suggest_experiments` keeps them to the
environments of its user: a definition, a run or an SLO of another one
changes nothing in the answer. The declared topology names no environment,
so its dependencies count only for a user who sees every environment.

A run or an SLO that names another environment than the target is no reason
for a fault there.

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

## How good the suggestions are

A test builds a node for each shipped example with one fault, asks the
generator, and checks that one suggestion has the same function, aims at
the same target and probes with the same plugin. Today 6 of 36 match.
Each miss has a kept reason, and the score can not drop below its floor.

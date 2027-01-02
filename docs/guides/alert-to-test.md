---
title: From an alert to a test
parent: Send telemetry
grand_parent: Guides
nav_order: 8
summary: "Tumult suggests a test that repeats what an alert saw, and a person starts it"
---

# From an alert to a test

An alert says what went wrong today. Tumult suggests a test that repeats it,
so you can see whether your service copes next time.

```mermaid
flowchart TD
    accTitle: From an alert to a test
    accDescr: An alert on a service that a registered experiment names is looked up in a fixed table. A symptom with a fault leads to a suggested test. A person reads the test and starts it. An alert that came during a run, or that has no fitting row, leads to no test, and the page says why.
    A[Alert] --> R{Came during<br/>a run of Tumult?}
    R -->|yes| D[Proof that your<br/>monitoring saw it]
    R -->|no| T{Table: symptom<br/>and kind of service}
    T -->|a fault fits| S[Suggested test]
    T -->|none fits| W[No test, and why]
    S -->|a person| F[Read what it does<br/>and why]
    F -->|a person| X[Run, by the normal rules]
```

A fixed table decides, and no model. A suggestion never starts by itself. It
repeats the **symptom**. It does not say what caused the alert.

> New here? [From an alert to a passed test](alert-to-passed-test.md) shows it in
> six pictures, in the demo.

## An example

`PostgresqlDown` fires on `orders-db` in `staging`. A registered experiment names
that service and its container. So **Resilience** says:

> **Stop orders-db without warning, and start it again after 2 seconds**<br/>
> It must be back within 10 seconds. Suggested by 3 alerts in staging, the
> last 5m ago.

| Step | What you do | What happens |
|---|---|---|
| 1 | Press **See the test** | You read what it does, why, and what may feel it. A look keeps nothing. **Alerts** has the same link |
| 2 | Press **Start this test** | Tumult keeps it as a draft in your name and asks for the run |
| 3 | Approve the run | Outside production you may approve your own. In production another person does |
| 4 | Read the run | The container stops, starts again, and is back in time, or not |

When it passes, the suggestion is gone. When the alert fires again, it returns.

![The page of a suggested test: when it passes, the button Start this test, why, and what it does step by step](../images/3.1.4/screenshots/suggested-test.png)

A Viewer reads the same page, without the button.

## Where a suggestion comes from

| Source | How |
|---|---|
| An alert that a tool sent | [Receive alerts](receive-alerts.md), with [rules to copy](warn-before-a-limit.md) |
| An alert that Tumult read | [Connect Tumult to your tools](../operate/connect-your-tools.md) |
| An incident of PagerDuty or incident.io | [By its title](../operate/incidents-of-your-tools.md#from-an-incident-to-a-test) |
| A post-mortem, once you confirm what went wrong | [Read the cause from a post-mortem](odd-behaviour.md#read-the-cause-from-a-post-mortem) |
| A forecast that a service will pass its limit | [The test to run before that](odd-behaviour.md#the-test-to-run-before-that), on the page **Alerts** |

## When an alert leads to a test

| Rule | What to do when it does not hold |
|---|---|
| The alert names a service | Add the label `service` to the rule of the alert |
| A registered experiment has that service as its target, by the same name and in the same environment | Register one |
| For a test of a database: one step of that experiment gives its address, and its password, if it has one, [from a declared secret](../concepts/suggested-experiments.md#a-database-with-a-password) | Put both in one step, and move the password to a variable |
| The table below knows the symptom | Add the label `tumult_symptom` to the rule, with a name of the table |
| The symptom has a test for this kind of service | Do what the page says |
| It came during no run of Tumult | Nothing: it shows the [time to detect](receive-alerts.md#alerts-during-a-test) |
| No run since the last alert passed with a test of this symptom | Nothing |

Open an alert on the page **Alerts** to read why it has no test, and what to
do.

- **The same alert again** raises the count. It makes no second suggestion.
- **Alerts with other names** and the same symptom on one service are one
  suggestion too.
- **An alert and an incident** of the same trouble are one suggestion.
- **An old alert** no longer counts when it started more than 30 days before
  the newest one.

## Symptoms and tests

Tumult reads the words in the name of the alert: `KubePodNotReady` and
`pod not ready` are the same. The longest match wins. The label
`tumult_symptom`, such as `tumult_symptom: down`, comes before the name.

<!-- symptoms:start -->
| `tumult_symptom` | The alert says | Words in its name, such as | Test |
|---|---|---|---|
| `down` | it went down, or restarts again and again | down, crash looping, crash loop, crashlooping | container: `tumult-containers::kill-container` |
| `hangs` | it does not answer, or is not healthy | not ready, unhealthy, not healthy, unresponsive | redis: `tumult-db-redis::block-clients`<br/>container: `tumult-containers::pause-container` |
| `connections-full` | it has too many connections | too many connections, max connections, max connections reached, connections exhausted | postgres: `tumult-db-postgres::exhaust-connections` |
| `connections-lost` | it loses connections | connection lost, connections lost, lost connection, lost connections | postgres: `tumult-db-postgres::kill-connections`<br/>mysql: `tumult-db-mysql::kill-connections` |
| `slow-queries` | its queries are slow | slow queries, slow query, query slow, queries slow | postgres: `tumult-db-postgres::inject-latency` |
| `locks` | its queries wait for a lock | dead lock, dead locks, deadlock, deadlocks | postgres: `tumult-db-postgres::lock-table`<br/>mysql: `tumult-db-mysql::lock-table` |
| `traffic` | it gets more traffic than usual | high traffic, traffic high, traffic spike, maxed out | http-service: `load::oha` |
| `slow` | it answers slowly | slow, slowness, latency, high latency | postgres: `tumult-db-postgres::inject-latency`<br/>k8s-workload: `tumult-kubernetes::pod_network_latency` |
| `cpu` | it is short of CPU | high cpu, cpu high, cpu load, cpu usage high | k8s-workload: `tumult-kubernetes::pod_stress` |
| `memory` | it is short of memory | out of memory, high memory, memory high, memory usage high | None. The tools that take memory from a container leave their limit or their load in place when a run is broken off, and in a pod only a person can say how much is safe to take |
| `disk` | its disk is full or slow | disk full, disk space, out of disk space, disk pressure | None. Tumult fills a disk in the folder of a rehearsal only, never the one of a service |
| `network` | its network is cut or loses data | network errors, network receive errors, network transmit errors, network unavailable | None. The network tools act on the machine that runs Tumult, or leave their rule in place when a run is broken off |
| `dns` | names are not found, or found slowly | dns, dns error, dns latency, servfail | None. The DNS tools act on the machine that runs Tumult, not on one service |
| `replication` | a copy of its data is late, or another server leads | replication lag, replica lag, replication broken, replication slot | None. A failover changes which server leads, so a person plans it |
| `queue` | messages wait in a queue | consumer lag, consumer group lag, group lag, queue length | None. The Kafka tools need a consumer group, or act on the machine that runs Tumult |
| `certificate` | a certificate ends, or has ended | certificate, certificates, cert, certs | None. A certificate test needs the file of one certificate, which an alert does not name |
| `clock` | its clock is wrong | clock skew, clock drift, time drift, clock not synchronising | None. The clock tools change the time of one command, not the clock of a service |
| `errors` | it answers with errors | error rate, high error rate, error rate high, 5xx | None. Errors have many causes, and the alert does not say which. A test of the wrong one would show nothing |
| `change` | a change of it did not go well | rollout stuck, not rolled out, rollout failed, deployment failed | None. No tool of Tumult repeats a bad change |
<!-- symptoms:end -->

The fault of each test ends by itself or has an undo. See
[How each fault ends](../concepts/suggested-experiments.md#how-each-fault-ends).

## Put a suggestion away

Press **Put away** on the page Resilience and give a reason. The suggestion
goes under **put away**. It comes back when it happens again after that,
and then says who put it away and why.

## Agents

`tumult_suggest_experiments` lists these tests with the others, under the rule
`alerted-without-test`. The field `summary` has the words of the page. The names of the alerts are in one field,
`alert_names_from_outside`: cut, without hidden characters, and in no sentence
of Tumult. A draft holds none of them. An agent cannot put a suggestion away.

## Read them with the API

```bash
curl -H "Authorization: Bearer $TUMULT_DAEMON_TOKEN" \
  "$TUMULT_DAEMON_URL/api/alerts/suggestions?environment=staging"
```

`test.summary` has the two lines of a suggestion. `GET /api/candidates/{id}` with
its `candidate` gives the whole test, and `POST /api/drafts` makes the draft. See the
[HTTP API](../reference/http-api.md#star-map-scores-and-risks).

## What was tested

Each row of the table goes from an alert to a draft in a test, on a real lake.
The runs of these tests use a stand-in for the target. No test ran against a
Kubernetes cluster.

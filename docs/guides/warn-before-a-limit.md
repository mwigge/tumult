---
title: Warn before a limit is reached
parent: Send telemetry
grand_parent: Guides
nav_order: 7.5
summary: "Three alert rules for Prometheus and Grafana to copy, what each one misses, and the test that Tumult suggests for them"
---

# Warn before a limit is reached

Your service gets slower. Will you hear of it before your users do? Copy a rule
into Prometheus or Grafana, and see its alert in Tumult with a test to run.

```mermaid
flowchart LR
    accTitle: From a slow service to a test
    accDescr: The service sends how long its answers take to Prometheus. Three rules look at the slowest 5 percent. Past the limit says it has happened. The early line says it is slower than usual. The prediction says the limit is expected within 30 minutes. Each alert goes to Tumult, which suggests one test for the service, and a person starts it.
    M[How long<br/>answers take] --> E[Past the early line]
    M --> P[Limit expected<br/>in 30 minutes]
    M --> L[Past the limit]
    E --> A[Alerts in Tumult]
    P --> A
    L --> A
    A --> T[One suggested test,<br/>a person starts it]
```

## 1. Choose a rule

**Begin with the early line**, next to the rule for the limit. It is easy to
understand, and in [our small test](#how-good-is-this) it did well on a calm service. Add the
prediction later, if you miss something.

| Rule | Good at | Misses, or gets wrong | How early |
|---|---|---|---|
| `HttpSlowPastLimit` | Jumps, and everything else that lasts | Never early | 5 minutes after |
| `HttpSlowPastEarlyLine` | Slow climbs of a calm service | Stays on when a climb stops between the line and the limit. Warns often when the service is restless | 40 minutes before, in the slow climb of the test file |
| `HttpSlowLimitExpected` | Steady climbs of about an hour, also of a restless service | Jumps and fast climbs. Wrong for some minutes when a climb or a jump stops just under the limit | 25 minutes before, in the same climb |

A prediction can be wrong, so its text says "expected". It goes away when the
numbers no longer say it, after 10 more minutes. Do not wake anybody for it.

> **No rule sees a jump coming.** No warning does not mean that all is well.

## 2. Copy it

| You have | Copy | To |
|---|---|---|
| Prometheus 2.42 or newer | [`examples/alerts/prometheus-rules.yml`](https://github.com/mwigge/tumult/blob/main/examples/alerts/prometheus-rules.yml) | A file that `rule_files` of `prometheus.yml` names |
| Grafana 13 | [`examples/alerts/grafana-rules.yml`](https://github.com/mwigge/tumult/blob/main/examples/alerts/grafana-rules.yml) | The folder `provisioning/alerting` of Grafana |

Both read `http.server.request.duration`, the standard metric of OpenTelemetry.
Prometheus calls it `http_server_request_duration_seconds`.

| The rules expect | If yours differs |
|---|---|
| The service in the label `job`, as `checkout` or `shop/checkout` | Write your label in place of `job` |
| One environment in each Prometheus | Add `job=~"..."` or your label for the environment to the metric, or staging and production become one number |
| Steps of the histogram near your limit | See [Mind the steps](#mind-the-steps) |

## 3. Set the limit

Look up the usual value first. Ask Prometheus, once the rules have run for a day
or more:

```text
quantile_over_time(0.5, service:http_server_request_duration_seconds:p95[1w])
```

| Value | How | Example |
|---|---|---|
| Usual | The answer to the question above | 0.12 |
| Limit | What you promised, such as your [objective](slis-and-slos.md) | 0.25 |
| Early line | Two thirds of the way from usual to the limit | 0.12 + 0.65 × 0.13, so about 0.2 |

In Prometheus, each service has two lines. Copy them for the next service. A
service with no limit gives no alert.

```yaml
- record: service:http_server_request_duration_seconds:limit
  expr: vector(0.25)
  labels:
    service: checkout
- record: service:http_server_request_duration_seconds:early_line
  expr: vector(0.2)
  labels:
    service: checkout
```

In Grafana, change the numbers in the rules. The top of the file says which.

### Mind the steps

Prometheus does not keep each answer. It counts how many were faster than some
steps, and the standard ones near here are 0.1 and 0.25 seconds. When every
answer takes 0.11 seconds, it can only say "between 0.1 and 0.25", and reads
0.24. The early line then warns of a calm service, and a climb looks like a jump.

Give the metric closer steps around your limit, in the SDK of your service:

```text
0.05, 0.1, 0.125, 0.15, 0.175, 0.2, 0.225, 0.25, 0.3, 0.5, 1, 2.5
```

## 4. Test it

`promtool` comes with Prometheus. It plays made-up readings to the rules and
checks when each one fires. In the `tumult` folder:

```bash
docker run --rm -v "$PWD/examples/alerts:/rules:ro" --entrypoint promtool \
  prom/prometheus:v3.17.0 test rules /rules/prometheus-rules.test.yml
```

It ends with `SUCCESS`. The test file also holds what the rules miss:

| Made-up readings | Past the limit | Early line | Prediction |
|---|---|---|---|
| Calm | Silent | Silent | Silent |
| Slow climb, past the limit after 130 minutes | After | Before | Before |
| Fast climb, past the limit after 13 minutes | After | **Too late** | **Silent** |
| Jump that stays | After | **Too late** | **Silent** |
| Jump that goes back after 10 minutes | After | **Too late** | Silent |
| Climb that stops half way | Silent | Silent | Silent |
| Climb or jump that stops just under the limit | Silent | Warns, and stays on | **Wrong** for some minutes |

Did you change a limit? Then change the readings of the test too. Grafana has no
such test: its file holds the same rules, for one service.

## 5. See it in Tumult

1. [Connect the sender](receive-alerts.md#2-connect-the-sender), or let Tumult
   [read your Grafana](../operate/connect-grafana.md).
2. Open **Alerts**. Each alert has its service, its summary and its test.
3. Press **See the test**, read it, and start it when you like.

The label `tumult_symptom: slow` tells Tumult what the alert is about. So all
three alerts on one service lead to **one** suggestion.

| Your service, as a registered experiment names it | The test |
|---|---|
| Runs on Kubernetes | The network of one pod gets slower for 30 seconds |
| Is a PostgreSQL that the experiment reaches by its address, with no password or with one [from a declared secret](../concepts/suggested-experiments.md#a-database-with-a-password) | One slow query |
| Is a PostgreSQL whose password is written out in the step | None, until you move the password to a variable. The page says how |
| Something else, such as a container | None. The page says why, and what to do |

The name of the service in the alert must be the one in the experiment. More in
[From an alert to a test](alert-to-test.md#when-an-alert-leads-to-a-test).

## How good is this?

We measured rules like these on a recording. It is a small proof.

| What | The numbers |
|---|---|
| Real | 28 hours of one demo shop on one machine: three services, no errors, no planned fault, no weekend |
| Made up | The climbs and jumps that were laid over those readings, to count what is seen in time |
| Early line | On checkout, a calm service, a line at 65 % of the way kept every goal we had set. On all three services together, a line at 60 % gave 3 wrong warnings and 25 right ones |
| Straight line | No wrong warning and 9 right ones. It saw 179 of 206 made-up climbs of one hour early enough, but 7 of 221 of half an hour |
| Jumps | 0 of 34 real jumps were seen before |

**These numbers are not the numbers of the rules above.** The recording was
read minute by minute, and its straight line was the middle slope of all pairs of
readings. Prometheus reads the last 5 minutes, and its `predict_linear` is a line
of least squares, which one odd reading moves more. No wrong warning in 28 hours
does not prove that there is none in a week.

Count for yourself: let the rules run for two weeks with no one woken, and compare
their alerts with what happened.

## Next

- [Receive alerts](receive-alerts.md): the token, the sender and what is kept
- [From an alert to a test](alert-to-test.md): every symptom and its test
- [See odd behaviour early](odd-behaviour.md): what Tumult itself expects for the
  next seven days

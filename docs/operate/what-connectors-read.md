---
title: What Tumult reads and sends
parent: Connect Tumult to your tools
grand_parent: Operate
nav_order: 7
summary: "What a connector reads from your tool, how often and for how long it is kept, what goes back, and how to watch it"
---

# What Tumult reads and sends

A connector reads only what `read` names in the
[connectors file](connectors-file.md). Traces, logs and single values stay in
the tool.

![The data model of alerts, incidents, causes and suggested tests, with the lake tables and the pages that show them](../images/3.0/diagrams/model-alerts-incidents.svg)

## What Tumult reads

A number that the tool does not have stays empty.

| `read` | What comes | Where you see it | Kept |
|---|---|---|---|
| `services` | Each service the tool saw: requests a second, share of errors, p99 | Star Map, under **Seen by** | The numbers of the last window. 5,000 services at most, each for 90 days after it was seen last |
| `calls` | Which service calls which service or database, with the same numbers | Star Map, on the arrow | The same, 20,000 calls at most |
| `alerts` | The alerts that are open now, 1,000 at most | Page **Alerts**, and the panel Detection of a run | One row for each alert, from its start to its end |
| `incidents` | The open incidents and those of the last 30 days, with their post-mortems, 1,000 at a time. For incident.io: what changed in the last 30 days | Page **Incidents** | One row for each incident. An update in the tool changes it |
| `metrics` | Two series: requests a second (spans a second from SigNoz) and p99, as the lowest, the mean and the highest value of each hour | Page **Performance**: [what is odd and what will reach a limit](../guides/odd-behaviour.md) | 50 services and 2,400 rows a day at most, for 400 days |

An example of each, from the lake:

```bash
tumult analyze --query "SELECT source, service, calls_per_s, error_share, p99_ns FROM outside_services ORDER BY service LIMIT 3"
```

The tables: [`outside_services`](../reference/lake/telemetry.md#outside_services)
and the ones after it.

<!-- Screenshot to come: docs/images/3.1.4/screenshots/starmap-seen-by.png, the drawer of a service on the Star Map: which tool saw it, when, and what it measured. -->

## How often

| What | How often |
|---|---|
| Most tools | Every 5 minutes, one question at a time |
| Dynatrace | Every 15 minutes |
| Metrics | Once an hour |
| Post-mortems | 20 at a time. The same one again after an hour, for 30 days |
| After a stop of `tumultd` | It goes on where it was, for a day at most. Incidents are read for the whole time |
| After a failure | It waits longer each time, 15 minutes at most, or as long as the tool asks. What it knew stays, with its age |

`every_minutes` changes the pace. The largest set, 5,000 services with 20,000
calls read every 5 minutes, made the lake 4 MB larger in a day.

## What Tumult makes of it

| Question | Answer |
|---|---|
| Does it change what a person declared? | Never. And the numbers of two tools are never added up |
| Which environment is it? | The one in the file, for all services of the key. When one tool holds staging and production, both show under it |
| Which services have series? | Those that a run tested, that a [topology](../guides/chaosgraph.md#declare-your-topology) declares, or that send spans to Tumult in the same environment |
| What is missed? | An alert that starts and ends between two questions. Send the [messages](../guides/receive-alerts.md) too when that matters: an alert of SigNoz or Grafana that comes both ways is one alert |

## When an alert ends

| Case | What happens |
|---|---|
| The tool no longer lists it | It ends, at the time Tumult asked |
| Dynatrace, and it began more than 7 days ago | It ends when Dynatrace says that its problem is closed. When Tumult could not read Dynatrace for 7 days after that, the alert stays open |
| You take the connector out of the file | An open alert is `unknown`: nobody told Tumult that it ended. It leads to no test, and the page says when it was last read. An open incident too |
| You put it back, with the same name and environment | It is open again or ends, as the tool says |
| The alert also came as a message | It stays open, since a message can end it |
| The file was refused | No alert changes |

## What goes back

With `write_back = true` each finished run of the environment goes to the tool,
usually within a minute, with its start and its end.

- Tumult notes each run that the tool took, so a restart sends none again. When
  the daemon stops in the moment between the answer and its note, it tries that
  run once more.
- The first time, the runs of the last day go out.
- What goes out is the whole list in the part of your tool: no output, no error
  text, no variable and no person. The link to a run needs `kronika_url`.
- Tumult never writes a silence and never changes a rule or an alert.

## Watch a connector

The page **Alerts** in Krönika has a line for each connector.

| State | What it means | What to do |
|---|---|---|
| `unknown` | Something was not tried yet | Wait a minute |
| `up` | Every last try went well | Nothing. A note says when the answer was only a part |
| `degraded` | The last try of something failed, or it is late | An Operator reads why beside it |

| Metric on `/metrics` | Labels |
|---|---|
| `tumultd_connector_tries_total` | `connector`, `feed`, `result`: `good` or `failed` |
| `tumultd_connector_last_good_ns` | `connector`, `feed` |

The SLI is the share of good tries. A good start is 99 % over 28 days, since a
tool of yours has upgrades and pauses of its own:

```text
sum by (connector) (rate(tumultd_connector_tries_total{result="good"}[1h]))
/ sum by (connector) (rate(tumultd_connector_tries_total[1h]))
```

A tool that is away does not make `tumultd` unready, and it stops no run.

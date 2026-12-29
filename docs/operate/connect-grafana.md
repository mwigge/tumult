---
title: Connect Grafana
parent: Connect Tumult to your tools
grand_parent: Operate
nav_order: 2
summary: "Read the alerts of Grafana, and the services, calls and metrics of its Tempo, and mark each finished run on your dashboards"
---

# Connect Grafana

Works with your own Grafana, and by its documents with Grafana Cloud. Tested with
Grafana 13.4.1, Tempo 2.9.4 and Prometheus 2.51, not with Grafana Cloud.

```mermaid
flowchart LR
  accTitle: Tumult and Grafana
  accDescr: Tempo counts the spans and writes the numbers to a Prometheus or a Mimir. tumultd asks for them through Grafana, and reads the alerts of Grafana itself. With write back, each finished run is one annotation in Grafana.
  Tempo -->|counts spans| P[Prometheus or Mimir]
  P --> G[Grafana]
  G -->|"alerts, services,<br/>calls, metrics"| T[tumultd]
  T -->|one annotation a run| G
```

## 1. Make the key

Open **Administration**, **Users and access**, **Service accounts**. Make an
account with the role below, and a token for it. The token is the key. A token of
an access policy of Grafana Cloud does not work here.

| The key should | Least role | With custom roles, in Grafana Cloud and Enterprise |
|---|---|---|
| Read | Viewer | Viewer |
| Mark runs | Editor. It may change dashboards and alert rules too | `annotations:read` and `annotations:create`, for `annotations:type:organization` |

## 2. Write the entry

Your own Grafana and Grafana Cloud differ only in `url` and in the key.

```toml
[[connector]]
name = "grafana-team"
kind = "grafana"
url = "https://team.grafana.net"
environment = "staging"
key_file = "/home/you/.tumult/keys/grafana"
read = ["alerts", "services", "calls", "metrics"]
write_back = true
write_key_file = "/home/you/.tumult/keys/grafana-write"
kronika_url = "https://tumult.example.com"
```

Then [check it and start the daemon](connect-your-tools.md#connect-a-tool).

## 3. Show your runs on a dashboard

A run is one annotation, from its start to its end. It belongs to no dashboard.

1. Open the settings of the dashboard, then **Annotations**.
2. Add a query: data source **-- Grafana --**, filter by **Tags**, tag `tumult`.

| Part of the annotation | Value |
|---|---|
| Text | The name of the run, its environment, service, kind of fault and outcome, and a link to its page in Krönika |
| Tags | `tumult`, `tumult-run:<id>`, `environment:<name>`, `service:<name>`, `fault:<kind>`, `outcome:<how it ended>` |

- Everybody who sees the dashboard sees the runs, also on one you share.
- Tumult looks for the tag with the id of the run first, so a restart makes no
  second mark.

## What each part needs

| `read` | Needs | Without it |
|---|---|---|
| `alerts` | Rules of Grafana itself. Alerts of a Mimir or Prometheus of their own are not read: [send those](../guides/receive-alerts.md) | No alert |
| `services`, `metrics` | Tempo with the processor `span-metrics` | A note, and no failure |
| `calls` | Tempo with the processor `service-graphs` | A note, and no failure |

See [how to turn the processors on](https://grafana.com/docs/tempo/latest/metrics-from-traces/).

| Question | Answer |
|---|---|
| Which data source is asked? | The one that Tempo names for its service map, else the default Prometheus, else the only one. `metrics_source` names another |
| Why has a service no numbers? | It took no request. One that only calls others has none |
| Why is there no p99? | It needs classic histograms. The steps of Tempo start at 0.1 s, so a shorter call has no p99 on the Star Map: nobody measured it |

## What Grafana costs

At the default pace, all four parts take 99 requests an hour, or 2,376 a day.
A finished run takes two more.

| `read` | Requests |
|---|---|
| `alerts` | 1 every 5 minutes |
| `services` | 3 every 5 minutes |
| `calls` | 4 every 5 minutes |
| `metrics` | 3 an hour |

Grafana Cloud also counts the samples that a question reads, and gives 20
million units a month for each series, at 10 units a sample. With a sample a
minute, Tumult reads each series of Tempo about 100,000 times a month. That is 1
million units, 5 % of the
[allowance](https://grafana.com/docs/grafana-cloud/platform/pricing-and-usage/metrics/#fair-use-query-allowance).

## Next

- [What Tumult reads and sends](what-connectors-read.md)
- [Send alerts with a webhook](../guides/receive-alerts.md): for the rules of a
  Mimir or a Prometheus

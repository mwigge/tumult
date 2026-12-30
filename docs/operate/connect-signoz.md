---
title: Connect SigNoz
parent: Connect Tumult to your tools
grand_parent: Operate
nav_order: 1
summary: "Read the services, calls, alerts and metrics of SigNoz, and send each finished run there as one span"
---

# Connect SigNoz

Works with your own SigNoz and with SigNoz Cloud. Tested with SigNoz v0.157.2,
not with its cloud.

```mermaid
flowchart LR
  accTitle: Tumult and SigNoz
  accDescr: SigNoz gives tumultd its services, calls, alerts and metrics. With write back, tumultd sends each finished run to SigNoz as one span named tumult.run.
  S[SigNoz] -->|"services, calls,<br/>alerts, metrics"| T[tumultd]
  T -->|"span tumult.run"| S
```

## 1. Make the key

Make a service account with the role `signoz-viewer`, and a key for it. A viewer
can read and change nothing. See
[service accounts](https://signoz.io/docs/manage/administrator-guide/iam/service-accounts/).

## 2. Write the entry

The last three lines send your runs. Leave them out to only read.

```toml
[[connector]]
name = "signoz-team"
kind = "signoz"
url = "https://signoz.example.com"
environment = "staging"
key_file = "/home/you/.tumult/keys/signoz"
read = ["alerts", "services", "calls"]
write_back = true
otlp_url = "http://signoz-ingester:4318"
kronika_url = "https://tumult.example.com"
```

SigNoz Cloud asks for a key of its own to send with. Name its file in
`write_key_file`.

Then [check it and start the daemon](connect-your-tools.md#connect-a-tool).

## 3. Find your runs in SigNoz

SigNoz has no way to mark a run on a chart, so a run is one OpenTelemetry span.
Open **Traces** and filter by `name = 'tumult.run'`.

| Part of the span | Value |
|---|---|
| Service and name | `tumult`, `tumult.run` |
| `resilience.experiment.name`, `resilience.experiment.id` | The name and the id of the run |
| `resilience.target.system`, `resilience.target.environment` | The service it tested, and where |
| `resilience.fault.type`, `resilience.outcome.status` | The kind of fault, and how the run ended |
| `tumult.run.url` | The page of the run in Krönika |

A span that is sent twice has the same trace id.

## Good to know

| Question | Answer |
|---|---|
| Where do the services and calls come from? | From two routes that the pages of SigNoz use and its API documents do not name. When a later version moves one, that part alone stops, and the page Alerts says so |
| How many requests? | `services`, `calls` and `alerts`: one each every 5 minutes. `metrics`: two an hour. A finished run: one |
| What does it cost? | We did not look at the prices of SigNoz Cloud |

## Next

- [What Tumult reads and sends](what-connectors-read.md)
- [From an alert to a test](../guides/alert-to-test.md)

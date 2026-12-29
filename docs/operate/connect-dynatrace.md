---
title: Connect Dynatrace
parent: Connect Tumult to your tools
grand_parent: Operate
nav_order: 3
summary: "Read the services, calls, problems and metrics of Dynatrace, send each finished run as one event, and know what it can cost"
---

# Connect Dynatrace

> **We tested against a stand-in that we wrote, and never against a real
> Dynatrace.** Start with an environment that is not production, and tell us
> what you find.
{: .important }

```mermaid
flowchart LR
  accTitle: Tumult and Dynatrace
  accDescr: Dynatrace gives tumultd its services, calls, open problems and metrics, with a key that only reads. With write back, tumultd sends each finished run as one event, with a second key that only sends events.
  D[Dynatrace] -->|"services, calls,<br/>problems, metrics<br/>(first key)"| T[tumultd]
  T -->|"one event a run<br/>(second key)"| D
```

## Try it with no account

The demo has a small server of our own in the place of Dynatrace. It is off by
default, and its values are made up. Its name is `dynatrace-stand-in` on every
page. Tumult calls any server that is not at an address of Dynatrace a "Dynatrace
stand-in", in the line of the connector and in `tumult connector`.

```bash
COMPOSE_PROFILES=dynatrace-stand-in make demo
```

Its page, <http://localhost:3302/>, shows the event of each run. `.env` keeps the
choice, so a plain `make demo` starts it again. This line switches it off:

```bash
COMPOSE_PROFILES= make demo
```

It takes the container away, and with it every other profile of the demo.
Krönika keeps what it read.

## 1. Make the key

Make a service user that can only read, and a platform token for it with an end
date. Give the token the scopes of what you want to read:

| `read` | Scopes |
|---|---|
| `services`, `calls` | `storage:buckets:read`, `storage:smartscape:read` |
| `metrics` | Those, and `storage:metrics:read` |
| `alerts` | Those of `services`, and `storage:events:read` |

To send runs, make a second token that may send events and do nothing else. A
platform token and a classic token both work for that.

## 2. Write the entry

```toml
[[connector]]
name = "dynatrace-team"
kind = "dynatrace"
url = "https://abc12345.apps.dynatrace.com"
environment = "staging"
key_file = "/home/you/.tumult/keys/dynatrace"
read = ["services", "calls", "alerts"]
write_back = true
write_key_file = "/home/you/.tumult/keys/dynatrace-events"
kronika_url = "https://tumult.example.com"
```

Dynatrace Managed is not supported.

Then [check it and start the daemon](connect-your-tools.md#connect-a-tool).

## 3. Find your runs in Dynatrace

The run is one event of the type `CUSTOM_INFO`. This type opens no problem, so it
pages nobody.

| Part of the event | Value |
|---|---|
| Title | `Tumult: Stop the cache, completed` |
| Where it is | On the service with the name of the target. When there is none, on the whole environment |
| `tumult.run.id`, `tumult.experiment`, `tumult.environment` | The id, the name and the environment of the run |
| `tumult.target`, `tumult.fault`, `tumult.outcome` | What it tested, the kind of fault, and how the run ended |
| `tumult.run.url` | The page of the run in Krönika |

An event that is sent twice has the same `tumult.run.id`.

## What it becomes in Tumult

| In Dynatrace | In Tumult |
|---|---|
| A service of the topology | A service on the Star Map. Its stable id is kept in `remote_id` |
| Two services with one name | One name with no id, no series and no numbers: Tumult does not guess |
| A call from a service to a service or a monitored database | An arrow on the Star Map. The topology has no numbers for it |
| An open problem of the last 7 days | An alert, on the service that Dynatrace names as the root cause, else on the one service it affects. With more than one, no service is named. It has no link to Dynatrace, as we do not know the address of the page |
| Requests a second, and p99 of the response time | `requests_per_s` and `p99_ns` for each hour |

## What it can cost

Dynatrace charges for the data that a question reads. The topology and the
metrics are free of that, so only `alerts` can cost. Tumult asks every 15
minutes and sets a limit of 1 GB for each question:

| | At the default pace | With `every_minutes = 60` |
|---|---|---|
| Questions for the problems in a day | 24 x 60 / 15 = 96 | 24 |
| The most they can read in a day | 96 x 1 GB = 96 GB | 24 GB |
| The most a day can cost | 96 x your price for 1 GB | 24 x your price for 1 GB |

- **Your price** is in your contract with Dynatrace, on the line for queries of
  events. We found no public price that we could check, so there is no sum in
  money here. What is free and what is not is from the
  [licence pages](https://docs.dynatrace.com/latest/administer/license/telemetry.md),
  read on 2026-12-27. With Full-Stack Monitoring the problems are included.
- This is the most, not what to expect: a question reads the problems of 7 days
  and no more. Look at the use in your Dynatrace account after the first day.
- At the limit Dynatrace stops and gives a part of the answer. The page Alerts
  then has a note, and no alert ends because it is missing.
- `tumult connector check` asks for the problems once too.
- An event for a run is charged as data that you send, and is about 1 KB.

## What is not proven

These come from its public pages, and some of them from what we know of the
product:

| What | When it is wrong |
|---|---|
| The form of the answers and of the questions | The feed fails, and the page Alerts says so |
| The names of the two metrics, and microseconds for the response time | No series, or a wrong p99 |
| A problem is in the answer while it began or changed in the last 7 days | An alert ends too early, or stays open after its problem was closed |
| The scope to send events. The pages of Dynatrace differ, and `openpipeline:events.davis:ingest` or the classic `events.ingest` is the best reading | The feed `runs` fails |
| The address for events, `https://abc12345.live.dynatrace.com` | The feed `runs` fails |

## Next

- [What Tumult reads and sends](what-connectors-read.md)

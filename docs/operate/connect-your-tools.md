---
title: Connect Tumult to your tools
parent: Operate
nav_order: 3.5
summary: "Let Tumult read the services, calls, alerts and incidents of your SigNoz, Grafana, Dynatrace, PagerDuty or incident.io, tell it of finished runs, and keep the keys safe"
---

# Connect Tumult to your tools

Your team already has a tool that sees alerts, services, metrics or incidents. A
connector reads what that tool knows. The Star Map and the pages Alerts and
Incidents show it with its source. When you turn it on, a connector also tells
the tool of each finished run.

| Your tool | What Tumult reads | What a finished run is there | Tested with |
|---|---|---|---|
| [SigNoz](#connect-signoz), your own or its cloud | Services, calls, alerts, metrics | One span | SigNoz v0.157.2 |
| [Grafana](#connect-grafana), your own or Grafana Cloud | Its own alerts. Services, calls and metrics when it has a Tempo | One mark on your dashboards, from start to end | Grafana 13.4.1, Tempo 2.9.4 and Prometheus 2.51. Not with Grafana Cloud |
| [Dynatrace](#connect-dynatrace), its cloud | Services, calls, problems, metrics | One event | **A stand-in that we wrote, and never a real Dynatrace.** See [what is not proven](#what-is-not-proven-for-dynatrace) |
| [PagerDuty](#connect-pagerduty) | Incidents and their reviews | Nothing: Tumult only reads | **A stand-in that we wrote, and never the real PagerDuty.** See [what is not proven](#what-is-not-proven-for-the-incident-tools) |
| [incident.io](#connect-incidentio) | Incidents and their post-mortems | Nothing: Tumult only reads | **A stand-in that we wrote, and never the real incident.io.** See [what is not proven](#what-is-not-proven-for-the-incident-tools) |

```mermaid
flowchart LR
  accTitle: What goes between Tumult and a tool of yours
  accDescr: The connectors file names the tool, and a key file of its own holds the key. tumultd reads services, calls, open alerts, a few hourly series or incidents from the tool with that key, through one guarded client, and keeps them in its lake. The Star Map and the pages Alerts and Incidents show them with their source. When write back is on, tumultd sends each finished run to the tool, as a span, a mark or an event.
  file["Connectors file<br/>and key file"] --> daemon["tumultd"]
  tool["Your tool"] -->|"services, calls,<br/>open alerts, hourly series,<br/>incidents"| daemon
  daemon -->|"finished runs,<br/>only with write_back"| tool
  daemon --> lake[("Lake")]
  lake --> map["Star Map"]
  lake --> alerts["Page Alerts"]
  lake --> incidents["Page Incidents"]
```

## Connect a tool

The steps are the same for each tool. The part of your tool says which key to
make and what to write in step 3.

1. Make a key in your tool that can only read.
2. Put the key in a file that only you can read. The command waits for you
   to paste the key and press Enter, so the key is not in the history of
   your shell.

   ```bash
   mkdir -p ~/.tumult/keys
   chmod 700 ~/.tumult ~/.tumult/keys
   (umask 077; read -rs KEY; printf '%s\n' "$KEY" > ~/.tumult/keys/signoz)
   ```

3. Write the entry of the tool in `~/.tumult/connectors.toml`. Use the full path
   of the key file: `~` does not work in it.
4. Check it. The command sends nothing about a run.

   ```bash
   tumult connector check signoz-team
   ```

   ```text
   signoz-team (SigNoz)
     address     https://signoz.example.com/
     environment staging
     key file    /home/you/.tumult/keys/signoz
     reads       alerts, services, calls
     write back  off
     least role  signoz-viewer to read
     signed in   yes, as tumult-reader (signoz-viewer)
     alerts      the key may read them
     services    the key may read them
     calls       the key may read them
   Connector 'signoz-team' works.
   ```

5. Give the file to the daemon: set `TUMULT_CONNECTORS_FILE` to its full path
   and start `tumultd` again. The files must then belong to root or to the user
   that runs `tumultd`.

`tumult connector list` shows every connector of the file and asks no tool.

## Connect SigNoz

### The key for SigNoz

Make a service account with the role `signoz-viewer`, and a key for it. A viewer
can read and change nothing. See
[service accounts](https://signoz.io/docs/manage/administrator-guide/iam/service-accounts/).

### The entry for SigNoz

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

### Where SigNoz has it from

The services and the calls come from two routes that the pages of SigNoz use and
its API documents do not name. When a later version moves one, that part alone
stops, and the page Alerts says so.

### A run in SigNoz

SigNoz has no way to mark a run on a chart, so the run is one OpenTelemetry span.
To find the runs, open Traces and filter by `name = 'tumult.run'`.

| Part of the span | Value |
|---|---|
| Service and name | `tumult`, `tumult.run` |
| `resilience.experiment.name`, `resilience.experiment.id` | The name and the id of the run |
| `resilience.target.system`, `resilience.target.environment` | The service it tested, and where |
| `resilience.fault.type`, `resilience.outcome.status` | The kind of fault, and how the run ended |
| `tumult.run.url` | The page of the run in Krönika |

A span that is sent twice has the same trace id.

### What SigNoz costs

`services`, `calls` and `alerts` take one request each every 5 minutes, and
`metrics` takes two an hour. A finished run is one more. We did not look at the
prices of SigNoz Cloud.

## Connect Grafana

### The key for Grafana

Open **Administration**, **Users and access**, **Service accounts**. Make an
account with the role below, and a token for it. The token is the key. A token of
an access policy of Grafana Cloud does not work here.

| The key should | Least role | With custom roles, in Grafana Cloud and Enterprise |
|---|---|---|
| Read | Viewer | Viewer |
| Mark runs | Editor. It may change dashboards and alert rules too | `annotations:read` and `annotations:create`, for `annotations:type:organization` |

### The entry for Grafana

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

### Where Grafana has it from

| `read` | Needs | Without it |
|---|---|---|
| `alerts` | Rules of Grafana itself. Alerts of a Mimir or Prometheus of their own are not read: [send those](../guides/receive-alerts.md) | No alert |
| `services`, `metrics` | Tempo with the processor `span-metrics` | A note, and no failure |
| `calls` | Tempo with the processor `service-graphs` | A note, and no failure |

See [how to turn the processors on](https://grafana.com/docs/tempo/latest/metrics-from-traces/).

Tempo writes these numbers to a Prometheus or a Mimir, and Tumult asks for them
through Grafana. It takes the data source that Tempo names for its service map,
else the default Prometheus, else the only one. `metrics_source` names another.

A service has the numbers of the requests it took. One that only calls others has
none. p99 needs classic histograms.

The p99 of a call is as exact as the steps of Tempo, which start at 0.1 s by
default. A shorter time has no p99 on the Star Map, because nobody measured it.

### A run in Grafana

The run is one annotation. It belongs to no dashboard. To show it on yours, open
the settings of the dashboard, then **Annotations**, and add a query: data source
**-- Grafana --**, filter by **Tags**, tag `tumult`. A dashboard that you share
with everybody shows the runs too.

| Part of the annotation | Value |
|---|---|
| Text | The name of the run, its environment, service, kind of fault and outcome, and a link to its page in Krönika |
| Tags | `tumult`, `tumult-run:<id>`, `environment:<name>`, `service:<name>`, `fault:<kind>`, `outcome:<how it ended>` |

Grafana takes the same annotation twice. So Tumult looks for the tag with the id
of the run first, and makes no second one, also after a stop or a lost answer.

### What Grafana costs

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

## Connect Dynatrace

> No real Dynatrace was asked yet. Start with an environment that is not
> production, and tell us what you find.
{: .important }

### The key for Dynatrace

Make a service user that can only read, and a platform token for it with an end
date. Give the token the scopes of what you want to read:

| `read` | Scopes |
|---|---|
| `services`, `calls` | `storage:buckets:read`, `storage:smartscape:read` |
| `metrics` | Those, and `storage:metrics:read` |
| `alerts` | Those of `services`, and `storage:events:read` |

To send runs, make a second token that may send events and do nothing else. A
platform token and a classic token both work for that.

### The entry for Dynatrace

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

### Where Dynatrace has it from

| In Dynatrace | In Tumult |
|---|---|
| A service of the topology | A service on the Star Map. Its stable id is kept in `remote_id` |
| Two services with one name | One name with no id, no series and no numbers: Tumult does not guess |
| A call from a service to a service or a monitored database | An arrow on the Star Map. The topology has no numbers for it |
| An open problem of the last 7 days | An alert, on the service that Dynatrace names as the root cause, else on the one service it affects. With more than one, no service is named. It has no link to Dynatrace, as we do not know the address of the page |
| Requests a second, and p99 of the response time | `requests_per_s` and `p99_ns` for each hour |

### A run in Dynatrace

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

### What Dynatrace costs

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

### What is not proven for Dynatrace

These come from its public pages, and some of them from what we know of the
product:

| What | When it is wrong |
|---|---|
| The form of the answers and of the questions | The feed fails, and the page Alerts says so |
| The names of the two metrics, and microseconds for the response time | No series, or a wrong p99 |
| A problem is in the answer while it began or changed in the last 7 days | An alert ends too early, or stays open after its problem was closed |
| The scope to send events. The pages of Dynatrace differ, and `openpipeline:events.davis:ingest` or the classic `events.ingest` is the best reading | The feed `runs` fails |
| The address for events, `https://abc12345.live.dynatrace.com` | The feed `runs` fails |

### Try it with no account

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

## Connect PagerDuty

### The key for PagerDuty

Open **Integrations**, **Developer Tools**, **API Access Keys**. Make a key and
tick **Read-only API Key**. It can then change nothing. See
[API access keys](https://support.pagerduty.com/main/docs/api-access-keys).

### The entry for PagerDuty

In the EU the address is `https://api.eu.pagerduty.com`. `browser_url` is where
your team opens PagerDuty, for the link from an incident to its page.

```toml
[[connector]]
name = "pagerduty-team"
kind = "pagerduty"
url = "https://api.pagerduty.com"
browser_url = "https://your-team.pagerduty.com"
environment = "production"
key_file = "/home/you/.tumult/keys/pagerduty"
read = ["incidents"]
```

### Where PagerDuty has it from

The service of an incident is the one that PagerDuty names. Its post-mortem is
the Post-Incident Review.

## Connect incident.io

### The key for incident.io

Open **Settings**, **API keys**. Make a key with only the rights to view. See
[API keys](https://docs.incident.io/admin/api-keys).

### The entry for incident.io

```toml
[[connector]]
name = "incident-io-team"
kind = "incident_io"
url = "https://api.incident.io"
browser_url = "https://app.incident.io"
environment = "production"
key_file = "/home/you/.tumult/keys/incident-io"
read = ["incidents"]
```

### Where incident.io has it from

The service of an incident comes from a custom field with the name **Service**,
**Services**, **Affected services** or **Impacted services**. Tumult keeps
[no text of a private incident](#when-the-text-goes).

## What is not proven for the incident tools

The answers of both tools are read by their public API documents.

| What | When it is wrong |
|---|---|
| The form of the answers | The feed fails, and the page Alerts says so |
| PagerDuty: every incident that is over, the last one first | Some that are over are missing |
| PagerDuty: an answer that says there is no review, for a plan without them | A note says that the key may read no post-mortem |
| incident.io: a key with only the rights to view reads the post-mortems | The same note |
| incident.io: the name of the field with the services | The incident has no service, until a person adds a link |

## Try them with no account

The demo has a small server of our own in the place of PagerDuty and incident.io.
It is off by default, and its incidents are made up. Its connectors are
`pagerduty-stand-in` and `incident-io-stand-in` on every page. Tumult calls any
server that is not at an address of the tool a "PagerDuty stand-in" or an
"incident.io stand-in".

```bash
COMPOSE_PROFILES=incident-stand-ins make demo
```

Its page, <http://localhost:3303/>, lists the incidents.
[Switch it off](#try-it-with-no-account) as the one for Dynatrace. Both together
are `COMPOSE_PROFILES=dynatrace-stand-in,incident-stand-ins`.

## From an incident to a test

The page **Incidents** shows the incidents of your tools under **From your tools**.
Each has the test it leads to, or why there is none.

- **The service has the same name** in the tool and in a registered experiment? Then
  Tumult suggests the test, by [the table for alerts](../guides/alert-to-test.md).
- **It has another name?** Open the incident and add a link to the service as Tumult
  knows it. Your links stay when the tool changes the incident.
- **An alert told of the same trouble?** That is one suggestion, which counts both.
- **It has a post-mortem?** Open the incident and press **Read the post-mortem**.
  Tumult proposes what went wrong, you confirm what is true, and the page shows the
  test for that in the place of the one from the title.
  [How it works](../guides/odd-behaviour.md#read-the-cause-from-a-post-mortem).

What you can do depends on the state of the incident:

| State | Name what went wrong | The missing test |
|---|---|---|
| over | Yes | A test counts when it ran after the end. When the tool gives no end, the time of its last change counts |
| open | Yes | Shown, but no test counts before the end |
| unknown | Yes | None: nobody can tell if the incident ended |
| taken back | No, only take a cause back | None |

An incident of a tool is no report to an authority. The
[DORA score](../guides/dora-score.md) does not read it, and Tumult never says how
grave it is for DORA.

### What is kept of an incident

| Kept | Not kept |
|---|---|
| Its id, title, state, severity, service and times | Who opened it, who took it, who acknowledged it, and every role |
| The post-mortem of one that is over, 32,000 characters at most | Notes, messages, calls and follow-ups |
| | Names that the tool gives for the incident, and e-mail addresses: they are taken out of the title and the post-mortem |
| | The title and the post-mortem of one that is private, declined, merged or deleted in the tool |

**A name that only stands in the text stays**, such as "Kim restarted it". Tumult can
not know that it is a person. Write roles in a post-mortem, not names.

### Who reads the text

The title and the post-mortem are for an Operator and up.

| Way | Viewer | Operator and up |
|---|---|---|
| Page **Incidents**, `GET /api/incidents`, `tumult incident` | Ids, state, severity, times, services and links | The text too |
| Suggested tests | The id of the incident, and what kind of trouble it was | The same |
| What went wrong | What a person confirmed, in the words of Tumult | Also the sentences that a read of the post-mortem found |
| SQL of a user or an agent: `tumult_analyze_store`, `POST /api/ask` | No text | No text |
| The [portable archive](../guides/data-portability.md#portable-archive) | No text in it | No text in it |
| A copy of the lake file, such as `tumult store backup` | Who holds the file reads all of it | The same |

### When the text goes

Tumult takes the title and the post-mortem out of the lake at the next read after
an incident became private, was declined, cancelled or merged, or is no longer
shown to the key. The incident stays with its id and its times, as **taken back**.

- An incident that did not change for 30 days is looked for once a day.
- Tumult needs the whole list for this. With more than 1,000 incidents in it, it
  can not tell what is missing, and the page Alerts has a note.
- What a person confirmed stays: it is what that person said, in the words of
  Tumult. It has no word of the post-mortem that is not in the table of Tumult, and
  no digest of it. A person can take it back.
- A backup that you made before still has the text.
- Without its connector in the file Tumult hears of no change, so the text that is
  there stays.

## What Tumult reads

Each only when `read` names it. A number that the tool does not have stays empty.

| `read` | What comes | Where you see it | Kept |
|---|---|---|---|
| `services` | Each service the tool saw: requests a second, share of errors, p99 | Star Map, under **Seen by** | The numbers of the last window. 5,000 services at most, each for 90 days after it was seen last |
| `calls` | Which service calls which service or database, with the same numbers | Star Map, on the arrow | The same, 20,000 calls at most |
| `alerts` | The alerts that are open now, 1,000 at most | Page **Alerts**, and the panel Detection of a run | One row for each alert, from its start to its end |
| `incidents` | The open incidents and those of the last 30 days, with their post-mortems, 1,000 at a time. For incident.io: what changed in the last 30 days | Page **Incidents** | One row for each incident. An update in the tool changes it |
| `metrics` | Two series: requests a second (spans a second from SigNoz) and p99, as the lowest, the mean and the highest value of each hour | Page **Performance**: [what is odd and what will reach a limit](../guides/odd-behaviour.md) | 50 services and 2,400 rows a day at most, for 400 days |

Traces, logs and single values stay in the tool. The largest set, 5,000 services
with 20,000 calls read every 5 minutes, made the lake 4 MB larger in a day.

- **How often.** Every 5 minutes, and every 15 for Dynatrace, one question at a
  time, and the metrics once an hour. `every_minutes` changes it.
- **When does a post-mortem come?** Tumult asks for 20 of them at a time, and for the
  same one again after an hour, for 30 days.
- **After a stop.** Tumult goes on where it was, for a day at most. What a tool
  saw before that is not read. The incidents are read for the whole time.
- **After a failure.** It waits longer each time, 15 minutes at most, or as long
  as the tool asks. What it knew stays, with its age.
- **Nothing is declared.** What a tool saw never changes or removes what a person
  declared, and the numbers of two tools are never added up.
- **All services of the key count for one environment**, the one in the file.
  When one tool holds staging and production, both show under it.
- **Which services have series?** Those that a run tested, that a
  [topology](../guides/chaosgraph.md#declare-your-topology) declares, or that
  send spans to Tumult in the same environment.
- **When does an alert end?** When the tool no longer lists it, at the time Tumult
  asked. SigNoz and Grafana list every open alert. Dynatrace is asked for 7 days,
  so an alert that began before that ends only when Dynatrace says that its
  problem is closed. When Tumult could not read Dynatrace for 7 days after that,
  it never hears of it, and the alert stays open.
- **What when I take a connector out of the file?** Its open alerts are then
  `unknown`: nobody told Tumult that they ended. The page Alerts says when each
  one was last read. They are not under **open**, and lead to no test. Put the
  connector back with the same name and environment, and they are open again or
  end, as the tool says. An alert that also came as a message stays open, since a
  message can end it. A file that was refused changes no alert.
- **And its incidents?** One that was open is then `unknown` too. It leads to no
  test, and its page says when it was last read. One that is over stays as it is.
- **What is missed?** An alert that starts and ends between two questions is not seen. Send
  the [messages](../guides/receive-alerts.md) too when that matters: an alert of
  SigNoz or Grafana that comes both ways is one alert.

The tables:
[`outside_services`](../reference/lake/telemetry.md#outside_services) and the
ones after it.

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

## The connectors file

| Field | Needed | What it says |
|---|---|---|
| `name` | Yes | The name in commands and logs: letters, digits, dots, `-` and `_`, at most 64 |
| `kind` | Yes | The kind of tool: `signoz`, `grafana`, `dynatrace`, `pagerduty` or `incident_io` |
| `url` | Yes | The address of the tool, and the only one Tumult reads from. No user, no password, and nothing after `?` or `#`. For Dynatrace `https://<your environment>.apps.dynatrace.com` |
| `environment` | Yes | The environment its facts belong to, such as `staging` |
| `key_file` | Yes | The full path of the file that holds the key |
| `read` | Yes | What Tumult reads: `alerts`, `services`, `calls`, `metrics`, and only `incidents` for PagerDuty and incident.io |
| `private_address` | No, `false` | `true` when the tool is on this machine or in your own network |
| `browser_url` | No, `url` | Not for Dynatrace. The tool as a browser reaches it, for the link from an alert to its rule or from an incident to its page |
| `every_minutes` | No, `5`; `15` for Dynatrace | The minutes between two reads, 1 to 60 |
| `write_back` | No, `false` | `true` sends each finished run of the environment to the tool. Not for PagerDuty and incident.io, and the two fields below neither |
| `write_key_file` | Dynatrace, with `write_back` | The full path of the file with the key that sends runs. Without it, Tumult uses `key_file` for Grafana, and sends no key to SigNoz |
| `kronika_url` | No | Krönika as a browser reaches it, for the link in each run |
| `otlp_url` | SigNoz, with `write_back` | SigNoz only: where the tool takes OTLP over HTTP, without `/v1/traces` |
| `metrics_source` | No | Grafana only: the uid of the data source with the numbers of Tempo. It stands at the end of the address of its page |

A field that Tumult does not know, or that the kind has no use for, refuses the
file.

| Who reads it | Where |
|---|---|
| `tumult connector` | `--file <FILE>`, else the file `TUMULT_CONNECTORS_FILE` names, else `~/.tumult/connectors.toml` |
| `tumultd` | The file `TUMULT_CONNECTORS_FILE` names, once, at its start |

The file is judged as the [tool policy file](../security/tool-policy-file.md#who-must-own-it)
is: it and each folder above it belong to root or to the user that runs
Tumult, and nobody else may write them. When `tumultd` can not take the file,
it logs `connectors.not_taken` with the reason and runs with no connector.

## Keep the key safe

| Rule | Why |
|---|---|
| The key is in a file of its own, never in the connectors file | You can show the connectors file to others |
| Only the owner may read the key file: `chmod 600` | Another user of the machine could use the key. The group may read it only when root owns the file, as Kubernetes mounts a secret for a service |
| The key file belongs to root or to the user that runs Tumult | Nobody else can put another key there |
| Do not put it in a folder of [`secret_sources`](../security/tool-policy-file.md#secret_sources) | An experiment may read the files there |
| Give the key the right to read, and an end date | A lost key then does little harm |
| Send runs with a key of its own: `write_key_file` | The key that Tumult uses most can then change nothing |

Tumult reads the key at each request, so a new key works with no restart. The key
is in no log, no error and no output. When a tool sends the key back in an
answer, Tumult shows `[key]` in its place.

## Where a request may go

- Only to the host and the port in `url`, and with write back in `otlp_url` or to
  the events address of the same Dynatrace environment. Tumult follows no
  redirect and uses no proxy.
- For Dynatrace only to `<your environment>.apps.dynatrace.com` and
  `<your environment>.live.dynatrace.com`, or to a private address that you name.
- Never to a link-local or a cloud metadata address, whatever the file says.
  The address behind a name is judged too.
- To a private address only with `private_address = true`.
- Over `https`, with a certificate that the machine trusts. `http` works only
  for a private address.
- One try takes 15 seconds at most, and an answer has 8 MiB at most. A busy
  server is asked three times at most. When it asks to wait longer than 10
  seconds, Tumult stops and says how long to wait. A run is sent once in a try,
  and so is a question to Dynatrace, since each one can cost.

Is the certificate of your tool from a CA of your own? Add the CA to the
certificates of the system, or name its PEM file in `SSL_CERT_FILE`.

## When the check fails

Each message says what to do. These are the common ones.

| The message says | Do this |
|---|---|
| the server does not take the key | Make a new key in the tool and put it in the key file |
| the key has no right to this | Give the user of the key the role to read it, or take it out of `read` |
| the key may not write there | Give the user of the key the least role that may write, or name another key in `write_key_file` |
| no data source with the uid in `metrics_source` | Copy the uid from the end of the address of the data source in Grafana |
| the server has a private address | Add `private_address = true` when the address is right |
| the server sends Tumult to another address | Put the address where your browser ends in `url` |
| the server answered with a web page | Check that `url` is the tool itself, and that no sign-in page is before it |
| others than its owner may read it | `chmod 600` on the key file |

## Next

- [Daemon settings and health](daemon-settings.md): `TUMULT_CONNECTORS_FILE`
  and the other settings.
- [CLI reference](../guides/cli-reference.md#tumult-connector): the commands
  and their flags.

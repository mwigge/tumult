---
title: Connect Tumult to your tools
parent: Operate
nav_order: 3.5
summary: "Let Tumult read the services, calls and alerts of your SigNoz or Grafana and the incidents of your PagerDuty or incident.io, and keep the keys safe"
---

# Connect Tumult to your tools

Your team already has a tool that sees alerts, services, metrics or incidents. This
page says how to connect Tumult to it, what comes in, and what goes back.

A connector reads what the tool knows, and the Star Map and the pages Alerts and
Incidents show it with its source. When you turn it on, a connector also tells the tool of each
finished run.

| Your tool | Connect it | What a finished run is there |
|---|---|---|
| SigNoz, your own or its cloud | [Connect SigNoz](#connect-signoz) | A span |
| Grafana, your own or Grafana Cloud | [Connect Grafana](#connect-grafana) | A mark on your dashboards, from start to end |
| PagerDuty | [Connect PagerDuty](#connect-pagerduty) | Nothing: Tumult only reads |
| incident.io | [Connect incident.io](#connect-incidentio) | Nothing: Tumult only reads |

```mermaid
flowchart LR
  accTitle: What goes between Tumult and a tool of yours
  accDescr: The connectors file names the tool, and a key file of its own holds the key. tumultd reads services, calls, open alerts, a few hourly series or incidents from the tool with that key, through one guarded client, and keeps them in its lake. The Star Map and the pages Alerts and Incidents show them with their source. When write back is on, tumultd sends each finished run to the tool, as a span or a mark.
  file["Connectors file<br/>and key file"] --> daemon["tumultd"]
  tool["Your tool"] -->|"services, calls,<br/>open alerts, hourly series,<br/>incidents"| daemon
  daemon -->|"finished runs,<br/>only with write_back"| tool
  daemon --> lake[("Lake")]
  lake --> map["Star Map"]
  lake --> alerts["Page Alerts"]
  lake --> incidents["Page Incidents"]
```

## Connect SigNoz

1. In SigNoz, make a service account with the role `signoz-viewer`, and a
   key for it. A viewer can read and change nothing. See
   [service accounts](https://signoz.io/docs/manage/administrator-guide/iam/service-accounts/).
2. Put the key in a file that only you can read. The command waits for you
   to paste the key and press Enter, so the key is not in the history of
   your shell.

   ```bash
   mkdir -p ~/.tumult/keys
   chmod 700 ~/.tumult ~/.tumult/keys
   (umask 077; read -rs KEY; printf '%s\n' "$KEY" > ~/.tumult/keys/signoz)
   ```

3. Write `~/.tumult/connectors.toml`. Use the full path of the key file: `~`
   does not work in it.

   ```toml
   [[connector]]
   name = "signoz-team"
   kind = "signoz"
   url = "https://signoz.example.com"
   environment = "staging"
   key_file = "/home/you/.tumult/keys/signoz"
   read = ["alerts", "services", "calls"]
   ```

4. Check it.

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

`tumult connector list` shows every connector of the file and sends nothing.

Tumult was tested with SigNoz v0.157.2. The services and the calls come from
two routes that the pages of SigNoz use and its API documents do not name. When
a later version moves one, that part alone stops, and the page Alerts says so.

## Connect Grafana

It works as with SigNoz: a key in a file, an entry in `connectors.toml`,
`tumult connector check`. Your own Grafana and Grafana Cloud differ only in
`url` and in the key.

1. In Grafana, open **Administration**, **Users and access**, **Service
   accounts**. Make one with the role below, and a token for it. The token is the
   key. A token of an access policy of Grafana Cloud does not work here.

   | The key should | Least role | With custom roles, in Grafana Cloud and Enterprise |
   |---|---|---|
   | Read | Viewer | Viewer |
   | Mark runs | Editor. It may change dashboards and alert rules too | `annotations:read` and `annotations:create`, for `annotations:type:organization` |

2. Put each key in a file of its own, as in [step 2 of SigNoz](#connect-signoz).
3. Add this to `~/.tumult/connectors.toml`. The last three lines mark your runs.
   Leave them out to only read.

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

4. Run `tumult connector check grafana-team`, and give the file to `tumultd` as in
   step 5 of SigNoz.
5. Show the runs on a dashboard. Open its settings, then **Annotations**, and add
   a query: data source **-- Grafana --**, filter by **Tags**, tag `tumult`. A
   dashboard that you share with everybody shows the runs too.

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

### What it costs

At the default pace, all four parts take 99 requests an hour, or 2,376 a day.
A finished run takes two more.

| Every 5 minutes | Requests |
|---|---|
| `alerts` | 1 |
| `services` | 3 |
| `calls` | 4 |

`metrics` takes 3 requests an hour.

Grafana Cloud also counts the samples that a question reads, and gives 20
million units a month for each series, at 10 units a sample. With a sample a
minute, Tumult reads each series of Tempo about 100,000 times a month. That is 1
million units, 5 % of the
[allowance](https://grafana.com/docs/grafana-cloud/platform/pricing-and-usage/metrics/#fair-use-query-allowance).

Tumult was tested with Grafana 13.4.1, Tempo 2.9.4 and Prometheus 2.51, and not
with Grafana Cloud.

## Connect PagerDuty

Tumult was tested against a stand-in that we wrote from the public API documents,
and not against the service.

1. In PagerDuty, open **Integrations**, **Developer Tools**, **API Access Keys**.
   Make a key and tick **Read-only API Key**. It can then change nothing. See
   [API access keys](https://support.pagerduty.com/main/docs/api-access-keys).
2. Put the key in a file of its own, as in [step 2 of SigNoz](#connect-signoz).
3. Add this to `~/.tumult/connectors.toml`. In the EU the address is
   `https://api.eu.pagerduty.com`. `browser_url` is where your team opens
   PagerDuty, for the link from an incident to its page.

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

4. Run `tumult connector check pagerduty-team`, and give the file to `tumultd` as in
   step 5 of SigNoz.

The service of an incident is the one that PagerDuty names, and its post-mortem is
the Post-Incident Review.

## Connect incident.io

Tumult was tested against a stand-in that we wrote from the public API documents,
and not against the service.

1. In incident.io, open **Settings**, **API keys**. Make a key with only the rights to
   view. See [API keys](https://docs.incident.io/admin/api-keys).
2. Put the key in a file of its own, as in [step 2 of SigNoz](#connect-signoz).
3. Add this to `~/.tumult/connectors.toml`.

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

4. Run `tumult connector check incident-io-team`, and give the file to `tumultd` as in
   step 5 of SigNoz.

The service of an incident comes from a custom field with the name **Service**,
**Services**, **Affected services** or **Impacted services**. Private incidents are
not kept.

## Try them with no account

The demo has a small server of our own in the place of PagerDuty and incident.io.
It is off by default and its incidents are made up. Its connectors are
`pagerduty-stand-in` and `incident-io-stand-in` on every page:

```bash
COMPOSE_PROFILES=incident-stand-ins make demo
```

Its page, <http://localhost:3303/>, lists the incidents.

## From an incident to a test

The page **Incidents** shows the incidents of your tools under **From your tools**.
Each has the test it leads to, or why there is none.

- **The service has the same name** in the tool and in a registered experiment? Then
  Tumult suggests the test, by [the table for alerts](../guides/alert-to-test.md).
- **It has another name?** Open the incident and add a link to the service as Tumult
  knows it. Your links stay when the tool changes the incident.
- **An alert told of the same trouble?** That is one suggestion, which counts both.

An incident of a tool is no report to an authority. The
[DORA score](../guides/dora-score.md) does not read it, and Tumult never says how
grave it is for DORA.

### What is kept of an incident

| Kept | Not kept |
|---|---|
| Its id, title, state, severity, service and times | Who opened it, who took it, who acknowledged it, and every role |
| The post-mortem of one that is over, 32,000 characters at most | Notes, messages, calls and follow-ups |
| | Names that the tool gives for the incident, and e-mail addresses: they are taken out of the title and the post-mortem |

**A name that only stands in the text stays**, such as "Kim restarted it". Tumult can
not know that it is a person. Write roles in a post-mortem, not names.

On the pages and in `GET /api/incidents` the title and the post-mortem are for an
Operator and up. A Viewer reads the ids, times, services and links there. SQL that a
user may write on the lake reads the text too, as it does for the reports of a legal
entity.

## What Tumult reads

Each only when `read` names it.

| `read` | What comes | Where you see it | Kept |
|---|---|---|---|
| `services` | Each service the tool saw: requests a second, share of errors, p99 | Star Map, under **Seen by** | The numbers of the last window. 5,000 services at most, each for 90 days after it was seen last |
| `calls` | Which service calls which service or database, with the same numbers | Star Map, on the arrow | The same, 20,000 calls at most |
| `alerts` | The alerts that are open now, 1,000 at most | Page **Alerts**, and the panel Detection of a run | One row for each alert, from its start to its end |
| `incidents` | The open incidents and those of the last 30 days, with their post-mortems, 1,000 at a time. For incident.io: what changed in the last 30 days | Page **Incidents** | One row for each incident. An update in the tool changes it |
| `metrics` | Two series: spans a second and p99, as the lowest, the mean and the highest value of each hour | In the lake: `outside_series_hourly` | 50 services and 2,400 rows a day at most, for 400 days |

Traces, logs and single values stay in the tool. The largest set, 5,000 services
with 20,000 calls read every 5 minutes, made the lake 4 MB larger in a day.

- **How often.** Every 5 minutes, one question at a time, and the metrics once an
  hour. `every_minutes` changes it.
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
  asked. An alert that starts and ends between two questions is not seen. Send
  the [messages](../guides/receive-alerts.md) too when that matters: an alert
  that comes both ways is one alert.

The tables:
[`outside_services`](../reference/lake/telemetry.md#outside_services) and the
ones after it.

## What goes back

With `write_back = true` each finished run of the environment goes to the tool,
usually within a minute.

- Tumult notes each run that the tool took, so a restart sends none again.
- The first time, the runs of the last day go out.
- No output, no error text, no variable and no person goes out.
- Tumult never writes a silence and never changes a rule or an alert.

### To Grafana

A run is one annotation with a start and an end. It belongs to no dashboard, so
each dashboard that asks for the tag `tumult` shows it.

| Part | Value |
|---|---|
| Text | The name of the run, its environment, service, kind of fault and outcome, and a link to its page in Krönika when `kronika_url` is set |
| Tags | `tumult`, `tumult-run:<id>`, `environment:<name>`, `service:<name>`, `fault:<kind>`, `outcome:<how it ended>` |

Grafana takes the same annotation twice. So Tumult looks for the tag with the id
of the run first, and makes no second one, also after a stop or a lost answer.

### To SigNoz

SigNoz has no way to mark a run on a chart, so the run is one OpenTelemetry span:

| Part of the span | Value |
|---|---|
| Service and name | `tumult`, `tumult.run` |
| Start and end | Those of the run |
| `resilience.experiment.name`, `resilience.experiment.id` | The name and the id of the run |
| `resilience.target.system`, `resilience.target.environment` | The service it tested, and where |
| `resilience.fault.type`, `resilience.outcome.status` | The kind of fault, and how the run ended |
| `tumult.run.url` | The page of the run in Krönika, when `kronika_url` is set |

When the daemon stops in the moment between the answer and its note, the run goes
out once more with the same trace id.

To find the runs in SigNoz, open Traces and filter by `name = 'tumult.run'`.

```toml
write_back = true
otlp_url = "http://signoz-ingester:4318"
kronika_url = "https://tumult.example.com"
```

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
| `kind` | Yes | The kind of tool: `signoz`, `grafana`, `pagerduty` or `incident_io` |
| `url` | Yes | The address of the tool, and the only one Tumult reads from. No user, no password, and nothing after `?` or `#` |
| `environment` | Yes | The environment its facts belong to, such as `staging` |
| `key_file` | Yes | The full path of the file that holds the key |
| `read` | Yes | What Tumult reads: `alerts`, `services`, `calls`, `metrics`, and only `incidents` for PagerDuty and incident.io |
| `private_address` | No, `false` | `true` when the tool is on this machine or in your own network |
| `browser_url` | No, `url` | The tool as a browser reaches it, for the link from an alert to its rule or from an incident to its page |
| `every_minutes` | No, `5` | The minutes between two reads, 1 to 60 |
| `write_back` | No, `false` | `true` sends each finished run of the environment to the tool. Not for PagerDuty and incident.io |
| `otlp_url` | SigNoz, with `write_back` | Where the tool takes OTLP over HTTP, without `/v1/traces` |
| `otlp_key_file` | No, SigNoz only | The full path of the file with the key to send with. SigNoz Cloud asks for one, which goes out as `signoz-ingestion-key` |
| `write_key_file` | No, Grafana only | The full path of the file with the key that marks runs. Without it, `key_file` is used for both |
| `metrics_source` | No, Grafana only | The uid of the data source with the numbers of Tempo. It stands at the end of the address of its page |
| `kronika_url` | No | Krönika as a browser reaches it, for the link in each run |

A field that Tumult does not know refuses the file.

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
| Mark runs with a key of its own: `write_key_file` | The key that Tumult uses most can then change nothing |

Tumult reads the key at each request, so a new key works with no restart. The key is in no log, no error and no output. When a tool sends the
key back in an answer, Tumult shows `[key]` in its place.

## Where a request may go

- Only to the host and the port in `url`, and in `otlp_url` with write back. Tumult follows no redirect and uses
  no proxy.
- Never to a link-local or a cloud metadata address, whatever the file says.
  The address behind a name is judged too.
- To a private address only with `private_address = true`.
- Over `https`, with a certificate that the machine trusts. `http` works only
  for a private address.
- One try takes 15 seconds at most, and an answer has 8 MiB at most. A busy
  server is asked three times at most. When it asks to wait longer than 10
  seconds, Tumult stops and says how long to wait. A run is sent once in a try.

Is the certificate of your tool from a CA of your own? Add the CA to the
certificates of the system, or name its PEM file in `SSL_CERT_FILE`.

## When the check fails

Each message says what to do. These are the common ones.

| The message says | Do this |
|---|---|
| the server does not take the key | Make a new key in the tool and put it in the key file |
| the key has no right to this | Give the user of the key the role to read it, or take it out of `read` |
| the key may not write there | Give the service account the role Editor, or name another key in `write_key_file` |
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

---
title: Connect Tumult to your tools
parent: Operate
nav_order: 3.5
summary: "Let Tumult read the services, calls and alerts of your SigNoz or Dynatrace, tell it of finished runs, and keep the keys safe"
---

# Connect Tumult to your tools

Your team already has a tool that sees alerts, services and metrics. This
page says how to connect Tumult to it, what comes in, and what goes back.

A connector reads what the tool knows, and the Star Map and the page Alerts show
it with its source. When you turn it on, a connector also tells the tool of each
finished run.

| Kind | Tested with |
|---|---|
| `signoz` | A real SigNoz, v0.157.2 |
| `dynatrace` | **A stand-in that we wrote, and never a real Dynatrace.** See [what is not proven](#what-is-not-proven-for-dynatrace) |

```mermaid
flowchart LR
  accTitle: What goes between Tumult and a tool of yours
  accDescr: The connectors file names the tool, and a key file of its own holds the key. tumultd reads services, calls, open alerts and a few hourly series from the tool with that key, through one guarded client, and keeps them in its lake. The Star Map and the page Alerts show them with their source. When write back is on, tumultd sends each finished run to the tool as one span.
  file["Connectors file<br/>and key file"] --> daemon["tumultd"]
  tool["Your tool, such as SigNoz"] -->|"services, calls,<br/>open alerts, hourly series"| daemon
  daemon -->|"finished runs,<br/>only with write_back"| tool
  daemon --> lake[("Lake")]
  lake --> map["Star Map"]
  lake --> alerts["Page Alerts"]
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

## Connect Dynatrace

> Tumult was tested against a stand-in, not against a real Dynatrace. Start with
> an environment that is not production, and tell us what you find.
{: .important }

1. In Dynatrace, make a service user that can only read, and a platform token
   for it with an end date. Give the token the scopes of what you want to read:

   | `read` | Scopes | What a question costs |
   |---|---|---|
   | `services`, `calls` | `storage:buckets:read`, `storage:smartscape:read` | Nothing |
   | `metrics` | Those, and `storage:metrics:read` | Nothing extra |
   | `alerts` | Those of `services`, and `storage:events:read` | The data it reads. See [what a day costs](#what-a-day-of-dynatrace-costs) |

2. Put the token in a file that only you can read, as in step 2 for SigNoz.
3. Write the entry in `~/.tumult/connectors.toml`.

   ```toml
   [[connector]]
   name = "dynatrace-team"
   kind = "dynatrace"
   url = "https://abc12345.apps.dynatrace.com"
   environment = "staging"
   key_file = "/home/you/.tumult/keys/dynatrace"
   read = ["services", "calls", "alerts"]
   ```

4. Run `tumult connector check dynatrace-team`. It says for each part whether
   the token may read it.

| In Dynatrace | In Tumult |
|---|---|
| A service of the topology | A service on the Star Map. Its stable id is kept in `remote_id` |
| Two services with one name | One name with no id, no series and no numbers: Tumult does not guess |
| A call from a service to a service or a monitored database | An arrow on the Star Map. The topology has no numbers for it |
| An open problem of the last 7 days | An alert, on the service that Dynatrace names as the root cause, else on the one service it affects. With more than one, no service is named. It has no link to Dynatrace, as we do not know the address of the page |
| Requests a second, and p99 of the response time | `requests_per_s` and `p99_ns` for each hour |

### What a day of Dynatrace costs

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
- At the limit Dynatrace stops and gives a part of the answer. Tumult then says
  so on the page Alerts, and ends no alert on a part.
- `tumult connector check` asks for the problems once too.
- An event for a run is charged as data that you send, and is about 1 KB.

### What is not proven for Dynatrace

No real Dynatrace was asked. These come from its public pages, and some of them
from what we know of the product:

| What | When it is wrong |
|---|---|
| The form of the answers and of the questions | The feed fails, and the page Alerts says so |
| The names of the two metrics, and microseconds for the response time | No series, or a wrong p99 |
| An open problem is in the answer for 7 days at least | An alert ends too early |
| The scope to send events. The pages of Dynatrace differ, and `openpipeline:events.davis:ingest` or the classic `events.ingest` is the best reading | The feed `runs` fails |
| The address for events, `https://abc12345.live.dynatrace.com` | The feed `runs` fails |

Dynatrace Managed is not supported.

### Try it with no account

The demo has a small server of our own in the place of Dynatrace. It is off by
default, its values are made up, and its name is `dynatrace-stand-in` on every
page:

```bash
COMPOSE_PROFILES=dynatrace-stand-in make demo
```

Its page, <http://localhost:3302/>, shows the event of each run.

## What Tumult reads

Each only when `read` names it. The numbers are those of SigNoz; the
[table for Dynatrace](#connect-dynatrace) says what differs.

| `read` | What comes | Where you see it | Kept |
|---|---|---|---|
| `services` | Each service SigNoz saw: requests a second, share of errors, p99 | Star Map, under **Seen by** | The numbers of the last window. 5,000 services at most, each for 90 days after it was seen last |
| `calls` | Which service calls which service or database, with the same numbers | Star Map, on the arrow | The same, 20,000 calls at most |
| `alerts` | The alerts that are open now, 1,000 at most | Page **Alerts**, and the panel Detection of a run | One row for each alert, from its start to its end |
| `metrics` | Two series: spans a second and p99, as the lowest, the mean and the highest value of each hour | In the lake: `outside_series_hourly` | 50 services and 2,400 rows a day at most, for 400 days |

Traces, logs and single values stay in SigNoz. The largest set, 5,000 services
with 20,000 calls read every 5 minutes, made the lake 4 MB larger in a day.

- **How often.** Every 5 minutes for SigNoz and every 15 for Dynatrace, one
  question at a time, and the metrics once an hour. `every_minutes` changes it.
- **After a stop.** Tumult goes on where it was, for a day at most. What a tool
  saw before that is not read.
- **After a failure.** It waits longer each time, 15 minutes at most, or as long
  as the tool asks. What it knew stays, with its age.
- **Nothing is declared.** What a tool saw never changes or removes what a person
  declared, and the numbers of two tools are never added up.
- **All services of the key count for one environment**, the one in the file.
  When one SigNoz holds staging and production, both show under it.
- **Which services have series?** Those that a run tested, that a
  [topology](../guides/chaosgraph.md#declare-your-topology) declares, or that
  send spans to Tumult in the same environment.
- **When does an alert end?** When the tool no longer lists it, at the time Tumult
  asked. An alert that starts and ends between two questions is not seen. Send
  the [messages](../guides/receive-alerts.md) too when that matters: an alert of
  SigNoz that comes both ways is one alert.

The tables:
[`outside_services`](../reference/lake/telemetry.md#outside_services) and the
ones after it.

## What goes back

With `write_back = true` each finished run of the environment goes to the tool,
usually within a minute.

### To SigNoz: one span

SigNoz has no way to mark a run on a chart, so the run is one OpenTelemetry span:

| Part of the span | Value |
|---|---|
| Service and name | `tumult`, `tumult.run` |
| Start and end | Those of the run |
| `resilience.experiment.name`, `resilience.experiment.id` | The name and the id of the run |
| `resilience.target.system`, `resilience.target.environment` | The service it tested, and where |
| `resilience.fault.type`, `resilience.outcome.status` | The kind of fault, and how the run ended |
| `tumult.run.url` | The page of the run in Krönika, when `kronika_url` is set |

That is the whole list: no output, no error text, no variable and no person.

- Tumult notes each run that the tool took, so a restart sends none again. When
  the daemon stops in the moment between the two, the run goes out once more
  with the same trace id.
- The first time, the runs of the last day go out.
- Tumult never writes a silence and never changes a rule or an alert.

To find the runs in SigNoz, open Traces and filter by `name = 'tumult.run'`.

```toml
write_back = true
otlp_url = "http://signoz-ingester:4318"
kronika_url = "https://tumult.example.com"
```

### To Dynatrace: one event

The run is one event of the type `CUSTOM_INFO`, with the start and the end of
the run. This type opens no problem, so it pages nobody.

| Part of the event | Value |
|---|---|
| Title | `Tumult: Stop the cache, completed` |
| Where it is | On the service with the name of the target. When there is none, on the whole environment |
| `tumult.run.id`, `tumult.experiment`, `tumult.environment` | The id, the name and the environment of the run |
| `tumult.target`, `tumult.fault`, `tumult.outcome` | What it tested, the kind of fault, and how the run ended |
| `tumult.run.url` | The page of the run in Krönika, when `kronika_url` is set |

That is the whole list here too. It needs a second token, in a file of its own,
that may send events and do nothing else:

```toml
write_back = true
events_key_file = "/home/you/.tumult/keys/dynatrace-events"
kronika_url = "https://tumult.example.com"
```

A platform token and a classic token both work here. When the daemon stops in
the moment between the answer of Dynatrace and its own note, the event goes out
once more, with the same `tumult.run.id`.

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
| `kind` | Yes | The kind of tool: `signoz` or `dynatrace` |
| `url` | Yes | The address of the tool, and the only one Tumult reads from. No user, no password, and nothing after `?` or `#`. For Dynatrace `https://<your environment>.apps.dynatrace.com` |
| `environment` | Yes | The environment its facts belong to, such as `staging` |
| `key_file` | Yes | The full path of the file that holds the key |
| `read` | Yes | What Tumult reads: `alerts`, `services`, `calls`, `metrics` |
| `private_address` | No, `false` | `true` when the tool is on this machine or in your own network |
| `browser_url` | No, `url` | SigNoz only: the tool as a browser reaches it, for the link from an alert to its rule |
| `every_minutes` | No, `5`; `15` for Dynatrace | The minutes between two reads, 1 to 60 |
| `write_back` | No, `false` | `true` sends each finished run of the environment to the tool. SigNoz needs `otlp_url` for it, and Dynatrace `events_key_file` |
| `otlp_url` | With `write_back` | SigNoz only: where the tool takes OTLP over HTTP, without `/v1/traces` |
| `otlp_key_file` | No | SigNoz only: the full path of the file with the key to send with. SigNoz Cloud asks for one, which goes out as `signoz-ingestion-key` |
| `events_key_file` | With `write_back` | Dynatrace only: the full path of the file with the token that may send events |
| `kronika_url` | No | Krönika as a browser reaches it, for the link in each run |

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

Tumult reads the key at each request, so a new key works with no restart. The key is in no log, no error and no output. When a tool sends the
key back in an answer, Tumult shows `[key]` in its place.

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
| the server has a private address | Add `private_address = true` when the address is right |
| the server sends Tumult to another address | Put the address where your browser ends in `url` |
| the server answered with a web page | Check that `url` is the tool itself, and that no sign-in page is before it |
| others than its owner may read it | `chmod 600` on the key file |

## Next

- [Daemon settings and health](daemon-settings.md): `TUMULT_CONNECTORS_FILE`
  and the other settings.
- [CLI reference](../guides/cli-reference.md#tumult-connector): the commands
  and their flags.

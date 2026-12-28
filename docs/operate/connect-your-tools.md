---
title: Connect Tumult to your tools
parent: Operate
nav_order: 3.5
summary: "Let Tumult read the services, calls and alerts of your SigNoz, tell it of finished runs, and keep the keys safe"
---

# Connect Tumult to your tools

Your team already has a tool that sees alerts, services and metrics. This
page says how to connect Tumult to it, what comes in, and what goes back.

A connector reads what the tool knows, and the Star Map and the page Alerts show
it with its source. When you turn it on, a connector also tells the tool of each
finished run. The first kind is SigNoz.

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

## What Tumult reads

Each only when `read` names it.

| `read` | What comes | Where you see it | Kept |
|---|---|---|---|
| `services` | Each service SigNoz saw: requests a second, share of errors, p99 | Star Map, under **Seen by** | The numbers of the last window. 5,000 services at most, each for 90 days after it was seen last |
| `calls` | Which service calls which service or database, with the same numbers | Star Map, on the arrow | The same, 20,000 calls at most |
| `alerts` | The alerts that are open now, 1,000 at most | Page **Alerts**, and the panel Detection of a run | One row for each alert, from its start to its end |
| `metrics` | Two series: spans a second and p99, as the lowest, the mean and the highest value of each hour | Page **Performance**: [what is odd and what will reach a limit](../guides/odd-behaviour.md) | 50 services and 2,400 rows a day at most, for 400 days |

Traces, logs and single values stay in SigNoz. The largest set, 5,000 services
with 20,000 calls read every 5 minutes, made the lake 4 MB larger in a day.

- **How often.** Every 5 minutes, one question at a time, and the metrics once an
  hour. `every_minutes` changes it.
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
- **When does an alert end?** When SigNoz no longer lists it, at the time Tumult
  asked. An alert that starts and ends between two questions is not seen. Send
  the [messages](../guides/receive-alerts.md) too when that matters: an alert
  that comes both ways is one alert.

The tables:
[`outside_services`](../reference/lake/telemetry.md#outside_services) and the
ones after it.

## What goes back

With `write_back = true` each finished run of the environment goes to the tool,
usually within a minute. SigNoz has no way to mark a run on a chart, so the run
is one OpenTelemetry span:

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
| `kind` | Yes | The kind of tool: `signoz` |
| `url` | Yes | The address of the tool, and the only one Tumult reads from. No user, no password, and nothing after `?` or `#` |
| `environment` | Yes | The environment its facts belong to, such as `staging` |
| `key_file` | Yes | The full path of the file that holds the key |
| `read` | Yes | What Tumult reads: `alerts`, `services`, `calls`, `metrics` |
| `private_address` | No, `false` | `true` when the tool is on this machine or in your own network |
| `browser_url` | No, `url` | The tool as a browser reaches it, for the link from an alert to its rule |
| `every_minutes` | No, `5` | The minutes between two reads, 1 to 60 |
| `write_back` | No, `false` | `true` sends each finished run of the environment to the tool. It needs `otlp_url` |
| `otlp_url` | With `write_back` | Where the tool takes OTLP over HTTP, without `/v1/traces` |
| `otlp_key_file` | No | The full path of the file with the key to send with. SigNoz Cloud asks for one, which goes out as `signoz-ingestion-key` |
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
| the server has a private address | Add `private_address = true` when the address is right |
| the server sends Tumult to another address | Put the address where your browser ends in `url` |
| the server answered with a web page | Check that `url` is the tool itself, and that no sign-in page is before it |
| others than its owner may read it | `chmod 600` on the key file |

## Next

- [Daemon settings and health](daemon-settings.md): `TUMULT_CONNECTORS_FILE`
  and the other settings.
- [CLI reference](../guides/cli-reference.md#tumult-connector): the commands
  and their flags.

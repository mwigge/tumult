---
title: The connectors file and its keys
parent: Connect Tumult to your tools
grand_parent: Operate
nav_order: 8
summary: "Every field of connectors.toml, how to keep a key safe, where a request may go, and what to do when the check fails"
---

# The connectors file and its keys

```mermaid
flowchart LR
  accTitle: The connectors file and its key files
  accDescr: The connectors file names each tool and the path of a key file. The command tumult connector and the daemon read both. A request goes only to the address in the file.
  F["connectors.toml<br/>names the tool"] --> K["Key file<br/>only its owner reads it"]
  F --> C["tumult connector"]
  F --> D["tumultd,<br/>once at its start"]
  K --> C
  K --> D
  C --> U["Only the address<br/>in the file"]
  D --> U
```

## The fields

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

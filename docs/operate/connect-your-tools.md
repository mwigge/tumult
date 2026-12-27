---
title: Connect Tumult to your tools
parent: Operate
nav_order: 3.5
summary: "The connectors file: name the observability tools your team already uses, keep their keys safe, and check that Tumult can read them"
---

# Connect Tumult to your tools

Your team already has a tool that sees alerts, services and metrics. This
page says how to let Tumult reach it, and how to check that it works.

In this version a connector is **listed and checked**. Tumult does not copy
data from the tool yet, and it writes nothing to it. The only kind so far is
SigNoz.

```mermaid
flowchart LR
  accTitle: How Tumult reaches a tool of yours
  accDescr: You write the address of the tool in the connectors file and the key in a file of its own. The tumult command line and the daemon read the connectors file. The check goes through one guarded client to the one address in the file.
  file["Connectors file"] --> tumult["tumult connector check"]
  file --> daemon["tumultd, at its start"]
  key["Key file, private"] --> client
  tumult --> client["Guarded client"]
  client -->|"only this address"| tool["Your tool"]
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
   read = ["alerts", "services"]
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
     reads       alerts, services
     write back  off
     signed in   yes, as tumult-reader (signoz-viewer)
     alerts      the key may read them
     services    the key may read them
   Connector 'signoz-team' works.
   ```

`tumult connector list` shows every connector of the file and sends nothing.

Tumult asks SigNoz by the routes that its API documents of v0.157.2 describe.
It was tested against a stand-in, not against a running SigNoz.

## The connectors file

| Field | Needed | What it says |
|---|---|---|
| `name` | Yes | The name in commands and logs: letters, digits, dots, `-` and `_`, at most 64 |
| `kind` | Yes | The kind of tool: `signoz` |
| `url` | Yes | The address of the tool, and the only one Tumult sends a request to. No user, no password, and nothing after `?` or `#` |
| `environment` | Yes | The environment its facts belong to, such as `staging` |
| `key_file` | Yes | The full path of the file that holds the key |
| `read` | Yes | What Tumult reads: `alerts`, `services`, `calls`, `metrics` |
| `private_address` | No, `false` | `true` when the tool is on this machine or in your own network |
| `write_back` | No, `false` | `true` lets Tumult write to the tool. No kind can do it yet, and the check says so |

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

Tumult reads the key at each request, so a new key works at once, with no
restart. The key is in no log, no error and no output. When a tool sends the
key back in an answer, Tumult shows `[key]` in its place.

## Where a request may go

- Only to the host and the port in `url`. Tumult follows no redirect and uses
  no proxy.
- Never to a link-local or a cloud metadata address, whatever the file says.
  The address behind a name is judged too.
- To a private address only with `private_address = true`.
- Over `https`, with a certificate that the machine trusts. `http` works only
  for a private address.
- One try takes 15 seconds at most, and an answer has 8 MiB at most. A busy
  server is asked three times at most. When it asks to wait longer than 10
  seconds, Tumult stops and says how long to wait.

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

---
title: Connect Tumult to your tools
parent: Operate
nav_order: 3.5
has_children: true
# The page links its child pages, so no list of them at the end.
has_toc: false
summary: "Let Tumult read the services, calls, alerts and incidents of your SigNoz, Grafana, Dynatrace, PagerDuty or incident.io, tell it of finished runs, and keep the keys safe"
---

# Connect Tumult to your tools

Your team already has a tool that sees alerts, services or incidents. A
**connector** reads what it knows, and Tumult suggests a test from it.

| Your tool | What Tumult reads | What a finished run is there | Tested with |
|---|---|---|---|
| [SigNoz](connect-signoz.md) | Services, calls, alerts, metrics | One span | SigNoz v0.157.2 |
| [Grafana](connect-grafana.md) | Its own alerts. With a Tempo: services, calls and metrics too | One mark on your dashboards | Grafana 13.4.1, Tempo 2.9.4 and Prometheus 2.51. Not with Grafana Cloud |
| [Dynatrace](connect-dynatrace.md) | Services, calls, problems, metrics | One event | **Our own stand-in, never a real Dynatrace** |
| [PagerDuty](connect-pagerduty.md) | Incidents and their reviews | Nothing | **Our own stand-in, never the real PagerDuty** |
| [incident.io](connect-incident-io.md) | Incidents and their post-mortems | Nothing | **Our own stand-in, never the real incident.io** |

![From your tools to a tested fix: the connectors of tumultd read alerts, incidents, services and hourly numbers into the lake, the pages show them with a suggested test, and a finished run goes back to the tool](../images/3.0/diagrams/flow-connect-tools.svg)

## See it first, with no account

```bash
COMPOSE_PROFILES=incident-stand-ins make demo
```

The demo starts a small server of ours in the place of PagerDuty and
incident.io, with made-up incidents. Follow
[From an alert to a passed test](../guides/alert-to-passed-test.md), or open
**Alerts**: each connector has a line.

<!-- Screenshot to come: docs/images/3.1.4/screenshots/alerts.png, the page Alerts: a line for the receiver and for each connector, then the alerts with the run they came during and the test they lead to. -->

## Connect a tool

The steps are the same for each tool. The page of your tool says which key to
make and what to write in step 3.

1. **Make a key** in your tool that can only read.
2. **Put the key in a file** that only you can read. The command waits for you
   to paste the key and press Enter, so it is not in the history of your shell.

   ```bash
   mkdir -p ~/.tumult/keys
   chmod 700 ~/.tumult ~/.tumult/keys
   (umask 077; read -rs KEY; printf '%s\n' "$KEY" > ~/.tumult/keys/signoz)
   ```

3. **Name the tool** in `~/.tumult/connectors.toml`. Use the full path of the
   key file: `~` does not work in it.

   ```toml
   [[connector]]
   name = "signoz-team"
   kind = "signoz"
   url = "https://signoz.example.com"
   environment = "staging"
   key_file = "/home/you/.tumult/keys/signoz"
   read = ["alerts", "services", "calls"]
   ```

4. **Check it.** The command sends nothing about a run.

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

5. **Give the file to the daemon.** Set `TUMULT_CONNECTORS_FILE` to its full
   path and start `tumultd` again. The files must then belong to root or to the
   user that runs `tumultd`.

`tumult connector list` shows every connector of the file and asks no tool.

## Go on

| You want to | Page |
|---|---|
| Know what comes in, how often, and what goes back | [What Tumult reads and sends](what-connectors-read.md) |
| Get from an incident to a test, and know who reads its text | [Incidents of your tools](incidents-of-your-tools.md) |
| Look up a field, keep the key safe, or fix a failed check | [The connectors file and its keys](connectors-file.md) |
| Send alerts with a webhook in place of a key | [Receive alerts](../guides/receive-alerts.md) |
| Look up a command | [CLI reference](../guides/cli-reference.md#tumult-connector) |

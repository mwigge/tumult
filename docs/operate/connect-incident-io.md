---
title: Connect incident.io
parent: Connect Tumult to your tools
grand_parent: Operate
nav_order: 5
summary: "Read the incidents of incident.io and their post-mortems, and get the test that each one asks for"
---

# Connect incident.io

> **We tested against a stand-in that we wrote, and never against the real
> incident.io.** Tell us what you find.
{: .important }

Tumult reads incidents and their post-mortems. It changes nothing there.

```mermaid
flowchart LR
  accTitle: Tumult and incident.io
  accDescr: tumultd reads the incidents and the post-mortems of incident.io. The page Incidents shows each one with the test it leads to. Nothing goes back.
  P[incident.io] -->|"incidents,<br/>post-mortems"| T[tumultd]
  T --> I["Page Incidents:<br/>the test it leads to"]
```

## Try it with no account

```bash
COMPOSE_PROFILES=incident-stand-ins make demo
```

The made-up incidents are on the page **Incidents**. More in
[the demo of the incident tools](incidents-of-your-tools.md#see-it-in-the-demo).

## 1. Make the key

Open **Settings**, **API keys**. Make a key with only the rights to view. See
[API keys](https://docs.incident.io/admin/api-keys).

## 2. Write the entry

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

Then [check it and start the daemon](connect-your-tools.md#connect-a-tool).

## 3. Open an incident

Its service comes from a custom field with the name **Service**, **Services**,
**Affected services** or **Impacted services**. Tumult keeps
[no text of a private incident](incidents-of-your-tools.md#when-the-text-goes).
Go on with
[From an incident to a test](incidents-of-your-tools.md#from-an-incident-to-a-test).

## What is not proven

The answers are read by the public API documents.

| What | When it is wrong |
|---|---|
| The form of the answers | The feed fails, and the page Alerts says so |
| A key with only the rights to view reads the post-mortems | A note says that the key may read no post-mortem |
| The name of the field with the services | The incident has no service, until a person adds a link |

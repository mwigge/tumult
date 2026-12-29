---
title: Connect PagerDuty
parent: Connect Tumult to your tools
grand_parent: Operate
nav_order: 4
summary: "Read the incidents of PagerDuty and their reviews, and get the test that each one asks for"
---

# Connect PagerDuty

> **We tested against a stand-in that we wrote, and never against the real
> PagerDuty.** Tell us what you find.
{: .important }

Tumult reads incidents and their Post-Incident Reviews. It changes nothing there.

```mermaid
flowchart LR
  accTitle: Tumult and PagerDuty
  accDescr: tumultd reads the incidents and the reviews of PagerDuty. The page Incidents shows each one with the test it leads to. Nothing goes back.
  P[PagerDuty] -->|"incidents,<br/>reviews"| T[tumultd]
  T --> I["Page Incidents:<br/>the test it leads to"]
```

## Try it with no account

```bash
COMPOSE_PROFILES=incident-stand-ins make demo
```

The made-up incidents are on the page **Incidents**. More in
[the demo of the incident tools](incidents-of-your-tools.md#see-it-in-the-demo).

## 1. Make the key

Open **Integrations**, **Developer Tools**, **API Access Keys**. Make a key and
tick **Read-only API Key**. It can then change nothing. See
[API access keys](https://support.pagerduty.com/main/docs/api-access-keys).

## 2. Write the entry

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

| Field | Value |
|---|---|
| `url` | In the EU `https://api.eu.pagerduty.com` |
| `browser_url` | Where your team opens PagerDuty, for the link from an incident to its page |

Then [check it and start the daemon](connect-your-tools.md#connect-a-tool).

## 3. Open an incident

Its service is the one that PagerDuty names, and its post-mortem is the
Post-Incident Review. Go on with
[From an incident to a test](incidents-of-your-tools.md#from-an-incident-to-a-test).

## What is not proven

The answers are read by the public API documents.

| What | When it is wrong |
|---|---|
| The form of the answers | The feed fails, and the page Alerts says so |
| Every incident that is over comes, the last one first | Some that are over are missing |
| An answer that says there is no review, for a plan without them | A note says that the key may read no post-mortem |

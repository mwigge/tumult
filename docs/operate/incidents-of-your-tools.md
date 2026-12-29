---
title: Incidents of your tools
parent: Connect Tumult to your tools
grand_parent: Operate
nav_order: 6
summary: "From an incident of PagerDuty or incident.io to a test, what Tumult keeps of it, who reads the text and when it goes"
---

# Incidents of your tools

The page **Incidents** shows the incidents of
[PagerDuty](connect-pagerduty.md) and [incident.io](connect-incident-io.md)
under **From your tools**. Each has the test it leads to, or why there is none.

<!-- Screenshot to come: docs/images/3.1.4/screenshots/incidents-tools.png, the incidents of two tools: one is open and leads to a test, and two are over. -->

## From an incident to a test

```mermaid
flowchart TD
  accTitle: From an incident to a test
  accDescr: The title of an incident leads to a test by the table for alerts, when a registered experiment has the same service. When the incident is over, its post-mortem proposes what went wrong, a person confirms it, and the test for that takes the place of the first one.
  I[Incident] --> S{Service with the<br/>same name in Tumult?}
  S -->|no| L[Add a link to<br/>the service]
  L --> T
  S -->|yes| T[Title: a test<br/>by the table for alerts]
  T --> O{Post-mortem?}
  O -->|yes| P[Tumult proposes,<br/>you confirm]
  P --> N[The test for<br/>what went wrong]
  O -->|no| R[See the test]
  N --> R
```

| The incident | What happens |
|---|---|
| Its service has the same name in a registered experiment | Tumult suggests the test, by [the table for alerts](../guides/alert-to-test.md#symptoms-and-tests) |
| Its service has another name | Open the incident and add a link to the service as Tumult knows it. Your links stay when the tool changes the incident |
| An alert told of the same trouble | One suggestion, which counts both |
| It has a post-mortem | Press **Read the post-mortem**. You confirm what is true, and [the test for that](../guides/odd-behaviour.md#read-the-cause-from-a-post-mortem) takes the place of the one from the title |

<!-- Screenshot to come: docs/images/3.1.4/screenshots/incident-open.png, the page of an open incident of PagerDuty: what the tool says, and the missing test in two lines with the button See the test. -->

What you can do depends on the state:

| State | Name what went wrong | The missing test |
|---|---|---|
| over | Yes | A test counts when it ran after the end. When the tool gives no end, the time of its last change counts |
| open | Yes | Shown, but no test counts before the end |
| unknown | Yes | None: nobody can tell if the incident ended |
| taken back | No, only take a cause back | None |

An incident of a tool is no report to an authority. The
[DORA score](../guides/dora-score.md) does not read it, and Tumult never says how
grave it is for DORA.

## See it in the demo

```bash
COMPOSE_PROFILES=incident-stand-ins make demo
```

| What | Where |
|---|---|
| Three made-up incidents | Page **Incidents**, and <http://localhost:3303/>, the page of the stand-in |
| Their two connectors | `pagerduty-stand-in` and `incident-io-stand-in`, on every page |
| Both stand-ins of the demo | `COMPOSE_PROFILES=dynatrace-stand-in,incident-stand-ins make demo` |
| Switch them off | `COMPOSE_PROFILES= make demo`. It takes every other profile away too, and Krönika keeps what it read |

It is off by default. Tumult calls any server that is not at an address of the
tool a "PagerDuty stand-in" or an "incident.io stand-in".

## What is kept of an incident

| Kept | Not kept |
|---|---|
| Its id, title, state, severity, service and times | Who opened it, who took it, who acknowledged it, and every role |
| The post-mortem of one that is over, 32,000 characters at most | Notes, messages, calls and follow-ups |
| | Names that the tool gives for the incident, and e-mail addresses: they are taken out of the title and the post-mortem |
| | The title and the post-mortem of one that is private, declined, merged or deleted in the tool |

**A name that only stands in the text stays**, such as "Kim restarted it". Tumult can
not know that it is a person. Write roles in a post-mortem, not names.

## Who reads the text

The title and the post-mortem are for an Operator and up.

| Way | Viewer | Operator and up |
|---|---|---|
| Page **Incidents**, `GET /api/incidents`, `tumult incident` | Ids, state, severity, times, services and links | The text too |
| Suggested tests | The id of the incident, and what kind of trouble it was | The same |
| What went wrong | What a person confirmed, in the words of Tumult | Also the sentences that a read of the post-mortem found |
| SQL of a user or an agent: `tumult_analyze_store`, `POST /api/ask` | No text | No text |
| The [portable archive](../guides/data-portability.md#portable-archive) | No text in it | No text in it |
| A copy of the lake file, such as `tumult store backup` | Who holds the file reads all of it | The same |

## When the text goes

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

## Next

- [From an alert to a test](../guides/alert-to-test.md)
- [Incident rows](../guides/dora-incidents.md): the incidents you report to an
  authority

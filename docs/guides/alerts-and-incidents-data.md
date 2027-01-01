---
title: The data of alerts and incidents
parent: Send telemetry
grand_parent: Guides
nav_order: 10
summary: "The tables behind alerts, incidents, causes and suggested tests: one diagram, what one row is, and queries to copy with their answers"
---

# The data of alerts and incidents

What Tumult keeps of an alert and an incident, and how it leads to a test. Read
it before you write a query.

![The data model: an alert is a row of alert_events, an incident a row of incident_versions with its text, its links and its confirmed causes. Both lead to a suggested test, which is worked out and not stored. Once you start it, it is a draft and a run](../images/3.0/diagrams/model-alerts-incidents.svg)

## What one row is

| Table | One row is | You join it by |
|---|---|---|
| [`alert_events`](../reference/lake/telemetry.md#alert_events) | One alert, from its start to its end. A repeat changes the row | `service`, `environment` |
| [`incident_versions`](../reference/lake/dora.md#incident_versions) | One incident of a tool, or one report to an authority | `lei`, `incident_ref` |
| [`incident_links`](../reference/lake/dora.md#incident_links) | One link of an incident: to a service, a test or a function | `lei`, `incident_ref` |
| [`incident_causes`](../reference/lake/dora.md#incident_causes) | One thing that went wrong, confirmed by a person | `lei`, `incident_ref` |
| [`incident_texts`](../reference/lake/dora.md#incident_texts) | The title and the post-mortem. No SQL over the daemon and no agent reads it. Who holds the lake file can | `lei`, `incident_ref` |
| [`experiment_drafts`](../reference/lake/daemon.md#experiment_drafts) | One version of a test you started | `id`, `registry_id` |
| [`runs`](../reference/lake/daemon.md#runs) | One run you asked for | `registry_id`, `experiment_id` |

| Not stored | Where it comes from |
|---|---|
| The suggested test | Worked out each time from the open alerts and incidents, the [table of symptoms](alert-to-test.md#symptoms-and-tests) and your registered experiments |
| The run an alert came during | The service, the environment and the [time](receive-alerts.md#alerts-during-a-test) |

## Queries to copy

The rows are from the demo with its incident stand-ins, and three alerts that we
sent. Yours differ. `tumult analyze` needs the lake for itself: stop `tumultd`
first, or read a [backup](data-portability.md#full-backup-and-restore).

**Which alerts are open?**

```sql
SELECT name, service, severity, notices, resolved_at_ns IS NULL AS open
FROM alert_events ORDER BY started_at_ns DESC
```

```text
name            service        severity  notices  open
PostgresqlDown  demo-postgres  critical  1        true
JobsNotReady    api-worker     critical  1        false
HighErrorRate   demo-app       critical  1        false
```

**Which alert came during a run of the same service?** The five minutes after the
run count too.

```sql
SELECT a.name, r.experiment_name,
       round((a.started_at_ns - r.ts_ns) / 1e9, 1) AS seconds_after_start
FROM alert_events a
JOIN run_roots r ON r.target_system = a.service
WHERE a.started_at_ns BETWEEN r.ts_ns AND r.ts_ns + r.duration_ns + 300000000000
```

```text
name          experiment_name                                                                 seconds_after_start
JobsNotReady  api-worker jobs SLO: a short freeze of the worker while the budget allows care  3.0
```

**Which services had an incident?** An incident of a tool has the stage `none`. A
report to an authority has a stage.

```sql
SELECT v.source, v.incident_ref, v.stage, l.target AS service
FROM incident_versions v JOIN incident_links l USING (lei, incident_ref)
WHERE l.kind = 'service' ORDER BY v.source, v.incident_ref
```

```text
source       incident_ref        stage         service
dora-its     DEMO-INC-1          initial       api-worker
dora-its     DEMO-INC-1          intermediate  api-worker
dora-its     DEMO-INC-1          final         api-worker
incident_io  INC-1               none          demo-postgres
pagerduty    PSTANDIN1798521155  none          demo-postgres
pagerduty    PSTANDINOVER        none          demo-app
```

**What came of the suggested tests?**

```sql
SELECT d.version, d.environment, d.drafted_by, r.state, g.name
FROM experiment_drafts d
JOIN runs r USING (registry_id)
JOIN run_registry g ON g.id = d.registry_id
```

```text
version  environment  drafted_by  state             name
1        demo         admin       pending_approval  Stop demo-postgres without warning, and start it again after 2 seconds
```

## From an alert to its test, over the API

```bash
curl -H "Authorization: Bearer $TUMULT_DAEMON_TOKEN" \
  "$TUMULT_DAEMON_URL/api/alerts/suggestions?environment=demo"
```

| Field | What it says |
|---|---|
| `test.summary` | What the test does and when it passes |
| `test.reads` | The secrets that the test reads, by name, and whether the tool policy lists each |
| `candidate` | The id to read the whole test with `GET /api/candidates/{id}` |

Every route is in the [HTTP API](../reference/http-api.md#star-map-scores-and-risks).

## Next

- [What Tumult reads and sends](../operate/what-connectors-read.md)
- [Who reads the text of an incident](../operate/incidents-of-your-tools.md#who-reads-the-text)
- [What the lake holds](../operate/lake-tables.md): every other table

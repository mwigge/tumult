---
title: Recovery, incidents and SLOs
parent: Krönika pages
grand_parent: Reference
nav_order: 3
summary: "The Disaster recovery, Incidents and SLO pages: what each answers and where its data comes from"
---

# Recovery, incidents and SLOs

These pages follow how well a service comes back and how well it serves:
the DR tests of each target, the major incidents a legal entity reported,
and the SLOs with their error budget.

![The data model of the recovery pages: runs, manual records, plans, incidents and SLO tables, and the API of the DR, Incidents and SLO pages](../images/3.0/diagrams/model-kronika-recovery.svg)

## Pages

### Disaster recovery

Route `/dr`. Which target needs its next DR test, and did the last one meet
its RTO and RPO?

![Disaster recovery: the due register of each target, and its RTO and RPO over time](../images/3.0/screenshots/dr.png)

A DR test is a run of kind `dr`, or a submitted or verified manual record
of a type the house counts as DR: by default `failover`, `drill`,
`restore` and `backup`. An aborted or interrupted run proves nothing, so it
is no DR test anywhere: not on the page, in the API, in the DR test report
or in the due register.

| Part | What it shows | Data from |
|---|---|---|
| Due register | One row per target: its state, its last DR test with date, origin and verdict, when the next is due and why, the plan that covers it, and the RTO and RPO held against what the last test measured | `GET /api/dr`; [`experiments`, `nfr_verdicts`](../operate/lake-tables.md#a-run-and-its-evidence), [`manual_experiments`, `manual_exercise_plans`](../operate/lake-tables.md#manual-records), [`ict_functions`](../operate/lake-tables.md#the-register-the-score-and-dora), `org.yaml` |
| RTO and RPO over time | Per target, what each test measured, with the target as a dashed line. A diamond is a manual test. A triangle is a run that did not recover, drawn at the least its RTO was | `GET /api/dr`; the view [`dr_tests`](../operate/lake-tables.md#the-views) |
| DR tests in the period | Newest first, 20 to a page. A run links its page, a record opens on the Manual page | `GET /api/dr` |
| Filters | A target, an environment and a period of 90 days, 1 year or 3 years, kept in the URL | `GET /api/dr` |

The state of a target in the register:

| State | When |
|---|---|
| `ok` | The next test is due in more than 30 days |
| `due` | The next test is due within 30 days |
| `overdue` | The day of the next test is past |
| `never tested` | The target has no DR test |

Under the day the next test is due, a row names the changes of an open
[re-test after a change](../guides/retest-after-change.md) that a DR test
of the target answers. Read
[When a DR test is overdue](kronika-manual.md#when-a-dr-test-is-overdue).
A lake with no DR test says so, and links to the
[DR guide](../guides/disaster-recovery.md) and to the Manual page.

`GET /api/dr` answers with three parts:

| Field | What it holds |
|---|---|
| `targets` | The register. A target has `retest`, the open re-test a DR test of it answers, and `cause`: `interval`, or `change` when the re-test is due sooner |
| `tests` | One page of the DR tests of the period, with the columns of `dr_tests`. A run that did not recover has `rto_at_least_s`, the least its RTO was |
| `summary` | The targets per state, and the tests per origin and verdict |

| Query | What it does |
|---|---|
| `from`, `to` | The period in unix nanoseconds, both ends included. By default the 365 days up to now |
| `target`, `environment` | Keep one target system, or one of your environments |
| `limit`, `cursor` | Page the tests: 100 by default, 1000 at most. `next_cursor` in the answer gives the next page |

A query field the API does not know is refused with 400. The period
selects the tests; the register shows the targets as they are now.

- **API:** `GET /api/dr`.

### Incidents

Route `/incidents`. Which incidents did your tools and a legal entity have,
and which test is missing? `?lei=` picks the legal entity; with none, the
page shows the first one of the register. Read
[Read the incidents](../guides/dora-incidents.md#read-the-incidents) and
the [incident file format](../schemas/incidents.md).

![Incidents: the incident feed and one row per incident, with its stage, dates, loop, late reports and links](../images/3.0/screenshots/incidents.png)

| Part | What it shows | Data from |
|---|---|---|
| From your tools | One row per incident that a [connector](../operate/incidents-of-your-tools.md#from-an-incident-to-a-test) read: its state (`unknown` when [no connector reads it any more](../operate/what-connectors-read.md#when-an-alert-ends)), service, start, how long it lasted and the test it leads to | `GET /api/incidents`, `from_tools` |
| Feed | Whether the DORA score reads the incidents, and the last import | `GET /api/incidents`; [`incident_imports`](../operate/lake-tables.md#the-register-the-score-and-dora) |
| Incident list | One row per incident: reference, stage, when it occurred, when its last report was sent, its loop (`closed`, `open` or `not scored`), late reports and links | `GET /api/incidents`; the view [`incident_latest`](../operate/lake-tables.md#the-views), [`incident_versions`, `incident_links`](../operate/lake-tables.md#the-register-the-score-and-dora) |
| Empty list | Whether no file was imported yet, or the last import said there was no incident in its period | `GET /api/incidents` |

- **API:** `GET /api/incidents`.

### Incident

Route `/incidents/{lei}/{ref}`. What happened in one incident, and is its
loop closed?

![Incidents: one incident with its loop, links, reports and dates](../images/3.0/screenshots/incident-detail.png)

| Part | What it shows | Data from |
|---|---|---|
| Loop | `closed`, `open` or `not scored`, and why | `GET /api/incidents/{lei}/{ref}`; [`incident_links`](../operate/lake-tables.md#the-register-the-score-and-dora) and the runs of the linked tests |
| Links | A function opens the DORA page, a service and a test the Experiments page. A workload is not a link | `GET /api/incidents/{lei}/{ref}` |
| Add or remove a link | The form under the links, and the `×` of a link (Operator) | `POST /api/incidents/{lei}/{ref}/links`, `DELETE /api/incidents/{lei}/{ref}/links`; writes `incident_links` |
| What went wrong, and the missing test | The causes a person confirmed, the test of each, and a field for the post-mortem (Operator). For an incident of a tool a button reads the post-mortem that Tumult keeps, and the title leads to a test until a cause is confirmed. A missing test is two lines, and **See the test** opens its page | `GET /api/incidents/{lei}/{ref}/causes`, `POST /api/incidents/{lei}/{ref}/causes/read`, `POST /api/incidents/{lei}/{ref}/causes`, `DELETE /api/incidents/{lei}/{ref}/causes`; [`incident_causes`](../operate/lake-tables.md#the-register-the-score-and-dora). See [Read the cause from a post-mortem](../guides/odd-behaviour.md#read-the-cause-from-a-post-mortem) |
| Reports | Each report as it was sent, with a sentence for each late one | `GET /api/incidents/{lei}/{ref}`; [`incident_versions`](../operate/lake-tables.md#the-register-the-score-and-dora) |
| Dates | The dates of the incident by name | `GET /api/incidents/{lei}/{ref}` |

| Role | Reads |
|---|---|
| Viewer | The ids, stages, dates and links. The page says the rest is hidden |
| Operator and up | Also the text of the reports and the records of activities, and adds or removes links |

![The page of an open incident of PagerDuty: what the tool says, and the missing test in two lines with the button See the test](../images/3.1.4/screenshots/incident-open.png)

An incident of a tool has the route `/incidents/tool:<connector>/{ref}`. It shows
the test it leads to, or why there is none, its links and its post-mortem. The
post-mortem is text of the tool, for an Operator and up.

- **API:** `GET /api/incidents/{lei}/{ref}`,
  `POST /api/incidents/{lei}/{ref}/links`,
  `DELETE /api/incidents/{lei}/{ref}/links`,
  `GET /api/incidents/{lei}/{ref}/causes`,
  `POST /api/incidents/{lei}/{ref}/causes/read`,
  `POST /api/incidents/{lei}/{ref}/causes`,
  `DELETE /api/incidents/{lei}/{ref}/causes`.

### Alerts

Route `/alerts`. Which alerts did my monitoring send, which came during a
test, and which test do they lead to?

![The page Alerts: a line for the receiver and for each connector, then the alerts with the run they came during and the test they lead to](../images/3.1.4/screenshots/alerts.png)

| Part | What it shows | Data from |
|---|---|---|
| Receiver | Whether alerts come in, and when the last one came | `GET /api/alerts`; [`tokens`](../operate/lake-tables.md#access-and-the-schema), [`alert_events`](../operate/lake-tables.md#telemetry) |
| Connector | One line for each tool that Tumult reads: how it is, what it does, when it last worked, and why something fails (Operator) | `GET /api/connectors`; [`connector_feeds`](../operate/lake-tables.md#telemetry) |
| Expected in the next 7 days | The services whose forecast passes the limit of an SLO, the soonest first: the day, the range, the model and the [test to run before that](../guides/odd-behaviour.md#the-test-to-run-before-that). One line when there is none | `GET /api/alerts/expected`; [`outside_series_hourly`](../operate/lake-tables.md#telemetry) |
| Alerts | One row per alert: open, past, or unknown when [no connector reads it any more](../operate/what-connectors-read.md#when-an-alert-ends), severity, service, environment, start, how long, and its source. Open a row for its notices and, as an Operator, its labels, description and links | `GET /api/alerts`; `alert_events` |
| During the run | The run on the same service whose fault came before it, with the time from the fault to the alert | `GET /api/alerts`; `alert_events`, [`run_roots`](../operate/lake-tables.md#the-views) |
| Suggested test | **See the test** opens the [test that repeats the alert](../guides/alert-to-test.md) on [its page](kronika-runs.md#draft). Open the row to read what the test does, or why there is none and what to do | `GET /api/alerts`; [`run_registry`](../operate/lake-tables.md#runs-the-daemon-starts), `alert_events` |
| Filters | Open or past (every alert that is not open), source, time, service and environment, kept in the URL. An open alert shows whenever it started. Only service and environment count for what is expected | `GET /api/alerts` |
| Connect Alertmanager | While no alert ever came: the lines to copy into `alertmanager.yml` | This page |

An alert is no [incident](#incidents): an incident is a report a legal entity
files. How to connect a sender, and when an alert counts as noticed in a run,
is in [Receive alerts](../guides/receive-alerts.md).

- **API:** `GET /api/alerts`, `GET /api/alerts/expected`,
  `GET /api/connectors`.

### SLOs

Route `/slos`. Which SLO is met, and how much error budget is left? Each
SLO is shown over its window: its `window_days` days up to the last
complete UTC day. Read
[Define and follow SLOs in Krönika](../guides/slo-define.md).

![SLOs: each SLO with its attainment, error budget left and burn rate](../images/3.0/screenshots/slos.png)

| Part | What it shows | Data from |
|---|---|---|
| Table | Name and id, attainment with `met` or `missed`, error budget left, burn rate of the last day, test advice, target and window, status, service with environment and kind of SLI | `GET /api/slos`; [`slo_definitions`, `slo_daily`](../operate/lake-tables.md#slos) |
| Test advice | A chip: `room`, `care`, `protect`, `freeze`, or `no band` when the window holds no event. The reason is on hover and read by a screen reader | `GET /api/slos` |
| New SLO | The button opens the guided flow | none |

- The numbers come first, so a phone shows them beside the name.
- A window with no event shows a dash and `not checked`.
- A status is `draft`, `active` or `retired`. You see only the SLOs of the
  environments of your scopes.
- A lake with no SLO says so, and links to the guided flow.

- **API:** `GET /api/slos`.

### SLO detail

Route `/slos/{id}`. How does one SLO stand, and which runs tested it?

![The page of one SLO: its numbers, Test advice, Tests of this SLO, days, alerts, file and versions](../images/3.0/screenshots/slo-detail.png)

| Part | What it shows | Data from |
|---|---|---|
| Numbers | Attainment, error budget left as a share and as a time, burn rate of the window and of the last day | `GET /api/slos/{id}`; [`slo_definitions`, `slo_daily`](../operate/lake-tables.md#slos) |
| Test advice | The band in words, with its reason. **Test this SLI** opens the experiments that named the SLO, or the guide when none did | `GET /api/slos/{id}` |
| Tests of this SLO | The runs that named the SLO, newest first: date, experiment, verdict, band at start and budget burned | `GET /api/slos/{id}/runs`; [`run_slo_impacts`](../operate/lake-tables.md#slos), [`run_roots`](../operate/lake-tables.md#the-views) |
| Days | The good and valid events of each day of the window | `GET /api/slos/{id}` |
| Alerts | Each alert with its windows, the burn rate it fires at, and **firing**, **quiet** or **may fire** | `GET /api/slos/{id}` |
| File and versions | The file, and each version with who saved it and when | `GET /api/slos/{id}` |
| Decide | **Activate** a draft, **Retire** a draft or an active SLO (Approver) | `POST /api/slos/{id}/activate`, `POST /api/slos/{id}/retire` |
| Bring back as draft | Saves a retired SLO again as a new draft (Operator) | `POST /api/slos` |

- The person who saved a draft may not activate it. A refused decision
  shows the reason of the API.
- **Edit** (Operator) opens the guided flow with the fields of the SLO; a
  save adds a new draft version.
- With no run, **Tests of this SLO** says to name the SLO in an experiment
  objective with `slo: <id>`. Only the runs of your environments show.
- When the SLO names operations and no event of its window has one, the
  page says so, with how many entry spans had other operations. An
  operation is the `http.route` of a span, else its name.
- Days cannot tell a window under a day. An alert whose long window burns
  at its rate may fire: only its short window could say. An alert whose
  long window is under a day needs counts finer than a day.
- An SLO that is not there, or is outside your scopes, shows the error of
  the API with the link back to the list.

- **API:** `GET /api/slos/{id}`, `GET /api/slos/{id}/runs`, `POST /api/slos`,
  `POST /api/slos/{id}/activate` and `POST /api/slos/{id}/retire`.

### New SLO

Route `/slos/new`. How do I write a new SLO?

![The new SLO page with its five steps filled in and the file checked](../images/3.0/screenshots/slos-new.png)

| Step | What you fill in | Data from |
|---|---|---|
| 1. Start from | A proposal of the telemetry, or a blank SLO. A service narrows the proposals; they read 7, 14 or 30 days. **Use** fills the steps | `GET /api/slo/suggest`; [`spans`, `metric_histograms`](../operate/lake-tables.md#telemetry) |
| 2. SLI | What counts as a good event | none |
| 3. Target and window | The target, the window and the error budget as a time | none |
| 4. Alerts and DORA | The page and ticket alerts, and the DORA function | none |
| 5. Name and review | The id and the name, **Check the SLO**, then **Save as draft** (Operator) | `POST /api/slo/check`, `POST /api/slos`; writes [`slo_definitions`](../operate/lake-tables.md#slos) |

- `/slos/new?from={id}`, the **Edit** link of an SLO page, starts from the
  saved SLO, under the title **Edit SLO**. Alerts other than the page and
  the ticket of the flow are kept as written.
- The page saves only a file that passed the check as it stands. A field
  changed after the check asks for a new check.
- When the lake has an SLO of the same id, the check says its version and
  status: a save adds a new draft version of it.
- A save opens the page of the SLO.

- **API:** `GET /api/slo/suggest`, `POST /api/slo/check`,
  `GET /api/slos/{id}` and `POST /api/slos`.

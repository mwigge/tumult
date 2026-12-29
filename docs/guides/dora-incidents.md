---
title: Incident rows
parent: Read the evidence
grand_parent: Guides
nav_order: 2.4
summary: "Import incidents, read the six incident rows, and close the loop with a test"
---

# Incident rows

Six DORA rows and pillar L of the maturity read the incidents of a legal
entity. You import the reports you sent to your authority, and link each
incident to the test of its failure mode. This page shows what Tumult keeps
and how it reads each report.

![Incidents: from the file to the rows and pillar L. An import writes incident_imports, incident_versions and incident_links; the incident gives the six rows its facts and deadlines; a linked test closes the loop](../images/3.0/diagrams/model-dora-incidents.svg)

## What Tumult keeps

| Table | One row is | Main fields |
|---|---|---|
| `incident_imports` | One file you imported | `import_id`, `lei`, `source_format`, `period_from`, `period_to`, `incident_count` |
| `incident_versions` | One report of one incident | `incident_ref`, `stage`, `submitted_at_ns`, `submitted_at_given`, `fields_json` (the ITS fields), `records_json` |
| `incident_links` | One link of an incident | `incident_ref`, `kind` (`function`, `service`, `test`), `target`, `added_by` |
| `incident_causes` | One cause a person [confirmed](odd-behaviour.md#read-the-cause-from-a-post-mortem) | `incident_ref`, `symptom`, `confirmed_by` |

An incident that Tumult read from [PagerDuty or
incident.io](../operate/incidents-of-your-tools.md#from-an-incident-to-a-test) is in
these tables too, under the name of its connector. No DORA row and no pillar reads
it, since your authority got no report of it. Its title and its post-mortem are in
`incident_texts`, which [no SQL of a user
reads](../operate/incidents-of-your-tools.md#who-reads-the-text).

SQL that a Viewer or the agent of a Viewer sends to `tumult_analyze_store` reads
every column of `incident_versions` but `fields_json` and `records_json`: they are
the text of your reports, for an Operator and up, as on the pages. The view
`incident_latest` reads both, so a Viewer uses the table.

A field of a report is named by its number in the template of ITS (EU)
2025/302. The fields the score reads:

| Field | Meaning | Demo value |
|---|---|---|
| `1.1` | The stage of the report | `initial_notification` |
| `2.1` | The reference of the incident | `DEMO-INC-1` |
| `2.2` | Detected | D-30, 08:10 UTC |
| `2.3` | Classified | D-30, 09:00 UTC |
| `2.5` | The classification criteria | `critical_services_affected`, `duration_and_service_downtime` |
| `3.2` | Occurred | D-30, 07:55 UTC |
| `3.3` | Services recovered | D-30, 11:40 UTC |
| `3.34` | Temporary actions | Payments ran on the standby worker pool |
| `4.6` | Resolution | The pool now restarts a frozen worker |
| `4.7`, `4.8` | Root cause addressed, resolved | D-14, D-13 |

## Read the incidents

The demo imports one made-up incident, `DEMO-INC-1`, from
`demo/kronika/incidents/demo-incident.json`. D-30 means 30 days before the
day the demo starts. Its `tumult` block links the function `cif-0001`, the
service `api-worker` and the test of the api-worker freeze. The file
names its days as `@D-30@`, so fill them in first. To import it yourself,
from a clone of the repository:

```bash
sh demo/kronika/incidents/seed-incidents.sh --print > demo-incident.json
tumult incident import demo-incident.json --format tumult
```

The legal entity of the file must be in the org file of the daemon. The
demo uses `demo/kronika/org.yaml`. For a file with no links of its own, add
one with `--link`, such as `--link test=db-failover`.

Then open **Incidents** in Krönika. The feed line says whether the score
reads the incidents, and when the last file came in.

![Incidents: one incident with its loop, links, reports and dates](../images/3.0/screenshots/incident-detail.png)

| Part of an incident | What it shows |
|---|---|
| Loop | `closed` when every linked test passed after the incident was over. `open` says why: no test is linked, or none passed since. `not scored` says why the score does not read it |
| Links | A function opens the DORA page, a service and a test their runs. An operator adds and removes links here, or with `tumult incident link` and `tumult incident unlink` |
| Reports | Each report as you sent it, and a sentence for each late one |
| Dates | Occurred, detected, classified, recovered and resolved |

A viewer reads the ids, stages, dates and links. An operator also reads
the text of each report.

## Incident rows

Each row reads one fact of each incident. Its value is the share of the
incidents of the function that show the fact, among those the row asks it
of.

| Row | Profile | Fact | Met when | Asked |
|---|---|---|---|---|
| `dora.art11.8` | full | `records` | A report holds a record of activities, or the temporary actions (3.34) | From the incident |
| `dora.art13.3` | full | `lessons` | A report holds the resolution (4.6), and a test is linked | From the incident |
| `dora.art18.1` | every | `classified` | The reports give the time of classification (2.3) and the criteria (2.5), or reclassify it as non-major | From the incident |
| `dora.art19.4.a` | every | `initial_notification` | The initial notification is submitted | 4 hours after classification, at most 24 hours after detection |
| `dora.art19.4.b` | every | `intermediate_report` | The intermediate report is submitted | 72 hours after the initial notification |
| `dora.art19.4.c` | every | `final_report` | The final report is submitted | One month after the last intermediate report |

### The deadlines of DEMO-INC-1, step by step

| Report | Deadline worked out | Due | Sent | Cell text |
|---|---|---|---|---|
| Initial notification | The sooner of classified + 4 h (D-30 13:00) and detected + 24 h (D-29 08:10) | D-30 13:00 | D-30 12:30 | on time |
| Intermediate report | Initial notification sent + 72 h | D-27 12:30 | D-26 10:00 | sent 21 h 30 min after its deadline |
| Final report | Intermediate report sent + one month | D+4 10:00 | D-12 15:00 | on time |

So `dora.art19.4.b` reads one line like
`DEMO-INC-1: intermediate report sent 21 h 30 min after its deadline`.
Lateness never lowers the value: a report counts once it is submitted.

- The deadlines are those of RTS 2025/301 Art. 5(1). A report not yet
  submitted starts the next deadline from its own deadline. The weekend
  relief of Art. 5(4) is not applied.
- A report whose file gives only a day, such as a report to
  Finansinspektionen, counts as sent by the end of that day. Past its
  deadline, the cell says `time not given` instead of how late.
- The three reports are asked of a major incident only.
- An incident counts for the functions it links. With no function link it
  counts for every function of the entity. A service link binds no
  function.
- An incident counts for 365 days from when it occurred (3.2), else from
  when it was detected (2.2). A past year reads its incidents as they stood
  at its end.
- The feed is connected while the entity imported a file in the last 365
  days. A file with no incident says there was none: the rows read no
  events. With no import, the rows are unknown.

## Loop closure

An incident is **closed** when every test linked to it has a passing run
after the incident was over. Over is the latest of occurred (3.2),
recovered (3.3), root cause addressed (4.7) and resolved (4.8). It was
**tested before** when a linked test ran before it occurred.

| Incident | Linked test | Runs of the test | Closed | Tested before |
|---|---|---|---|---|
| `DEMO-INC-1` | api-worker freeze | The demo seed runs it after D-13 | yes | no |
| An incident with no test link | none | | no, never | no |

A test link names an experiment by its `title`, exactly. A run of that
title counts, and so does a verified manual record with that name.

```mermaid
flowchart LR
  accTitle: How an incident closes the loop
  accDescr: An imported incident links a test. A run of that test before the incident means the failure mode was tested before. A passing run after the incident was over closes it. Pillar L counts the incidents closed and the incidents tested before.
  import["Imported incident"] --> linked["Linked test"]
  linked -->|"ran before it occurred"| before["Tested before"]
  linked -->|"passed after it was over"| closed["Closed"]
  linked -->|"no pass yet, or no test linked"| open["Open"]
  before --> pillar["Pillar L"]
  closed --> pillar
  open --> pillar
```

Pillar L is 0.75 times the share of incidents and findings closed, plus
0.25 times the share of incidents tested before
(`score.loop_closure_weight`, `score.loop_previously_tested_weight`). With
no incident it is the share of findings closed. A finding is a test that
failed; a later passing run of it closes it.

```text
L = 0.75 × 100 × (incidents closed + findings closed) / (incidents + findings)
  + 0.25 × 100 × incidents tested before / incidents
```

With `DEMO-INC-1` alone, closed and not tested before, and no finding:
`L = 0.75 × 100 × 1/1 + 0.25 × 100 × 0/1 = 75`.

![The Incidents page of the demo: the feed line and DEMO-INC-1 with its stage, loop closed and one late report](../images/3.1.2/screenshots/incidents-list.png)

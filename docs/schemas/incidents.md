---
title: Incident files
parent: Reference
nav_order: 8
summary: "The file format tumult.incidents/v1, and the adapters that read the incident reports an entity sent to Finansinspektionen or the CSSF"
---

# Incident files

Tumult reads the major ICT-related incidents of a financial entity from a
file of the format `tumult.incidents/v1`. You do not have to write it by
hand: two adapters read the reports you already sent to Finansinspektionen
or the CSSF, and make each one into a file of this format.

![The incident file: a file holds incidents, an incident holds reports with ITS fields and records, and a tumult block of links. Two adapters make the same file from a national report. An import writes three lake tables](../images/3.0/diagrams/model-incident-file.svg)

The JSON Schema is
[tumult.incidents.v1.schema.json](tumult.incidents.v1.schema.json). Import a
file of any kind with
[`tumult incident import`](../guides/cli-reference.md#tumult-incident), or
with `POST /api/incidents/import` (see
[HTTP API](../reference/http-api.md#incidents)). What the import keeps in
the lake, and how the DORA score reads it, is in
[Incident rows](../guides/dora-incidents.md).

## The parts of a file

| Part | Key | Type | Needed | What it holds | Example |
|---|---|---|---|---|---|
| File | `format` | text | yes | Always `tumult.incidents/v1` | `tumult.incidents/v1` |
| File | `lei` | LEI | yes | The legal entity the file is for | `529900T8BM49AURSDO55` |
| File | `period` | `from`, `to` days | yes | The days the file covers. A file with no incident says there was none in its period | `{"from": "2026-01-01", "to": "2026-12-31"}` |
| File | `incidents` | list | yes | The incidents | |
| Incident | `reports` | list | yes | Every report of the incident. All have the same field 2.1 | |
| Incident | `tumult` | object | no | What the incident touches in Tumult. See [Links](#links) | `{"functions": ["cif-0001"]}` |
| Report | `its` | object | yes | The fields of the report, by their number in the template of ITS (EU) 2025/302. `1.1` and `2.1` are needed | `{"1.1": "initial_notification", "2.1": "INC-1"}` |
| Report | `submitted_at` or `submitted_by` | time | one of them | When it was sent. See [When a report was sent](#when-a-report-was-sent) | `2026-03-02T12:30:00Z` |
| Report | `records` | list | no | What the entity did, with times: the records of activities of DORA Art. 11(8) | |
| Record | `at`, `text` | time, text | yes | One thing done, and when | `{"at": "2026-03-02T08:20:00Z", "text": "failed over to site B"}` |

The stage of a report is field 1.1:

| `1.1` | Stage |
|---|---|
| `initial_notification` | The first report |
| `intermediate_report` | An update |
| `final_report` | The root cause and the fix |
| `major_incident_reclassified_as_non-major` | The incident is no longer major |

The fields the DORA score reads, such as 2.2 (detected) and 3.3 (services
recovered), are listed with the demo values in
[What Tumult keeps](../guides/dora-incidents.md#what-tumult-keeps).
Tumult drops the contact persons (fields 1.7 to 1.12) and the indicators of
compromise (3.35) when it reads a file: the schema marks them "Not stored".

## A file, step by step

This small file has one incident with one report and one record. It holds
a contact address in field 1.8, which Tumult does not keep:

```json
{
  "format": "tumult.incidents/v1",
  "lei": "529900T8BM49AURSDO55",
  "period": {"from": "2026-01-01", "to": "2026-12-31"},
  "incidents": [{
    "reports": [{
      "submitted_at": "2026-03-02T12:30:00Z",
      "its": {
        "1.1": "initial_notification",
        "1.8": "kim@example.com",
        "2.1": "INC-1",
        "2.4": "Card payments failed."
      },
      "records": [{"at": "2026-03-02T08:20:00Z", "text": "failed over to site B"}]
    }]
  }]
}
```

Import it, with `TUMULT_DAEMON_URL` set to the daemon. The legal entity
must be in the register of the org file, as Demo Firm is in the demo.
Another LEI refuses the import:

```bash
tumult incident import incidents.json --format tumult
```

```text
529900T8BM49AURSDO55 INC-1: created
not kept: 1.8 (personal or security data that Tumult does not store)
```

The same file a second time changes nothing, and says so:

```text
529900T8BM49AURSDO55 INC-1: duplicate
not kept: 1.8 (personal or security data that Tumult does not store)
```

`tumult incident show 529900T8BM49AURSDO55 INC-1` ends with what was kept:

```text
fields:
  1.1: initial_notification
  2.1: INC-1
  2.4: Card payments failed.
records:
  2026-03-02T08:20:00Z  failed over to site B
```

The demo has a longer file, with three reports of one incident and a
`tumult` block: `demo/kronika/incidents/demo-incident.json`. Its days are
placeholders such as `@D-30@`, which the demo fills in. So the file does
not import as it is.

## When a report was sent

| Key | Use it when | Example |
|---|---|---|
| `submitted_at` | The source gives the time it was sent, in UTC to the second | `2026-03-02T12:30:00Z` |
| `submitted_by` | The source gives no time of its own: the latest time it was sent | A report to Finansinspektionen gives only its day; a CSSF file gives one time for all its sections |

- A report counts as sent at the time of either key.
- It is called late only by a time its file gives. A report sent by a time
  past its deadline says "time not given" instead, on the Incidents page
  and in the reasons of the DORA rows.
- A report sent after the time of the import refuses the file.

## Links

The `tumult` block of an incident, and each `--link` of an import, names
what the incident touches in Tumult. No function means the whole legal
entity.

| Key | Link | A target is | Example |
|---|---|---|---|
| `functions` | `function` | The id of a function of the legal entity in the register. Another id refuses the import, and the error names the functions the entity has | `cif-0001` |
| `services` | `service` | The name of a service | `payments-api` |
| `workloads` | `workload` | The name of a workload | `api-worker` |
| `tests` | `test` | The title of an experiment, exactly as its `title`, or the name of a manual record of a test discipline | `db-failover` |

Import the file of the example above once more, with a link:

```bash
tumult incident import incidents.json --format tumult --link test=db-failover
```

```text
529900T8BM49AURSDO55 INC-1: updated
not kept: 1.8 (personal or security data that Tumult does not store)
warning: test 'db-failover' matches no run or manual record yet: a test link names an experiment by its title, and the incident closes once a run of that title passes
```

A test link closes the incident once a run of that title passes after the
incident was over. A test that no run or manual record names yet is kept,
with the warning above. Add or remove a link of a kept incident with
`tumult incident link` and `tumult incident unlink`, or on the
[Incident page](../reference/kronika-recovery.md#incident).

## Adapters for national reports

| Authority | Adapter | What one file holds | `--format` |
|---|---|---|---|
| Finansinspektionen (Sweden) | `fi_se_v2` | One report, DORA schemas of version 2 | `fi-se-v2` |
| CSSF (Luxembourg) | `cssf_dictir_v1` | DICTIR v1.0.0: a header and up to three sections | `cssf-dictir-v1` |

Both adapters follow the same rules:

| Rule | What it means |
|---|---|
| One incident a file | A file becomes one incident with its reports. The parser then reads the result, so it passes the same checks as any other file |
| Never guess | An unknown key, schema version or value refuses the file. The error names the key, the field number and the value |
| Keep only the template | The contact persons (1.7 to 1.12) and the indicators of compromise (3.35) are dropped. Keys that are not fields of the template, such as attached files or a summary of changes, are not kept |
| No empty text | An empty text is no value |
| The affected entity | The entity is field 1.6. With no 1.6 it is the submitting entity (1.3a): the ITS asks for 1.6 only when the two differ |
| The period | The day the reports were sent |

Options fill in what a file does not say. A value the file gives too must
be the same:

| Option | Fills in |
|---|---|
| `--lei` | The LEI, to pick one entity of a report that names several. Give it once per entity |
| `--reference` | The reference of the incident (field 2.1), for a CSSF file of only later sections |
| `--submitted-at` | The time the report was sent (RFC 3339), in place of the day or time the report gives |

### Finansinspektionen, schema version 2

- One file is one report. `schemaRef` must name one of the three schemas of
  version 2 (initial, intermediate, final), and field 1.1 must fit it. A
  reclassification fits all three.
- FI writes the tokens of the template, so the values need no table.
- The table of affected entities gives fields 1.4 to 1.6.
- The file gives only the day it was sent (`reportingDate`). The report
  counts as sent by 23:59:59 UTC on that day (`submitted_by`), so it never
  shows as sent earlier than it was, and it is never called late. Give the
  time with `--submitted-at` when you know it.

### CSSF, DICTIR v1.0.0

| Part of the file | How the adapter reads it |
|---|---|
| Header | Must say `DICTIR` and `v1.0.0`. Its `creationTimestamp` is the time the last section was sent |
| Each section with a field of the template | A report of its stage. A file of all three sections gives three reports. Each section before the last was sent by the time of the file (`submitted_by`), so it is never called late |
| Initial section | Holds the reference (2.1) and the LEI. A file of only later sections needs them as options |
| A CSSF token | Mapped to the token of the template, such as `SERVICE_DOWNTIME` to `duration_and_service_downtime`. `YES` and `NO` become true and false |
| A time | Any offset and a fraction of a second; written in UTC, to the second |
| Field 2.6 | One of the 30 states of the EEA. Another country refuses the file |
| `incidentReclassifiedAsMinor` set to true | Adds a report of the stage reclassified, with the reasons as field 2.10, as ITS Art. 5 asks |

Sources: the
[FI schemas](https://www.fi.se/sv/rapportera/rapportera-i-fidac/scheman-och-tekniska-beskrivningar/),
the [CSSF schema](https://edesk.apps.cssf.lu/edesk-dashboard/docs/epi/jsonschema/v1_0_0/dictir-input-jsonschema-v1_0_0)
and the
[CSSF user guide](https://www.cssf.lu/wp-content/uploads/Major-ICT-related-Incident-Notification-User-Guide.pdf).

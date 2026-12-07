---
title: Incident files
parent: Reference
nav_order: 8
summary: "The file format tumult.incidents/v1, and the adapters that read the incident reports an entity sent to Finansinspektionen or the CSSF"
---

# Incident files

Tumult reads the major ICT-related incidents of a financial entity from a
file of the format `tumult.incidents/v1`. Its JSON Schema is
[tumult.incidents.v1.schema.json](tumult.incidents.v1.schema.json). The keys
under `its` are the field numbers of the incident template of ITS (EU)
2025/302.

An entity does not have to write this file by hand. Two adapters read the
reports it already sent to its competent authority, and make each file into
a file of this format.

Import a file of either kind with
[`tumult incident import`](../guides/cli-reference.md#tumult-incident), or
with `POST /api/incidents/import` (see
[HTTP API](../reference/http-api.md#incidents)).

## Adapters for national reports

| Authority | Adapter | What one file holds | Source format |
|---|---|---|---|
| Finansinspektionen (Sweden) | `fi_se_v2` | One report, DORA schemas of version 2 | `fi-se-v2` |
| CSSF (Luxembourg) | `cssf_dictir_v1` | DICTIR v1.0.0: a header and up to three sections | `cssf-dictir-v1` |

Both adapters follow the same rules:

- A file becomes one incident with its reports. The parser then reads the
  result, so it passes the same checks as any other file.
- An adapter never guesses. An unknown key, schema version or value refuses
  the file. The error names the key, the field number and the value.
- The contact persons (fields 1.7 to 1.12) and the indicators of compromise
  (3.35) are dropped. Keys that are not fields of the template, such as
  attached files or a summary of changes, are not kept.
- An empty text is no value.
- The entity is the affected entity (field 1.6). When the file has no 1.6,
  the entity is the submitting entity (1.3a): the ITS asks for 1.6 only when
  the two differ.
- The period of the result is the day the reports were sent.

Options fill in what a file does not say: the LEI, to pick one entity of a
report that names several; the reference of the incident (field 2.1); and
the time the report was sent. A value the file gives too must be the same.

### Finansinspektionen, schema version 2

- One file is one report. `schemaRef` must name one of the three schemas of
  version 2 (initial, intermediate, final), and field 1.1 must fit it. A
  reclassification fits all three.
- FI writes the tokens of the template, so the values need no table.
- The table of affected entities gives fields 1.4 to 1.6.
- The file gives only the day it was sent (`reportingDate`). The report
  counts as sent at 23:59:59 UTC on that day, so it never shows as sent
  earlier than it was. Give the time as an option when you know it.

### CSSF, DICTIR v1.0.0

- The header must say `DICTIR` and `v1.0.0`. Its `creationTimestamp` is the
  time the reports were sent.
- Each section that holds a field of the template is a report of its stage.
  A file of all three sections gives three reports.
- The reference (2.1) and the LEI are in the initial section. A file of only
  later sections needs them as options.
- A value table maps each CSSF token to the token of the template, for
  example `SERVICE_DOWNTIME` to `duration_and_service_downtime`. `YES` and
  `NO` become true and false.
- A time may have any offset and a fraction of a second. The adapter writes
  it in UTC, to the second.
- Field 2.6 takes the 30 states of the EEA. Another country refuses the file.
- `incidentReclassifiedAsMinor` set to true adds a report of the stage
  reclassified, with the reasons as field 2.10, as ITS Art. 5 asks.

Sources: the
[FI schemas](https://www.fi.se/sv/rapportera/rapportera-i-fidac/scheman-och-tekniska-beskrivningar/),
the [CSSF schema](https://edesk.apps.cssf.lu/edesk-dashboard/docs/epi/jsonschema/v1_0_0/dictir-input-jsonschema-v1_0_0)
and the
[CSSF user guide](https://www.cssf.lu/wp-content/uploads/Major-ICT-related-Incident-Notification-User-Guide.pdf).

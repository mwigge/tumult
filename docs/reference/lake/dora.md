---
title: The register, incidents and DORA
parent: Lake column reference
grand_parent: Reference
nav_order: 5
summary: "The columns of the function register, the score inputs, the daily status, incidents and the register of information"
---

# The register, incidents and DORA

The function register of the org file, the daily score, the incidents a financial entity imports, and the register of information it files.

![The register, the score, incidents, manual records and SLOs, and how they link](../../images/3.0/diagrams/erd-lake-dora.svg)

**Null**: `yes` when the column can be empty. A time that ends in `_ns`
is nanoseconds since 1970 in UTC.

## Example queries

Run each with `tumult analyze --query "<SELECT>"`. The rows are from a
daemon that started with the org file of the demo,
`demo/kronika/org.yaml`, and imported one incident. Yours differ.

The functions of the register, with their legal entity:

```sql
SELECT f.register_code, f.name, f.is_critical_or_important AS critical,
       f.rto_s, e.name AS entity
FROM ict_functions f
JOIN ict_legal_entities e ON e.lei = f.lei
ORDER BY f.register_code
LIMIT 4
```

```text
register_code  name              critical  rto_s      entity
F1             Checkout          true      NULL       Tumult Learning Lab
F1             Order processing  true      3600.0000  Demo Firm
F2             Messaging         true      NULL       Demo Firm
F2             Lab orders        true      30.0000    Tumult Learning Lab
```

The status of every requirement on the newest day:

```sql
SELECT status, count(*) AS requirements
FROM requirement_status_daily
WHERE as_of = (SELECT max(as_of) FROM requirement_status_daily)
GROUP BY ALL
ORDER BY requirements DESC
```

```text
status    requirements
unknown   105
none      76
designed  11
```

The level of each legal entity, day by day:

```sql
SELECT as_of, lei, level, index_value
FROM maturity_daily
ORDER BY as_of DESC, lei
```

```text
as_of       lei                   level  index_value
2026-12-26  529900T8BM49AURSDO55  1      1.0000
2026-12-26  TMLT00LEARNLAB000165  1      1.0000
```

Each incident as it is now, with what it links to:

```sql
SELECT l.incident_ref, l.stage, l.major, l.versions, k.kind, k.target
FROM incident_latest l
LEFT JOIN incident_links k
  ON k.lei = l.lei AND k.incident_ref = l.incident_ref
```

```text
incident_ref  stage    major  versions  kind  target
INC-1         initial  true   1         test  db-failover
```

<!-- lake-columns: start. Made by scripts/check-lake-docs.py --write from scripts/lake-docs/columns.toml. Do not edit by hand. -->

## `ict_legal_entities`

One row per legal entity of the function register in the org file. A sync of the register writes it again.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `lei` | `VARCHAR` | no | The Legal Entity Identifier (ISO 17442) of the entity. The key that the functions, incidents and register imports name. | `529900T8BM49AURSDO55` |
| `name` | `VARCHAR` | no | The name of the legal entity. | `Demo Firm` |
| `country` | `VARCHAR` | yes | The country of the entity, from the org file. | `SE` |
| `entity_type` | `VARCHAR` | yes | The type of financial entity, from the org file. | `investment firm` |
| `competent_authority` | `VARCHAR` | yes | The authority that supervises the entity, from the org file. | `Finansinspektionen` |
| `profile` | `VARCHAR` | no | The framework the entity is scored under: `full` or `simplified`. | `simplified` |
| `flags` | `VARCHAR` | no | The flags of the entity, such as `microenterprise` or `tlpt_designated`, as a JSON array in text. | `["nis2"]` |
| `feeds` | `VARCHAR` | no | The evidence feeds the entity says it has connected, such as `incident` or `slo`, as a JSON array in text. A feed listed here changes no score. | `["incident"]` |
| `registry_signed_by` | `VARCHAR` | yes | Who signed off the requirement registry for this entity. | `compliance owner` |
| `registry_signed_at` | `VARCHAR` | yes | The day the registry was signed off, as `YYYY-MM-DD` text. | `2026-11-13` |
| `updated_at_ns` | `BIGINT` | no | When the sync wrote the row, in nanoseconds since 1970 UTC. | `1767225600000000000` |

## `ict_functions`

One row per function, legal entity and licensed activity of the register. A function that leaves the register stays, with `active` false, so its code is never used again.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `function_id` | `VARCHAR` | no | The id of the function: its `ict.entity.id` on telemetry. | `cif-0042` |
| `register_code` | `VARCHAR` | no | The code of the function in the register, `F` and a number. The lake gives it on the first sync of the function, legal entity and activity, after the highest code of the entity, and never changes it. | `F1` |
| `lei` | `VARCHAR` | no | The legal entity the function belongs to. Links to `ict_legal_entities.lei`. | `529900T8BM49AURSDO55` |
| `name` | `VARCHAR` | no | The name of the function. | `Order processing` |
| `licensed_activity` | `VARCHAR` | no | The licensed activity of this row. A function with two activities has two rows. | `payment services` |
| `tier` | `VARCHAR` | no | How much the function matters: `critical`, `important` or `other`. | `critical` |
| `is_critical_or_important` | `BOOLEAN` | no | True when `tier` is `critical` or `important`. | `true` |
| `reasons` | `VARCHAR` | yes | Why the function has its tier. | `customer payments` |
| `last_assessed` | `VARCHAR` | yes | The day of the last criticality assessment, as `YYYY-MM-DD` text. | `2026-09-01` |
| `rto_s` | `DOUBLE` | yes | The recovery time objective of the function, in seconds. | `14400.0` |
| `rpo_s` | `DOUBLE` | yes | The recovery point objective of the function, in seconds. | `NULL` |
| `impact` | `VARCHAR` | yes | The impact of losing the function, from the org file. | `high` |
| `org_unit` | `VARCHAR` | yes | The path in the org tree of the unit that owns the function. | `platform/edge` |
| `declared` | `VARCHAR` | no | The requirement ids the entity has a plan or policy for, as a JSON array in text. | `["dora.art28.8"]` |
| `test_plan` | `VARCHAR` | no | The tests the entity plans for the function, each with its kind and the days between runs, as a JSON array in text. | `[{"interval_days":365,"kind":"dr"}]` |
| `active` | `BOOLEAN` | no | False once the function left the register or is declared retired. | `true` |
| `position` | `BIGINT` | no | The place of the function in the register as declared, from 0. | `0` |
| `registered_at_ns` | `BIGINT` | no | When the row was first written, in nanoseconds since 1970 UTC. | `1767225600000000000` |
| `updated_at_ns` | `BIGINT` | no | When a sync last wrote the row, in nanoseconds since 1970 UTC. | `1767225600000000000` |

## `ict_function_services`

One row per mapping from telemetry to a function. A sync of the register writes them all again.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `function_id` | `VARCHAR` | no | The function the telemetry counts for. Links to `ict_functions.function_id`. | `cif-0042` |
| `kind` | `VARCHAR` | no | What `pattern` matches: `entity` (an `ict.entity.id`) or `service` (a `service.name` glob). | `service` |
| `pattern` | `VARCHAR` | no | The entity id, or the glob of service names. | `checkout*` |
| `position` | `BIGINT` | no | The place of the mapping in the register as declared, from 0. | `1` |

## `ict_register_history`

One row per version of the function register. A sync or a scored day that finds new content keeps it as a new version.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `version` | `BIGINT` | no | The number of the version, from 1. | `1` |
| `content_hash` | `VARCHAR` | no | The SHA-256 of `register_json`, in lower-case hex. | `3f1c...e9a0` |
| `register_json` | `VARCHAR` | no | The whole register as JSON: the legal entities, the functions and the services, in that order. | `{"legal_entities":[...],"functions":[...],"services":[...]}` |
| `recorded_at_ns` | `BIGINT` | no | When the version was kept, in nanoseconds since 1970 UTC. | `1767225600000000000` |

## `house_params_history`

One row per set of house parameters a scored day used, kept the first time it is used.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `params_hash` | `VARCHAR` | no | The SHA-256 of `params_json`, in lower-case hex. The daily rows name it. | `a71b...04cd` |
| `params_json` | `VARCHAR` | no | The house parameters of the score as canonical JSON. | `{"gates":{...},...}` |
| `recorded_at_ns` | `BIGINT` | no | When the set was first kept, in nanoseconds since 1970 UTC. | `1767225600000000000` |

## `requirement_status_daily`

One row per day, function and requirement: the evidence status of the requirement for the function that day. A new score of the same day replaces the row. Days older than 800 days are deleted.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `as_of` | `DATE` | no | The UTC day the status is for. | `2026-12-01` |
| `function_id` | `VARCHAR` | no | The function. Links to `ict_functions.function_id`. | `cif-0042` |
| `requirement_id` | `VARCHAR` | no | The requirement of the DORA catalogue. | `rts1774.art40` |
| `status` | `VARCHAR` | no | The evidence status: `na`, `unknown`, `no_events`, `none`, `designed`, `existing` or `operating`. | `existing` |
| `value` | `DOUBLE` | yes | The evidence value behind the status, from 0 to 1, when there is one. | `1.0` |
| `source` | `VARCHAR` | no | `snapshot` for a day scored on that day. `proof` for a past day that the proof tool stored, which counts only when the daemon runs with the proof opt-in. | `snapshot` |
| `computed_at_ns` | `BIGINT` | no | When the day was scored, in nanoseconds since 1970 UTC. | `1767225600000000000` |
| `register_version` | `BIGINT` | yes | The version of the register the day was scored with. Links to `ict_register_history.version`. NULL on days stored before schema v28. | `1` |
| `params_hash` | `VARCHAR` | yes | The house parameters the day was scored with. Links to `house_params_history.params_hash`. NULL on days stored before schema v28. | `a71b...04cd` |
| `registry_version` | `VARCHAR` | yes | The version of the requirement registry the day was scored with. NULL on days stored before schema v28. | `2026.12.5` |

## `maturity_daily`

One row per day and legal entity: the maturity level and index the score showed that day. A new score of the same day replaces the row. The quarterly history reads this table.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `as_of` | `DATE` | no | The UTC day the score is for. | `2026-12-01` |
| `lei` | `VARCHAR` | no | The legal entity. Links to `ict_legal_entities.lei`. | `529900T8BM49AURSDO55` |
| `level` | `INTEGER` | no | The maturity level shown: the lower of the highest gate passed and the index rounded down. An internal scale that no regulation defines. | `2` |
| `index_value` | `DOUBLE` | no | The maturity index, from 1 to 5: 1 plus 4 times the weighted mean of the pillars. | `2.4` |
| `unknown_share` | `DOUBLE` | no | The share of the weight with unknown evidence, from 0 to 1, that the index was shown with. | `0.25` |
| `source` | `VARCHAR` | no | `snapshot` for a day scored on that day, or `proof` for a past day the proof tool stored. | `snapshot` |
| `computed_at_ns` | `BIGINT` | no | When the day was scored, in nanoseconds since 1970 UTC. | `1767225600000000000` |
| `register_version` | `BIGINT` | yes | The version of the register the day was scored with. NULL on days stored before schema v28. | `1` |
| `params_hash` | `VARCHAR` | yes | The house parameters the day was scored with. NULL on days stored before schema v28. | `a71b...04cd` |
| `registry_version` | `VARCHAR` | yes | The version of the requirement registry the day was scored with. NULL on days stored before schema v28. | `2026.12.5` |

## `incident_imports`

One row per import of an incident file, and one per read of an incident tool that brought something new. Never changed or deleted.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `import_id` | `VARCHAR` | no | The id of the import. The API gives a new UUID. | `imp-1` |
| `lei` | `VARCHAR` | no | The legal entity the file is for, or `tool:` and the name of the connector. | `529900T8BM49AURSDO55` |
| `source_format` | `VARCHAR` | no | The format of the file: `tumult-v1` (`tumult.incidents/v1`), `fi-se-v2` (a report to Finansinspektionen) or `cssf-dictir-v1` (a DICTIR report to the CSSF). For a read of a tool `pagerduty` or `incident_io`. | `tumult-v1` |
| `file_sha256` | `VARCHAR` | no | The SHA-256 of the file, in lower-case hex. | `9c2e...41b7` |
| `period_from` | `DATE` | no | The first day of the period the file covers. | `2026-03-01` |
| `period_to` | `DATE` | no | The last day of the period the file covers. | `2026-03-31` |
| `imported_by` | `VARCHAR` | no | Who imported the file: the user name of the caller, or `connector` and its name. | `ops` |
| `imported_at_ns` | `BIGINT` | no | When the file was imported, in nanoseconds since 1970 UTC. | `1772440200000000000` |
| `incident_count` | `BIGINT` | no | How many incidents the file held. | `1` |

## `incident_versions`

One row per report of an incident: one version. An import adds only the reports the lake does not keep yet. The view `incident_latest` reads the newest version of each incident. An incident that a [connector](../../operate/incidents-of-your-tools.md#from-an-incident-to-a-test) read from an incident tool is one row too, which changes when the tool changes it. Its title and post-mortem are in `incident_texts`.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `lei` | `VARCHAR` | no | The legal entity of the incident. `tool:` and the name of the connector for one of a tool. | `529900T8BM49AURSDO55` |
| `incident_ref` | `VARCHAR` | no | The reference of the incident: field 2.1 of the ITS report. | `INC-1` |
| `authority_ref` | `VARCHAR` | yes | The reference the competent authority gave: field 3.1 of the report. NULL until the authority gives one. | `CAFIX0123456789AB` |
| `stage` | `VARCHAR` | no | The stage of the report: `initial`, `intermediate`, `final` or `reclassified` (a major incident reclassified as non-major). `none` for an incident of a tool, which is no report. | `initial` |
| `submitted_at_ns` | `BIGINT` | no | When the report was sent, in nanoseconds since 1970 UTC. When the file gives no time, the latest time it was sent by. | `1772454600000000000` |
| `content_sha256` | `VARCHAR` | no | The SHA-256 of the JSON of the report, in lower-case hex. The same report sent again adds no version. | `5d0a...c3f2` |
| `fields_json` | `VARCHAR` | no | The fields of the report by ITS field number, as JSON. For an incident of a tool: its id 2.1, start 2.2 and end 4.8. | `{"2.1":"INC-1","2.4":"payments were down",...}` |
| `records_json` | `VARCHAR` | no | The records of activities of the report, each with `at` and `text`, as JSON. | `[{"at":"2026-03-02T08:20:00Z","text":"failed over"}]` |
| `source` | `VARCHAR` | no | Where the version came from: `dora-its`, a report to an authority, or `pagerduty` or `incident_io`. | `dora-its` |
| `import_id` | `VARCHAR` | no | The import that added the version. Links to `incident_imports.import_id`. | `imp-1` |
| `recorded_at_ns` | `BIGINT` | no | When the lake stored the version: the time of its import, in nanoseconds since 1970 UTC. | `1772440200000000000` |
| `submitted_at_given` | `BOOLEAN` | yes | True when the file gives the time the report was sent. False when it gives only a day or one time for all sections, so the report is never called late by it. Default `true`. | `true` |
| `environment` | `VARCHAR` | yes | The environment of the connector that read the incident. NULL for a report. | `staging` |
| `tool_json` | `VARCHAR` | yes | What the tool says of the incident beside its text, as JSON: `status` (`open`, `over` or `withdrawn`), `severity`, `link`, `services`, `started_at_ns` and `ended_at_ns`. NULL for a report. | `{"status":"over","severity":"P1",...}` |
| `text_asked_ns` | `BIGINT` | yes | When Tumult last asked the tool for the post-mortem, in nanoseconds since 1970 UTC. NULL before the first time and for a report. | `1772440200000000000` |

## `incident_texts`

One row per incident of a tool that has a text. The row goes when the tool takes the incident back or no longer shows it. No SQL of a caller reads this table, and no snapshot of the lake has it.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `lei` | `VARCHAR` | no | `tool:` and the name of the connector. | `tool:pagerduty-team` |
| `incident_ref` | `VARCHAR` | no | The incident: what its tool calls it. Links to `incident_versions.incident_ref`. | `PT4KHLK` |
| `title` | `VARCHAR` | no | Its title. Text of the tool. | `orders-db is down` |
| `post_mortem` | `VARCHAR` | yes | Its post-mortem, at most 32,000 characters. Text of the tool. NULL before Tumult read one. | `A lock on orders...` |

## `incident_links`

One row per link of an incident to a function, service, workload or test. An import adds links; a person may add or remove one.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `lei` | `VARCHAR` | no | The legal entity of the incident, or `tool:` and the name of the connector. | `529900T8BM49AURSDO55` |
| `incident_ref` | `VARCHAR` | no | The incident: field 2.1. Links to `incident_versions.incident_ref`. | `INC-1` |
| `kind` | `VARCHAR` | no | What the incident touches: `function`, `service`, `workload` or `test`. | `function` |
| `target` | `VARCHAR` | no | The function id, service name, workload name or experiment name. A `test` is a test that must pass after the incident. | `cif-0001` |
| `added_by` | `VARCHAR` | no | Who added the link: the importer, the person who added it, or `connector` and its name. | `ops` |
| `added_at_ns` | `BIGINT` | no | When the link was added, in nanoseconds since 1970 UTC. | `1772440200000000000` |
| `import_id` | `VARCHAR` | yes | The import that added the link. NULL for a link a person added. | `imp-1` |

## `incident_causes`

One row per symptom that a person confirmed for an incident. It has no text of the incident. The row stays when a tool takes its incident back, and a person may remove it.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `lei` | `VARCHAR` | no | The legal entity of the incident, or `tool:` and the name of the connector. | `529900T8BM49AURSDO55` |
| `incident_ref` | `VARCHAR` | no | The incident: field 2.1. Links to `incident_versions.incident_ref`. | `INC-1` |
| `symptom` | `VARCHAR` | no | The name of the symptom in the table of Tumult. | `connections-full` |
| `words_json` | `VARCHAR` | no | The words of that table that the text held, as JSON. `[]` when the person named the symptom without a text. | `["too many connections"]` |
| `text_sha256` | `VARCHAR` | yes | The SHA-256 of the text, in lower-case hex. NULL without a text, and for an incident of a tool. | `5d0a...c3f2` |
| `confirmed_by` | `VARCHAR` | no | Who confirmed it. | `olga` |
| `confirmed_at_ns` | `BIGINT` | no | When it was confirmed, in nanoseconds since 1970 UTC. | `1772440200000000000` |

## `roi_imports`

One row per import of a register of information file (an EBA report package or its table files). The same file sent again adds a row with the first `import_id` and no template rows.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `import_id` | `VARCHAR` | no | The id of the import. The API gives a new UUID. A file sent again keeps the id of its first import. | `imp-1` |
| `lei` | `VARCHAR` | no | The legal entity the register is of: the `entityID` of the package. | `529900T8BM49AURSDO55` |
| `scope` | `VARCHAR` | yes | `IND` (one entity) or `CON` (consolidated). NULL for a loose table file. | `IND` |
| `ref_date` | `DATE` | yes | The reference date of the register: `refPeriod` of the package. NULL for a loose table file. | `2026-12-31` |
| `module` | `VARCHAR` | yes | The EBA module the package says it is made for. NULL for a loose table file. | `dora/4.0` |
| `file_name` | `VARCHAR` | no | The name of the file sent. | `529900T8BM49AURSDO55.IND_SE_DORA010100_DORA_2026-12-31.zip` |
| `file_sha256` | `VARCHAR` | no | The SHA-256 of the file, in lower-case hex. | `e41f...7a20` |
| `imported_by` | `VARCHAR` | no | Who sent the file: the user name of the caller. | `ops` |
| `imported_at_ns` | `BIGINT` | no | When the file was sent, in nanoseconds since 1970 UTC. | `1767225600000000000` |
| `function_rows` | `BIGINT` | no | How many rows of B_06.01 the import kept. | `2` |
| `provider_rows` | `BIGINT` | no | How many rows of B_05.01 the import kept. | `2` |
| `service_link_rows` | `BIGINT` | no | How many rows of B_02.02 the import kept. | `2` |
| `assessment_rows` | `BIGINT` | no | How many rows of B_07.01 the import kept. | `1` |
| `warnings_json` | `VARCHAR` | no | What the reader found and kept anyway, such as an unknown code, as a JSON array of text. At most 100. | `[]` |

## `roi_functions`

One row per row of template B_06.01 (functions) of an import. The cells are kept as the file gave them.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `import_id` | `VARCHAR` | no | The import. Links to `roi_imports.import_id`. | `imp-1` |
| `line` | `BIGINT` | no | The line of the row in its table file. | `2` |
| `function_code` | `VARCHAR` | yes | B_06.01 c0010: the function identifier. | `F1` |
| `activity` | `VARCHAR` | yes | B_06.01 c0020: the licensed activity, an `eba_TA` code. | `eba_TA:x28` |
| `function_name` | `VARCHAR` | yes | B_06.01 c0030: the name of the function. An email address in it is removed. | `Card payments` |
| `lei` | `VARCHAR` | yes | B_06.01 c0040: the LEI of the entity. | `529900T8BM49AURSDO55` |
| `criticality` | `VARCHAR` | yes | B_06.01 c0050: critical or important, an `eba_BT` code. | `eba_BT:x28` |
| `reasons` | `VARCHAR` | yes | B_06.01 c0060: the reasons for the criticality. An email address in it is removed. | `Customers pay by card, day and night` |
| `assessed_on` | `DATE` | yes | B_06.01 c0070: the day of the last assessment. | `2026-09-01` |
| `rto_hours` | `BIGINT` | yes | B_06.01 c0080: the RTO, in whole hours. | `2` |
| `rpo_hours` | `BIGINT` | yes | B_06.01 c0090: the RPO, in whole hours. | `1` |
| `impact` | `VARCHAR` | yes | B_06.01 c0100: the impact of a discontinuity, an `eba_ZZ` code. | `eba_ZZ:x793` |
| `redacted` | `BOOLEAN` | no | True when the reader removed personal data from the row. | `false` |

## `roi_providers`

One row per row of template B_05.01 (ICT third-party service providers) of an import, without the currency and the annual expense. The names of a provider that is a person are not kept, and its codes are kept as hashes.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `import_id` | `VARCHAR` | no | The import. Links to `roi_imports.import_id`. | `imp-1` |
| `line` | `BIGINT` | no | The line of the row in its table file. | `2` |
| `provider_code` | `VARCHAR` | yes | B_05.01 c0010: the code of the provider. `sha256:` and a hash when it names a person or its type is not known. | `549300CLOUDPROVIDR38` |
| `code_type` | `VARCHAR` | yes | B_05.01 c0020: the type of the code, an `eba_qCO` code. | `eba_qCO:qx2000` |
| `other_code` | `VARCHAR` | yes | B_05.01 c0030: another code of the provider, hashed like `provider_code`. | `DE123456789` |
| `other_code_type` | `VARCHAR` | yes | B_05.01 c0040: the type of the other code. | `eba_qCO:qx2004` |
| `legal_name` | `VARCHAR` | yes | B_05.01 c0050: the legal name. NULL for a provider that is not a legal person. | `Cloud Provider GmbH` |
| `latin_name` | `VARCHAR` | yes | B_05.01 c0060: the name in the Latin alphabet. NULL for a provider that is not a legal person. | `Cloud Provider GmbH` |
| `person_type` | `VARCHAR` | yes | B_05.01 c0070: legal person or individual, an `eba_CT` code. | `eba_CT:x212` |
| `hq_country` | `VARCHAR` | yes | B_05.01 c0080: the country of the head office, an `eba_GA` code. | `eba_GA:DE` |
| `parent_code` | `VARCHAR` | yes | B_05.01 c0110: the code of the ultimate parent, hashed like `provider_code`. | `549300CLOUDPARENT036` |
| `parent_code_type` | `VARCHAR` | yes | B_05.01 c0120: the type of the parent code. | `eba_qCO:qx2000` |
| `redacted` | `BOOLEAN` | no | True when the reader removed personal data from the row. | `false` |

## `roi_service_links`

One row per row of template B_02.02 (the ICT services that support each function) of an import, without the notice periods and the governing law.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `import_id` | `VARCHAR` | no | The import. Links to `roi_imports.import_id`. | `imp-1` |
| `line` | `BIGINT` | no | The line of the row in its table file. | `2` |
| `contract_ref` | `VARCHAR` | yes | B_02.02 c0010: the contractual arrangement reference. | `C-1` |
| `entity_lei` | `VARCHAR` | yes | B_02.02 c0020: the LEI of the entity that uses the service. | `529900T8BM49AURSDO55` |
| `provider_code` | `VARCHAR` | yes | B_02.02 c0030: the code of the provider, hashed when it names a person. | `549300CLOUDPROVIDR38` |
| `provider_code_type` | `VARCHAR` | yes | B_02.02 c0040: the type of the provider code. | `eba_qCO:qx2000` |
| `function_code` | `VARCHAR` | yes | B_02.02 c0050: the function the service supports, a `function_code` of B_06.01. | `F1` |
| `service_type` | `VARCHAR` | yes | B_02.02 c0060: the type of ICT service, an `eba_TA` code `S01` to `S19`. | `eba_TA:S17` |
| `starts_on` | `DATE` | yes | B_02.02 c0070: the start day of the arrangement. | `2024-01-01` |
| `ends_on` | `DATE` | yes | B_02.02 c0080: the end day of the arrangement. | `9999-12-31` |
| `termination_reason` | `VARCHAR` | yes | B_02.02 c0090: the reason the arrangement ended. | `NULL` |
| `provision_country` | `VARCHAR` | yes | B_02.02 c0130: the country where the service is provided, an `eba_GA` code. | `eba_GA:DE` |
| `stores_data` | `VARCHAR` | yes | B_02.02 c0140: whether the service stores data, an `eba_BT` code. | `eba_BT:x28` |
| `storage_country` | `VARCHAR` | yes | B_02.02 c0150: the country where the data is stored. | `eba_GA:DE` |
| `processing_country` | `VARCHAR` | yes | B_02.02 c0160: the country where the data is processed. | `eba_GA:IE` |
| `sensitiveness` | `VARCHAR` | yes | B_02.02 c0170: how sensitive the data is, an `eba_ZZ` code. | `eba_ZZ:x792` |
| `reliance` | `VARCHAR` | yes | B_02.02 c0180: the level of reliance on the service, an `eba_ZZ` code. | `eba_ZZ:x796` |
| `redacted` | `BOOLEAN` | no | True when the reader removed personal data from the row. | `false` |

## `roi_assessments`

One row per row of template B_07.01 (the assessment of each ICT service) of an import.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `import_id` | `VARCHAR` | no | The import. Links to `roi_imports.import_id`. | `imp-1` |
| `line` | `BIGINT` | no | The line of the row in its table file. | `2` |
| `contract_ref` | `VARCHAR` | yes | B_07.01 c0010: the contractual arrangement reference. | `C-1` |
| `provider_code` | `VARCHAR` | yes | B_07.01 c0020: the code of the provider, hashed when it names a person. | `549300CLOUDPROVIDR38` |
| `provider_code_type` | `VARCHAR` | yes | B_07.01 c0030: the type of the provider code. | `eba_qCO:qx2000` |
| `service_type` | `VARCHAR` | yes | B_07.01 c0040: the type of ICT service. | `eba_TA:S17` |
| `substitutability` | `VARCHAR` | yes | B_07.01 c0050: how easily the provider can be replaced, an `eba_ZZ` code. | `eba_ZZ:x961` |
| `substitutability_reason` | `VARCHAR` | yes | B_07.01 c0060: why the provider is not substitutable, an `eba_ZZ` code. | `eba_ZZ:x963` |
| `last_audit_on` | `DATE` | yes | B_07.01 c0070: the day of the last audit of the provider. | `2026-06-30` |
| `exit_plan` | `VARCHAR` | yes | B_07.01 c0080: whether an exit plan exists, an `eba_BT` code. | `eba_BT:x28` |
| `reintegration` | `VARCHAR` | yes | B_07.01 c0090: whether the service can be brought back in house, an `eba_ZZ` code. | `eba_ZZ:x966` |
| `discontinuing_impact` | `VARCHAR` | yes | B_07.01 c0100: the impact of ending the service, an `eba_ZZ` code. | `eba_ZZ:x793` |
| `alternatives` | `VARCHAR` | yes | B_07.01 c0110: whether other providers exist, an `eba_BT` code. | `eba_BT:x28` |
| `alternatives_text` | `VARCHAR` | yes | B_07.01 c0120: the other providers, as free text. An email address in it is removed. | `Other Cloud AB ([email removed])` |
| `redacted` | `BOOLEAN` | no | True when the reader removed personal data from the row. | `true` |

<!-- lake-columns: end -->

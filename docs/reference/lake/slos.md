---
title: SLOs
parent: Lake column reference
grand_parent: Reference
nav_order: 4
summary: "The columns of the SLO versions, their daily events and what each run cost an SLO"
---

# SLOs

Each version of an SLO, its good and valid events a day, and what a run did to it. See [SLIs and SLOs](../../guides/slis-and-slos.md).

![The register, the score, incidents, manual records and SLOs, and how they link](../../images/3.0/diagrams/erd-lake-dora.svg)

**Null**: `yes` when the column can be empty. A time that ends in `_ns`
is nanoseconds since 1970 in UTC.

## Example queries

Run each with `tumult analyze --query "<SELECT>"`. The rows are from a lake
with one SLO, saved as a draft, and one run that named it. Yours differ.

The SLOs and their versions:

```sql
SELECT slo_id, version, status, created_by FROM slo_definitions
```

```text
slo_id                        version  status  created_by
api-worker-jobs-availability  1        draft   anonymous
```

`anonymous` is the name on a daemon with no users.

What each run cost an SLO:

```sql
SELECT e.title, i.slo_id, i.bad_events, i.budget_burned, i.band_at_start
FROM run_slo_impacts i
JOIN experiments e ON e.experiment_id = i.experiment_id
```

```text
title                    slo_id                        bad_events  budget_burned  band_at_start
api-worker jobs SLO ...  api-worker-jobs-availability  2           0.0001         NULL
```

`budget_burned` is a share: 0.0001 is 0.01 %. The title is cut short here.

The days of an SLO, and how many requests they hold:

```sql
SELECT count(*) AS days, sum(valid) AS valid, sum(good) AS good
FROM slo_daily
WHERE slo_id = 'api-worker-jobs-availability'
```

```text
days  valid  good
28    0      0
```

One row a day of the window. `valid` is 0 here: no service sent a request
of the SLI to this lake.

<!-- lake-columns: start. Made by scripts/check-lake-docs.py --write from scripts/lake-docs/columns.toml. Do not edit by hand. -->

## `slo_definitions`

One row per version of an SLO. A save that changes the SLO or its status adds a version, so a stored day or run can name the version it was judged by.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `slo_id` | `VARCHAR` | no | The id of the SLO. Its Star Map node is `slo:<id>`. | `api-worker-jobs-availability` |
| `version` | `BIGINT` | no | The number of the version: 1 for the first save of the SLO. | `2` |
| `status` | `VARCHAR` | no | Where the SLO stands: `draft` (saved, not approved), `active` (approved for use) or `retired` (no longer in use). | `active` |
| `spec_json` | `VARCHAR` | no | The SLO as Tumult checks it, as JSON: service, SLI, target, window, criticality, alerts and test policy. | `{"id":"api-worker-jobs-availability","service":"api-worker",...}` |
| `content_hash` | `VARCHAR` | no | The SHA-256 of `spec_json`, in lower-case hex. | `b2c4...19fe` |
| `created_by` | `VARCHAR` | no | Who saved the version, or who approved or retired it. | `alice` |
| `created_at_ns` | `BIGINT` | no | When the version was saved, in nanoseconds since 1970 UTC. | `1767225600000000000` |

## `slo_daily`

One row per SLO version, UTC day and environment: the good and the valid events of the day. A window adds up days. A day is counted 10 minutes after it ends, and a later count with more valid events replaces it.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `slo_id` | `VARCHAR` | no | The SLO. Links to `slo_definitions.slo_id`. | `api-worker-jobs-availability` |
| `slo_version` | `BIGINT` | no | The version of the SLO the day was counted by. Links to `slo_definitions.version`. | `2` |
| `as_of` | `DATE` | no | The UTC day. | `2026-12-01` |
| `environment` | `VARCHAR` | yes | The environment the SLO names. NULL when it names none and every environment counts. | `demo` |
| `good` | `BIGINT` | no | The good events of the day, by the SLI. Never more than `valid`. | `86210` |
| `valid` | `BIGINT` | no | The valid events of the day, by the SLI. | `86400` |
| `computed_at_ns` | `BIGINT` | no | When the day was counted, in nanoseconds since 1970 UTC. | `1764633600000000000` |

## `run_slo_impacts`

One row per run and SLO its objectives name: what the run cost the SLO. Read from the probe samples of the run.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `experiment_id` | `VARCHAR` | no | The run. Links to `experiments.experiment_id`. | `b09beb93-c844-4d46-a631-64bdc94d9c75` |
| `slo_id` | `VARCHAR` | no | The SLO an objective of the run names. Links to `slo_definitions.slo_id`. | `api-worker-jobs-availability` |
| `bad_events` | `BIGINT` | yes | The samples of the run that were bad by the SLI. | `3` |
| `budget_burned` | `DOUBLE` | yes | The share of the error budget of one window that the run spent, from 0. Above 1 when the run alone spent more than a window allows. NULL without an event, or when the events cover no time. | `0.0004` |
| `downtime_seen_s` | `DOUBLE` | yes | How long the service was down as the events saw it, in seconds: from the outage seen to the recovery seen (RTS 2024/1772 Art. 3(2)). 0 when they saw no outage. NULL without an event. | `12.5` |
| `projected_downtime_s` | `DOUBLE` | yes | The time to detect, to act and to recover added up, in seconds, from the RTS 2024/1772 reading. NULL when no alert would detect the outage, or no outage was seen. | `1212.5` |
| `rts_json` | `VARCHAR` | yes | The outage read against the RTS 2024/1772 preset, as JSON: times, the alert that would fire first, each limb and whether the criterion is met. NULL when no outage was seen. | `{"critical_service":true,"time_to_act_s":900.0,...}` |
| `band_at_start` | `VARCHAR` | yes | The test advice band of the SLO when the run started: `room`, `care`, `protect` or `freeze`. NULL when the run could not read the budget of the SLO, and on rows stored before schema v34. | `room` |

<!-- lake-columns: end -->

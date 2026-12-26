---
title: Manual records
parent: Lake column reference
grand_parent: Reference
nav_order: 6
summary: "The columns of manual records, their steps, links, action items, plans, sign-offs, audit trails and files"
---

# Manual records

A test a person ran by hand, such as a DR exercise, with its plan and its sign-offs.

![Where the DR evidence lives: runs and their verdicts, manual records with plans, steps, files and sign-offs, and the dr_tests view](../../images/3.0/diagrams/erd-dr-evidence.svg)

**Null**: `yes` when the column can be empty. A time that ends in `_ns`
is nanoseconds since 1970 in UTC.

## Example queries

Run each with `tumult analyze --query "<SELECT>"`. The rows are from a
lake with the sample record of
[tumult manual](../../guides/cli-reference.md#the-record-body), made with
`tumult manual create --file record.toon --by bob`. Yours differ.

The records:

```sql
SELECT experiment_name, exercise_type, outcome_status, status,
       recovery_time_s, rto_target_s, entered_by
FROM manual_experiments
```

```text
experiment_name             exercise_type  outcome_status  status  recovery_time_s  rto_target_s  entered_by
Payments database failover  failover       passed          draft   240.0000         300.0000      bob
```

The steps of a record:

```sql
SELECT s.ordinal, s.title, s.actor, s.result
FROM manual_exercise_steps s
JOIN manual_experiments m ON m.id = s.experiment_id
ORDER BY s.ordinal
```

```text
ordinal  title                actor  result
1        Stop the primary     bob    done
2        Promote the replica  bob    done
```

The audit trail of the records. The first change of a record has no hash
before it:

```sql
SELECT action, changed_by, prev_hash IS NULL AS first,
       length(new_hash) AS hash_chars
FROM manual_experiment_audit
ORDER BY changed_at_ns
```

```text
action  changed_by  first  hash_chars
create  bob         true   64
```

A draft is no row of the view `dr_tests` yet: only a submitted or verified
record is.

<!-- lake-columns: start. Made by scripts/check-lake-docs.py --write from scripts/lake-docs/columns.toml. Do not edit by hand. -->

## `manual_experiments`

One row per manual test record: a GameDay, tabletop, failover, pentest, TLPT, drill, restore or backup test that a person entered by hand. Each write seals the row again.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `id` | `VARCHAR` | no | The id of the record, a ULID. | `01KCQ8Z5M3X7R2T9V4B6N1D8F0` |
| `experiment_name` | `VARCHAR` | no | The name of the test. | `payments-db failover` |
| `exercise_type` | `VARCHAR` | no | The kind of test: `gameday`, `tabletop`, `failover`, `pentest`, `tlpt`, `drill`, `restore`, `backup` or `other`. | `failover` |
| `executed_at_ns` | `BIGINT` | no | When the test ran, in nanoseconds since 1970 (UTC). | `1767225800000000000` |
| `hypothesis` | `VARCHAR` | no | What the team expected to hold during the test. | `The standby takes the writes within 900 s` |
| `method` | `VARCHAR` | no | What the team did. | `Stop the primary and promote the standby` |
| `outcome_status` | `VARCHAR` | no | How the test went: `passed`, `failed`, `partial` or `inconclusive`. An `inconclusive` record is left out of the score. | `passed` |
| `hypothesis_met` | `BOOLEAN` | yes | Whether the hypothesis held. NULL when not said. | `true` |
| `findings` | `VARCHAR` | yes | What the test found, as free text. | `NULL` |
| `action_items` | `JSON` | yes | The older list of actions, as a JSON list of plain texts. Actions with owners are in `manual_action_items`. | `[]` |
| `target_system` | `VARCHAR` | yes | The system the test was on. | `payments-db` |
| `target_environment` | `VARCHAR` | yes | The environment the test was on. | `production` |
| `blast_radius` | `VARCHAR` | yes | What the test could affect, as free text. | `NULL` |
| `recovery_time_s` | `DOUBLE` | yes | The actual RTO: how long the recovery took, in seconds. | `600.0` |
| `duration_s` | `DOUBLE` | yes | How long the test took, in seconds. | `3600.0` |
| `origin` | `VARCHAR` | no | Where the record came from. Tumult writes `manual`. Default `'manual'`. | `manual` |
| `entered_by` | `VARCHAR` | no | The user who entered the record. This user may not sign it off. | `carol` |
| `entered_at_ns` | `BIGINT` | no | When the record was entered, in nanoseconds since 1970 (UTC). | `1767225900000000000` |
| `attestation` | `VARCHAR` | no | The statement of the person who entered the record that it is true. A submit needs it, and may write it again. | `I attest this record reflects the exercise as executed.` |
| `status` | `VARCHAR` | no | Where the record is in its review: `draft`, `submitted`, `verified` or `rejected`. Only a draft can be edited. A verified record scores like an automated run. Default `'draft'`. | `verified` |
| `reviewed_by` | `VARCHAR` | yes | The user who verified or rejected the record. NULL until then. | `alice` |
| `reviewed_at_ns` | `BIGINT` | yes | When the record was verified or rejected, in nanoseconds since 1970 (UTC). | `1767226000000000000` |
| `review_note` | `VARCHAR` | yes | The note of the reviewer. A reject needs one. | `NULL` |
| `renewal_due_ns` | `BIGINT` | yes | When the test should be done again, in nanoseconds since 1970 (UTC), as entered. | `NULL` |
| `framework_refs` | `VARCHAR[]` | yes | The requirements the record cites. A DORA reference must be one the registry knows. A reference to another framework is kept unchecked. | `[DORA Art. 12(2)]` |
| `batch_id` | `VARCHAR` | yes | The `import_batches.id` of the import that made the record. NULL when it was entered one by one. | `manual-import-01KCQ8Z5M3X7R2T9V4B6N1D8F0` |
| `content_hash` | `VARCHAR` | no | The seal of the record: the SHA-256, in hex, of its content as canonical JSON. Each write seals it again. | `9c1e4b...a7d2` |
| `rto_target_s` | `DOUBLE` | yes | The planned RTO, in seconds. | `3600.0` |
| `rpo_target_s` | `DOUBLE` | yes | The planned RPO: the seconds of committed writes from before the outage that may be lost. | `300.0` |
| `rpo_measured_s` | `DOUBLE` | yes | The actual RPO: the seconds of committed writes from before the outage that were lost. | `120.0` |
| `data_verified` | `BOOLEAN` | yes | Whether the data was checked after the recovery: `true` complete, `false` loss or damage found, NULL not checked. | `true` |
| `participants` | `JSON` | yes | Who took part, as a JSON list of `name` and `role`. | `[{"name":"alice","role":"dr lead"}]` |
| `plan_id` | `VARCHAR` | yes | The `manual_exercise_plans.id` of the plan this record fulfils once it is verified. | `01KCQ8W2H6J9K3L5M7N9P1Q3R5` |
| `hash_version` | `INTEGER` | yes | The form `content_hash` was made in. 1 for a row sealed before schema v22, 2 for every later write. Default `1`. | `2` |
| `findings_severity` | `VARCHAR` | yes | How much the findings matter: `low`, `medium`, `high` or `critical` (DORA Art. 24(5)). | `high` |
| `tester` | `VARCHAR` | yes | The name of who ran the test (DORA Art. 24(4)). | `Red Team Ltd` |
| `tester_kind` | `VARCHAR` | yes | Whether the tester is `internal` or `external`. | `external` |
| `tlpt_attestation_ref` | `VARCHAR` | yes | A record of type `tlpt`: the reference of the attestation the TLPT authority issued (RTS 2025/1190 Art. 14). | `TLPT-ATT-2026-07` |
| `tlpt_attested_at_ns` | `BIGINT` | yes | A record of type `tlpt`: when the attestation was issued, in nanoseconds since 1970 (UTC). | `1767225800000000000` |
| `tlpt_summary_ref` | `VARCHAR` | yes | A record of type `tlpt`: the reference of the test summary report (RTS 2025/1190 Art. 12). | `TSR-2026-07` |
| `scenarios` | `VARCHAR[]` | yes | The plan scenarios of RTS 2024/1774 the test covered, by id. Each must be one of the closed set. | `[power_outage]` |

## `manual_exercise_steps`

One row per step of the timeline of a record, in order.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `experiment_id` | `VARCHAR` | no | The `manual_experiments.id` of the record. | `01KCQ8Z5M3X7R2T9V4B6N1D8F0` |
| `ordinal` | `INTEGER` | no | The place of the step in the timeline, from 1. | `1` |
| `title` | `VARCHAR` | no | What the step was. | `Stop the primary` |
| `actor` | `VARCHAR` | yes | Who took the step. | `alice` |
| `started_at_ns` | `BIGINT` | yes | When the step started, in nanoseconds since 1970 (UTC). | `8640000000000000` |
| `ended_at_ns` | `BIGINT` | yes | When the step ended, in nanoseconds since 1970 (UTC). Not before the start. | `8640060000000000` |
| `result` | `VARCHAR` | yes | How the step went: `done`, `failed` or `skipped`. | `done` |
| `note` | `VARCHAR` | yes | A note on the step. | `restored to the 02:14 snapshot` |

## `manual_experiment_links`

One row per link from a record to what the test touched, in order.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `experiment_id` | `VARCHAR` | no | The `manual_experiments.id` of the record. | `01KCQ8Z5M3X7R2T9V4B6N1D8F0` |
| `ordinal` | `INTEGER` | no | The place of the link in the record, from 1. | `1` |
| `kind` | `VARCHAR` | no | What the link points at: `function` (an `ict_functions.function_id`), `entity` (an `ict.entity.id`), `registry` (a `run_registry.id`), `run` (an experiment id) or `gameday` (a daemon run id). Only the kind is checked. | `function` |
| `linked_id` | `VARCHAR` | no | The id of the thing the link points at. | `cif-0001` |
| `label` | `VARCHAR` | yes | A name for the link to show. | `payments` |

## `manual_action_items`

One row per action that came out of a record, with its owner, in order.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `id` | `VARCHAR` | no | The id of the action. | `01KCQ8ZB4C6D8E0F2G4H6J8K0M` |
| `experiment_id` | `VARCHAR` | no | The `manual_experiments.id` of the record. | `01KCQ8Z5M3X7R2T9V4B6N1D8F0` |
| `ordinal` | `INTEGER` | no | The place of the action in the record, from 1. | `1` |
| `title` | `VARCHAR` | no | What must be done. | `Tune restore parallelism` |
| `owner` | `VARCHAR` | no | Who owns the action. | `carol` |
| `due_at_ns` | `BIGINT` | yes | When the action is due, in nanoseconds since 1970 (UTC). | `11232000000000000` |
| `ticket` | `VARCHAR` | yes | A ticket key or URL that tracks the action. | `OPS-12` |
| `status` | `VARCHAR` | no | Where the action is. Tumult stores `open`. This and the two columns after it are not part of the seal. Default `'open'`. | `open` |
| `closed_at_ns` | `BIGINT` | yes | When the action was closed, in nanoseconds since 1970 (UTC). | `NULL` |
| `closed_by` | `VARCHAR` | yes | Who closed the action. | `NULL` |
| `severity` | `VARCHAR` | yes | How much the action matters: `low`, `medium`, `high` or `critical` (DORA Art. 24(5)). | `medium` |
| `retest_kind` | `VARCHAR` | yes | What retested the action: `run` (an automated run) or `record` (another manual record). | `run` |
| `retest_id` | `VARCHAR` | yes | The experiment id of the run, or the id of the record, that retested the action. | `exp-restore-1` |

## `manual_exercise_plans`

One row per planned exercise: which test is due when, and who owns it. Each write seals the plan again.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `id` | `VARCHAR` | no | The id of the plan, a ULID. | `01KCQ8W2H6J9K3L5M7N9P1Q3R5` |
| `name` | `VARCHAR` | no | The name of the plan. | `payments-db failover` |
| `exercise_type` | `VARCHAR` | no | The kind of test planned, as in `manual_experiments.exercise_type`. A record must be of the same type to fulfil the plan. | `failover` |
| `target_system` | `VARCHAR` | yes | The system the test will be on. | `payments-db` |
| `target_environment` | `VARCHAR` | yes | The environment the test will be on. | `production` |
| `function_id` | `VARCHAR` | yes | The `ict_functions.function_id` of the function the test will cover. | `cif-0001` |
| `scope` | `VARCHAR` | yes | What the test will cover. | `Promote the standby and move the writers` |
| `owner` | `VARCHAR` | no | Who makes sure the test runs. | `alice` |
| `planned_at_ns` | `BIGINT` | yes | When the test is set to run, in nanoseconds since 1970 (UTC). Not after the due date. | `7776000000000000` |
| `due_at_ns` | `BIGINT` | no | When the test must have run, in nanoseconds since 1970 (UTC). | `8640000000000000` |
| `interval_days` | `INTEGER` | yes | Days from one run of the test to the next, 1 to 3650. When a record fulfils the plan, a new plan is made, due this many days after the test ran. | `365` |
| `rto_target_s` | `DOUBLE` | yes | The planned RTO, in seconds. | `900.0` |
| `rpo_target_s` | `DOUBLE` | yes | The planned RPO, in seconds. | `60.0` |
| `status` | `VARCHAR` | no | Where the plan is: `planned`, `fulfilled` (a verified record fulfilled it) or `cancelled`. Only a planned plan can be edited. Default `'planned'`. | `planned` |
| `created_by` | `VARCHAR` | no | The user who made the plan. | `alice` |
| `created_at_ns` | `BIGINT` | no | When the plan was made, in nanoseconds since 1970 (UTC). | `1767225600000000000` |
| `updated_by` | `VARCHAR` | yes | The user who last changed the plan. | `NULL` |
| `updated_at_ns` | `BIGINT` | yes | When the plan last changed, in nanoseconds since 1970 (UTC). | `NULL` |
| `content_hash` | `VARCHAR` | no | The seal of the plan: the SHA-256, in hex, of every other column as canonical JSON. | `4be07f...19c3` |

## `manual_signoffs`

One row per sign-off of a record. Each sign-off links the one before it on the same record.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `id` | `VARCHAR` | no | The id of the sign-off, a ULID. | `01KCQ90A1B3C5D7E9F1G3H5J7K` |
| `subject_id` | `VARCHAR` | no | The id of what was signed: a `manual_experiments.id`. | `01KCQ8Z5M3X7R2T9V4B6N1D8F0` |
| `subject_kind` | `VARCHAR` | no | What was signed. Tumult writes `record`. | `record` |
| `role` | `VARCHAR` | no | The role of the signer. Tumult writes `reviewer`. | `reviewer` |
| `signed_by` | `VARCHAR` | no | The user who signed. Not the user who entered, edited, submitted or attached to the record. | `alice` |
| `signed_at_ns` | `BIGINT` | no | When the sign-off was made, in nanoseconds since 1970 (UTC). | `1767226000000000000` |
| `decision` | `VARCHAR` | no | `approved`, which verifies the record, or `rejected`, which rejects it. | `approved` |
| `note` | `VARCHAR` | yes | The note of the signer. A reject needs one. | `NULL` |
| `signed_hash` | `VARCHAR` | no | The `content_hash` of the record that was signed. | `9c1e4b...a7d2` |
| `prev_hash` | `VARCHAR` | yes | The `link_hash` of the sign-off before it on the same record. NULL for the first. | `NULL` |
| `link_hash` | `VARCHAR` | no | The SHA-256, in hex, of this sign-off and `prev_hash`. A change or a deleted row breaks the chain. | `e51f0a...6b88` |

## `manual_experiment_audit`

One row per change of a record. Nothing is changed or deleted. The rows of a record form a hash chain.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `id` | `VARCHAR` | no | The id of the audit row, a ULID. | `01KCQ8Z5N0P2Q4R6S8T0V2W4X6` |
| `experiment_id` | `VARCHAR` | no | The `manual_experiments.id` of the record. | `01KCQ8Z5M3X7R2T9V4B6N1D8F0` |
| `changed_by` | `VARCHAR` | no | The user who made the change. | `carol` |
| `changed_at_ns` | `BIGINT` | no | When the change was made, in nanoseconds since 1970 (UTC). | `1767225900000000000` |
| `action` | `VARCHAR` | no | What changed: `create`, `edit`, `submit`, `attach`, `verify` or `reject`. A record of a version before 3.1.2 may have `signoff`. | `create` |
| `diff` | `JSON` | yes | What the change was, as JSON. | `{"experiment_name":"payments-db failover","exercise_type":"failover","outcome_status":"passed"}` |
| `prev_hash` | `VARCHAR` | yes | The `content_hash` of the record before the change. NULL on `create`. | `NULL` |
| `new_hash` | `VARCHAR` | no | The `content_hash` of the record after the change. An `attach` keeps the seal, so it equals `prev_hash`. | `9c1e4b...a7d2` |
| `link_hash` | `VARCHAR` | yes | The SHA-256, in hex, of this row and the `link_hash` of the row before it. NULL on a row written before schema v22. | `b03d77...51ea` |

## `manual_plan_audit`

One row per change of a plan. Nothing is changed or deleted. The rows of a plan form a hash chain.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `id` | `VARCHAR` | no | The id of the audit row, a ULID. | `01KCQ8W2J0K2L4M6N8P0Q2R4S6` |
| `plan_id` | `VARCHAR` | no | The `manual_exercise_plans.id` of the plan. | `01KCQ8W2H6J9K3L5M7N9P1Q3R5` |
| `changed_by` | `VARCHAR` | no | The user who made the change. | `alice` |
| `changed_at_ns` | `BIGINT` | no | When the change was made, in nanoseconds since 1970 (UTC). | `1767225600000000000` |
| `action` | `VARCHAR` | no | What changed: `create`, `edit`, `cancel` or `fulfil`. | `create` |
| `diff` | `JSON` | yes | What the change was, as JSON. | `{"record_id":"01KCQ8Z5M3X7R2T9V4B6N1D8F0","next_plan_id":null}` |
| `prev_hash` | `VARCHAR` | yes | The `content_hash` of the plan before the change. NULL on `create`. | `NULL` |
| `new_hash` | `VARCHAR` | no | The `content_hash` of the plan after the change. | `4be07f...19c3` |
| `link_hash` | `VARCHAR` | yes | The SHA-256, in hex, of this row and the `link_hash` of the row before it. | `7a2c90...0fd4` |

## `evidence_attachments`

One row per piece of evidence added to a manual record: a link, or a file kept in the `attachments` folder next to the lake.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `id` | `VARCHAR` | no | The id of the attachment, a ULID. | `01KCQ8ZF2G4H6J8K0M2N4P6Q8R` |
| `experiment_id` | `VARCHAR` | no | The `manual_experiments.id` of the record. | `01KCQ8Z5M3X7R2T9V4B6N1D8F0` |
| `kind` | `VARCHAR` | no | What it is: `url` or `ticket` (a link), `file` (a stored file) or `log_excerpt` (reserved). | `file` |
| `uri` | `VARCHAR` | no | The link. For a file, the API path that serves it. | `/api/manual/experiments/01KCQ8Z5M3X7R2T9V4B6N1D8F0/attachments/01KCQ8ZF2G4H6J8K0M2N4P6Q8R/file` |
| `label` | `VARCHAR` | yes | A name to show. For a file, its original name. | `restore-report.pdf` |
| `file_hash` | `VARCHAR` | yes | A file: its SHA-256, in hex. The file is kept at `attachments/<first 2 hex>/<hash>`. | `5d41a2...c3f9` |
| `added_by` | `VARCHAR` | no | The user who added it. | `carol` |
| `added_at_ns` | `BIGINT` | no | When it was added, in nanoseconds since 1970 (UTC). | `1767225950000000000` |
| `media_type` | `VARCHAR` | yes | A file: its media type, read from the bytes: `application/pdf`, `image/png`, `image/jpeg`, `text/plain`, `text/csv` or `application/json`. | `application/pdf` |
| `size_bytes` | `BIGINT` | yes | A file: its size in bytes, at most 25 MB. | `48213` |

## `import_batches`

One row per import of many rows at once: manual records imported as drafts, or a CSV or journal file read by the manual importer of `tumult-ingest`.

| Column | Type | Null | Meaning | Example |
|---|---|---|---|---|
| `id` | `VARCHAR` | no | The id of the import. `manual-import-` and a ULID for records, `import-` and a time for a file. | `manual-import-01KCQ8Z5M3X7R2T9V4B6N1D8F0` |
| `source` | `VARCHAR` | no | Where the rows came from: `manual-api` for records, or the name of the imported file. | `manual-api` |
| `imported_at_ns` | `BIGINT` | no | When the import ran, in nanoseconds since 1970 (UTC). | `1767225700000000000` |
| `rows` | `INTEGER` | no | How many records, span rows or runs the import wrote. | `3` |
| `label` | `VARCHAR` | yes | A label the person gave the import. | `q4 tabletops` |

<!-- lake-columns: end -->

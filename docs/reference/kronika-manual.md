---
title: Manual evidence
parent: Krönika pages
grand_parent: Reference
nav_order: 5
summary: "The Manual page: record, plan, sign off, attach and verify tests run by hand"
---

# Manual evidence

Some tests are run by hand: a DR exercise, a failover drill, a tabletop, a
threat-led penetration test. The Manual page records them as evidence that
a person signs, with an audit trail that a check can prove.

![The data model of manual evidence: plans, records with their steps, actions, links and files, sign-offs and two audit trails, and the API of the Manual page](../images/3.0/diagrams/model-kronika-manual.svg)

| Thing | Lake table | One row is |
|---|---|---|
| Record | [`manual_experiments`](../operate/lake-tables.md#manual-records) | One test run by hand, with its status: `draft`, `submitted`, `verified` or `rejected` |
| Step, action, link | `manual_exercise_steps`, `manual_action_items`, `manual_experiment_links` | A step in order, an action with an owner, a link to a function, run or ticket |
| File | [`evidence_attachments`](../operate/lake-tables.md#a-run-and-its-evidence) | A file or a link added as evidence. The bytes are in the `attachments` folder next to the lake |
| Plan | `manual_exercise_plans` | An exercise that is due, with its owner and due date |
| Sign-off | `manual_signoffs` | One approval or rejection, hash-chained |
| Audit row | `manual_experiment_audit`, `manual_plan_audit` | One change of a record or a plan, hash-chained |
| Import batch | `import_batches` | Records imported at once |

## Pages

### Manual

Route `/manual`. Which tests run by hand are planned, waiting for sign-off
or done?

![Manual evidence: a failover drill open, with the plan it fulfils, its recovery, steps, actions, file and sign-off](../images/3.0/screenshots/manual.png)

| Tab | What it does | Data from |
|---|---|---|
| New entry | Records an exercise as a draft, then submits it (Operator). See [Record a DR exercise](#record-a-dr-exercise) | `POST /api/manual/experiments`, `PUT /api/manual/experiments/{id}`, `POST /api/manual/experiments/{id}/submit`; writes [`manual_experiments`](../operate/lake-tables.md#manual-records) and its child tables |
| Plans | Lists the plans with their due dates; plans, edits and cancels one (Operator) | `GET /api/manual/plans`, `GET /api/manual/plans/{id}`, `POST /api/manual/plans`, `PATCH /api/manual/plans/{id}`, `POST /api/manual/plans/{id}/cancel`; `manual_exercise_plans`, `manual_plan_audit` |
| Verification queue | The submitted records; open one to read all that was entered, then sign it off (Approver) | `GET /api/manual/experiments`, `POST /api/manual/experiments/{id}/verify`, `POST /api/manual/experiments/{id}/reject`; `manual_signoffs` |
| All records | Every record; open one for its hypothesis, method, findings, steps, actions, evidence, sign-offs and audit trail | `GET /api/manual/experiments/{id}`; every table above |
| Import | Takes records as JSON, as drafts in one batch (Operator) | `POST /api/manual/import`; writes `import_batches` |
| Evidence of a record | Upload and download files (Operator uploads) | `POST /api/manual/experiments/{id}/attachments`, `GET /api/manual/experiments/{id}/attachments/{attachment_id}/file`; [`evidence_attachments`](../operate/lake-tables.md#a-run-and-its-evidence) |
| Verify audit trail | Checks a record or a plan again, straight from the lake | `GET /api/manual/experiments/{id}/audit/verify`, `GET /api/manual/plans/{id}/audit/verify` |

The URL keeps what you look at:

| URL | Opens |
|---|---|
| `/manual?tab=records&target=payments-db&environment=production` | Plans, queue and records of one target, as the Star Map drawer opens it. **Show every target** clears it |
| `/manual?tab=records&record=<id>` | One record, as the DR and Experiments pages link it |
| `/manual?tab=records&status=verified` | The records of one status |

- `GET /api/manual/experiments?status=` takes `draft`, `submitted`,
  `verified` or `rejected`. Any other status is a 400 that lists them. An
  empty status lists every record.
- A link in the evidence of a record opens in a new tab when it is http or
  https. Any other address shows as text, such as a ticket key like
  `OPS-7`. A `javascript:` link stored by an older version shows as text.
- When the API refuses a change, the page shows the reason the API gives.

- **API:** `GET /api/manual/experiments`, `GET /api/manual/experiments/{id}`,
  `POST /api/manual/experiments`, `PUT /api/manual/experiments/{id}`,
  `POST /api/manual/experiments/{id}/submit`,
  `POST /api/manual/experiments/{id}/verify`,
  `POST /api/manual/experiments/{id}/reject`,
  `GET /api/manual/experiments/{id}/audit/verify`,
  `POST /api/manual/experiments/{id}/attachments`,
  `GET /api/manual/experiments/{id}/attachments/{attachment_id}/file`,
  `POST /api/manual/import`, `GET /api/manual/plans`,
  `POST /api/manual/plans`, `GET /api/manual/plans/{id}`,
  `PATCH /api/manual/plans/{id}`, `POST /api/manual/plans/{id}/cancel`,
  `GET /api/manual/plans/{id}/audit/verify`.

## Record a DR exercise

The form of **New entry** takes what an auditor asks of a restore test, a
failover drill or a tabletop:

| Field group | What it holds |
|---|---|
| What and where | The exercise type (`restore` and `backup` included), the target system and environment, and the plan it fulfils. The list shows the planned plans of the same type and target. A plan fills the target and the planned RTO and RPO where the form is blank |
| Recovery | The planned RTO and RPO, the actual recovery time and RPO, and whether the data was verified after the recovery |
| People and steps | The participants with their roles, the steps in order with their start, end and result |
| Actions | Each with an owner, a due date and a severity. An action can name the run or the record that retested it |
| Severity | How much the findings matter: `low`, `medium`, `high` or `critical` (DORA Art. 24(5)) |
| Tester | The tester, `internal` or `external` (DORA Art. 24(4)) |
| Framework refs | The requirements the record is evidence for. See [Cite a requirement](#cite-a-requirement) |
| Plan scenarios | The scenarios of RTS 2024/1774 the exercise tested, such as `premises_loss, power_outage`. An unknown id is refused with 422 and the nearest id. See [Plan scenarios](../guides/dora-plan-scenarios.md#plan-scenarios) |

A field with a * is required. When one is missing, the page lists all that
is missing. You choose the outcome: the form has no default.

Save the draft first. Then attach files and links in **Evidence**, and
submit it with **Save & submit**.

The form sends the actions as `actions`, not as the older `action_items`
list. The MCP tool `tumult_manual_create_draft`, the draft of a
break-glass run and the demo seed do the same. When you edit an older draft, each plain
action item becomes an action that still needs an owner.

## Cite a requirement

A record names the requirements it is evidence for in `framework_refs`.
Name a DORA requirement by its registry id. The
[DORA score](../guides/dora-rows.md#requirement-ids) explains the ids.

| You send | What happens |
|---|---|
| `dora.art12.1` (Art. 12(1)) or `dora.art12` (the article) | Stored |
| `dora.art12.9`, an id the registry does not know | Refused with 422, and nothing is stored: `'dora.art12.9' is not a requirement id of the DORA registry; did you mean 'dora.art12'?` |
| `Art. 12(1)`, a reference that names no framework | Refused the same way |
| `DORA Art. 12(1)`, an older form of a known id | Kept as written. The score, the Star Map and a run report read it as `dora.art12.1` |
| `ISO 27001 A.5.30` or `NIS2 Art. 21(2)(c)` | Kept as written and not checked: the registry holds DORA only |

The same check runs on a draft edit, an import and a draft over MCP.

## Record a TLPT

A record of type `tlpt` is a threat-led penetration test. It takes the TLPT
block of the TLPT RTS (Delegated Regulation (EU) 2025/1190). Its actions
are the remediation plan (Art. 13).

```mermaid
flowchart LR
  accTitle: The parts of a TLPT record
  accDescr: A TLPT record holds the attestation of the TLPT authority and the test summary report. Its actions are the remediation plan. Each item names the run or the record that retested it.
  tlpt["record of type tlpt<br/>tester: external"] --> att["attestation<br/>reference and date"]
  tlpt --> tsr["test summary report<br/>reference"]
  tlpt --> plan["remediation plan<br/>the actions"]
  plan --> item["item: owner, due date,<br/>severity"]
  item -->|retested by| retest["a run or a record"]
```

On the page, choose the type `tlpt`: the **TLPT** panel opens and
**Actions** becomes **Remediation plan**. With the API:

```json
{"exercise_type": "tlpt", "findings_severity": "high",
 "tester": {"name": "Red Team Ltd", "kind": "external"},
 "tlpt": {"attestation_ref": "TLPT-ATT-2026-07", "attested_at_ns": 1795000000000000000,
          "summary_report_ref": "TSR-2026-07"},
 "actions": [{"title": "Remove stale VPN accounts", "owner": "carol", "severity": "critical",
              "retest": {"kind": "run", "id": "exp-vpn-retest"}}]}
```

| Sent as | Read back as | Values |
|---|---|---|
| `tlpt.attestation_ref`, `tlpt.attested_at_ns` | `tlpt_attestation_ref`, `tlpt_attested_at_ns` | The attestation of the TLPT authority (Art. 14) |
| `tlpt.summary_report_ref` | `tlpt_summary_ref` | The test summary report (Art. 12) |
| `findings_severity`, an action's `severity` | `findings_severity`, `severity` | `low`, `medium`, `high`, `critical` |
| `tester.kind` | `tester`, `tester_kind` | `internal`, `external` |
| An action's `retest.kind`, `retest.id` | `retest_kind`, `retest_id` | `run` (an automated run) or `record` (a manual record), by its id |

- The `tlpt` block is refused with 400 on a record of another type. Any
  other value is refused with 400 and the values it may be.
- All of them are part of the seal of the record, so the audit verify finds
  a direct edit of any of them.

## Plan an exercise

A plan says which manual exercise is due when, and who owns it. Plan one on
the **Plans** tab, or send `POST /api/manual/plans`.

| Field | Needed | What it is |
|---|---|---|
| `name`, `exercise_type`, owner | Yes | What the plan is and who owns it |
| Target system and environment | Yes | What it tests |
| `due_at_ns` | Yes | When it is due. On the page a due date holds the whole day |
| `function_id` | No | A function of the register |
| `scope` | No | What it will test |
| Planned date, interval in days, planned RTO and RPO | No | When it runs, how often it comes back, what it must meet |

```mermaid
flowchart LR
  accTitle: The life of a plan
  accDescr: A plan starts as planned. A verified record that names it fulfils it, and a plan with an interval then comes back as a new planned plan. Someone can cancel a planned plan. A planned plan past its due date is overdue.
  planned["planned"] -->|record verified| fulfilled["fulfilled"]
  planned -->|cancel| cancelled["cancelled"]
  planned -->|due date passed| overdue["overdue finding"]
  fulfilled -->|interval| next["next plan, planned"]
```

- A plan of a DR type with no interval comes back every 365 days. The DR
  types are the ones the house counts as `dr`: by default `failover`,
  `drill`, `restore` and `backup`.
- **Edit** on its row, or `PATCH /api/manual/plans/{id}`, changes a
  planned plan. A field sent as `null` is cleared. **Cancel** with a
  reason, or `POST /api/manual/plans/{id}/cancel`, cancels it.
- Every change seals the plan and adds a row to its audit trail.
  `GET /api/manual/plans/{id}` shows both.
- To fulfil a plan, send its id as `plan_id` with the record. The plan must
  still be planned, and the record must test what the plan planned: the
  same exercise type, and the same target system, environment and function
  where the plan sets them. Else the API answers 422 and names the field.
  The check runs again when the record is verified.
- When the record is verified, the plan is fulfilled. A plan with an
  interval comes back, due one interval after the day the exercise ran. A
  rejected record leaves the plan as it was.

## When a plan is overdue

A plan still planned after its due date is marked overdue on the **Plans**
tab, and is a finding on the Resilience page:

| Days past due | Finding `manual_exercise_overdue` |
|---|---|
| Up to 30 | Medium |
| More than 30 | High |

The finding goes away when a verified record fulfils the plan, or when
someone cancels it. An overdue plan does not change the compliance score.

## When a DR test is overdue

The risk scan keeps a register of when each target needs its next DR test.
A target is in it when it has a DR test, declares an RTO, or has a planned
DR exercise. The next test is due one interval after the last one. A DR
run whose probes saw no outage is no last test: it proved nothing about
recovery.

| The interval comes from | When |
|---|---|
| A planned DR exercise of the target | First |
| The DR test plan of its function in the register | Else |
| 365 days | Else |

A target past its date is the finding `dr_test_overdue` on the Resilience
page (see [Findings about recovery](kronika-evidence.md#findings-about-recovery)):

| Days past due | Target of another criticality | Target of criticality `critical` or `high` |
|---|---|---|
| Up to 30 | Medium | High |
| More than 30 | High | Critical |

A target that a planned DR exercise covers gets no such finding: its plan
is the one that is overdue, with `manual_exercise_overdue`. So one late
test is one finding.

A change can make a DR test due sooner. A substantive change of a service
of a critical or important function asks for a re-test, which a `dr` test
of a target of that function answers, in the environment of the change.
When that re-test is due before the interval, the DR page shows the target
`due` by the day of the re-test, or `overdue` once it is past, with the
cause `change`. A target never tested stays `never tested`. The finding of
an open re-test is `retest_after_change`, not `dr_test_overdue`. Read
[Re-test after a change](../guides/retest-after-change.md).

## Sign off a record

Verifying a record is a sign-off. A record stays submitted until one other
user approves it. That approval verifies the record and fulfils its plan.

```mermaid
flowchart LR
  accTitle: The sign-off of a record
  accDescr: A submitted record is verified by the approval of one other user. A reject by any reviewer rejects it.
  submitted["submitted"] -->|approval by another user| verified["verified"]
  submitted -->|reject| rejected["rejected"]
```

| Do it | On the page | With the API |
|---|---|---|
| Approve | **Verification queue**, open the record, **Approve** | `POST /api/manual/experiments/{id}/verify` |
| Reject | The same, **Reject** with a note | `POST /api/manual/experiments/{id}/reject` with a note |
| See the sign-offs | **All records**, open the record | `GET /api/manual/experiments/{id}`, field `signoffs` |

- The user who entered the record, edited it, submitted it or attached
  evidence to it may not sign it off. The API answers 422 with the reason.
- A sign-off is a row of `manual_signoffs`. It keeps the seal of the record
  it signed (`signed_hash`) and links the sign-off before it.
- Before version 3.1.2 a house could ask for more sign-offs with
  `manual_required_signoffs` in the org file. The file is still read, the
  parameter has no effect, and `tumult org check` warns of it. A record that
  waits with one of two approvals needs one more, from the same user or
  another. A verified record keeps every sign-off it got.

## Attach a file

A record can keep files as evidence: a runbook log, a screenshot, an export
of the data you restored. On the page, choose the file in **Evidence** and
**Upload file**. The list shows the type, size and SHA-256 of each file, and
**Download** gives it back. With the API, send the bytes as the body, and
the name in the query:

```bash
curl -H "Authorization: Bearer $TOKEN" --data-binary @runbook-log.pdf \
  -H 'Content-Type: application/octet-stream' \
  "$TUMULT/api/manual/experiments/$ID/attachments?name=runbook-log.pdf"
```

While auth is open, also send who attaches it, with `&added_by=alice`.

```mermaid
flowchart LR
  accTitle: How a file becomes evidence
  accDescr: The bytes of the file are sent as the body. Tumult reads its type from the bytes and stores it once in the lake folder by its SHA-256. An attach row of the audit trail names the file and its hash. The seal of the record stays as it was.
  body["bytes of one file<br/>application/octet-stream"] --> check["type read from the bytes<br/>at most 25 MB"]
  check --> store["lake folder<br/>attachments/3f/3f9a..."]
  check --> audit["audit row: attach<br/>names the file and its hash"]
```

| Rule | Answer when broken |
|---|---|
| At most 25 MB (26,214,400 bytes) | 413, and nothing of it is kept |
| PDF, PNG, JPEG, plain text, CSV or JSON, read from the bytes. Text is CSV or JSON when the name ends in `.csv` or `.json` | 415 with the list of allowed types; also when the name says another type than the bytes are |
| The body is `application/octet-stream`. A page on another site cannot send this type without asking first, so it cannot attach a file in your name | 415 |

- The file is stored once, by its SHA-256, in the `attachments` folder next
  to the lake database. The same file sent twice is one stored file.
- You can attach a file in any status, also after the record is verified.
  The attach is a row of the audit trail that names the file and its hash.
  It does not change the seal. A file cannot be removed.
- A link (`url` or `ticket`) is still sent as JSON, while the record is a
  draft or submitted.
- `GET /api/manual/experiments/{id}` lists each file with its `file_hash`,
  `media_type`, `size_bytes`, and its name as `label`. The download of a
  file needs the Viewer role, and always comes as a download, never as a
  page the browser opens.
- The lake export and the full backup carry the files in their
  `attachments` folder, and a restore brings them back.

## Verify the audit trail

`GET /api/manual/experiments/{id}/audit/verify` and
`GET /api/manual/plans/{id}/audit/verify` check a record or a plan again,
straight from the lake. They need the Viewer role, as the verify of a run
does. On the page, open the record or the plan and choose **Verify audit
trail**: it says ok, or lists each problem.

```mermaid
flowchart LR
  accTitle: What the audit verify checks
  accDescr: Each audit row links the row before it, and the last one leaves the seal the record holds. Each sign-off links the sign-off before it and signs a seal of the audit trail.
  create["audit row: create"] --> submit["audit row: submit"] --> verify["audit row: verify"]
  verify -->|new_hash| seal["seal of the record"]
  signoff["sign-off"] -.->|signed_hash| submit
```

| Check | It fails when |
|---|---|
| The seal | The seal computed again, in the form the record was sealed in (`hash_version`), is not the stored one. A record verified before 3.0.4 keeps form 1, which does not cover the reviewer, the steps, the actions or the links |
| The chain | An audit row does not start from the seal the row before it left, or the last row does not leave the stored seal |
| Each row | Its `link_hash` over its own fields and the row before it does not match: a row was changed, moved or deleted. Rows written before 3.0.4 have none: they count as `legacy_rows`, and the chain starts after them |
| The reviewer | It is not the one of the verify or reject row |
| Each sign-off | It does not link the one before it, sign a seal the trail holds, or have the audit row that names it |
| Each file | It has no attach row, an attach row names a missing attachment, or the stored file is gone or does not hash to its `file_hash` |

The answer is `ok: true`, or `ok: false` with `problems`. Each problem names
the `table` and the `row`, and the `field` when the check can tell:

```json
{"experiment_id": "01KAQ...", "ok": false, "chain_valid": false,
 "hash_version": 2, "legacy_rows": 0,
 "problems": [{"table": "manual_experiments", "row": "01KAQ...",
   "field": "reviewed_by",
   "problem": "reviewed_by is 'mallory', but the verify row of the audit trail is by 'carol'"}]}
```

## From the command line

`tumult manual` does all of this from a terminal or a script. It sends each
request to the daemon API, with the URL of `TUMULT_DAEMON_URL` and the token
of `TUMULT_DAEMON_TOKEN`, so the same roles and rules apply. The
[CLI reference](../guides/cli-reference.md#tumult-manual) lists every flag.

```bash
tumult manual create --file failover.toon     # the record body, as TOON or JSON
tumult manual submit 01KAQ...
tumult manual sign-off 01KAQ... --approve     # as another user
tumult manual attach 01KAQ... runbook-log.pdf
tumult manual verify 01KAQ...                 # exits 1 when it is not ok
tumult manual show 01KAQ... --format json
```

```mermaid
flowchart LR
  accTitle: Who does what from the command line and over MCP
  accDescr: An agent over MCP may list and read records and plans, and draft a record. A person with tumult manual submits the draft, other people sign it off, and anyone may verify it. Both reach the same records.
  agent["agent over MCP<br/>list, read, draft"] --> lake["manual records"]
  person["person with tumult manual<br/>submit, sign off, attach, verify"] --> api["daemon API"] --> lake
```

| Who | May |
|---|---|
| A person with `tumult manual` | Create, submit, sign off, attach, verify, list and show |
| An agent over MCP (`tumult_manual_list`, `tumult_manual_get`, `tumult_manual_create_draft`, `tumult_manual_plans_list`) | List, read and draft. No MCP tool submits, signs off, verifies or attaches: an agent may draft, a person signs |

- The file of `create` is the body of `POST /api/manual/experiments`, and
  the file of `plans create` the body of `POST /api/manual/plans`. A field
  the API does not know is refused, and the error names it.
- `list` filters by `--status`, `--type`, `--target`, `--from` and `--to`.
  `show` prints the steps, actions, links, attachments and sign-offs, the
  severities, the tester, the TLPT block and what retested an action, and
  says when the record still needs a sign-off.
- Every read takes `--format json` and prints what the API answered.
- While the daemon has no user yet, `--by` names who acts. With auth on,
  the user of the token acts.

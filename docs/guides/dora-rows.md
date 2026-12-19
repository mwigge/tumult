---
title: How a row is scored
parent: Read the evidence
grand_parent: Guides
nav_order: 2.2
summary: "The value and the status of one requirement row, the ids, and what counts as a restore, capacity or Art. 25(1) test"
---

# How a row is scored

A requirement row is one cite of the law, such as Art. 24(6). For each
function, Tumult takes the best evidence the row accepts and gives it a
value and a status. This page shows the rule, step by step.

![From evidence to the status of a row: runs, records and verdicts give a cell value, the value gives a cell status, the weakest cell gives the row status](../images/3.0/diagrams/model-dora-evidence.svg)

## The parts of a row

`GET /api/dora` lists every row. This is `rts1774.art40` as the registry
holds it:

| Field | What it means | `rts1774.art40` |
|---|---|---|
| `id` | The registry id | `rts1774.art40` |
| `cite` | The cite of the law | `RTS 2024/1774 Art. 40` |
| `title` | What the row checks, in the house's words | Backup and restore procedures tested at least once every year |
| `weight` | 1 minor, 2 normal, 3 core, 5 gating | `5` |
| `evidence` | The class of evidence: a test, telemetry, a feed or an attestation | test |
| `window_days` | Days in which evidence counts in full | `365` |
| `selector` | Which evidence counts | a run that restored, of kind `dr` |
| `profiles` | The profiles the row applies to | `simplified` |

## Coverage

For each function and row, Tumult takes the best evidence:

```text
value = freshness × outcome × strength
```

| Factor | Values |
|---|---|
| Freshness | 1 inside the window of the row, then it halves every quarter of the window |
| Outcome | passed 1, partial 0.75, failed 0.5. An aborted or interrupted run is no evidence |
| Strength | direct 1, supporting 0.75, indirect 0.25, manual test record 0.75 |

Freshness of a passed, direct run, for a row with a window of 365 days:

| Age of the run | Past the window | Freshness | Value |
|---|---|---|---|
| 150 days | no | 1 | 1 |
| 365 days | no | 1 | 1 |
| 456 days | one quarter of the window | 0.5 | 0.5 |
| 548 days | two quarters | 0.25 | 0.25 |

Coverage of an article is the mean of the values, weighted by the weight
of the row and the tier of the function (critical 3, important 2, other
1.5). Each number comes with its **unknown share**: the rows Tumult cannot
see because no source is connected. The page shows it hatched. For example,
`dora.art28.3` reads the register of information, so it is unknown until
you import one.

- The recovery rows, Art. 12(6) and 12(7), judge each DR run against its
  own RTO and RPO first, and those of the function second. A run that did
  not recover failed. A run that measured no recovery is no evidence.
- Some rows count critical or important functions only, such as
  `dora.art28.8` (exit plan tested).
- `dora.art25.1` counts four disciplines: chaos, performance, robustness
  and security. A DR run counts as robustness.

### The status of a cell and a row

| Status | Rule |
|---|---|
| `na` | The profile does not have the row |
| `unknown` | No source of the evidence class is connected |
| `no_events` | The source is connected and nothing happened |
| `none` | No value of 0.75 or more, and nothing declared. Reads **insufficient** when a run or a record is held |
| `designed` | A plan, schedule or target is declared, but no value is 0.75 or more. A declaration never gives more |
| `existing` | A value of 0.75 or more today |
| `operating` | A value of 0.75 or more today and on each of the last 180 stored days |

A row takes its weakest cell. It is Operating when every cell is at least
Existing and the Operating cells hold 80 % of the tier weight. The daemon
stores each day (`KRONIKA_SCORE_SNAPSHOT_INTERVAL`, default `24h`). Only
stored days count, and a missed day starts the streak again.

| Function | Tier | Value | Days in a row | Cell status |
|---|---|---|---|---|
| `cif-0001` Payments | critical | 1 | 150 | existing |
| `cif-0002` Reporting | important | 0.75 | 180 | operating |
| `ops-0003` Intranet | other | 0 | 0 | none |
| **Row** | | | | **none, read as insufficient** |

These are the cells of worked example B on the [DORA score](dora-score.md)
page. The API keeps `none` in `status` and gives the words in
`status_text`. The column **Evidence** of the expectation table names the
best record of the weakest function that holds one, and opens the evidence
drawer of the row.

<!-- Screenshot to come: docs/images/3.1.2/screenshots/dora-expectation-table.png, the expectation table of the DORA view for Demo Firm: rows with their status, the expected status and the Evidence column. -->

## Requirement ids

Each row has one id, written from its cite, with one dot for each part:

| Cite | Registry id |
|---|---|
| Art. 24(6) | `dora.art24.6` |
| Art. 11(6)(a) | `dora.art11.6.a` |
| Art. 12(3), second subparagraph | `dora.art12.3.sub2` |
| Art. 11(6)(a), substantive changes | `dora.art11.6.a.change` |
| Art. 25 of the RTS 2024/1774 | `rts1774.art25` |

An article is `dora.art24`. Use the id where you name a requirement:

| Where | Field | Example |
|---|---|---|
| A manual record | `framework_refs` | `["dora.art12.1", "ISO 27001 A.5.30"]` |
| A run | `regulatory.requirements[].id` | `dora.art12.1` |
| A game day | `experiments[].compliance_maps` | `dora.art11.6.a` |
| An org file | `functions[].declared` | `dora.art28.8` |

Five rows had another id before Tumult 3.0.9. The old id still names the
same row:

| Old id | Registry id |
|---|---|
| `dora.art10.1.spof` | `dora.art10.1` |
| `dora.art11.6a` | `dora.art11.6.a` |
| `dora.art11.6b` | `dora.art11.6.b` |
| `dora.art11.6.switchover`, `dora.art11.6` | `dora.art11.6.sub2` |
| `dora.art12.3.ccp` | `dora.art12.3.sub2` |

What Tumult does with an id you write:

| You write | Tumult reads | Why |
|---|---|---|
| `dora.art12.1` | `dora.art12.1` | The registry id |
| `DORA Art. 12(1)`, `DORA-Art12` | `dora.art12.1`, `dora.art12` | An older form |
| `Art. 24(6)` in a run whose `frameworks` lists DORA | `dora.art24.6` | A bare cite |
| `dora.art24-6` | refused: did you mean `dora.art24.6`? | Not an id |
| `dora.art24.2` | refused: did you mean `dora.art24`? | No row for that paragraph |
| `ISO 27001 A.5.30` | kept as written | Another framework |

An id the registry does not know is refused before the first step: 422
from the manual API, an error from `tumult validate`, `tumult run`,
`tumult gameday run`, `tumult org check`, `POST /api/org`, the MCP tools
and the run queue of the daemon. The daemon still reads a stored org file
that holds one.

## Links to the law

The catalogue and the OSCAL catalog link each row to its article and
paragraph on EUR-Lex. Tumult builds the links from the id and calls no web
site:

| Registry id | Article | Paragraph |
|---|---|---|
| `dora.art24.6` | [ELI of Art. 24](https://eur-lex.europa.eu/eli/reg/2022/2554/art_24/oj) | [Art. 24(6) in the text](https://eur-lex.europa.eu/legal-content/EN/TXT/HTML/?uri=CELEX:32022R2554#024.006) |
| `rts1774.art26` | [ELI of Art. 26](https://eur-lex.europa.eu/eli/reg_del/2024/1774/art_26/oj) | [Art. 26 in the text](https://eur-lex.europa.eu/legal-content/EN/TXT/HTML/?uri=CELEX:32024R1774#art_26) |

A point or a subparagraph opens its paragraph. The links point to the text
as published in the Official Journal. An act not in this table, or a
paragraph the act does not have, gets no link:

| Key | Act | CELEX |
|---|---|---|
| `dora` | DORA, Regulation (EU) 2022/2554 | 32022R2554 |
| `rts1772` | RTS 2024/1772, classification of incidents | 32024R1772 |
| `rts1773` | RTS 2024/1773, policy on ICT services of third parties | 32024R1773 |
| `rts1774` | RTS 2024/1774, ICT risk management | 32024R1774 |
| `its2956` | ITS 2024/2956, register of information | 32024R2956 |
| `rts301` | RTS 2025/301, content of major incident reports | 32025R0301 |
| `its302` | ITS 2025/302, forms of major incident reports | 32025R0302 |
| `rts532` | RTS 2025/532, subcontracting | 32025R0532 |
| `rts1190` | RTS 2025/1190, threat-led penetration testing | 32025R1190 |

## Art. 8: identify functions and links

Under `full` the score has a row for each paragraph of Art. 8. Under
`simplified`, Art. 16(1) replaces Art. 8.

| Row | Asks for | Counts |
|---|---|---|
| `dora.art8.1` | Functions and their ICT assets classified, reviewed yearly | For each function, a verified record that cites the row within the year |
| `dora.art8.2` | Sources of ICT risk and risk scenarios reviewed yearly | A verified record that cites the row |
| `dora.art8.3` | Risk assessed on each major change | A verified record. Not asked of a microenterprise |
| `dora.art8.4` | Links and dependencies of the ICT assets mapped | The share of the function's services seen in telemetry |
| `dora.art8.5` | Processes that depend on providers, and the links to them | A verified record, for critical or important functions |
| `dora.art8.6` | Inventories updated | A verified record |
| `dora.art8.7` | Legacy ICT systems risk-assessed yearly | A verified record. Not asked of a microenterprise |

A record cites a row like this: `framework_refs: ["dora.art8.2"]`. The
[external peers](star-map.md#external-peers) of the Star Map help you find
the links of Art. 8(5), but a peer is not evidence. A verified record is.

## What counts as a restore test

Four rows ask that a backup, a restore or a switchover is tested. A run
counts only when it ran a step that backs up or restores data, or promotes
a standby. A `dr` run that only kills connections is no restore test.

| Row | Profile | Asks for |
|---|---|---|
| Art. 12(2) | full | Backup and restoration tested |
| Art. 11(6), second subparagraph | full | Switchover to redundant capacity tested yearly |
| Art. 16(1)(f) | simplified | Continuity through backup and restoration |
| RTS 2024/1774 Art. 40 | simplified | Backup and restore tested every year |

| Plugin | Steps that count |
|---|---|
| `tumult-db-postgres` | `backup`, `restore`, `promote-replica` |

```mermaid
flowchart LR
  accTitle: Which runs count as a restore test
  accDescr: A run counts only when it ran a backup or restore step. A run whose step failed is a failed test. A run whose step succeeded counts with the outcome of the run.
  run["A run"] --> step{"Ran a backup or<br/>restore step?"}
  step -->|no| none["No evidence for these rows"]
  step -->|"yes, it failed"| failed["A failed test"]
  step -->|"yes, it succeeded"| outcome["The outcome of the run"]
```

Tumult reads the steps from the trace of the run, in the method and the
rollbacks. A `process` step names no plugin function, so it does not
count. A verified manual record of type `failover`, `drill`, `restore` or
`backup` counts too.

## What counts as a capacity test

`rts1774.art9` (capacity and performance management) counts a
[load run](load-testing-guide.md) for a critical or important function in
the last 90 days, under `full`, when all three hold:

| Check | Passes when | Example that fails |
|---|---|---|
| The target | It is bound to a critical or important function | a load run on a function of tier `other` |
| The load | It ran its whole plan: it measured requests, was not aborted, and no window is missing | a run aborted in the second window |
| The objective | One objective of kind `latency`, `throughput` or `capacity` was `met` or `breached` | every objective `inconclusive` |

A run with a breached objective is a failed test. A chaos run with a load
counts too. A test plan of kind `performance` makes the row Designed until
a run counts. Under `simplified` the row is not applicable.

## Test types of article 25(1)

Art. 25(1) lists twelve types of test. The DORA view counts, for each
type, the runs and records of the last 365 days.

| Id | Test type | Tumult evidence |
|---|---|---|
| `vulnerability_scans` | Vulnerability assessments and scans | `security` runs |
| `scenario_based` | Scenario-based tests | `chaos` and `dr` runs; `failover`, `drill`, `restore`, `backup`, `gameday` and `tabletop` records |
| `performance` | Performance testing | `performance` (or `load`) and `robustness` runs |
| `penetration` | Penetration testing | `pentest` and `tlpt` records |
| `open_source_analysis`, `network_security`, `gap_analysis`, `physical_security`, `questionnaires_scanning`, `source_code_review`, `compatibility`, `end_to_end` | The other eight | Left to other tools |

- A run or a verified record counts once, for one type.
- A record counts only when `manual_kinds` counts its exercise type as a
  test. `tabletop` is not on that list by default; `other` never counts.
- The source of a type reads `runs`, `records`, `runs and records` or
  `none`.

This panel is a view, not a score. The row `dora.art25.1` keeps its own
rule, as [Coverage](#coverage) says. The R2 evidence pack has the same
table. The mapping is in
[`test_types.rs`](https://github.com/mwigge/tumult/blob/main/tumult-compliance/src/dora/test_types.rs).

<!-- Screenshot to come: docs/images/3.1.2/screenshots/dora-test-types.png, the Art. 25(1) test types panel of the DORA view for Demo Firm, with the count and source of each type. -->

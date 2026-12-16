---
title: DORA score
parent: Read the evidence
grand_parent: Guides
nav_order: 2
summary: "Coverage per article and a 1 to 5 level"
---

# DORA score

The DORA score answers two questions for one legal entity:

1. **Coverage**: for each DORA article and each business function, is
   there evidence, how fresh is it, and how much can Tumult not see?
2. **Maturity**: an internal level from 1 to 5, and the node that holds
   it down.

Open **Scores**, then **DORA and maturity** (`/scores?view=dora`).

![The DORA view: level, coverage and the article by function heatmap](../images/3.0/screenshots/scores-dora.png)

**Read this first.** The score says what evidence exists. It does not
say that you comply with the regulation. The 1 to 5 level is an internal
scale: no authority defines it. The same rule holds for `tumult
compliance` and the GameDay score: they give numbers, never a verdict.
Read [What the summary counts](../regulatory-mapping.md#what-the-summary-counts).

![From evidence to a DORA score](../images/3.0/diagrams/flow-dora-score.svg)

## Declare your functions

The score counts per business function, not per service. Declare the
legal entity and its functions in the org file: `KRONIKA_ORG_FILE`, or
`org.yaml` next to the lake file.

```yaml
legal_entities:
  - lei: 529900T8BM49AURSDO55
    name: Demo Firm
    profile: simplified        # full or simplified
nodes:                         # the org units a function may name
  - {name: platform, kind: domain}
  - {name: compute, parent: platform}
functions:
  - id: cif-0001               # the ict.entity.id your telemetry carries
    name: Order processing
    tier: critical             # critical, important or other
    licensed_activities: [payment-services]
    impact: high               # low, medium, high or not_assessed
    roi_code: F1               # its code in your register of information
    last_assessed: 2026-11-30  # the day of its last assessment
    org_unit: platform/compute
    rto_s: 3600                # recovery time objective, in seconds
    rpo_s: 3600                # recovery point objective, in seconds
    services: ["api-worker*", order-archive]
```

The daemon reads the file again every minute
(`KRONIKA_REGISTER_RELOAD_INTERVAL`), so a change needs no restart. A
file with any error is refused as a whole, and the lake keeps the
previous register. The page shows the state of the register: `ok`,
`stale`, `invalid` or `none`. Check a file first with `tumult org check`,
or load it at once with `POST /api/org`; see
[Star Map data](star-map-data.md#check-a-file-and-load-it-at-once).

Each active function is also an entity on the [Star Map](star-map.md),
with its tier, also when it sends no telemetry.

A function you no longer run keeps its id with `retired: true`. At the
next reload it leaves the score, the evidence pack and the Star Map.
Take the line away and it comes back, with the same id.

The profile picks the rows: under `simplified`, Art. 16 and Delegated
Regulation 2024/1774 replace Arts. 5 to 15. An id looks like `cif-0042`.

### Fields for the register of information

Some fields of a function are columns of template B_06.01 of the
register of information (RoI). `tumult org check` and `POST /api/org`
check them against the lists of the EBA (data point model 4.0):

| Field | What it takes | Check |
|---|---|---|
| `licensed_activities` | The EBA code of each activity, such as `eba_TA:x222` (execution of payment transactions), or the short name `payment-services` (`eba_TA:x28`) or `supporting-function` (`eba_TA:x276`) | Refused when the EBA list does not have it. A warning when Annex II does not list it for the `entity_type` of the legal entity |
| `impact` | `low`, `medium`, `high` or `not_assessed` | Refused for any other word |
| `reasons` | Why the function is critical or important | Refused above 300 characters. A warning above 255, the length in the EBA data model |
| `roi_code` | The code of the function in your RoI tool: `F` and a number, such as `F1` | Refused in another form, when two functions of one legal entity have it, or when the function has more than one licensed activity |
| `last_assessed` | The day the function was last assessed, as `YYYY-MM-DD` | Refused in another form, also by the daemon. With no date, B_06.01 says the function was never assessed, and the export warns |
| `rto_s`, `rpo_s` | The recovery time and the recovery point the function aims at, in seconds | Refused when negative, also by the daemon. B_06.01 takes whole hours, so the export rounds up and warns |
| `entity_type`, on a legal entity | The EBA type of entity: its code, such as `eba_CT:x599`, or its label, such as `Investment firms` | A warning when it is not an EBA type. Then the activities are not checked against Annex II |

Annex II lists `eba_TA:x28`, the activity of `payment-services`, for credit
institutions only. A payment institution names each of its own payment
activities by its code, such as `eba_TA:x222`. When it sets its
`entity_type` and uses the short name, the check warns.

Two functions of one legal entity must not have both the same name and
the same licensed activity: the RoI keys a function by them. A warning
does not refuse the file. A retired function is not checked. The daemon
still reads a file that fails one of the other checks, so an older file
keeps working.

### Export template B_06.01

Tumult writes your functions as template B_06.01 of the RoI: the table
file `b_06.01.csv` that an RoI tool puts in the report package for your
authority. The file has the DPM column codes `c0010` to `c0100` and the
EBA codes of data point model 4.0, one row per active function. Tumult
does not make the whole package: the other tables hold contracts and
providers, which Tumult does not keep.

Get the file in one of three ways:

- In Krönika, open the DORA view of **Scores** and press
  **Download B_06.01** under reporting readiness.
- From the API: `GET /api/roi/b_06.01.csv?lei=<LEI>`. Leave out `lei`
  for every legal entity.
- From the CLI: `tumult roi export org.yaml --out b_06.01.csv`.

`tumult dora export roi` and `GET /api/dora/export/roi` give the same
file. The other DORA exports, the catalogue, the OSCAL files and the
OSCAL results, are in
[Exports for auditors and authorities](dora-exports.md).

| Column | From | Rule |
|---|---|---|
| `c0010` | `roi_code` | Needed |
| `c0020` | `licensed_activities` | One activity per function |
| `c0050`, `c0070` | `tier`, `last_assessed` | With no date, the function was never assessed: `eba_BT:x21` and `9999-12-31` |
| `c0080`, `c0090` | `rto_s`, `rpo_s` | Hours, rounded up: 7200 s is `2`, 5400 s is `2`, under an hour is `1`, none is `0` |
| `c0100` | `impact` | None gives `eba_ZZ:x799`, not assessed |

The export reads the org file as it is now. When the authority would
reject the file, the export lists every fault, such as a function with no
`roi_code` or no licensed activity, and writes nothing. A rounded time and
a function never assessed are warnings.

In Krönika, the **RoI code** column of the functions under reporting
readiness shows the `roi_code` of each function: the code the export
writes in `c0010`. A dash means the function has none.

### Import the register of information

Tumult can keep the RoI you file with your authority, and compare it with
the peers your services call (see
[Reconcile the register](#reconcile-the-register-with-what-tumult-sees)).
Give Tumult what you have:

- The report package, the zip that your RoI tool makes.
- The folder that the zip unpacks to.
- One table file, such as `b_06.01.csv`. Name its legal entity with `lei`.

Import it in one of two ways:

- From the CLI: `tumult roi import <ZIP, FOLDER OR FILE>`. Add
  `--lei <LEI>` for a table file.
- From the API: `POST /api/roi/imports?name=<file name>&lei=<LEI>` with the
  file as the body. This needs the Operator role.

Tumult keeps four templates. It reads each column by its DPM code in the
header, so the order of the columns does not matter.

| Template | What | Not kept |
|---|---|---|
| B_06.01 | Functions | |
| B_05.01 | ICT third-party service providers | Currency and annual cost (`c0090`, `c0100`) |
| B_02.02 | The services that support each function | Notice periods and governing law (`c0100` to `c0120`) |
| B_07.01 | The assessment of each service | |

The other templates of the package are passed over. The legal entity must
be in `legal_entities` of your org file. An entity you add with
`POST /api/org` takes an import at once. The same file for the same legal
entity again is a duplicate: Tumult keeps no row twice and names the first
import. It counts the file as sent again (see
[The register in force](#the-register-in-force)).

Tumult keeps no personal data:

- A provider that is not a legal person keeps no name.
- A passport number, a national identity number, a code of an unknown
  type, and each code of a provider that is an individual are kept as a
  SHA-256 hash. The tables still join on the hash.
- An email address in a text is removed.

Each row says when data was removed from it. Tumult is not the validator
of your register. An unknown EBA code is kept as it is, with a warning. A
date or an hour that does not read is left empty, with a warning. Tumult
refuses a file it cannot read safely, and keeps nothing of it:

- More than 64 MiB, more than 64 files in the zip, or more than 512 MiB
  unpacked.
- A path outside the package, or a symbolic link.
- A file that is not part of a DORA package.
- A column that the template does not have, a column given twice, or a
  missing key column.
- A file that is not UTF-8.

`GET /api/roi/imports?lei=` lists each time a file was sent, with its
import id, its dates and the rows of each template. A file sent again is
listed again under the id of its first import.

### The register in force

You can import more than one register for a legal entity: a new package
each year, a fixed package, or one table file. Tumult reads one of them,
the register in force. Of the imports of the entity, it takes:

1. The ones that hold B_05.01, the providers. A table file of B_06.01
   alone does not hide the providers of your package.
2. Of those, the one of the latest reference date (`refPeriod`). A table
   file has no reference date, so a package comes first.
3. Of those, the one you sent last. Send a package again to put it back
   in force.

The reconciliation and the row `dora.art28.3` read the same register in
force. The answer of an import names it in `in_force`, and
`tumult roi import` prints it.

To take a wrong import away, remove it. Tumult removes each of its rows
and takes the register in force again from the imports that are left:

- From the CLI: `tumult roi remove <IMPORT ID>`.
- From the API: `DELETE /api/roi/imports/<IMPORT ID>`. This needs the
  Operator role.

### Reconcile the register with what Tumult sees

Tumult sets the register you imported against the external peers your
functions call: the databases, brokers and vendor APIs on the
[Star Map](star-map.md). An ext node is not a provider. So you say which
peers belong to which provider, in two sections of the org file:

```yaml
providers:
  - code: 549300CLOUDPROVIDR38   # the provider code in B_05.01 (c0010)
    peers: [card-gateway, "*.stripe.com"]
own_peers: [payments-db]         # peers that are your own
```

A pattern names a peer as the Star Map does, with or without `ext:`. A `*`
matches any run of characters. Tumult never matches a peer to a provider
by a name or a domain alone. A provider with no code or no peer, a code
listed twice and an empty pattern are refused.

```mermaid
flowchart LR
  accTitle: How Tumult reconciles the register of information
  accDescr: The providers of the imported register, the binding in the org file and the peers that telemetry shows meet in one check. Each peer that a function reaches is covered by a provider, is your own, or is not in the register. A peer not in the register is a risk.
  roi["Imported register: providers of B_05.01"]
  org["org.yaml: providers and own_peers"]
  spans["Telemetry: peers the functions reach"]
  check{"Each peer"}
  provider["provider"]
  own["own"]
  risk["not_in_register: risk peer_not_in_register"]
  roi --> check
  org --> check
  spans --> check
  check --> provider
  check --> own
  check --> risk
```

Tumult reads the [register in force](#the-register-in-force) of each
legal entity. It takes each peer
that an active function of the entity reaches in at most four calls, as
the `dora` block of an ext node counts them, but for every tier. Each peer
gets one cover:

| Cover | When |
|---|---|
| `provider` | You bound the peer to a provider, and B_05.01 of the register lists that provider |
| `own` | A pattern of `own_peers` names the peer |
| `not_in_register` | Nothing covers the peer |

A peer that is `not_in_register` is the risk `peer_not_in_register`, in
`GET /api/risks` and on its ext node of the Star Map. It is high when a
critical or important function reaches the peer, and medium otherwise.
When you bound the peer to a provider that B_05.01 does not list, the
finding says so, so you know which side to fix. Fix the register or the
org file, or suppress the finding with a reason. The finding goes when the
daemon next reads an org file that covers the peer.

See the reconciliation in one of two ways:

- From the CLI: `tumult roi reconcile`. Add `--lei <LEI>` for one legal
  entity, or `--json` for the answer of the daemon.
- From the API: `GET /api/roi/reconciliation?lei=<LEI>`. This needs the
  Viewer role and no environment scopes.

The row `dora.art28.3` reads the reconciliation of the register in force.
It is known from the first import, and stays fresh for a year after the
register in force was last sent. Open findings do not lower the row: they
show as risks.

## Coverage

For each function and requirement row, Tumult takes the best evidence:

```text
value = freshness × outcome × strength
```

| Factor | Values |
|---|---|
| Freshness | 1 inside the row's window, then it halves every quarter of the window |
| Outcome | passed 1, partial 0.75, failed 0.5. An aborted or interrupted run is no evidence |
| Strength | direct 1, supporting 0.75, indirect 0.25, manual test record 0.75 |

The recovery rows, Art. 12(6) and 12(7), judge each DR run and each
verified manual record against its own RTO and RPO first, and those of its
function second. A run that did not recover failed its recovery. A run that
measured no recovery (no outage seen, a failed method, a watch cut short)
is no evidence for these rows.

Coverage of an article is the mean of these values, weighted by the row
and by the tier of the function (critical 3, important 2, other 1.5).
Every number comes with its unknown share, the hatched part of a cell:
rows Tumult cannot see because no source is connected. For example,
`dora.art28.3` reads the register of information, so it is unknown until
you import one.

Some rows count critical or important functions only. `dora.art28.8`
(exit plan tested) is one: as Art. 28(8) asks, a function of the tier
`other` does not count against it.

`dora.art25.1` asks for more than one kind of test. It counts the four
disciplines: chaos, performance, robustness and security. A DR run or a
manual DR exercise counts as robustness, as in the test coverage pillar
of the maturity and on the Resilience page. So a robustness run and a DR
run of one function are one discipline, and the row needs one more.

Each cell also has an evidence status:

| Status | Rule |
|---|---|
| None | Nothing declared, and no value of 0.75 or more |
| Designed | A plan, schedule or target is declared, but no value is 0.75 or more. A declaration never gives more |
| Existing | Value of 0.75 or more today |
| Operating | Value of 0.75 or more today and on each of the last 180 stored days |

A status of None reads **insufficient** when a run or a record is held:
the evidence is there, but its value is below 0.75, for example a failed
run. A row takes the weakest of its functions, so it also reads
insufficient when one function has evidence and another has none. With
nothing held it reads none. The API keeps the value `none` in `status`
(`actual` in the expectation table), and gives the words in
`status_text` (`actual_text`). The page and the evidence pack show the
words.

The column **Evidence** of the expectation table (`evidence`) names the
best record of the weakest function that holds one, and opens the
evidence drawer of the row. A function with no record is skipped, so a row
that reads insufficient always has a record to open. A row with no record
at all has no link.

The daemon stores each day's status (`KRONIKA_SCORE_SNAPSHOT_INTERVAL`,
default `24h`). Only stored days count, and a missed day starts the
streak again.

## Requirement ids

Each row of the score has one id, the registry id. It is written from
the cite of the row, with one dot for each part of the cite:

| Cite | Registry id |
|---|---|
| Art. 24(6) | `dora.art24.6` |
| Art. 11(6)(a) | `dora.art11.6.a` |
| Art. 12(3), second subparagraph | `dora.art12.3.sub2` |
| Art. 11(6)(a), substantive changes | `dora.art11.6.a.change` |
| Art. 25 of the RTS 2024/1774 | `rts1774.art25` |
| Art. 17(2) of the RTS 2024/1774 | `rts1774.art17.2` |

An article the registry has rows of is `dora.art24`. No two rows have
the same cite. `GET /api/dora` lists every row with its `id` and `cite`.

Five rows had another id before Tumult 3.0.9. The old id still names the
same row, and a stored record, journal, game day or org file keeps the
text it has:

| Old id | Registry id |
|---|---|
| `dora.art10.1.spof` | `dora.art10.1` |
| `dora.art11.6a` | `dora.art11.6.a` |
| `dora.art11.6b` | `dora.art11.6.b` |
| `dora.art11.6.switchover`, `dora.art11.6` | `dora.art11.6.sub2` |
| `dora.art12.3.ccp` | `dora.art12.3.sub2` |

Use this id where you name a requirement:

| Where | Field | Example |
|---|---|---|
| A manual record | `framework_refs` | `["dora.art12.1", "ISO 27001 A.5.30"]` |
| A run | `regulatory.requirements[].id` | `dora.art12.1` |
| A game day | `experiments[].compliance_maps` | `dora.art11.6.a` |
| An org file | `functions[].declared` | `dora.art28.8` |

```mermaid
flowchart LR
  accTitle: One id for one requirement
  accDescr: The registry id and the older forms of the same requirement read as one registry id. The score, the Star Map and the run report all show that id. A DORA id the registry does not know is refused with the nearest one.
  new["dora.art12.1"] --> id["registry id<br/>dora.art12.1"]
  old["DORA Art. 12(1)<br/>Art. 12(1) under DORA"] --> id
  id --> score["DORA score<br/>row dora.art12.1"]
  id --> star["Star Map<br/>DORA Art. 12"]
  id --> report["run report<br/>Art. 12(1) (dora.art12.1)"]
  typo["dora.art12.9"] -->|refused| near["did you mean dora.art12?"]
```

- A DORA id the registry does not know is refused when you write it:
  422 from the manual API, an error from `tumult validate` and
  `tumult run`, from `tumult gameday run` and `POST /api/gamedays/validate`
  (game day ids), and from `tumult org check` and `POST /api/org`
  (declared ids). Every other way to run an experiment refuses it too,
  before the first step: the MCP tools, and the run queue of the daemon
  for runs, schedules and GameDays. A daemon run fails with the error. The
  daemon still reads a stored org file that holds one.
- The error names the id the reference is read as, never another row:
  `dora.art24-6` gives `dora.art24.6`, and a paragraph with no row, such
  as `dora.art24.2`, gives its article `dora.art24`.
- The older forms are still read: `DORA Art. 24(6)`, `DORA-Art24`,
  `RTS 2024/1774 Art. 25`, and a bare `Art. 24(6)` in a run whose
  `frameworks` lists DORA. The score, the Star Map and the run report read
  each one as its registry id, so they show the same requirement. A record
  stored with an older form now counts for its row.
- An id of another framework, such as `ISO 27001 A.5.30`, is kept as
  written. The registry holds DORA only.

## Links to the law

Two DORA exports link each row to the article and the paragraph of the
law it reads: the catalogue and the OSCAL catalog. See
[Exports for auditors and authorities](dora-exports.md). The DORA view in
Krönika and `GET /api/dora` link the whole act. Tumult builds the links
from the registry id and calls no web site to do it:

| Registry id | Article | Paragraph |
|---|---|---|
| `dora.art24.6` | [ELI of Art. 24](https://eur-lex.europa.eu/eli/reg/2022/2554/art_24/oj) | [Art. 24(6) in the text](https://eur-lex.europa.eu/legal-content/EN/TXT/HTML/?uri=CELEX:32022R2554#024.006) |
| `rts1774.art26` | [ELI of Art. 26](https://eur-lex.europa.eu/eli/reg_del/2024/1774/art_26/oj) | [Art. 26 in the text](https://eur-lex.europa.eu/legal-content/EN/TXT/HTML/?uri=CELEX:32024R1774#art_26) |

- The article link is the ELI of the article on EUR-Lex.
- The paragraph link opens the text of the act at the paragraph. A point,
  such as (a), and a subparagraph open their paragraph. A row with no
  paragraph opens its article. A row that reads one clause of a point,
  such as `dora.art11.6.a.change`, opens the paragraph of the point.
- The links point to the text as published in the Official Journal, not
  to a consolidated version or a corrigendum.
- An act that is not in the table below, or an article or paragraph that
  the act does not have, gets no link. The paragraphs of each article
  were read from the Official Journal text on 2026-12-07.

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

Art. 8 asks you to identify your functions and ICT assets, and how they
link. Under `full` the score has a row for each paragraph. Under
`simplified`, Art. 16(1) replaces Art. 8, so these rows are not
applicable.

| Row | Asks for | Counts |
|---|---|---|
| `dora.art8.1` | Functions and their ICT assets classified and documented, reviewed at least yearly | For each function of the register, a verified record that cites the row within the year |
| `dora.art8.2` | Sources of ICT risk, threats and weak points identified; risk scenarios reviewed yearly | A verified record that cites the row |
| `dora.art8.3` | Risk assessed on each major change | A verified record. Not asked of a microenterprise |
| `dora.art8.4` | Links and dependencies of the ICT assets mapped | The share of the function's services seen in telemetry. Unknown while no call between services is observed |
| `dora.art8.5` | Processes that depend on ICT third-party providers, and the links to the providers behind critical or important functions | A verified record, for critical or important functions |
| `dora.art8.6` | Inventories updated periodically and on each major change | A verified record |
| `dora.art8.7` | Legacy ICT systems risk-assessed yearly, and before and after each new connection | A verified record. Not asked of a microenterprise |

- `dora.art8.1` is a gap for each function that no record covers. A
  `last_assessed` date on a function is a declaration, so it never gives
  more than Designed.
- The other rows that count a record are attestations: each is unknown
  until a verified record cites it, such as
  `framework_refs: ["dora.art8.2"]`.

> **Art. 8(5) and the Star Map.** The
> [external peers](star-map.md#external-peers) of the Star Map, such as
> databases, brokers and vendor APIs, can help you find these links. A peer
> is a technical endpoint, not an ICT third-party provider, and it is not
> counted as evidence. A verified record that cites `dora.art8.5` is. The
> DORA view shows this note in the evidence drawer of the row.

## What counts as a restore test

Four rows ask that a backup, a restore or a switchover is tested. A run
counts for them only when it ran a step that backs up or restores data,
or promotes a standby. The kind of the run does not decide: a `dr` run
that only kills connections is no test of a restore.

| Row | Profile | Asks for |
|---|---|---|
| Art. 12(2) | full | Backup and restoration tested |
| Art. 11(6), second subparagraph | full | Switchover to redundant capacity tested yearly |
| Art. 16(1)(f) | simplified | Continuity through backup and restoration |
| RTS 2024/1774 Art. 40 | simplified | Backup and restore tested every year |

Under `simplified`, the test coverage pillar (T) of the maturity level
reads the RTS row.

```mermaid
flowchart LR
  accTitle: Which runs count as a restore test
  accDescr: A run counts only when it ran a backup or restore step. A run whose step failed is a failed test. A run whose step succeeded counts with the outcome of the run.
  run["A run"] --> step{"Ran a backup or<br/>restore step?"}
  step -->|no| none["No evidence for these rows"]
  step -->|"yes, it failed"| failed["A failed test"]
  step -->|"yes, it succeeded"| outcome["The outcome of the run"]
```

| Plugin | Steps that count |
|---|---|
| `tumult-db-postgres` | `backup`, `restore`, `promote-replica` |

- Tumult reads the steps from the trace of the run, in the method and in
  the rollbacks. For a run that sent no trace, it reads the actions of the
  method from the definition the run was stored with.
- A `process` step names no plugin function, so it does not count.
- A verified manual record counts as before: an exercise whose type
  `manual_kinds` maps to `dr` (`failover`, `drill`, `restore` and
  `backup` by default).

## What counts as a capacity test

Art. 9 of Delegated Regulation (EU) 2024/1774 asks for capacity and
performance management: know the capacity your ICT systems need, use
resources well, and watch availability, efficiency and capacity
shortages. A [load run](load-testing-guide.md) is direct evidence of it.

| Row | Profile | Functions | Window | Counts |
|---|---|---|---|---|
| `rts1774.art9` | full | Critical or important | 90 days | A run whose load ran its whole plan and judged an objective on latency, throughput or capacity |

A run counts for the row when all three hold:

1. Its target is bound to a critical or important function.
2. Its load ran its whole plan: it measured requests, it was not
   aborted, and no window of the plan is missing.
3. At least one objective of kind `latency`, `throughput` or `capacity`
   was judged: `met` or `breached`, not `inconclusive`.

```mermaid
flowchart LR
  accTitle: Which runs count as a capacity test
  accDescr: A run counts for RTS 2024/1774 Art. 9 only when it ran a load. The load must have run its whole plan, and an objective on latency, throughput or capacity must have been judged. A run with a breached objective is a failed test. Any other run is no evidence for the row.
  run["A run"] --> load{"Ran a load?"}
  load -->|no| none["No evidence for this row"]
  load -->|yes| plan{"Ran its<br/>whole plan?"}
  plan -->|no| none
  plan -->|yes| judged{"Latency, throughput or<br/>capacity objective judged?"}
  judged -->|no| none
  judged -->|yes| outcome["The outcome of the run"]
```

- Under `simplified` the row is not applicable: Title II of the RTS,
  where Art. 9 is, does not bind an Art. 16(1) entity.
- Art. 9 binds every ICT system. The score asks it of critical or
  important functions only, and the window of 90 days is a house choice.
- The kind of the run does not decide. A chaos run with a load counts,
  and a run of kind `load` is a performance run.
- A run with a breached objective is a failed test: it counts with the
  outcome of the run.
- An objective on a probe, in a run with no `load` block, is no evidence
  for this row.
- A test plan of kind `performance` (or `load`) declares the row, so it
  reads Designed until a run counts.
- Art. 9(2), the care for systems that are slow to buy or use many
  resources, is not seen from a run.

## SLO rows and pillar S

Two rows and pillar S of the maturity read the SLOs of the legal entity.
Write and save an SLO as in [SLIs and SLOs](slis-and-slos.md). The daemon
counts its events one UTC day at a time.

| Row | Profile | Counts a function when |
|---|---|---|
| `dora.art10.2` | full | An active SLO serves it, has a burn-rate alert, and counted events in its window |
| `dora.art17.3.a` | every | The same |

```mermaid
flowchart LR
  accTitle: How an SLO row reads a function
  accDescr: The row is unknown when no active SLO of the entity has a counted day. It is 0 when no active SLO serves the function, or none of them has a burn-rate alert. It reads no events when those SLOs counted no event in their window. Otherwise it is 1.
  feed{"An active SLO of the<br/>entity has a counted day?"} -->|no| unknown["Unknown"]
  feed -->|yes| serves{"An active SLO<br/>serves the function?"}
  serves -->|no| zero["0"]
  serves -->|yes| alert{"It has a<br/>burn-rate alert?"}
  alert -->|no| zero
  alert -->|yes| events{"It counted events<br/>in its window?"}
  events -->|no| none["No events"]
  events -->|yes| one["1"]
```

- The house reads the burn-rate alerts of an SLO as its alert thresholds
  (Art. 10(2)) and its early warning (Art. 17(3)(a)). Whether the SLO met
  its target does not change the row. Pillar S reads that.
- An SLO serves the function it names. With no function named, it
  serves the functions its service supports in the register.
- Only an active SLO counts. A draft is not approved yet, and a retired
  SLO is no longer in use. A past view reads each SLO in the version it
  had then.
- The window is that of the SLO, 1 to 90 days, not the 30 days of the
  row. A day with no event is kept as 0 of 0: it is a counted day with no
  event.
- The feed is connected while an active SLO of the entity has a counted
  day in its window. With none, the rows and S are unknown.
- To see which SLO counts, open the evidence drawer of the row. For each
  function it lists each SLO the row read, with what it gave: `alerting`,
  `no alert` or `no events`. Each SLO links its page. The feed line `slo`
  links the SLOs page.

**Pillar S** is the attainment of the active SLOs over their windows.
Each SLO weighs its criticality (blocking 3, major 2, minor 1) times the
tier of the function it serves (critical 3, important 2, other 1.5). An
SLO that serves several functions weighs as the most critical one.

| An SLO over its window | Credit |
|---|---|
| Met, with a quarter or more of the budget left | 1 |
| Met, with less than a quarter of the budget left | 0.75 |
| Missed | 0 |
| No valid event | Left out |

S is 100 times the weighted credit over the weights. With only SLOs that
counted no event, S reads no events and leaves the index. The numbers
are in the `score.slo` section of the org file.

Level 3 also needs 180 days of SLO history (`score.gates.l3_slo_history_days`).
A day of history is a day on which an active SLO counted a valid event,
in any of its active versions. When you activate an SLO, the daemon
counts the days of its window from the spans still in the lake, so its
history can start before that day.

## What a test cost an SLO

A run can name an SLO in its objectives, with `slo: <id>`. The run then
keeps two facts of that SLO: the band of its
[test advice](slis-and-slos.md#test-advice) when the run started, and the
share of its error budget the run burned. The testing rows of Art. 24 and
Art. 25 cite both facts with the run. So the evidence says why the test
ran then and what it cost. The whole path, from the error budget to these
rows, is on [From SLO to DORA evidence](../concepts/slo-to-dora-evidence.md).

| Cited with the run | Where it comes from |
|---|---|
| The SLO, by id and name | The active SLO the run named, in the version in force |
| Band at start | `room`, `care`, `protect` or `freeze`, kept when the run started |
| Budget burned | The share of the error budget of one window that the run burned |

- Only an active SLO is cited. A draft is not approved yet, and a retired
  SLO is no longer in use. A view of a past day cites the SLOs that were
  active on that day.
- A run that named no active SLO is cited as before.
- The citation is evidence, not a new rule. It does not change the value
  or the status of any row.
- The band reads `not kept` when the run could not read the budget at its
  start, and for a run kept before Tumult 3.1.1. The budget burned reads
  `no events` when the run read no event of the SLO.
- The budget burned has two decimals, as on the run page and the SLO
  page, so a small cost such as `0.02 %` does not read as `0 %`.

An example. A chaos run of `ledger` named the SLO `ledger-availability`.
When it started, 40 % of the error budget was left, so the advice was
`care`. The run burned 4 % of the budget. In the evidence drawer of
Art. 24(6), the run has this line:

```text
SLO Ledger answers · band at start care · budget burned 4.00 %
```

<!-- Screenshot to come: docs/images/3.0/screenshots/dora-slo-cost.png, the
evidence drawer of Art. 24(6) with a run that named an SLO. -->

`GET /api/dora/24` gives the same facts in the evidence row of the run:

```json
"slos": [
  {
    "slo_id": "ledger-availability",
    "name": "Ledger answers",
    "band_at_start": "care",
    "budget_burned": 0.04
  }
]
```

The OSCAL results cite the same facts, as
[Exports for auditors and authorities](dora-exports.md#the-oscal-results)
says. The testing year report has a section on each SLO, as
[The testing year](#the-testing-year) says.

## Re-test after a change

DORA Art. 11(6)(a) asks you to test the continuity and recovery plans
after any substantive change to the ICT systems behind a critical or
important function. Art. 17(2) of RTS 2024/1774 asks a central
counterparty or a central securities depository to test under stress
after a significant change. Neither text says what substantive means,
so the house rule below decides. For the steps of a team, from a deploy
to a release, read [Re-test after a change](retest-after-change.md).

| Row | Profile | Functions | Window | Counts |
|---|---|---|---|---|
| `dora.art11.6.a.change` | full | Critical or important | 365 days | A `dr` or `chaos` test after each substantive change |
| `rts1774.art17.2` | full, flag `ccp` or `csd` | Critical or important | 365 days | A `performance` or `chaos` test after each substantive change |

Tumult sees a change in two ways:

- **Observed**: a service of the function reports a new
  `service.version` in an environment. The version must keep speaking
  for 15 minutes, so a canary rolled back sooner asks nothing.
- **Recorded**: a person or a CI job records the change with
  `POST /api/changes` or `tumult change record`.

A change is substantive when one of these holds:

1. It is recorded with `substantive: true`.
2. Its semantic version has a new major or minor number: 1.4.2 to 1.5.0
   counts, 1.4.2 to 1.4.3 does not.
3. Its version is not a semantic version, such as a commit hash, and it
   differs. Build metadata after `+` never counts.
4. It is recorded with no version before it known.

A recorded change with no version before it given takes the version of
the change recorded before it, for the same service and environment.
With none recorded, it takes the version the telemetry saw there before
it.

A change recorded with `substantive: false` cancels every change of the
same service, environment and version. A change asks nothing when a
passing test of the row recorded the same version of the service before
the change: a rollback to a tested version, or a version tested in
staging before it reached prod.

```mermaid
flowchart LR
  accTitle: How a change asks for a re-test
  accDescr: A new version of a service of a critical or important function asks for a re-test when it is substantive and its version was not tested yet. The changes of one day and one environment ask for one re-test. A test of the row after the change, in the same environment or on the new version, answers it. Unanswered after 30 days, the re-test is overdue and holds the row at 0.
  change["New version of a service"] --> sub{"Substantive?"}
  sub -->|no| none["Asks nothing"]
  sub -->|yes| tested{"Version tested<br/>before?"}
  tested -->|yes| none
  tested -->|no| asked["Re-test asked"]
  asked --> test{"Test after the change,<br/>same environment or version?"}
  test -->|yes| done["The value of that test"]
  test -->|"no, after 30 days"| overdue["Overdue: the row is 0"]
```

- The changes of one environment within 24 hours of the first of them ask
  for one re-test, which names them all. A test that answers them ends
  that re-test early: a later change asks for a new one, and the answer
  keeps counting.
- A test answers the re-test when it started after the last change, and
  ran in the same environment or recorded the new version for that
  service. A run that saw more than one version records none.
- A re-test is asked for 30 days, and it does not count yet. The row
  keeps the value of the re-test before it, or reads no events. After 30
  days an unanswered re-test is overdue, and the row is 0 for that
  function. The weakest environment sets the value.
- With no `service.version` in the telemetry of the function and no
  recorded change, the row is unknown. So is every function while the
  lake still reads its version history back from the spans of an older
  lake.
- An observed change in spans with no environment never counts.
- A plan or a schedule does not declare the row: it runs on its own
  interval, not on a change. Name the row in `declared` of the function
  to make it Designed.
- Under `simplified` both rows are not applicable.

Change the house rule in the `score.retest` section of the org file:

| Key | Default | Meaning |
|---|---|---|
| `version_part` | `minor` | The least part of a semantic version that makes a change substantive: `major`, `minor`, `patch` or `any` |
| `settle_minutes` | 15 | Minutes a new version must keep speaking before its change counts, at most 1440 |
| `debounce_hours` | 24 | The changes of one environment within this many hours of the first ask for one re-test, until a test answers them, at most 720 |
| `grace_days` | 30 | Days to run the re-test before it is overdue, 1 to 3650 |

### The finding and the gate

A re-test that no test answered yet is open. Each row, function and
environment has at most one open re-test: the one asked first. Two
places show it before a release:

- **The risk list** (`GET /api/risks` and the Resilience page) shows it
  as the finding `retest_after_change`. It is high for a critical
  function and medium for an important one, one step more once it is
  overdue. The finding names the changed service, the changes, the
  function, the row and the day it is due, and it recommends the first
  test kind of the row. It stays one finding while more changes join the
  re-test. Accept it to snooze it: the row keeps its value, since an
  accepted finding is not a test.
- **The CI gate** (`GET /api/gate/{target}` and
  [`tumult gate`](cli-reference.md#tumult-gate)) names the functions
  behind the target, the evidence status of their DORA rows, and each
  open re-test with the id of its finding. An open re-test makes the
  verdict `warn` by default. `retest=fail` makes it `fail` and
  `retest=off` leaves it alone. An accepted finding holds nothing. The
  field `verdict` keeps its pipeline meaning, and the DORA rows never
  change it. The gate reads the tests of every environment you may see,
  so a test in staging answers a change of the version it recorded in
  prod. `env` narrows the open re-tests to that environment, and keeps
  those of a change that names no environment.

The functions behind a target are the one whose id is the target's name,
those of a service with that name or whose glob matches it, and those
its runs and changes bind to. A function whose versions nothing tells
has no open re-test: the gate lists it under `unknown`, with the reason,
and does not warn.

To ask before a deploy whether a new version would ask for a re-test,
pass it to the gate. The answer compares it with the version deployed
last in the environment, seen in the telemetry or recorded, by the house
rule above, and names the rows
that would ask. A version a passing test of the row already recorded
asks nothing.

```bash
tumult gate payments-api --env prod --service-version 1.6.0 --fail-on never
```

## Incident rows

Six rows read the incidents of the legal entity. Import them with
[`tumult incident import`](cli-reference.md#tumult-incident) or
`POST /api/incidents/import`, from a file of the format in
[Incident files](../schemas/incidents.md). A field below is named by its
number in the template of ITS (EU) 2025/302.

Each row reads one fact of each incident. Its value is the share of the
incidents of the function that show the fact, among those the row asks it
of.

| Row | Profile | Fact | Met when | Asked |
|---|---|---|---|---|
| `dora.art11.8` | full | `records` | A report holds a record of activities, or the temporary actions (3.34) | From the incident |
| `dora.art13.3` | full | `lessons` | A report holds the resolution (4.6), and a test is linked to the incident | From the incident |
| `dora.art18.1` | every | `classified` | The reports give the time of classification (2.3) and the criteria (2.5), or reclassify it as non-major | From the incident |
| `dora.art19.4.a` | every | `initial_notification` | The initial notification is submitted | 4 hours after classification, at most 24 hours after detection |
| `dora.art19.4.b` | every | `intermediate_report` | The intermediate report is submitted | 72 hours after the initial notification |
| `dora.art19.4.c` | every | `final_report` | The final report is submitted | One month after the last intermediate report |

- The deadlines are those of RTS 2025/301 Art. 5(1). A report is asked
  once it falls due, or once it is submitted. A report that is not
  submitted yet starts the next deadline from its own.
- A report counts once it is submitted, late or not. The cell says how
  late as text, such as `INC-7: intermediate report sent 21 h 30 min after
  its deadline (2026-03-05 12:30 UTC)` or `INC-7: final report not
  submitted, due 2026-04-20 10:00 UTC`. Lateness never lowers the value.
  The weekend relief of Art. 5(4) is not applied.
- A report is called late only by times its file gives. A report to
  Finansinspektionen gives only its day, and a CSSF file one time for all
  its sections. Such a report counts as sent by that time. When that is
  past its deadline, the cell says `time not given` instead of how late,
  such as `INC-7: initial notification sent by 2026-03-02 23:59 UTC, time
  not given (deadline 2026-03-02 13:00 UTC)`. So does a later report whose
  deadline counts from such a time.
- The three reports are asked of a major incident only. An incident
  reclassified as non-major still counts as classified.
- An incident counts for the functions it links. With no function link it
  counts for every function of the entity. A link to a service alone binds
  no function.
- An incident counts for 365 days from the time it occurred (3.2), else
  from the time it was detected (2.2).
- Only the reports submitted, and the links added, by the as-of time
  count. So a past year reads its incidents as they stood at its end.
- The feed is connected while the entity imported a file of incidents in
  the 365 days before. A file with no incident says there was none, and
  the rows read no events. With no import in that time the rows are
  unknown.

The cell shows ids, stages, dates and how late a report was, never the
text of an incident. Every role that reads the score can read the cell.

### Loop closure

Pillar L of the maturity reads the same incidents. An incident is closed
when every test linked to it has a passing run after the incident was
over. Over is the latest of the time it occurred, the time services
recovered (3.3), the time the root cause was addressed (4.7) and the time
it was resolved (4.8). A test link names an experiment by its title,
exactly as the `title` of the experiment file. A run of the experiment of
that title counts, and so does a verified manual record of a test
discipline with that name. A link that names no run or record yet is kept
with a warning. An incident with no linked test never closes.

An incident was tested before when a linked test ran before it occurred,
whether that run passed or failed.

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

L is 0.75 times the share of incidents and findings closed, plus 0.25
times the share of incidents tested before (`score.loop_closure_weight`
and `score.loop_previously_tested_weight`). With no incident it is the
share of findings closed.

## Read the incidents

Import the reports you sent to your authority, and link each incident to
the test of its failure mode:

```bash
tumult incident import reports.json --format tumult --link test=db-failover
```

Then open **Incidents** in Krönika. The feed line at the top says whether
the score reads the incidents, and when the last file came in. Each row is
one incident: its stage, when it occurred, its loop and how many of its
reports were late.

![Incidents: one incident with its loop, links, reports and dates](../images/3.0/screenshots/incident-detail.png)

Open an incident to see:

- **Loop:** `closed` when every linked test passed after the incident was
  over. `open` says why: no test is linked, or none passed since.
  `not scored` says why the score does not read it.
- **Links:** a function opens the DORA page, a service and a test their
  runs. An operator adds a link with the form under them, and removes one
  with its `×`. The command line does the same with `tumult incident link`
  and `tumult incident unlink`.
- **Reports:** each report as you sent it, and a sentence for each late
  one, as the incident rows give it. A report whose file gives no time of
  its own reads `by` its time, and says `time not given` when that is past
  its deadline.
- **Dates:** when it occurred, was detected, classified, recovered and
  resolved.

A viewer reads the ids, stages, dates and links. An operator also reads
the text of each report and the records of activities. The DORA page
links the incident feed to this page.

The Krönika demo imports one made-up incident, `DEMO-INC-1`. Its
intermediate report is late, and the seed runs its linked test after it,
so it shows as closed.

## Plan scenarios

Delegated Regulation (EU) 2024/1774 names the scenarios that continuity
plans must be tested against
([ELI](https://eur-lex.europa.eu/eli/reg_del/2024/1774/oj)). Tumult
tracks them for each critical or important function. It shows which
scenarios have a passing test, which failed, which are overdue and which
were never tested.

| Id | Scenario | RTS 2024/1774 |
|---|---|---|
| `cyber_attack` | A cyber attack | Art. 26(2)(a), Art. 39(1) |
| `switchover` | Switchover to the redundant capacity | Art. 25(2)(c), Art. 26(2)(a) |
| `backup_restore` | Restore from backups | Art. 25(2)(c), Art. 26(2)(a), Art. 39(2)(g), Art. 40(1) |
| `redundant_facility` | Switchover to redundant facilities | Art. 25(2)(c), Art. 26(2)(a) |
| `function_degraded` | A critical or important function degrades or fails | Art. 26(2)(b) |
| `third_party_failure` | An ICT third-party provider fails or goes insolvent | Art. 25(2)(b), Art. 26(2)(b), Art. 26(4) |
| `premises_loss` | Offices, business premises or data centres fail | Art. 26(2)(c) |
| `ict_asset_failure` | ICT assets or the communication network fail | Art. 26(2)(d) |
| `staff_unavailable` | Too few staff to keep operations going | Art. 26(2)(e) |
| `physical_event` | Climate events, natural disasters, pandemics, physical attacks | Art. 26(2)(f) |
| `insider_attack` | An insider attack | Art. 26(2)(g) |
| `political_instability` | Political or social instability | Art. 26(2)(h), Art. 25(2)(b) |
| `power_outage` | A widespread power outage | Art. 26(2)(i) |

Name the scenarios a test covers:

| Where | Field | Example |
|---|---|---|
| A run | `regulatory.scenarios` | `scenarios[2]: premises_loss,power_outage` |
| A manual record | `scenarios` | `["premises_loss"]` |

- An id that is not in the table is refused, with the nearest id: 422
  from the manual API, an error from `tumult validate` and `tumult run`.
  The MCP tools and the run queue of the daemon refuse it too, before the
  first step.
- A run counts for `backup_restore` only when it ran a backup or restore
  step, as in [What counts as a restore test](#what-counts-as-a-restore-test).
  A record counts as written.

The DORA view has a table of the plan scenarios of each critical or
important function.

![Plan scenarios per function on the DORA view](../images/3.0/screenshots/scores-dora-scenarios.png)

Each scenario of a function has one state:

| State | Rule |
|---|---|
| passed | A test passed in the last 365 days |
| failed | Tested in the last 365 days, and no test passed |
| overdue | Every test is older than 365 days |
| missing | Never tested. A gap, not a pass |

```mermaid
flowchart LR
  accTitle: From a tagged test to the plan scenario rows
  accDescr: A run or a manual record names the scenarios it tested. Tumult gives each scenario of each critical or important function a state, passed, failed, overdue or missing. The rows of RTS Art. 26 and Art. 39 are the mean of the best test of each scenario they need.
  run["A run<br/>regulatory.scenarios"] --> state
  record["A manual record<br/>scenarios"] --> state
  state["Per function and scenario:<br/>passed, failed, overdue, missing"] --> art26["rts1774.art26<br/>full: 13 scenarios"]
  state --> art39["rts1774.art39<br/>simplified: 2 scenarios"]
```

Two rows of the score read the states:

| Row | Profile | Scenarios it needs |
|---|---|---|
| `rts1774.art26` | full | All 13. A microenterprise needs 10: Art. 25(2)(c) spares it `switchover`, `backup_restore` and `redundant_facility` |
| `rts1774.art39` | simplified | `cyber_attack` and `backup_restore` |

The value of a row for a function is the mean, over the scenarios it
needs, of the best test of each scenario. A scenario never tested counts
0. The rule "one test per scenario" is the house's reading of Arts. 25(2)
and 26(2). The view shows what was tested. It does not say that a plan
complies.

## Test types of article 25(1)

DORA Art. 25(1)
([ELI](https://eur-lex.europa.eu/eli/reg/2022/2554/oj)) lists twelve
types of test a testing programme can hold. The DORA view has a panel
that shows, for each type, how many runs and records of the legal entity
are evidence of it in the last 365 days, and where they come from.

| Id | Test type | Tumult evidence |
|---|---|---|
| `vulnerability_scans` | Vulnerability assessments and scans | `security` runs |
| `open_source_analysis` | Open source analyses | Left to other tools |
| `network_security` | Network security assessments | Left to other tools |
| `gap_analysis` | Gap analyses | Left to other tools |
| `physical_security` | Physical security reviews | Left to other tools |
| `questionnaires_scanning` | Questionnaires and scanning software solutions | Left to other tools |
| `source_code_review` | Source code reviews where feasible | Left to other tools |
| `scenario_based` | Scenario-based tests | `chaos` and `dr` runs; `failover`, `drill`, `restore`, `backup`, `gameday` and `tabletop` records |
| `compatibility` | Compatibility testing | Left to other tools |
| `performance` | Performance testing | `performance` (or `load`) and `robustness` runs |
| `end_to_end` | End-to-end testing | Left to other tools |
| `penetration` | Penetration testing | `pentest` and `tlpt` records |

- A run or a verified record counts once, for one type.
- A manual record counts only when `manual_kinds` counts its exercise
  type as a test. A `tabletop` is not on that list by default, so it
  counts for no type until you add it. An `other` record counts for no
  type.
- The source of a type is `runs`, `records`, `runs and records` or
  `none`.
- A type left to other tools has no Tumult evidence. Test it with
  another tool and keep the result there.

This panel is a view, not a score. The row `dora.art25.1` keeps its own
rule: it counts the four disciplines, as [Coverage](#coverage) says. The
R2 evidence pack has the same table under **Art. 25(1) test types**. The
mapping is in
[`test_types.rs`](https://github.com/mwigge/tumult/blob/main/tumult-compliance/src/dora/test_types.rs).

## Maturity

![The maturity level with its pillars and gates](../images/3.0/screenshots/scores-maturity.png)

Five pillars, each 0 to 100: C conformance of telemetry, T test coverage,
S service-level objectives, R recovery inside the target, L incidents and
findings closed by a passing run.

```text
index = 1 + 4 × weighted mean of the pillars / 100
level = the lower of floor(index) and the highest gate passed
```

A gate is a condition a level needs whatever the index: for example,
level 3 needs recovery (R) of 60 or more. The page lists failed gates.

The pillars roll up from workload to organisation, with two rules:

- **Unknown counts as the lowest level.** A declared service that sends
  no telemetry and has no test pulls its parent down.
- **The weakest critical child caps the level.** A parent is never higher
  than a critical child.

So "level 1, capped by svc:order-archive" means a critical function names
a service that sends nothing. Instrument it or test it, and the cap lifts.

Alert-rule and forecast records are not ingested yet, so a live lake
reaches level 3 at most. Imported incidents give L a value: see
[Loop closure](#loop-closure). Active SLOs give S a value: see
[SLO rows and pillar S](#slo-rows-and-pillar-s).

## The testing year

DORA Art. 13(5) asks for a yearly report to the management body. RTS
2024/1774 Art. 25 asks that the results of the plan tests reach it. Tumult
gives one calendar year in two ways.

**The year view.** Add `year` to `GET /api/dora` or `GET /api/maturity`,
for example `?year=2025`. The year runs from 1 January to 31 December, in
UTC. Only the runs and records of that year count. A past year is scored
as of its last moment, and the year that runs now as of now. Every other
rule of the score stays the same. The answer names the year:

```json
"year": {"year": 2025, "from": "2025-01-01", "to": "2025-12-31", "time_zone": "UTC"}
```

A year with no tests answers with empty rows. A year that has not
started, a year before 1970 or a value that is not four digits is an
error 400.

**The report.** The testing year report (R6) is a ready annex for the
yearly report. It covers one critical or important function in one year:

- the tests of the year by kind, and each test with its id;
- each active SLO that serves the function: its attainment, the error
  budget left and the test advice as of the end of the year, or as of now
  while the year runs, and the tests of the year that named it, each with
  its band at start and the budget it burned;
- the registry rows of the function with no run or record of the year;
- the findings, each test that did not pass, with the re-tests after it
  and the day a later passing test closed it.

It gives numbers and ids only, no verdict. Make it with the API or with
`tumultd report`, as the
[reports reference](../reference/kronika-pages.md#testing-year-report-r6)
shows.

## What each stored day keeps

An auditor can ask which RTO, tier or weight gave a past day its status.
So the lake keeps the inputs of the score as a history:

| What | Where | When a row is added |
|---|---|---|
| Each version of the function register, as JSON, with its number and time | `ict_register_history` | A sync that changes the register. A sync that changes nothing adds none |
| Each set of house parameters, as JSON, under the SHA-256 of that JSON | `house_params_history` | The first stored day that is scored with the set |
| The register version, the parameters hash and the requirement registry version of the day | `requirement_status_daily`, `maturity_daily` | Each stored day |

A day stored before Tumult 3.0.7 has none of these and shows `not
recorded`.

The maturity history (`GET /api/maturity`) gives each day its
`register_version`, `params_hash` and `registry_version`, and the page
shows the register version. The evidence pack lists them for the stored
days.

A version or a set stays as long as a stored day names it. Stored days
are kept 800 days, so the history is kept as long. The newest register
version and the newest set always stay. The backup and the lake export
hold both tables.

## The API

| Request | Returns |
|---|---|
| `GET /api/dora?lei=&profile=&by=entity\|org&env=&year=` | Coverage per article and function, the expectation table, the plan scenarios per function (`scenarios`), the Art. 25(1) test types for the legal entity and per function (`test_types`) and register readiness. `year` scores one calendar year |
| `GET /api/dora/{article}?entity=&lei=&profile=&env=` | One article with every evidence row. `{article}` is the number (`24`), the registry id (`dora.art24`, or a row id such as `dora.art24.6`), an older form (`DORA-Art24`, `Art. 24`), or `rts1774` |
| `GET /api/maturity?lei=&profile=&by=node\|entity\|org&env=&year=` | Level, index, pillars, gates, the cap and four quarters of history, each with the inputs of its day. `year` scores one calendar year |
| `GET /api/roi/b_06.01.csv?lei=` | The functions as template B_06.01, see [Export template B_06.01](#export-template-b_0601). A refusal is a 409 with the list of `faults` to fix |
| `POST /api/roi/imports?name=&lei=` | Imports the register of information in the body, see [Import the register of information](#import-the-register-of-information). Answers `outcome` (`created` or `duplicate`), the rows of each template, the rows with personal data removed, the warnings and the register in force (`in_force`). A refused file is a 400 with the reason |
| `GET /api/roi/imports?lei=` | Each time a file was sent, oldest first: import ids, the reference date, the module, the time it was sent and the rows of each template |
| `DELETE /api/roi/imports/{id}` | Removes an import with each of its rows, see [The register in force](#the-register-in-force). Answers the register in force after it (`in_force`). An unknown id is a 404 |
| `GET /api/roi/reconciliation?lei=` | The register in force of each legal entity set against the peers its functions reach, with the cover of each peer, see [Reconcile the register](#reconcile-the-register-with-what-tumult-sees) |
| `GET /api/dora/export/{catalog,oscal,results,roi}` | Each DORA export as a file to save, see [Exports for auditors and authorities](dora-exports.md) |

All need the Viewer role, except `POST /api/roi/imports` and
`DELETE /api/roi/imports/{id}`, which need the Operator role. A user with
environment scopes sees only the functions in those scopes, and cannot
download B_06.01, import, list or remove the register, or read its
reconciliation: the register belongs to every environment.

## Change the house numbers

Every weight, window and gate is a house choice, not regulation. The
defaults are in
[`params.rs`](https://github.com/mwigge/tumult/blob/main/tumult-compliance/src/dora/params.rs).
Change any of them in the `score:` section of the org file:

```yaml
score:
  operating_days: 180
  targets: {simplified: 3}
  gates: {l3_recovery: 60}
```

Every answer lists your changes in `params.overridden`, and the page
shows them. A value out of range refuses the file.

## Next

- [Star Map](star-map.md): the same organisation as a graph.
- [Regulatory mapping](../regulatory-mapping.md): which tests count for which article.
- [From SLO to DORA evidence](../concepts/slo-to-dora-evidence.md): how a
  test that names an SLO reaches the rows of Art. 24 and 25.
- [Data portability](data-portability.md): take a backup before you upgrade.

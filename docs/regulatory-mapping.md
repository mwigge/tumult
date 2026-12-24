---
title: Regulatory mapping
parent: Reference
nav_order: 4
summary: "Which controls of DORA, NIS2, PCI-DSS, Basel, ISO 22301, ISO 27001 and SOC 2 a run gives evidence for, and where Tumult keeps it"
---

# Regulatory mapping

Which controls of seven frameworks a Tumult run gives evidence for, how
strong that evidence is, and where Tumult keeps it for an auditor.

> **Evidence, not compliance.** A run gives evidence toward a control.
> Passing runs do not prove compliance and are no legal attestation. An
> auditor decides compliance against the official text.

## How the evidence flows

![You write a regulatory block in the definition. A run copies it into its journal, and the lake keeps its plan scenarios. tumult compliance counts the journals into signals and lists the controls of the citation registry. The DORA score and the evidence pack read the runs against the DORA requirement registry.](images/3.0/diagrams/model-regulatory-evidence.svg)

| Thing | What it holds | Where it lives |
|---|---|---|
| Regulatory block | The frameworks, requirements, tester and plan scenarios of one test | The `regulatory` block of a definition, copied into its journal |
| Citation registry | 18 controls of 7 frameworks, each with its strength and a dated source | Built into Tumult: `tumult-core/src/compliance/citations.rs` |
| DORA requirement registry | The `dora.*` and `rts1774.*` ids the DORA score rates | Built into Tumult; see [Requirement ids](guides/dora-rows.md#requirement-ids) |
| Journal | The run and its evidence fields | The `.toon` file you keep |
| Lake `experiments` | One row a run, with `dora_scenarios` | The lake of the daemon |
| `tumult compliance` | Numbers per framework, no verdict | The terminal, or the MCP tool `tumult_compliance` |

## Frameworks

| Framework | `--framework` | Name in the block | Controls | Applies to | Source |
|---|---|---|---|---|---|
| DORA, Digital Operational Resilience Act (EU 2022/2554) | `dora` | `DORA` | 6 | EU financial entities | [EUR-Lex](https://eur-lex.europa.eu/eli/reg/2022/2554/oj) |
| NIS2 (EU 2022/2555) | `nis2` | `NIS2` | 3 | EU essential and important entities | [EUR-Lex](https://eur-lex.europa.eu/eli/dir/2022/2555/oj) |
| PCI-DSS 4.0 | `pci-dss` | `PCI-DSS` | 1 | Anyone who handles card data | [PCI SSC](https://www.pcisecuritystandards.org/document_library/) |
| Basel Committee (BCBS) principles | `basel-iii` | `Basel-III` | 2 | Banks | [BIS](https://www.bis.org/bcbs/publ/d516.htm) |
| ISO 22301:2019 | `iso-22301` | `ISO-22301` | 1 | Voluntary, often in contracts | [ISO](https://www.iso.org/standard/75106.html) |
| ISO 27001:2022 | `iso-27001` | `ISO-27001` | 2 | Voluntary, often in contracts | [ISO](https://www.iso.org/standard/27001) |
| SOC 2 (Trust Services Criteria 2017) | `soc2` | `SOC2` | 3 | Voluntary, often in contracts | [AICPA](https://www.aicpa-cima.com/topic/audit-assurance/audit-and-assurance-greater-than-soc-2) |

DORA on this page is the EU act. The DevOps "four keys" that share the
name are in the [metadata standard](metadata-standard/optional-groups.md#scores).

## One control of the registry

Each control is a citation with these fields. The example is DORA
Art. 12.

| Field | Meaning | Example |
|---|---|---|
| `framework` | The framework | DORA |
| `control_id` | The article, clause or requirement | `Art. 12` |
| `title` | The official title | Backup, restoration and recovery |
| `summary` | What the control asks, in short | Have backup and restoration procedures, test them periodically, and check data integrity when recovering |
| `evidence_type` | The kind of evidence a run gives | `recovery validation` |
| `strength` | How strong it is: `direct`, `supporting` or `indirect` | `supporting` |
| `evidence_note` | How a run gives evidence | Only runs that restore something count |
| `source_url` | The official text | <https://eur-lex.europa.eu/eli/reg/2022/2554/oj> |
| `last_verified` | When the citation was last checked against the source | `2026-11-13` |

The registry has a version, `2026.11`. A citation older than 18 months
fails a test of Tumult, so it gets checked again. List every control
with its source and date:

```bash
tumult compliance --framework dora --sources
```

## The controls

`tumult compliance` lists these controls. The last column names the field
of the journal or the table of the lake that holds the evidence.

### DORA

| Control | Strength | What a run shows | Where Tumult keeps it |
|---|---|---|---|
| Art. 24, testing programme | supporting | Definitions with hypothesis, method and rollbacks, and the runs of each. For a daemon run, who started it and who approved it | definition files; journals; lake `experiments`; daemon `run_audit` (`actor`) and `approval_decisions` (`approver`) |
| Art. 24(6), yearly tests | supporting | When each test ran and how often. Whether every critical system was tested is up to your own inventory | journal `started_at_ns`; lake `experiments.started_at_ns` |
| Art. 25, testing of ICT tools and systems | direct | Scenario tests, and performance under fault and load | journal `method_results`, `during_result`, `load_result` |
| Art. 26, threat-led penetration testing | indirect | Not covered: a run is a resilience test, not a TLPT. It can help design TLPT scenarios | |
| Art. 11, response and recovery | direct | Recovery measured against a declared recovery time objective, and the rollbacks that ran | journal `post_result`, `objectives` (`rto_target_s`, `rto_measured_s`), `rollback_results` |
| Art. 12, backup and restoration | supporting | Only a run that restores something: the restore, and an integrity probe you declare, read after the fault | journal `post_result.probes` (`returned_to_baseline`) |

The DORA score reads two more rows from runs. They are rows of its
requirement registry, not of the citation registry, so
`tumult compliance` does not list them:

| Requirement id | What a run shows | Where Tumult keeps it |
|---|---|---|
| `rts1774.art9`, capacity and performance management | Only a load that ran its whole plan, with an objective on latency, throughput or capacity judged | journal `load_result`, `objectives`; lake `load_results`, `nfr_verdicts` |
| `dora.art11.6.a.change` and `rts1774.art17.2`, a test after a change | A test that ran after a new version of a service, in its environment or on that version | journal `target_version`; lake `experiments.target_version`, `service_version_sightings`, `service_changes` |

How the score reads Art. 25(1), Art. 9 of RTS 2024/1774 and a change is
in the [DORA score](guides/dora-rows.md#coverage), under
[What counts as a capacity test](guides/dora-rows.md#what-counts-as-a-capacity-test)
and [Re-test after a change](guides/dora-retest-rows.md#re-test-after-a-change).

### NIS2

| Control | Strength | What a run shows | Where Tumult keeps it |
|---|---|---|---|
| Art. 21(2)(c), business continuity | direct | Recovery measured after a fault, and data integrity checked | journal `post_result` |
| Art. 21(2)(b), incident handling | supporting | A controlled fault exercises incident handling. The reporting duties of Art. 23 are not covered | journals |
| Art. 21(2)(f), effectiveness of measures | supporting | The steady state before, during and after the fault, compared | journal `steady_state_before`, `during_result`, `steady_state_after` |

### PCI-DSS

| Control | Strength | What a run shows | Where Tumult keeps it |
|---|---|---|---|
| Req. 12.10.2, incident response plan tested every 12 months | supporting | A dated run that triggers the incident response procedure | journal `started_at_ns` |

Not covered: penetration testing (Req. 11.4) and segmentation testing
(Req. 11.4.5). A fault such as a network partition is not a security test.

### BCBS

| Control | Strength | What a run shows | Where Tumult keeps it |
|---|---|---|---|
| `OpRes Principle 4`, Principles for Operational Resilience | direct | Severe but plausible disruptions, with recovery measured | journal `during_result`, `post_result` |
| `BCBS 239 Principle 6`, risk data aggregation | indirect | Reporting systems that stay up under a fault. BCBS 239 is about risk data, so this is weak evidence | journal `during_result` of probes on the reporting system |

### ISO 22301

| Control | Strength | What a run shows | Where Tumult keeps it |
|---|---|---|---|
| Clause 8.5, exercise programme | direct | Scenario exercises with a report after each, and trends over time | journals; `tumult report` output; lake `experiments` (`tumult trend`) |

### ISO 27001

| Control | Strength | What a run shows | Where Tumult keeps it |
|---|---|---|---|
| A.5.30, ICT readiness for business continuity | direct | ICT continuity tested, with recovery measured | journal `post_result` |
| A.5.29, information security during disruption | supporting | How the system behaves during the fault | journal `during_result` |

### SOC 2

| Control | Strength | What a run shows | Where Tumult keeps it |
|---|---|---|---|
| CC7.5, recovery from incidents | direct | Recovery time against an objective | journal `post_result.mttr_s`, `objectives` |
| CC7.4, response to incidents | supporting | A controlled fault exercises the incident response programme | journal `method_results`, `rollback_results` |
| CC7.2, monitoring for anomalies | supporting | Spans and metrics of the target during the fault | the lake, on the Traces and Metrics pages |

## The evidence pack

The evidence pack (R2) of the daemon is a report for an auditor. It
covers four of the seven frameworks, with clause lists of its own:

| Framework | Name for R2 | What the pack holds |
|---|---|---|
| DORA | `dora` | A row for each paragraph of the requirement registry, with its evidence status and the runs and records behind it |
| NIS2 | `nis2` | Art. 21(2)(c) and Art. 21(2)(f), each `Unmapped` |
| ISO 27001 | `iso27001`, with no dash | A.5.29, A.5.30, A.8.13 and A.8.14, each `Unmapped` |
| SOC 2 | `soc2` | A1.2 and A1.3, each `Unmapped` |

`Unmapped` means that no reviewed mapping holds evidence for the clause:
the pack lists it so that an auditor can map it. The pack of SOC 2 lists
other criteria (A1.2, A1.3) than `tumult compliance` (CC7.x). PCI-DSS,
ISO 22301 and Basel have no pack. Every pack also lists the tests of its
period. See [Evidence pack (R2)](reference/kronika-reports.md#evidence-pack-r2).

<!-- Screenshot to come: docs/images/3.1.2/screenshots/report-evidence-pack-dora.png, the evidence pack (R2) of DORA in Krönika Reports, with the matrix rows of Art. 16 and of RTS 2024/1774 for Demo Firm and the runs and records behind them. -->

## Tag an experiment

Add a `regulatory` block to the definition. A run copies it into its
journal, and `tumult compliance` counts the journals that have one.

The failover lesson of the DR lab tags its run for two DORA rows and one
plan scenario (`dr-lab/tests/journals/failover.journal.toon`):

```toon
regulatory:
  frameworks[1]: DORA
  requirements[2]{id,description,evidence}:
    dora.art11.6.sub2,Switchover between primary and redundant capacity tested,"The journal of the run, with the RTO, the RPO and the server that takes the orders after it"
    dora.art12.6,Recovery time and recovery point objectives declared and met,"The journal of the run, with the RTO and the RPO against their targets"
  scenarios[1]: switchover
```

A block with a tester, in the list form:

```toon
regulatory:
  frameworks[2]: DORA, NIS2
  requirements[1]:
    - id: dora.art24.6
      description: Yearly test of the systems of a critical function
      evidence: Experiment definition and dated journals
  tester:
    name: Platform resilience team
    kind: internal
  scenarios[1]: premises_loss
```

| Field | Type | Required | What it means | Example |
|---|---|---|---|---|
| `frameworks` | list of text | yes | The frameworks the run counts for | `DORA, NIS2` |
| `requirements` | list | yes, may be empty | The controls the run gives evidence for | see below |
| `requirements[].id` | text | yes | A DORA registry id, or the id of another framework as written | `dora.art12.6` |
| `requirements[].description` | text | yes | What the control asks, in your words | Recovery time and recovery point objectives declared and met |
| `requirements[].evidence` | text | yes | What the run gives | The journal of the run, with the RTO and the RPO |
| `tester.name` | text | no | Who ran the test | Platform resilience team |
| `tester.kind` | `internal` or `external` | with `tester` | DORA Art. 24(4) | `internal` |
| `scenarios` | list of ids | no | The plan scenarios of RTS 2024/1774 the run tests | `switchover`, `backup_restore` |

The plan scenario ids are `cyber_attack`, `switchover`, `backup_restore`,
`redundant_facility`, `function_degraded`, `third_party_failure`,
`premises_loss`, `ict_asset_failure`, `staff_unavailable`,
`physical_event`, `insider_attack`, `political_instability` and
`power_outage`. See [Plan scenarios](guides/dora-plan-scenarios.md#plan-scenarios).

### What Tumult checks

| You write | Tumult does |
|---|---|
| A DORA id the registry knows, such as `dora.art25.1` | Keeps it |
| An older form: `DORA-Art24`, `DORA Art. 24(6)`, a bare `Art. 24(6)` when DORA is the only framework, or an [old row id](guides/dora-rows.md#requirement-ids) such as `dora.art11.6a` | Reads it as the same registry id. The HTML report shows the registry id next to the id as written |
| A DORA id the registry does not know | `tumult validate`, `tumult run`, the MCP tools and the run queue of the daemon refuse it before the first step, and name the nearest id |
| An id of another framework, such as `Art. 21(2)(c)` of NIS2 | Keeps it as written, unchecked |
| A plan scenario that is not one of the list | `tumult validate` refuses it and names the nearest |
| `compliance_maps` of a game day | Read the same way, under the frameworks of its `regulatory` block. `tumult gameday run` refuses an unknown DORA id before any experiment runs |

The lake keeps the plan scenarios of a run in `experiments.dora_scenarios`,
a JSON list such as `["switchover"]`. It does not keep the rest of the
`regulatory` block or the tags of a definition. Keep the journal files.

## What the summary counts

`tumult compliance` gives numbers, not a verdict. It never says compliant
or not compliant. Read the three journals of the DR lab tests:

```bash
tumult compliance dr-lab/tests/journals --framework dora
```

```text
=== DORA — Digital Operational Resilience Act (EU 2022/2554) ===

Tumult experiments produce technical EVIDENCE toward the controls below. [...]

Journals analyzed: 3
With regulatory tagging: 3

Experiment Results:
  completed: 3 run(s)

Evidence summary (NOT a compliance determination):
  Pass rate: 100.0% (3 passed, 0 failed, 0 with no evidence)
  Recovery within target: 100.0% of the runs that measured a recovery (3 of 3; 3 against their own RTO, 0 against 30s)

Source: https://eur-lex.europa.eu/eli/reg/2022/2554/oj
Mapped controls (evidence toward, not proof of, compliance):

  Art. 24 — General requirements for the performance of digital operational resilience testing
    Requires: Establish, maintain and review a sound, comprehensive ICT resilience testing programme, proportionate to risk and covering ICT systems supporting critical or important functions.
    Evidence [supporting / resilience testing]: Experiment definitions (hypothesis, method, rollbacks) and a run history of executed journals evidence a maintained, risk-based testing programme.
    Source: https://eur-lex.europa.eu/eli/reg/2022/2554/oj (last verified 2026-11-13)
  [...]

=== End Report ===
```

How the two numbers come out of the three journals:

| Journal | `status` | `post_result.mttr_s` | `objectives.rto_target_s` | Passed | Within target |
|---|---|---|---|---|---|
| `backup-restore` | completed | 3.76 | 30 | yes | yes, 3.76 ≤ 30 |
| `failover` | completed | 2.27 | 30 | yes | yes, 2.27 ≤ 30 |
| `switchover` | completed | 1.98 | 30 | yes | yes, 1.98 ≤ 30 |
| **Total** | | | | **3 of 3: 100.0 %** | **3 of 3: 100.0 %** |

| Line | What it counts |
|---|---|
| Journals analyzed | The `.toon` journals it could read. It skips one it cannot read, and says so |
| With regulatory tagging | The journals with a `regulatory` block |
| Experiment Results | The runs per status |
| Pass rate | Of the runs that passed or failed, the share that passed. `completed` passes; `deviated`, `failed` and `halted` fail; `aborted` and `interrupted` prove nothing. `none` when no run passed or failed |
| Recovery within target | Of the runs that measured a recovery, the share that came back within their own `rto_target_s`, or within 30 seconds when they declare none. A run that watched to the end and did not recover counts as measured and not within. `not measured` when no run measured one |

No threshold turns these numbers into a status. The command exits `0`
when it read at least one journal, whatever the numbers say. It exits
`1` when the folder holds no journal it can read, when the path does not
exist, or when the one journal file it names cannot be read.

The MCP tool `tumult_compliance` prints the same lines. Its structured
answer for the same folder:

```json
{
  "framework": "DORA",
  "journals_evaluated": 3,
  "passed": 3,
  "failed": 0,
  "no_evidence": 0,
  "pass_rate": 1.0,
  "recovered_within_target": 3,
  "recoveries_measured": 3,
  "recoveries_unmeasured": 0,
  "recovery_compliance": 1.0,
  "source_url": "https://eur-lex.europa.eu/eli/reg/2022/2554/oj",
  "disclaimer": "Tumult experiments produce technical EVIDENCE toward the controls below. [...]",
  "citations": [ "[...]" ]
}
```

It has no verdict. Before 3.0.9 the answer had a `verdict` field; a client
that read it gets no such field now. A folder with no journal it can read
is a tool error, with the words of the command.

A GameDay has one threshold. `tumult gameday run` exits `0` when the
GameDay score is 0.90 or more, and `1` below that. See
[tumult gameday](guides/cli-reference.md#tumult-gameday).

## Journals as audit evidence

Each field of a journal answers one question of an auditor. The values
are from `examples/recorded/postgres-failover.journal.toon`.

| Evidence | Journal field | Value in the example |
|---|---|---|
| What ran | `experiment_title`, `method_results` | `PostgreSQL failover — kill connections and verify recovery`; 2 steps, `pg-kill-idle` succeeded |
| When | `started_at_ns`, `ended_at_ns` | `1794852722817688068`, `1794852723041560568` (223 ms) |
| The steady state before and after | `steady_state_before`, `steady_state_after` | `met: true`, `met: true` |
| What happened under the fault | `during_result`, `probe_samples` | `pg-query`: 1 sample, mean 53, 0 breaches |
| How fast it recovered | `post_result`, `objectives` | `mttr_s: 0`; RTO verdict `met` against 30 s |
| Which rollbacks ran | `rollback_results`, `rollback_failures` | none, `0` |
| A guard that stopped the run | `halt` | none |
| Prediction against outcome | `estimate`, `analysis` | none in this run |
| The trace of each step | `trace_id`, `span_id` of each step result | empty: the run sent no telemetry |

`tumult report` turns a journal into HTML, PDF, JSON or JUnit. A run
without telemetry has an empty `trace_id`; with it, an auditor can go
from a report to the journal and on to the trace.

<!-- Screenshot to come: docs/images/3.1.2/screenshots/report-html-regulatory.png, the HTML report of a DR lab run from tumult report, with its section Regulatory mapping: the framework and each requirement with its registry id and its evidence. -->

Tumult deletes no evidence on its own: automatic retention must stay at
zero. Keep journals and the lake as long as your regulator or auditor
asks. Backup and export are in
[Data portability and recovery](guides/data-portability.md).

---
title: Plan scenarios
parent: Read the evidence
grand_parent: Guides
nav_order: 2.45
summary: "Tag a test with a scenario of RTS 2024/1774 and see which scenarios each function has tested"
---

# Plan scenarios

RTS 2024/1774 names the scenarios a continuity plan must be tested
against ([ELI](https://eur-lex.europa.eu/eli/reg_del/2024/1774/oj)). You
tag a test with the scenarios it covers. Tumult shows, for each critical
or important function, which scenarios passed, failed, are overdue or were
never tested.

![Plan scenarios: an experiment file or a manual record names its scenarios, Tumult gives each function and scenario a state, and two rows read the states](../images/3.0/diagrams/model-dora-scenarios.svg)

## Name the scenarios a test covers

The shipped example `examples/postgres-restore-rpo.toon` restores the
demo database and tags the scenario `backup_restore`:

```text
kind: dr
target:
  system: demo-postgres
regulatory:
  frameworks[1]: DORA
  requirements[1]:
    - id: rts1774.art39
  scenarios[1]: backup_restore
```

| Where | Field | Example |
|---|---|---|
| A run | `regulatory.scenarios` | `scenarios[2]: premises_loss,power_outage` |
| A manual record | `scenarios` | `["premises_loss"]` |

An id that is not in the list below is refused with the nearest id: 422
from the manual API, an error from `tumult validate` and `tumult run`, the
MCP tools and the run queue of the daemon. A run counts for
`backup_restore` only when it ran a backup or restore step, as in
[What counts as a restore test](dora-rows.md#what-counts-as-a-restore-test).
A record counts as written.

## The scenarios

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

## Plan scenarios

Each scenario of a function has one state:

| State | Rule |
|---|---|
| passed | A test passed in the last 365 days |
| failed | Tested in the last 365 days, and no test passed |
| overdue | Every test is older than 365 days |
| missing | Never tested. A gap, not a pass |

Two rows read the states:

| Row | Profile | Scenarios it needs |
|---|---|---|
| `rts1774.art26` | full | All 13. A microenterprise needs 10: Art. 25(2)(c) spares it `switchover`, `backup_restore` and `redundant_facility` |
| `rts1774.art39` | simplified | `cyber_attack` and `backup_restore` |

The value of a row for a function is the mean, over the scenarios it
needs, of the best test of each. A scenario never tested counts 0.

**In the demo.** Demo Firm is `simplified`, so `rts1774.art39` reads two
scenarios. `make demo-check` runs the restore example against
`demo-postgres`, which `cif-0001` binds:

| Function | `cyber_attack` | `backup_restore` | Value of `rts1774.art39` |
|---|---|---|---|
| `cif-0001` Order processing | missing, 0 | passed, 1 | (0 + 1) / 2 = **0.5** |
| `cif-0002` Messaging | missing, 0 | missing, 0 | **0** |
| `cif-0003` Batch settlement | missing, 0 | missing, 0 | **0** |

The rule "one test per scenario" is the house's reading of Arts. 25(2)
and 26(2). The view shows what was tested. It does not say that a plan
complies.

![Plan scenarios per function on the DORA view](../images/3.0/screenshots/scores-dora-scenarios.png)

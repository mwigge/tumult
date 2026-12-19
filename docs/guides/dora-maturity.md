---
title: Maturity and the testing year
parent: Read the evidence
grand_parent: Guides
nav_order: 2.48
summary: "The 1 to 5 level, its pillars and gates, the testing year, the stored history and the house numbers"
---

# Maturity and the testing year

The maturity is an internal level from 1 to 5 for a legal entity. Five
pillars give an index, and gates hold the level down until the evidence
is there. No authority defines this scale.

![Maturity: spans, the coverage matrix, SLOs, recovery verdicts and incidents give five pillars; the pillars give an index and the gates; the level is the lower of the two, stored once a day](../images/3.0/diagrams/model-dora-maturity.svg)

## Maturity

![The maturity level with its pillars and gates](../images/3.0/screenshots/scores-maturity.png)

| Pillar | Reads | 0 to 100 means |
|---|---|---|
| C, conformance | The telemetry of the services, by the conformance level each reaches | The tier-weighted share of services at each level |
| T, test coverage | The coverage matrix: the test disciplines of the critical and important functions (full), the yearly restore test (simplified) | How much of the test plan has evidence |
| S, SLOs | The active SLOs, see [SLO rows](dora-slo-rows.md#slo-rows-and-pillar-s) | Attainment, weighted |
| R, recovery | The latest measured recovery of each function | The share of functions whose recovery met its target |
| L, loop closure | Incidents and findings, see [Incident rows](dora-incidents.md#loop-closure) | Closed by a passing test, and tested before |

```text
index = 1 + 4 × weighted mean of the pillars / 100
level = the lower of floor(index) and the highest gate passed
```

| Pillar weight | C | T | S | R | L |
|---|---|---|---|---|---|
| `full` | 0.20 | 0.25 | 0.25 | 0.20 | 0.10 |
| `simplified` or microenterprise | 0.20 | 0.30 | 0.15 | 0.30 | 0.05 |

A pillar that is unknown counts as 0. A pillar that is left out (not
declared, no events) leaves the sum. The pillars roll up from workload to
organisation:

- **Unknown counts as the lowest level.** A declared service that sends no
  telemetry and has no test pulls its parent down.
- **The weakest critical child caps the level.** So "level 1, capped by
  svc:order-archive" means a critical function names a service that sends
  nothing. In the demo, `cif-0001` names `order-archive` on purpose.

### The gates

| Level | Needs, by default |
|---|---|
| 2 | A function register; 50 % of services at conformance 1; T of 25 or more |
| 3 | 80 % at conformance 1 and 50 % at conformance 2; T of 60; R of 60; the gating rows of each critical or important function Operating; an unknown share of 0.5 at most. Under `full` also S of 80 and 180 days of SLO history |
| 4 | 80 % at conformance 3; T 80, S 90, R 80, L 60; no gap on a core row; alert rules exported; a signed yearly report to the management body |
| 5 | 90 % at conformance 4; T 90, S 95, R 90, L 85; no gap at all; forecasts with provenance; a posture change over two quarters; a threat-led test when designated |

Alert rules and forecasts are not ingested yet, so a live lake reaches
level 3 at most. The page lists each failed gate in words.

### Two levels, worked out

These are the two worked examples the score code is tested against, as of
2026-11-13.

**Example A: a mid-size bank, `full`, eight functions.**

| Pillar | Value | Weight | Weight × value |
|---|---|---|---|
| C | 78.44 | 0.20 | 15.69 |
| T | 89.67 | 0.25 | 22.42 |
| S | 93.06 | 0.25 | 23.27 |
| R | 86.67 | 0.20 | 17.33 |
| L | 72.50 | 0.10 | 7.25 |
| **Sum** | | 1.00 | **85.95** |

```text
index = 1 + 4 × 85.95 / 100 = 4.44
level = lower of floor(4.44) = 4 and the highest gate passed, 4 = 4
```

The page reads "level 4 of target 3 (full)", and says the next level is
blocked by evidence-grade telemetry (conformance 4) on 40 % of services.

**Example B: a small investment firm, `simplified`, three functions.**

| Pillar | Value | Weight | Weight × value |
|---|---|---|---|
| C | 70 | 0.20 | 14.0 |
| T | 69 | 0.30 | 20.7 |
| S | left out: no SLO declared | | |
| R | 60 | 0.30 | 18.0 |
| L | 50 | 0.05 | 2.5 |
| **Sum** | | 0.85 | **55.2** |

```text
index = 1 + 4 × 55.2 / (100 × 0.85) = 3.60
level = lower of floor(3.60) = 3 and the highest gate passed, 2 = 2
```

The page reads "level 2 of target 3 (simplified)" and shows the index
greyed. The reason: "restore-test evidence for the critical function has
150 stored days in a row; 180 days of unbroken evidence is reached on
2026-12-13".

## The testing year

DORA Art. 13(5) asks for a yearly report to the management body. Tumult
gives one calendar year, 1 January to 31 December in UTC, in two ways.

**The year view.** Add `year` to `GET /api/dora` or `GET /api/maturity`:

```bash
curl -s -H "Authorization: Bearer $TOKEN" \
  "http://localhost:14318/api/dora?lei=529900T8BM49AURSDO55&year=2025" | jq .year
```

```json
{"year": 2025, "from": "2025-01-01", "to": "2025-12-31", "time_zone": "UTC"}
```

| `year` | Answer |
|---|---|
| A past year | Scored as of its last moment, with the runs and records of that year only |
| The year that runs now | Scored as of now |
| A year with no tests | Empty rows |
| A year not started, before 1970, or not four digits | Error 400 |

**The report.** The testing year report (R6) covers one critical or
important function in one year:

| Section | Holds |
|---|---|
| Tests | The tests of the year by kind, each with its id |
| SLOs | Each active SLO of the function: attainment, budget left and test advice at the end of the year, and the tests that named it with their band at start and budget burned |
| Gaps | The registry rows of the function with no run or record that year |
| Findings | Each test that did not pass, the re-tests after it, and the day a passing test closed it |

It gives numbers and ids, no verdict. Make it with the API or
`tumultd report`, as the
[reports reference](../reference/kronika-reports.md#testing-year-report-r6)
shows.

<!-- Screenshot to come: docs/images/3.1.2/screenshots/maturity-history.png, the history of the maturity on the DORA view of Demo Firm: four quarters with level, index and register version. -->

## What each stored day keeps

An auditor can ask which RTO, tier or weight gave a past day its status.
So the lake keeps the inputs of the score:

| Table | Columns | A row is added |
|---|---|---|
| `requirement_status_daily` | `as_of`, `function_id`, `requirement_id`, `status`, `value`, `register_version`, `params_hash`, `registry_version` | Each stored day, for each row and function |
| `maturity_daily` | `as_of`, `lei`, `level`, `index_value`, `unknown_share`, `register_version`, `params_hash`, `registry_version` | Each stored day, for each legal entity |
| `ict_register_history` | `version`, `content_hash`, `register_json`, `recorded_at_ns` | When a sync changes the register |
| `house_params_history` | `params_hash`, `params_json`, `recorded_at_ns` | The first day scored with a new set of house numbers |

A query of the last week of one row, as you would run it in the
[SQL guide](analytics-guide.md):

```sql
SELECT as_of, function_id, status, value
FROM requirement_status_daily
WHERE requirement_id = 'rts1774.art40'
ORDER BY as_of DESC, function_id
LIMIT 7;
```

- A day stored before Tumult 3.0.7 has no versions and shows
  `not recorded`.
- `GET /api/maturity` gives each day its `register_version`,
  `params_hash` and `registry_version`. The evidence pack lists them.
- Stored days are kept 800 days, and a version stays as long as a day
  names it. The backup and the lake export hold both history tables.

## Change the house numbers

Every weight, window and gate is a house choice, not regulation. The
defaults are in
[`params.rs`](https://github.com/mwigge/tumult/blob/main/tumult-compliance/src/dora/params.rs).
Change them in the `score:` section of the org file:

```yaml
score:
  operating_days: 180
  targets: {simplified: 3}
  gates: {l3_recovery: 60}
```

| Key | Default | What it sets |
|---|---|---|
| `existing_threshold` | 0.75 | The value a cell needs to be Existing |
| `operating_days` | 180 | Days in a row to be Operating |
| `operating_share` | 0.8 | Share of the tier weight that must be Operating for a row |
| `freshness_decay_fraction` | 0.25 | Past its window, evidence halves every quarter of the window |
| `criticality` | critical 3, important 2, other 1.5 | Tier weights |
| `targets` | full 3, simplified 3, microenterprise 2, designated for TLPT 4 | The target level |
| `gates` | see [The gates](#the-gates) | Thresholds of each level |
| `retest` | see [Re-test rows](dora-retest-rows.md) | When a change asks for a re-test |

Every answer lists your changes in `params.overridden`, and the page shows
them. A value out of range refuses the file.

---
title: DORA score
parent: Read the evidence
grand_parent: Guides
nav_order: 2
summary: "Coverage per article and a 1 to 5 level"
---

# DORA score

The DORA score says, for one legal entity, what evidence you hold for each
DORA requirement and each business function. It gives two numbers: the
**coverage** of each article, and an internal **level** from 1 to 5.

Open **Scores**, then **DORA and maturity** (`/scores?view=dora`).

![The DORA view: level, coverage and the article by function heatmap](../images/3.0/screenshots/scores-dora.png)

> **Read this first.** The score says what evidence exists. It does not say
> that you comply. No authority defines the 1 to 5 level. See
> [What the summary counts](../regulatory-mapping.md#what-the-summary-counts).

## The data model

![The data model of the DORA score: the org file, the evidence tables, the requirement registry, the score engine, the daily tables and the API](../images/3.0/diagrams/model-dora-score.svg)

| Thing | Where it lives | What it holds | Example |
|---|---|---|---|
| Legal entity | `legal_entities` of `org.yaml`, table `ict_legal_entities` | The LEI, the name and the profile (`full` or `simplified`) | `529900T8BM49AURSDO55`, Demo Firm, `simplified` |
| Function | `functions` of `org.yaml`, table `ict_functions` | A business function, its tier, its targets and the services behind it | `cif-0001` Order processing, `critical`, `rto_s: 3600` |
| Requirement row | Built in (the registry) | One cite of the law, with the evidence that counts for it | `dora.art24.6`, `rts1774.art40` |
| Evidence | Tables `experiments`, `manual_experiments`, `nfr_verdicts`, `slo_daily`, `incident_versions`, `roi_imports`, `service_changes` | Runs, signed records, SLOs, incidents, the register of information, deploys | A `dr` run that restored a database |
| Cell | Worked out, not stored | The value `v` and the status of one row for one function | `rts1774.art40` for `cif-0001`: `v = 1`, Existing |
| Stored day | `requirement_status_daily`, `maturity_daily` | The status of each cell, and the level of the entity, once a day | 2026-11-13, level 4, index 4.44 |
| Inputs of a day | `ict_register_history`, `house_params_history` | The register and the house numbers a stored day was scored with | `register_version`, `params_hash` of a day |

The demo has two legal entities in `demo/kronika/org.yaml`:

| LEI | Name | Profile | Functions |
|---|---|---|---|
| `529900T8BM49AURSDO55` | Demo Firm | `simplified` | `cif-0001` Order processing (critical), `cif-0002` Messaging (important), `cif-0003` Batch settlement (important) |
| `TMLT00LEARNLAB000165` | Tumult Learning Lab | `full` | `lab-0001` Checkout (critical), `lab-0002` Lab orders (critical), `lab-0003` Teaching API (important) |

## A score, step by step

This is worked example B of the score code: a small investment firm under
the `simplified` profile, on 2026-11-13. The row is `rts1774.art40`, a
yearly restore test. Its window is 365 days.

**1. Rate each piece of evidence.** `v = freshness × outcome × strength`.

| Function | Tier | Best evidence | Age | Freshness | Outcome | Strength | `v` |
|---|---|---|---|---|---|---|---|
| `cif-0001` Payments | critical | `dr` run that restored | 150 days | 1 | passed 1 | direct 1 | **1** |
| `cif-0002` Reporting | important | manual drill, signed | 276 days | 1 | passed 1 | manual 0.75 | **0.75** |
| `ops-0003` Intranet | other | none | | | | | **0** |

**2. Give each cell a status.** A value of 0.75 or more is Existing. Held
for 180 stored days in a row, it is Operating.

| Function | `v` | Days in a row at 0.75 or more | Status |
|---|---|---|---|
| `cif-0001` | 1 | 150 | Existing |
| `cif-0002` | 0.75 | 180 or more | Operating |
| `ops-0003` | 0 | 0 | None |

**3. The row takes its weakest cell.** The row is None. Since two
functions hold evidence, the page reads it as **insufficient**.

**4. Coverage weighs each function by its tier** (critical 3, important 2,
other 1.5):

```text
coverage = (3 × 1 + 2 × 0.75 + 1.5 × 0) / (3 + 2 + 1.5) = 4.5 / 6.5 = 0.69
```

**5. The level** reads five pillars and the gates. For this firm it is
level 2 with an index of 3.60: the critical function needs 30 more days of
restore evidence for level 3. See
[Maturity and the testing year](dora-maturity.md).

<!-- Screenshot to come: docs/images/3.1.2/screenshots/dora-row-drawer.png, the evidence drawer of row Art. 40 of RTS 2024/1774 for Demo Firm: each function with its value, status and best record. -->

## The pages of the score

| Task | Page |
|---|---|
| <a id="declare-your-functions"></a><a id="fields-for-the-register-of-information"></a><a id="export-template-b_0601"></a><a id="import-the-register-of-information"></a><a id="the-register-in-force"></a><a id="reconcile-the-register-with-what-tumult-sees"></a>Declare your functions, export B_06.01, import and reconcile the register of information | [Functions and the register](dora-register.md) |
| <a id="coverage"></a><a id="requirement-ids"></a><a id="links-to-the-law"></a><a id="art-8-identify-functions-and-links"></a><a id="what-counts-as-a-restore-test"></a><a id="what-counts-as-a-capacity-test"></a><a id="test-types-of-article-251"></a>See how one row gets its value and status, which ids to use, what counts as a restore or a capacity test | [How a row is scored](dora-rows.md) |
| <a id="slo-rows-and-pillar-s"></a><a id="what-a-test-cost-an-slo"></a>See how SLOs feed two rows and pillar S, and what a test cost an SLO | [SLO rows](dora-slo-rows.md) |
| <a id="re-test-after-a-change"></a><a id="the-finding-and-the-gate"></a>See how a deploy asks for a re-test | [Re-test rows](dora-retest-rows.md) |
| <a id="incident-rows"></a><a id="loop-closure"></a><a id="read-the-incidents"></a>Import incidents, read the six incident rows and the loop | [Incident rows](dora-incidents.md) |
| <a id="plan-scenarios"></a>Tag a test with a plan scenario of RTS 2024/1774 | [Plan scenarios](dora-plan-scenarios.md) |
| <a id="maturity"></a><a id="the-testing-year"></a><a id="what-each-stored-day-keeps"></a><a id="change-the-house-numbers"></a>Read the level, the testing year and the stored history; change the house numbers | [Maturity and the testing year](dora-maturity.md) |
| Save the catalogue, OSCAL and the results for an auditor | [Exports for auditors and authorities](dora-exports.md) |

## The API

| Request | Returns |
|---|---|
| `GET /api/dora?lei=&profile=&by=entity\|org&env=&year=` | Coverage per article and function, the expectation table, the plan scenarios (`scenarios`), the Art. 25(1) test types (`test_types`) and register readiness |
| `GET /api/dora/{article}?entity=&lei=&profile=&env=` | One article with every evidence row. `{article}` is `24`, `dora.art24`, a row id such as `dora.art24.6`, an older form such as `DORA-Art24`, or `rts1774` |
| `GET /api/maturity?lei=&profile=&by=node\|entity\|org&env=&year=` | Level, index, pillars, gates, the cap and four quarters of history |
| `GET /api/roi/b_06.01.csv?lei=` | The functions as template B_06.01. A refusal is a 409 with `faults` |
| `POST /api/roi/imports?name=&lei=` | Imports a register of information. Operator role |
| `GET /api/roi/imports?lei=` | Each file sent, oldest first |
| `DELETE /api/roi/imports/{id}` | Removes an import. Operator role. An unknown id is a 404 |
| `GET /api/roi/reconciliation?lei=` | The register in force against the peers the functions reach |
| `GET /api/dora/export/{catalog,oscal,results,roi}` | Each DORA export as a file, see [Exports](dora-exports.md) |

Every request needs the Viewer role, except the two marked Operator. A
user with environment scopes sees only the functions in those scopes. That
user cannot read or change the register of information, which belongs to
every environment.

A call for Demo Firm, with a token in `$TOKEN`:

```bash
curl -s -H "Authorization: Bearer $TOKEN" \
  "http://localhost:14318/api/maturity?lei=529900T8BM49AURSDO55" | jq '{level, index, target, headline}'
```

## Next

- [From SLI to DORA](../sli-to-dora/index.md): one test, from an SLO to the
  rows of Art. 24 and 25, one step a page.
- [Regulatory mapping](../regulatory-mapping.md): which tests count for
  which article.
- [Star Map](star-map.md): the same organisation as a graph.

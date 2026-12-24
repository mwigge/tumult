---
title: Exports for auditors and authorities
parent: Read the evidence
grand_parent: Guides
nav_order: 2.5
summary: "The DORA catalogue, OSCAL files and the register of information, from one place"
---

# Exports for auditors and authorities

Tumult writes its DORA view as files that people and other tools read: a
CSV file for your authority, and JSON files for your auditor and for
compliance tools. This page shows what is in each file, field by field.
For the steps in Krönika, see [6. Export for DORA](../sli-to-dora/6-export-for-dora.md).

![The DORA exports: the org file gives template B_06.01; the registry in the binary gives the catalogue, the OSCAL catalog and its profiles; the evidence in the lake, the registry and the org file give the OSCAL results. You get each file from a route, a command or the DORA view](../images/3.0/diagrams/model-dora-exports.svg)

| Export | Reader | Format | File name | Built from |
|---|---|---|---|---|
| Register of information, template B_06.01 | Your authority | CSV | `b_06.01.csv` | The org file |
| Catalogue | Anyone who maps their controls to the rows Tumult scores | Tumult JSON | `tumult-dora-catalogue-<version>.json` | The registry |
| OSCAL catalog | Tools that read OSCAL, such as compliance-trestle | OSCAL 1.2.1 JSON | `tumult-dora-catalog-<version>.oscal.json` | The registry |
| OSCAL profile | The same tools | OSCAL 1.2.1 JSON | `tumult-dora-profile-<core or full>-<version>.oscal.json` | The registry |
| OSCAL results | Your auditor | OSCAL 1.2.1 JSON | `tumult-dora-results-<LEI>-<day>.oscal.json` | The lake, the registry and the org file |

`<version>` is the registry version, such as `2026.12.5`. `<day>` is the
day the view is scored at. A deployment with no legal entity gets
`tumult-dora-results-<day>.oscal.json`.

**The files hold evidence, not a verdict.** The OSCAL results hold no
findings, because Tumult does not say whether a control is met. Each
statement of the catalog is the house reading of a paragraph, not the text
of the law. No export names a person. A link to evidence is relative to the
daemon, such as `/api/experiments/{id}`, so no file names a host.

## Get the files

| Export | Route | Command | Needs |
|---|---|---|---|
| B_06.01 | `GET /api/dora/export/roi?lei=`, the same file as `GET /api/roi/b_06.01.csv` | `tumult roi export org.yaml`, the same as `tumult dora export roi org.yaml` | The org file only |
| Catalogue | `GET /api/dora/export/catalog` | `tumult dora export catalog` | Nothing: no daemon, no lake |
| OSCAL catalog | `GET /api/dora/export/oscal` | `tumult dora export oscal` | Nothing |
| OSCAL profile | `GET /api/dora/export/oscal?profile=core` (or `full`) | `tumult dora export oscal --profile core` | Nothing |
| OSCAL results | `GET /api/dora/export/results?lei=&profile=&env=&year=` | `tumult dora export results --lei <LEI>` | A daemon: `TUMULT_DAEMON_URL` or `--daemon-url` |

Every command takes `--out <file>`. Without it, the file goes to stdout.

Each route needs the Viewer role. A user with environment scopes gets the
catalogue, the OSCAL files and the results of their own view, marked
`scoped`. They do not get B_06.01: it belongs to every environment.

In Krönika, open **DORA** and scroll to **Reporting readiness**. The
buttons are **Download B_06.01**, **OSCAL results**, **Catalogue (JSON)**,
**OSCAL catalog**, **OSCAL profile core** and **OSCAL profile full**. The
results are of the legal entity on show.

![Reporting readiness on the DORA view: the RoI code of each function, the Download B_06.01 button and the links to the files for auditors](../images/3.0/screenshots/dora-exports.png)

## Template B_06.01

One line per active function of the org file, under a header of the EBA
column codes (data point model 4.0).

| Column | Name | From `org.yaml` | Value | Example (`cif-0001`) |
|---|---|---|---|---|
| `c0010` | Function identifier | `roi_code` | `F` and a number | `F1` |
| `c0020` | Licensed activity | the one entry of `licensed_activities` | an `eba_TA` code | `eba_TA:x28` (payment services) |
| `c0030` | Function name | `name`, else `id` | text | `Order processing` |
| `c0040` | LEI of the financial entity | `lei` | 20 characters | `529900T8BM49AURSDO55` |
| `c0050` | Criticality or importance assessment | `tier`, when `last_assessed` is set | `eba_BT:x28` critical or important, `eba_BT:x29` other, `eba_BT:x21` not assessed | `eba_BT:x21` |
| `c0060` | Reasons for criticality or importance | `reasons` | text, 300 characters at most | `Customers cannot pay for their orders while it is down.` |
| `c0070` | Date of the last assessment | `last_assessed` | `yyyy-mm-dd`, or `9999-12-31` when not assessed | `9999-12-31` |
| `c0080` | Recovery time objective | `rto_s` | whole hours, rounded up, at least `1`; `0` when not set | `1` |
| `c0090` | Recovery point objective | `rpo_s` | as `c0080` | `0` |
| `c0100` | Impact of discontinuing the function | `impact` | `eba_ZZ:x791` low, `x792` medium, `x793` high, `x799` not assessed | `eba_ZZ:x793` |

### Worked example: the demo org file

The function `cif-0001` of Demo Firm, in `demo/kronika/org.yaml`:

```yaml
- id: cif-0001
  name: Order processing
  lei: 529900T8BM49AURSDO55
  tier: critical
  licensed_activities: [payment-services]
  impact: high
  reasons: Customers cannot pay for their orders while it is down.
  roi_code: F1
  rto_s: 3600
```

Export the functions of Demo Firm:

```console
$ tumult roi export demo/kronika/org.yaml --lei 529900T8BM49AURSDO55 --out b_06.01.csv
warning: function 'cif-0001': no last_assessed date, so B_06.01 says the assessment was not performed (eba_BT:x21, 9999-12-31)
warning: function 'cif-0002': no last_assessed date, so B_06.01 says the assessment was not performed (eba_BT:x21, 9999-12-31)
warning: function 'cif-0003': no last_assessed date, so B_06.01 says the assessment was not performed (eba_BT:x21, 9999-12-31)
wrote B_06.01 to b_06.01.csv
```

```text
c0010,c0020,c0030,c0040,c0050,c0060,c0070,c0080,c0090,c0100
F1,eba_TA:x28,Order processing,529900T8BM49AURSDO55,eba_BT:x21,Customers cannot pay for their orders while it is down.,9999-12-31,1,0,eba_ZZ:x793
F2,eba_TA:x276,Messaging,529900T8BM49AURSDO55,eba_BT:x21,Orders wait in the queue while it is down.,9999-12-31,0,0,eba_ZZ:x792
F3,eba_TA:x28,Batch settlement,529900T8BM49AURSDO55,eba_BT:x21,Payments settle a day late while it is down.,9999-12-31,0,0,eba_ZZ:x792
```

<!-- Screenshot to come: docs/images/3.1.2/screenshots/terminal-roi-export-lei.png, tumult roi export of the demo org file for Demo Firm, with its three warnings and the CSV. -->

Step by step for `F1`:

| What the org file says | Column | Why |
|---|---|---|
| `tier: critical`, no `last_assessed` | `c0050` = `eba_BT:x21`, `c0070` = `9999-12-31` | With no date, the function was never assessed. A warning says so |
| `rto_s: 3600` | `c0080` = `1` | 3600 seconds is one whole hour, so no warning |
| no `rpo_s` | `c0090` = `0` | The EBA reads `0` as not defined |
| `impact: high` | `c0100` = `eba_ZZ:x793` | The EBA code of high |

Add `last_assessed: 2026-11-01` to the function: `c0050` becomes
`eba_BT:x28`, `c0070` becomes `2026-11-01`, and the warning goes.

- A time that is not whole hours is rounded up, with a warning: 5400 s is
  `2`. A row never states a better time than the one you declared.
- A fault refuses the whole export and writes nothing: no `roi_code`, no
  licensed activity, more than one licensed activity, a code taken twice
  for one LEI, or reasons over 300 characters. The error lists every fault.
- Without `--lei`, the file has the functions of every legal entity.

To bring in the register you file, and set it against the peers Tumult
sees, see [Import the register of information](dora-register.md#import-the-register-of-information).

## The catalogue

The rows Tumult scores, with their links to the law. Its schema is
[dora-catalogue-1.schema.json](../schemas/dora-catalogue-1.schema.json).

| Key | What it holds | Count in `2026.12.5` |
|---|---|---|
| `version` | The registry version | `2026.12.5` |
| `disclaimer` | Evidence is not compliance | one text |
| `acts` | Each act: `key`, `short_name`, `title`, `celex`, `eli`, `eur_lex_eli`, `text_url` | 9 |
| `articles` | Each article: `key`, `title` | 17 |
| `requirements` | Each row Tumult scores | 58 |
| `scenarios` | The plan scenarios, with the rows each one feeds | 13 |
| `test_types` | The test types, with the run kinds that count | 12 |
| `old_ids` | Row ids that changed: `old` and the new `id` | 6 |

One row of `requirements`:

| Field | Meaning | Example |
|---|---|---|
| `id` | The row id, and the OSCAL control id | `dora.art5.2` |
| `act`, `article`, `cite` | Where it is in the law | `dora`, `5`, `Art. 5(2)` |
| `title` | The house reading, in one line | `Management body approves and oversees the ICT risk arrangements` |
| `weight` | How much it counts in the score | `2` |
| `evidence` | The class of evidence that counts | `manual` |
| `window_days` | How long the evidence stays fresh | `365` |
| `scope`, `scope_basis` | Which functions it binds, and why | `all`, `regulation` |
| `profiles`, `micro`, `micro_periodic`, `flag` | Which entity profiles it applies to | `full`, `any`, `false`, `none` |
| `strength` | Direct or indirect evidence | `direct` |
| `selector` | What evidence it reads | `{"kind": "attestation"}` |
| `article_eli`, `paragraph_url` | Links to the Official Journal | `https://eur-lex.europa.eu/eli/reg/2022/2554/art_5/oj` |

## The OSCAL catalog and profiles

The same rows as OSCAL. A group per act and per article, and a control per
row, with the row id as the control id.

| OSCAL object | What it holds | Example |
|---|---|---|
| `metadata.title` | The registry version | `DORA requirement catalogue of Tumult 2026.12.5` |
| `groups` | One per act, then one per article | `Governance and organisation` |
| control | One per row, with the props of [Props of Tumult](#props-of-tumult) | `dora.art5.2` |
| control `links` | The ELI of the article and the paragraph | `rel: reference`, `rel: alternate` |
| part `statement` | The house reading, with prop `reading` = `house` | `Management body approves ...` |
| part `assessment-method` | The evidence that counts, with prop `method` = `EXAMINE` and a `selector` | `A verified manual record that cites this row.` |
| profile `imports` | The catalog by file name, and the rows it holds | `tumult-dora-catalog-2026.12.5.oscal.json` |

| Profile | Rows | Which rows |
|---|---|---|
| `full` | 44 | The rows of an entity under the full framework with no flags set |
| `core` | 7 | Those rows of weight 3 or more |

The profiles import the catalog by its file name, so keep the files in
one folder. The files of registry `2026.12.5`:

- [tumult-dora-catalogue-2026.12.5.json](../downloads/dora/tumult-dora-catalogue-2026.12.5.json)
- [tumult-dora-catalog-2026.12.5.oscal.json](../downloads/dora/tumult-dora-catalog-2026.12.5.oscal.json)
- [tumult-dora-profile-full-2026.12.5.oscal.json](../downloads/dora/tumult-dora-profile-full-2026.12.5.oscal.json)
- [tumult-dora-profile-core-2026.12.5.oscal.json](../downloads/dora/tumult-dora-profile-core-2026.12.5.oscal.json)

A daemon of the same registry version serves the same bytes. A new
registry version adds its own files and keeps the older ones.

## The OSCAL results

One result for one legal entity: the evidence behind each cell of its DORA
view. A cell is one row for one function.

| Part of the file | What it holds |
|---|---|
| `metadata` | The title, such as `DORA evidence of Demo Bank on 2026-12-01`, the registry version and the disclaimer |
| `import-ap` | A link to the basis of the assessment in `back-matter`: Tumult writes no assessment plan |
| `local-definitions.activities` | One per row, such as `Evidence of Art. 5(2)`, with the evidence that counts |
| `results[0].props` | The view: `lei`, `profile`, `registry-version`, `params-hash`, and `year` or `scoped` when set |
| `results[0].local-definitions.components` | Each function (type `service`) and each of its services (type `software`) |
| `observations` | One per cell: the evidence status, the expected status, the value |
| `observations[].relevant-evidence` | The run or record that sets the value, each SLO the run named, and a link to the article view |
| `risks` | One per failed test: open until a later run of the same test passes |
| `back-matter.resources` | Each run, record, incident, SLO and import the file cites, with its link |

<!-- Screenshot to come: docs/images/3.1.2/screenshots/oscal-results-observation.png, one observation of the OSCAL results of Demo Firm, read with jq: Art. 25(1) for one function, with the run that sets its value and the SLO that run named. -->

### Worked example: one observation

A run of the test `ledger pod kill` passed on 2026-10-01. On 2026-12-01 it
sets the value of Art. 11(4) for the function Ledger (`cif-0001`). Its
observation, with the props shown as name and value:

```json
{
  "title": "Art. 11(4) for Ledger",
  "description": "Evidence status of Art. 11(4) (Business continuity and response plans tested periodically) for the function Ledger (cif-0001): existing.",
  "props": {
    "requirement-id": "dora.art11.4",
    "function-id": "cif-0001",
    "state": "known",
    "evidence-status": "existing",
    "expected-status": "operating",
    "value": "1",
    "streak-days": "0"
  },
  "relevant-evidence": [
    {
      "href": "#420f6328-ac62-5078-9fef-044f439f71c6",
      "description": "The run that sets the value of this cell: ledger pod kill on 2026-10-01, passed.",
      "props": [{"name": "value", "value": "1"}, {"name": "age-days", "value": "61"}]
    },
    {
      "href": "/api/dora/11?lei=529900T8BM49AURSDO55&entity=cif-0001",
      "description": "Every piece of evidence behind this cell, in the article view of Tumult."
    }
  ]
}
```

| Prop | Read it as |
|---|---|
| `state` = `known` | Tumult can see this cell. `unknown` and `no_events` keep the cell, with the reason in `remarks` |
| `evidence-status` = `existing` | The value is at or above the Existing threshold today. The scale is `none`, `designed`, `existing`, `operating`, and `unknown`, `no_events` or `na` when there is nothing to score |
| `expected-status` = `operating` | The status the house expects for this row |
| `value` = `1` | The value the run gives the cell |
| `age-days` = `61` | Days from the run (2026-10-01) to the day of the view (2026-12-01) |
| `streak-days` = `0` | Unbroken days, up to today, with the value at or above the Existing threshold |

### Worked example: the SLO a run named

In a row of Art. 24 or Art. 25, each active SLO the run named follows the
run. The run `r-slo` named the SLO `ledger-availability`:

```json
{
  "href": "#<uuid of the SLO in the back matter>",
  "description": "The SLO ledger-availability that the run r-slo named. Its test advice was in the care band when the run started, and the run burned 4 % of its error budget.",
  "props": [
    {"name": "slo-id", "ns": "https://tumult.rs/ns/oscal", "value": "ledger-availability"},
    {"name": "band-at-start", "ns": "https://tumult.rs/ns/oscal", "value": "care"},
    {"name": "budget-burned", "ns": "https://tumult.rs/ns/oscal", "value": "0.04"}
  ]
}
```

It has no `value` prop: the SLO says why the test ran then and what it
cost, and gives the cell nothing. A band or a budget the run could not read
has no prop. See [SLO rows](dora-slo-rows.md).

### Worked example: a risk

The test `ledger zone loss` failed on 2026-06-01 and passed again on
2026-06-15:

| Field | Value |
|---|---|
| `title` | `Failed test of Ledger: ledger zone loss` |
| `status` | `closed` |
| props `function-id`, `evidence-id` | `cif-0001`, `r-zone-1` |
| props `failed-at`, `closed-at` | `2026-06-01T00:00:00Z`, `2026-06-15T00:00:00Z` |
| prop `re-tests` | `1` |
| `statement` | `A later run of ledger zone loss passed on 2026-06-15, so the weakness this test found is closed.` |

### Links to the evidence

| Evidence | Links |
|---|---|
| Run | `/api/experiments/{id}` |
| Manual record | `/api/manual/experiments/{id}` and its `/audit/verify` |
| Incident | `/api/incidents/{lei}/{reference}` |
| SLO | `/api/slos/{id}` |
| Import of the register of information | `/api/roi/imports?lei=` and `/api/roi/reconciliation?lei=` |

The link to the article view repeats the `lei`, `profile`, `env` and
`year` of the request, so it opens the same view as the file.

### The year

| Request | Scored at | Same file on each download? |
|---|---|---|
| `year=2025`, a past year | The end of 2025, with only the evidence of 2025 | Yes |
| No `year`, or this year | The time of the download | No |

## Props of Tumult

Each prop Tumult adds has the namespace `https://tumult.rs/ns/oscal`. The
names do not change.

| Object | Props |
|---|---|
| Catalog control | `weight`, `evidence-class`, `window-days`, `scope`, `scope-basis`, `profiles`, `micro`, `micro-periodic`, `flag`, `strength` |
| Catalog part | `reading`, `selector`, `kinds`, `types`, `cited`, `feed`, `min`, `fact`, `evidence`, `exercise-types`, `run-kinds`, `last-verified`, `micro-exempt` |
| Act in the back matter | `celex` |
| Result | `lei`, `profile`, `profile-flag`, `registry-version`, `params-hash`, `year`, `scoped` |
| Function | `function-id`, `tier`, `registered`, `register-code` |
| Service | `supports`, `observed` |
| Activity | `requirement-id` |
| Observation | `requirement-id`, `function-id`, `state`, `evidence-status`, `expected-status`, `value`, `streak-days` |
| Relevant evidence | `value`, `age-days`; for an SLO a run named: `slo-id`, `band-at-start`, `budget-burned` |
| Run or manual record | `evidence-id`, `source`, `kind`, `exercise-type`, `outcome`, `at` |
| Incident, SLO or import | `evidence-id`, `source`, `at` |
| Risk | `function-id`, `evidence-id`, `failed-at`, `re-tests`, `closed-at` |

## Next

- [6. Export for DORA](../sli-to-dora/6-export-for-dora.md): the same
  exports as steps, in the demo.
- [DORA score](dora-score.md): what the view counts.
- [HTTP API](../reference/http-api.md): every route.
- [CLI reference](cli-reference.md#tumult-dora-export): every flag.

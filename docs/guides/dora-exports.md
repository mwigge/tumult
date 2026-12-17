---
title: Exports for auditors and authorities
parent: Read the evidence
grand_parent: Guides
nav_order: 2.5
summary: "The DORA catalogue, OSCAL files and the register of information, from one place"
---

# Exports for auditors and authorities

Tumult gives its DORA view as files that people and other tools read.

| Export | Who reads it | Format |
|---|---|---|
| Catalogue | Anyone who maps their own controls to the rows Tumult scores | Tumult JSON |
| OSCAL catalog and profiles | Tools that read OSCAL, such as compliance-trestle | OSCAL 1.2.1 JSON |
| OSCAL results | Your auditor: the evidence behind the DORA view of one legal entity | OSCAL 1.2.1 JSON |
| Register of information | Your authority: template B_06.01 of the register | CSV |

```mermaid
flowchart LR
    accTitle: Where each DORA export comes from
    accDescr: The registry in the binary gives the catalogue, the OSCAL catalog and its profiles. The lake and the org file give the OSCAL results of one legal entity. The org file gives template B_06.01. Each export is a route, a command and a link in Krönika.
    registry[Registry of rows] --> catalogue[Catalogue JSON]
    registry --> oscal[OSCAL catalog and profiles]
    lake[(Lake)] --> results[OSCAL results]
    org[org.yaml] --> results
    org --> roi[B_06.01 CSV]
    catalogue --> out[Route, command, Krönika link]
    oscal --> out
    results --> out
    roi --> out
```

**Read this first.** The files hold evidence, not a verdict. The OSCAL
results hold no findings: a finding says whether a control is satisfied,
and Tumult does not say that. Each statement of the catalog is the house
reading of a paragraph, not the text of the law, and each row links its
article and paragraph in the Official Journal. No export names a person.
A link to a run, a record, an incident, an SLO or an import of the
register is relative to the daemon, such as `/api/experiments/{id}`.

## Get the files

Each export is a route, a command and a link in Krönika.

| Export | Route | Command |
|---|---|---|
| Catalogue | `GET /api/dora/export/catalog` | `tumult dora export catalog` |
| OSCAL catalog | `GET /api/dora/export/oscal` | `tumult dora export oscal` |
| OSCAL profile | `GET /api/dora/export/oscal?profile=core` (or `full`) | `tumult dora export oscal --profile core` |
| OSCAL results | `GET /api/dora/export/results?lei=&profile=&env=&year=` | `tumult dora export results --lei <LEI>` |
| Register of information | `GET /api/dora/export/roi?lei=` | `tumult dora export roi org.yaml` |

In Krönika, open **DORA** in the side bar. The links are
under **Reporting readiness**, next to **Download B_06.01**. The results
link is for the legal entity on show.

![Reporting readiness on the DORA view: the RoI code of each function, the Download B_06.01 button and the links to the files for auditors](../images/3.0/screenshots/dora-exports.png)

- The catalogue and the OSCAL files come from the registry in the binary.
  The command needs no daemon and no lake for them.
- The results come from the daemon, since they are its view of its lake.
  Set `TUMULT_DAEMON_URL`, or pass `--daemon-url`. The query is the one of
  `GET /api/dora`.
- The register of information is read from the org file.
  `tumult roi export` is the same command as `tumult dora export roi`, and
  `GET /api/roi/b_06.01.csv` is the same file as
  `GET /api/dora/export/roi`. See
  [Export template B_06.01](dora-score.md#export-template-b_0601).

Each route needs the Viewer role. A user with environment scopes gets the
catalogue, the OSCAL files and the results of their own view, which is
marked `scoped`. They do not get the register of information: it belongs
to every environment.

## The files of the registry

The catalogue, the catalog and the profiles depend only on the registry
version. These are the files of registry `2026.12.5`:

- [tumult-dora-catalogue-2026.12.5.json](../downloads/dora/tumult-dora-catalogue-2026.12.5.json):
  the catalogue as Tumult JSON, with every row, its links to the law, the
  plan scenarios and the test types. Its schema is
  [dora-catalogue-1.schema.json](../schemas/dora-catalogue-1.schema.json).
- [tumult-dora-catalog-2026.12.5.oscal.json](../downloads/dora/tumult-dora-catalog-2026.12.5.oscal.json):
  the OSCAL catalog, with a control per row, grouped by act and article.
- [tumult-dora-profile-full-2026.12.5.oscal.json](../downloads/dora/tumult-dora-profile-full-2026.12.5.oscal.json):
  the rows of an entity under the full framework with no flags set.
- [tumult-dora-profile-core-2026.12.5.oscal.json](../downloads/dora/tumult-dora-profile-core-2026.12.5.oscal.json):
  those rows of weight 3 or more.

A daemon of the same registry version serves the same bytes. A new
registry version adds its own files, and the files of an older version
stay as they are. The profiles import the catalog by its file name, so
keep the files in one folder.

## The OSCAL results

The file is `tumult-dora-results-<LEI>-<day>.oscal.json`, for the day the
view is scored at. A deployment that registers no legal entity gets
`tumult-dora-results-<day>.oscal.json`. It holds one result for the legal
entity:

- an observation for each row and function, with the evidence status, the
  status the house expects and the value. A cell Tumult cannot see is
  kept, with the reason;
- the run or record that sets each value, and a link to the article view
  that lists the rest. A row of incidents, of SLOs or of the register cites
  each incident, SLO or import of the register it reads;
- in a row of Art. 24 or Art. 25, each active SLO that each run of the
  cell named, not only the run that sets the value, with the band of its
  test advice when the run started and the share of its error budget the
  run burned. The evidence says why the test ran then and
  what it cost. It gives the cell no value;
- a risk for each failed test, open until a later run of the same test
  passes.

An example. The run `r-slo` sets the value of Art. 24(6) for the ledger,
and it named the SLO `ledger-availability`. The observation cites the run,
then the SLO:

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

A band or a budget the run could not read has no prop. The rules of what
is cited are in
[What a test cost an SLO](dora-score.md#what-a-test-cost-an-slo).

With `year` of a past year, the view keeps the evidence of that calendar
year and is scored at its end, so every download gives the same file. The
running year is scored at the time of the download, as the view with no
`year` is, so each download gives a new file. Tumult writes
no OSCAL assessment plan, so `import-ap` points to a resource in the back
matter. That resource names the catalog, and the profile when one holds
exactly the rows of the result.

Each piece of evidence the file cites links the route that shows it:

| Evidence | Links |
|---|---|
| Run | `/api/experiments/{id}` |
| Manual record | `/api/manual/experiments/{id}` and its `/audit/verify` |
| Incident | `/api/incidents/{lei}/{reference}` |
| SLO | `/api/slos/{id}` |
| Import of the register of information | `/api/roi/imports?lei=` and `/api/roi/reconciliation?lei=` |

The link to the article view repeats the `lei`, `profile`, `env` and
`year` of the request. So the view it opens holds the same values as the
file. The article view lists the same incidents, SLOs and imports, each
with what it gives the cell.

## Props of Tumult

Each prop Tumult adds has the namespace `https://tumult.rs/ns/oscal`. The
names do not change.

| Object | Props |
|---|---|
| Catalog control | `weight`, `evidence-class`, `window-days`, `scope`, `scope-basis`, `profiles`, `micro`, `micro-periodic`, `flag`, `strength` |
| Catalog part | `reading`, `selector`, `kinds`, `types`, `cited`, `feed`, `min`, `fact`, `evidence`, `exercise-types`, `run-kinds`, `last-verified`, `micro-exempt` |
| Act in the back matter | `celex` |
| Result | `lei`, `profile`, `profile-flag`, `registry-version`, `params-hash`, `year`, `scoped` |
| Function or service | `function-id`, `tier`, `registered`, `register-code`, `supports`, `observed` |
| Activity | `requirement-id` |
| Observation | `requirement-id`, `function-id`, `state`, `evidence-status`, `expected-status`, `value`, `streak-days` |
| Relevant evidence | `value`, `age-days`; for an SLO a run named: `slo-id`, `band-at-start`, `budget-burned` |
| Run, record, incident, SLO or import | `evidence-id`, `source`, `kind`, `exercise-type`, `outcome`, `at` |
| Risk | `function-id`, `evidence-id`, `failed-at`, `re-tests`, `closed-at` |

## Next

- [DORA score](dora-score.md): what the view counts.
- [HTTP API](../reference/http-api.md): every route.
- [CLI reference](cli-reference.md#tumult-dora-export): every flag.

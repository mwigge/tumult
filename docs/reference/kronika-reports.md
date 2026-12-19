---
title: Reports
parent: Krönika pages
grand_parent: Reference
nav_order: 7
summary: "The Reports page: the six compliance reports, what each asks for and holds, and the quick digests"
---

# Reports

The Reports page makes the documents you give an auditor, the board or a
team: six compliance reports, each with its SHA-256, an HTML preview and a
PDF, and quick digests of your metrics.

![The data model of the reports: the lake tables and files each report reads, the report builder, the reports folder, and the API of the Reports page](../images/3.0/diagrams/model-kronika-reports.svg)

## Pages

### Reports

Route `/reports`. Which reports can I give an auditor or the board?

![Reports](../images/3.0/screenshots/reports.png)

| Part | What it shows | Data from |
|---|---|---|
| Compliance reports | The reports made, newest first, with their SHA-256, an HTML preview and a PDF | `GET /api/reports/v2`; the `reports/v2` folder next to the lake |
| Make a report | R1 to R5, with what each asks for (Operator) | `POST /api/reports/v2/generate`; the lake tables of each report below |
| Pickers | The runs for R3, the DR targets for R4, the manual DR tests for R5 | `GET /api/experiments`, `GET /api/dr`; [`run_roots`](../operate/lake-tables.md#the-views), [`manual_experiments`](../operate/lake-tables.md#manual-records) |
| Quick digests | The digests made, and a form to make one (Operator) | `GET /api/reports`, `POST /api/reports/generate`; the `reports` folder |
| Metrics | The metric definitions a digest can show | `GET /api/metrics`; the folder of `KRONIKA_METRICS_DIR` |

- A user with environment scopes sees only the reports made for
  environments inside those scopes. A report made by a user with no scopes
  covers every environment, so a scoped user does not see it, and its link
  is a 404. The same holds for the quick digests.
- R1, R2, R4, R5 and R6 end with the same note: the report holds evidence,
  and it is not a compliance verdict.

- **API:** `GET /api/reports/v2`, `POST /api/reports/v2/generate`,
  `GET /api/reports`, `POST /api/reports/generate`, `GET /api/experiments`,
  `GET /api/metrics`, `GET /api/dr`.

## The six reports

| Report | For | It asks for | Made by |
|---|---|---|---|
| R1 [Executive digest](#executive-digest-r1) | The management body | A period: 24 hours, 7, 14 or 30 days | The page, the API |
| R2 [Evidence pack](#evidence-pack-r2) | An auditor | A period, and a framework: DORA, NIS2, ISO 27001 or SOC 2 | The page, the API |
| R3 [Game-day report](#game-day-report-r3) | The team | A run, of the newest 500 of any age. A manual record is not a run | The page, the API |
| R4 [DR test report](#dr-test-report-r4) | An auditor | A target of the DR register, and 90 days, 1 year or 3 years | The page, the API, `tumultd report` |
| R5 [DR exercise report](#dr-exercise-report-r5) | An auditor | A submitted or verified manual DR exercise in your environments | The page, the API, `tumultd report` |
| R6 [Testing year report](#testing-year-report-r6) | The management body | A critical or important function, and a year | The API and `tumultd report` only |

`POST /api/reports/v2/generate` makes every report. `tumultd report` makes
R4, R5 and R6 from the command line. It only reads the lake, so it works
while the daemon runs. Each report states the SHA-256 of its PDF and the
time it was built.

### Executive digest (R1)

The resilience of the company over a period: the
[compliance score](kronika-shared.md#the-scores) of the company and its
change against the period before, how many experiments ran, the open
weaknesses, and the issues fixed with their mean time to recover. Then the
score trend, the score of each experiment, each domain of `org.yaml` and
each target, what is tested, the open weaknesses and an outlook.

```json
{"type": "executive-digest", "period": "7d"}
```

The period is a [time range](kronika-shared.md#time-ranges), 7 days by
default.

### Evidence pack (R2)

The pack is made for one framework: `dora`, `nis2`, `iso27001` or `soc2`.
Write `iso27001` with no dash here, though `tumult compliance` names it
`iso-27001`.

```json
{"type": "evidence-pack", "framework": "dora", "period": "30d"}
```

| Part of the pack | What it holds |
|---|---|
| Scope line | The period. The test register, independence count, attestation appendix and findings log list only the runs and records executed in it. Each experiment shows its latest run in the period |
| Traceability matrix (DORA only) | One row per paragraph of the DORA requirement registry, as `/api/dora` scores it at the end of the period, with its evidence status and the ids behind it. A status of none that holds a run or a record reads `insufficient` |
| Test register | The kind, the RTO and the RPO of each test |
| Independence | "N of M tests name an external tester". It reads the tester of each manual record. A run names its tester only in its journal, which the lake does not keep, so no run is counted. A named tester is a count, not a proof |
| Attestation appendix | The DR detail of each manual DR record. A DORA citation is named by its registry id, such as `dora.art24.6` |
| Approval chain | The approval requests made in the period |
| Inputs (DORA only) | For each stored day: the version of the function register, the first 12 characters of the hash of the house parameters, and the version of the requirement registry. Days with the same inputs share a line. A day stored before 3.0.7 shows `not recorded`. See [what each stored day keeps](../guides/dora-maturity.md#what-each-stored-day-keeps) |

- Only the DORA pack maps evidence to rows. The NIS2, ISO 27001 and SOC 2
  packs list a few clauses, each as `Unmapped`: no reviewed mapping holds
  evidence for them yet. PCI-DSS, ISO 22301 and Basel have no pack. See
  [the regulatory mapping](../regulatory-mapping.md#the-evidence-pack).
- A status says what evidence is held. It is not a compliance verdict. The
  note to check each clause against the licensed framework text is said
  once, under the matrix.

![The scope of an evidence pack and its independence line](../images/3.0/screenshots/report-evidence-pack.png)

### Game-day report (R3)

One run in detail, for the team: a summary, the blast radius and safety
checks, the timeline of its spans, the verdict of its hypothesis and
objectives, the findings, the rollback and the configuration.

```json
{"type": "game-day", "experiment_id": "<id>"}
```

A run stored only as its journal sent no trace, so its R3 says it has no
timeline of its steps. It does not list the spans the daemon wrote while it
stored the journal.

### DR test report (R4)

The DR tests of one target over a period. Each DR test, a run of kind `dr`
or a manual DR exercise, stands against the RTO and the RPO it planned,
with its verdict.

![A DR test report](../images/3.0/screenshots/report-dr-test.png)

```json
{"type": "dr-test", "target": "ledger"}
```

| Part | What it holds |
|---|---|
| Due state | The last DR test, when the next one is due, and the planned exercise that covers it |
| Each test | Its verdict against its planned RTO and RPO. "not recovered" for a test that did not recover, "no outage observed" for a run whose probes saw none, "not measured" (never "met") for a planned RPO nothing measured |
| Evidence | For a run: its id and trace id. For a manual record: its id, reviewer, sign-offs and each file with its SHA-256. The lake does not keep the SHA-256 of a journal: `tumult run` prints it when it writes the journal |
| Sign block | For the DR owner and the reviewer |

| Request field | What it does |
|---|---|
| `from`, `to` | The period in unix nanoseconds, by default the 365 days up to now |
| `environment` | Reads one of your environments |

The target must be named by a run, a manual record or a manual plan in the
environments the report reads. A target with runs but no DR test gets a
report that says so. Any other name is a 404:

```text
target names no run, manual record or plan in your environments
```

From the command line, with the daemon running or not:

```bash
tumultd report --template dr-test --target ledger --out ledger.pdf
```

`--from` and `--to` take a day as `YYYY-MM-DD`, `--environment` reads one
environment, and `--format html` writes the HTML. It prints the document
id, the SHA-256 of the file and the time it was built. A target that
nothing names fails with
`unknown target "<name>": no run, manual record or plan names it`.

### DR exercise report (R5)

One manual DR exercise: its plan, the people who took part, the steps with
their times, the RTO and RPO planned and actual with met or not, the data
check, the findings and actions with their severity and owners, the files
with their SHA-256 and the sign-offs. It says what the audit verify of the
record finds when the report is made, and ends with a block for the DR
owner and the reviewer to sign.

![A DR exercise report](../images/3.0/screenshots/report-dr-exercise.png)

```json
{"type": "dr-exercise", "record_id": "<id>"}
```

```bash
tumultd report --template dr-exercise --record <id> --out drill.pdf
```

### Testing year report (R6)

One critical or important function in one calendar year, for the
management body (DORA Art. 13(5), RTS 2024/1774 Art. 25). The year runs
from 1 January to 31 December, in UTC, and the report counts what the DORA
score counts for that year (the `year` parameter of `/api/dora`).

![A testing year report](../images/3.0/screenshots/report-testing-year.png)

```json
{"type": "testing-year", "function": "cif-0001", "year": 2025}
```

| Part | What it holds |
|---|---|
| Five numbers | Tests, rows without evidence, findings opened, findings closed and re-tests |
| Tests | By kind, as runs and manual records, each with its date and id |
| Service level objectives | Each active SLO that serves the function, with attainment, error budget left and test advice, and the tests of the year that named it, with band at start and budget burned. See [What a test cost an SLO](../guides/dora-slo-rows.md#what-a-test-cost-an-slo) |
| Rows without evidence | The rows of the DORA registry that bind the function and hold no run or record of the year |
| Findings | Each test that did not pass, the re-tests of the same experiment after it, and the day a later passing test closed it |

The report holds numbers and ids only. Without `year` it is this year. A
year that has not started is a 400. A function that is not a critical or
important function of the register in your environments is a 404.

```bash
tumultd report --template testing-year --function cif-0001 --year 2025 --out year.pdf
```

## Quick digests

A digest shows the metrics of the metrics folder of `tumultd`
(`KRONIKA_METRICS_DIR`) as an HTML page. The list shows them newest first.

| How | What it makes |
|---|---|
| Make one now: the page, or `POST /api/reports/generate` with `{"metric": "<name>"}` | One metric over all the data, written as `manual_<metric>_<time>.html` |
| On a schedule: set `KRONIKA_REPORT_INTERVAL`, such as `1h` | Each interval, `report_<time>.html`: every metric over the last interval, with a short summary when a language model answers. It covers every environment |
| Without storing it: `GET /report?metric=<name>`, or `tumultd report --metric <name>` | The digest of one metric at once; the command prints it, or writes it to `--out` |

Digests are files in the `reports` folder next to the lake. The API serves
each one at `/api/reports/<name>`. When the metrics folder is missing or
holds no metric definition, the panel says so, and `GET /api/metrics` gives
the same words in `notice`. To fix it, set `KRONIKA_METRICS_DIR` to the
folder of your metric definitions, or start `tumultd` in the folder that
holds `metrics/`.

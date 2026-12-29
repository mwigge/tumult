---
title: What every page shares
parent: Krönika pages
grand_parent: Reference
nav_order: 1
summary: "The colours of a run, the scores, the time ranges, the errors of the API and the theme"
---

# What every page shares

Some things look and work the same on every page of Krönika: the colour of
a run, the scores, the time range, the errors and the theme. They are here
once, so the page of each area can link to them.

![How a page of Krönika gets its data: the page, the API client, the auth check, the handler and the lake](../images/3.0/diagrams/model-kronika-pages.svg)

## Colours of a run

Badges, chart bands and legends use one colour for each way a run can end.
The colours come from `RUN_TONE` in `web/src/lib/tone.ts`. No chart rests on
them: a chart takes a green and an orange that people with colour blindness can
tell apart, and has a sign of its own for each end.

| Ended as | In the bars of the Overview | At its start in Metrics | In the timeline of a report |
|---|---|---|---|
| A pass | Plain | A solid line | `✓` |
| A fail | Stripes | A dashed line | `×` |
| No evidence | Plain, grey | A dotted line | `–` for a skipped step |

```mermaid
flowchart LR
  accTitle: The three colours of a run
  accDescr: A completed run is a pass in green. A deviated, failed or halted run is a fail in red. An aborted or interrupted run is no evidence in grey.
  pass["completed<br/>pass"]:::pass
  fail["deviated, failed, halted<br/>fail"]:::fail
  none["aborted, interrupted<br/>no evidence"]:::none
  classDef pass fill:#d1fae5,stroke:#059669,color:#064e3b
  classDef fail fill:#fee2e2,stroke:#dc2626,color:#7f1d1d
  classDef none fill:#f3f4f6,stroke:#6b7280,color:#374151
```

| Colour | Run ended as | What it means |
|---|---|---|
| Green | `completed` | A pass: the hypothesis held. |
| Red | `deviated`, `failed`, `halted` | A fail. |
| Grey | `aborted`, `interrupted` | No evidence: the run proves nothing either way. It is left out of counts, rates and scores. |

A run that has not ended yet (queued, running) is grey too. Amber marks a
state in between: a manual record that partly passed, a pending rollback, or
an approval request that was rejected or expired.

## The scores

Two scores run from 0 to 100. Two more run from 0 to 1 and belong to one
run.

| Score | Range | Where you see it | How it is made |
|---|---|---|---|
| Compliance score | 0 to 100 | Scores, the trend on Resilience, the gate, the Star Map drawer, report R1 | Each experiment scores its latest run. A target, a unit of `org.yaml` and the company take the mean of their experiments, weighted by criticality. |
| Resilience score | 0 to 100 | Resilience | Objective margins, discipline coverage, evidence freshness and recovery against target, per target and weighted by criticality. |
| GameDay score | 0 to 1 | `tumult gameday run`, `analyze`, the GameDays pages | Pass rate 30 %, recovery 25 %, load impact 25 %, compliance coverage 20 %. |
| Agentic score | 0 to 1 | Agentic runs | The share of contracts that passed, weighted by their severity. |

The compliance score of one experiment, from its latest run or verified
manual record:

| Latest evidence | Score |
|---|---|
| A pass in the last 30 days | 100 |
| A pass older than 30 days, or a manual record that partly passed (`partial`) | 75 |
| A failure | 50 |
| Never run | 0 |
| An `inconclusive` manual record | Does not count |

**Worked example.** A unit has one `critical` experiment that passed last
week, and three experiments of no criticality that failed. A `critical`
experiment counts 3 times, `high` 2 times, any other once:

```text
score = (3 × 100 + 1 × 50 + 1 × 50 + 1 × 50) / (3 + 1 + 1 + 1) = 450 / 6 = 75
```

With no `org.yaml`, each experiment counts once. The company score is
`portfolio` in `GET /api/scores` and the top node of `GET /api/scores/tree`,
so both give the same number. The digest calls it the portfolio score.

More on the GameDay score:

- Each run is judged against its own RTO. When no run measured a recovery,
  the recovery is `not measured` and the other three parts share its
  weight. A campaign of the daemon runs no shared load, so a declared load
  is `not measured` too.
- An aborted or interrupted run is left out of the pass rate. When no run
  passed or failed, the pass rate is `none` and the score is 0.
- `tumult gameday run` exits 0 at a score of 0.90 or more. The score is no
  compliance verdict.

Three more numbers are shares, not scores:

| Share | Where | What it counts |
|---|---|---|
| Pass rate | The Overview, `tumult compliance`, the MCP tool `tumult_compliance` | Of the runs that passed or failed, the share that passed. The Overview counts the runs of its window in the lake; `tumult compliance` counts the journals in a folder. |
| Recovery share | `tumult compliance` ("Recovery within target"), MCP `recovery_compliance` | Of the runs that measured a recovery, the share that came back within their RTO. Read [Recovery over many runs](../guides/objectives.md#recovery-over-many-runs). |
| DORA coverage | The DORA view | How well the evidence covers each DORA requirement, from 0 to 1. Read [Coverage](../guides/dora-rows.md#coverage). |

## Time ranges

A page with a time range keeps it in the URL, such as `/traces?range=15m`,
so a link to the page opens the same window.

| Page | Ranges it offers |
|---|---|
| Logs, Traces | `15m`, `1h`, `6h`, `24h`, `7d`, `14d` |
| Overview, Experiments, Metrics, Scores | `24h`, `7d`, `14d` |
| Star Map | `24h`, `7d`, `14d`, `30d` |
| Performance | `24h`, `7d`, `30d`, `90d` |

Logs and Traces read raw log records and spans, so a short range is exact.
The other pages show runs, scores and evidence. A run takes minutes, so
these pages start at a day. The Metrics page has a bucket control of its
own: `5m`, `1h` or `1d`.

The API takes `15m`, `1h`, `6h`, `24h`, `7d`, `14d` and `30d` on every
endpoint with a `range`, and cuts a chart into one bucket width per range:

| Range | `15m` | `1h` | `6h` | `24h` | `7d`, `14d`, `30d` |
|---|---|---|---|---|---|
| Bucket | 15 seconds | 1 minute | 5 minutes | 1 hour | 1 day |

Any other range is a `400`:

```json
{"error": "invalid range \"5m\"; expected 15m|1h|6h|24h|7d|14d|30d"}
```

- A change against the period before compares a range with the range just
  before it, of the same length.
- `GET /api/logs/volume`, `GET /api/timeseries` and `GET /api/metrics/query`
  take an `interval` of `15s`, `1m`, `5m`, `1h` or `1d`. Without one, they
  use the bucket of the range.
- `GET /api/forecast` and `GET /api/perf` keep ranges of their own: see
  [Forecasting](../guides/forecasting.md) and
  [Performance regression](../guides/performance-regression.md).

## Errors of the API

Every error of the JSON API has one shape: an object with the reason in
`error`. A few answers add a field beside it, such as `reason` or
`allowed`. When the API cannot read a body, a query or a path, the reason
names the field:

```json
{"error": "Failed to deserialize the JSON body into the target type: missing field `justification` at line 1 column 2"}
```

| Status | When |
|---|---|
| 400 | A query, a path or a JSON body does not parse. |
| 401 | No valid session or token, once the daemon has users. This check comes first, so a caller without a token cannot tell which paths exist. |
| 403 | The role or the environment scopes of the caller do not allow it. |
| 404 | Nothing is there. A path under `/api`, `/report`, `/healthz`, `/readyz`, `/metrics` or `/v1` that no route takes is a 404 too. |
| 405 | The path does not take this method, and `Allow` lists the methods it takes. A method that the path does not take needs the admin role, so a lower role gets 403. |
| 409 | The request conflicts with stored data. |
| 413, 415, 422 | The body is too large, its `Content-Type` is wrong, or a field is missing, unknown or of the wrong type. |
| 429, 503 | Too many requests, or the daemon cannot do it now. Try again later. |
| 500 | Something failed in the daemon. The answer says only `internal error`, and the log has the detail. |

Every other path is a page of the web UI: `GET` gets the page, and any
other method gets a 404. The three OTLP routes answer a batch they refuse
with an OTLP status, as
[observability setup](../guides/observability-setup.md#send-your-services-to-the-daemon)
says.

## Not on a page yet

| What | Read it with |
|---|---|
| Entities from [entity events](../guides/entity-events.md) | `GET /api/entities` |
| Forecast bands of semantic metrics | `GET /api/forecast` |
| A new org file, for admins: checked and put in force at once | `POST /api/org`, see [Star Map data](../guides/star-map-files.md#check-a-file-and-load-it-at-once) |
| Every other route without a page, such as `GET /api/lake/status` | The [HTTP API](http-api.md) |

## Theme and small screens

The theme button at the foot of the sidebar switches between dark, light
and auto. Auto follows your system, and dark is the default. The browser
keeps your choice. The pages and the charts follow the theme, and tooltips
escape every value that comes from the lake.

![The Overview in the dark theme](../images/3.0/screenshots/overview-dark.png)

Below 900 px wide, the sidebar folds behind the **Menu** button of a top
bar, and a wide table scrolls inside its panel. The
[UI standard](ui-standard.md#phone-layout) shows it.

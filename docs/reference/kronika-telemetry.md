---
title: Telemetry explorers
parent: Krönika pages
grand_parent: Reference
nav_order: 6
summary: "The Logs, Traces, Metrics and Ask pages: what each answers and where its data comes from"
---

# Telemetry explorers

These pages read the raw telemetry the daemon took in over OTLP and
OTel-Arrow: log records, spans and metric points. Ask turns a question
into SQL over the same tables.

![The data model of the telemetry explorers: the spans, logs and metric tables, the run windows, and the API of the Logs, Traces, Metrics and Ask pages](../images/3.0/diagrams/model-kronika-telemetry.svg)

| Table | One row is | Read by |
|---|---|---|
| [`logs`](../operate/lake-tables.md#telemetry) | A log record | Logs, a trace |
| [`spans`](../operate/lake-tables.md#telemetry) | A span | Traces, a trace, the scopes of every page |
| [`metric_sums`, `metric_gauges`, `metric_histograms`](../operate/lake-tables.md#telemetry) | A point of a metric | Metrics |
| [`experiment_runs`](../operate/lake-tables.md#the-views) | A run with its start and end | The run windows on the charts |

A user with environment scopes sees only the telemetry of those
environments. Ranges and buckets are in
[Time ranges](kronika-shared.md#time-ranges).

## Pages

### Logs

Route `/logs`. What did the services log?

![Logs](../images/3.0/screenshots/logs.png)

| Part | What it shows | Data from |
|---|---|---|
| Volume | Log records by severity over the range. Bars are 15 seconds wide over `15m`, 1 minute over `1h`, 5 minutes over `6h` | `GET /api/logs/volume`; [`logs`](../operate/lake-tables.md#telemetry) |
| Table | The log records, to search | `GET /api/logs`; [`logs`](../operate/lake-tables.md#telemetry) |
| Range | `15m`, `1h`, `6h`, `24h`, `7d`, `14d` | none |

- **API:** `GET /api/logs`, `GET /api/logs/volume`.

### Traces

Route `/traces`. Which requests were slow?

![Traces](../images/3.0/screenshots/traces.png)

| Part | What it shows | Data from |
|---|---|---|
| Scatter | The duration of each trace over the range | `GET /api/traces/durations`; [`spans`](../operate/lake-tables.md#telemetry) |
| Table | The traces, to filter | `GET /api/traces`; [`spans`](../operate/lake-tables.md#telemetry) |
| Range | `15m`, `1h`, `6h`, `24h`, `7d`, `14d`. A trace you open keeps it | none |

- **API:** `GET /api/traces`, `GET /api/traces/durations`.

### Trace

Route `/traces/{id}`. Where did one request spend its time?

![One trace of a demo run with its waterfall and the span drawer open](../images/3.1.2/screenshots/trace-waterfall.png)

| Part | What it shows | Data from |
|---|---|---|
| Waterfall | Each span of the trace on a time line | `GET /api/traces/{id}`; [`spans`](../operate/lake-tables.md#telemetry) |
| Span drawer | The attributes and the logs of one span | `GET /api/traces/{id}`; [`logs`](../operate/lake-tables.md#telemetry) |
| Run window | The run the trace falls in | `GET /api/experiments/windows`; [`experiment_runs`](../operate/lake-tables.md#the-views) |

A trace keeps the range of the page it came from:
`/traces/{id}?range=15m`. Its link back and the filters of its span drawer
go to the traces of the same range.

- **API:** `GET /api/traces/{id}`, `GET /api/experiments/windows`.

### Metrics

Route `/metrics`. How fast does my service answer, where is that heading, and
did a test push it out of the expected band?

![The panel Odd behaviour and limits of the demo: one service will reach its limit, one answered slower than usual, and a note that the numbers are made up](../images/3.1.4/screenshots/odd-behaviour.png)

![Metrics](../images/3.0/screenshots/metrics.png)

| Part | What it shows | Data from |
|---|---|---|
| Odd behaviour and limits | Which services are not as usual or will reach a limit. Not shown when no [connected tool](../operate/connect-your-tools.md) sends hourly numbers. A demo shows [three made-up services](../guides/odd-behaviour.md#see-it-in-the-demo). See [See odd behaviour early](../guides/odd-behaviour.md) | `GET /api/odd-behaviour`; `outside_series_hourly` |
| Your services | The answer time (p95), the requests a second and the share of errors of a service or one of its routes, from its server spans. The spans of Tumult do not count | `GET /api/metrics/services`, `GET /api/forecast`; [`spans`](../operate/lake-tables.md#telemetry) |
| Show forecast | After the line "now" the chart goes on as dashes, with a band that holds 8 of 10 readings. A sign at each predicted number names the model that made it. See [Forecasting](../guides/forecasting.md#the-numbers-of-a-service) | `GET /api/forecast` |
| What the service did while a test ran | Five runs in the time, each with the band from the readings before it: those that left the band, then the newest. **Look closer** shows the time around the first | `GET /api/forecast/runs` |
| Metric picker | Every metric the lake holds | `GET /api/metrics/catalog`; [`metric_sums`, `metric_gauges`, `metric_histograms`](../operate/lake-tables.md#telemetry) |
| Chart | One metric as a line, area or bar chart, grouped by an attribute if you like, in buckets of `5m`, `1h` or `1d` | `GET /api/metrics/query` |
| Tests in the chart | A thin line where a test began: solid for a pass, dashed for a fail and dotted for no evidence. Tests close together are one line with their count | `GET /api/experiments/windows`; [`experiment_runs`](../operate/lake-tables.md#the-views) |

- **API:** `GET /api/odd-behaviour`, `GET /api/metrics/services`,
  `GET /api/forecast`, `GET /api/forecast/runs`, `GET /api/metrics/catalog`,
  `GET /api/metrics/query`, `GET /api/experiments/windows`.

### Ask

Route `/ask`. What does the lake say to my question? You see the SQL the
question became, and the rows.

![Ask](../images/3.0/screenshots/ask.png)

| Part | What it does | Data from |
|---|---|---|
| Example questions | Six buttons, such as "How many experiments ran?" and "What is the pass rate?". Each has SQL of its own and needs no language model. Case and a last `?` do not matter | `POST /api/ask`; [`run_roots`, `run_completions`](../operate/lake-tables.md#the-views), [`spans`](../operate/lake-tables.md#telemetry) |
| Other questions | Go to a language model, whose SQL is checked before it runs | `POST /api/ask`; the tables of runs and telemetry |
| SQL and rows | The SQL and at most 500 rows | `POST /api/ask` |

What the SQL of the model may do:

| Rule | So that |
|---|---|
| One read, of the tables of runs and telemetry, with no access to files or the network | It cannot change the lake or reach out |
| Tumult checks the plan of the query | It never reads the tables of sign-in or webhooks, such as `users` and `tokens` |
| Only your environments | A scoped user sees no more than on the other pages |
| At most 500 rows, whatever `LIMIT` it holds | An answer stays small |

The model is `KRONIKA_LLM_BASE_URL`, by default a local Ollama, with
`KRONIKA_LLM_MODEL` and `KRONIKA_LLM_API_KEY`. See
[Daemon settings](../operate/daemon-settings.md#reports-and-questions).
When no model answers within 30 seconds, the page says that AI analytics is
not configured and names the settings. The example questions still work.

- **API:** `POST /api/ask`.

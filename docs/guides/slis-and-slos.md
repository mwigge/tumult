---
title: SLIs and SLOs
parent: Run experiments
grand_parent: Guides
nav_order: 3.5
summary: "Find the numbers users feel, set targets for them, and read an outage against DORA"
---

# SLIs and SLOs

An SLI (service level indicator) measures how a service behaves for its
users. An SLO (service level objective) is a target for an SLI over a time
window. This page shows how to find good SLIs, pick a target, spend the
error budget and read an outage against the DORA incident rules.

```mermaid
flowchart LR
    accTitle: From a user journey to an action
    accDescr: Pick a journey users care about. Measure it as an SLI, the good events over the valid events. Set an SLO, a target over a window. What the target leaves is the error budget. Burn-rate alerts watch how fast the budget goes and tell the team when to act.
    journey[A journey users care about] --> sli[SLI: good events over valid events]
    sli --> slo[SLO: a target over a window]
    slo --> budget[Error budget: what the target leaves]
    budget --> alerts[Burn-rate alerts]
    alerts --> act[Act: page, ticket, or slow down changes]
```

## The words

| Word | What it is | Example |
|---|---|---|
| SLI | Good events divided by valid events, from 0 to 100 % | Requests to `GET /orders` that did not fail, of all requests to it |
| SLO | A target for an SLI over a rolling window | 99.5 % over 28 days |
| Error budget | The share of events that may be bad: 100 % minus the target | 0.5 % of the requests in 28 days |
| Burn rate | How fast the budget goes, compared with the speed the target allows | At 1, the budget lasts exactly one window |
| SLA | A promise to a customer, with a penalty | Keep the SLO stricter than the SLA |

## Find the SLIs

Start from what users do, not from what is easy to measure.

1. List the journeys that matter, such as place an order, log in or check
   a payment.
2. For each one, ask what the user sees when it goes wrong. That is the SLI.
3. Write it as good events over valid events. Valid events are the ones the
   SLI judges: leave out health checks and requests the client cancelled.

Pick the SLI by the kind of service:

| Service | SLI | A good event |
|---|---|---|
| Request and answer (API, web page) | Availability | The request did not fail: no error, an HTTP status below 500 |
| | Latency | The answer came within a threshold, such as 300 ms |
| | Quality | The answer was complete, not a fallback |
| Pipeline (batch or stream) | Freshness | The data was updated within a time, such as 10 minutes |
| | Correctness | The output was right for a known input |
| | Coverage | The input was processed |
| Storage | Durability | Data that was written can be read back |

Three methods help you find candidates:

| Method | What it lists | Use it for |
|---|---|---|
| Four golden signals | Latency, traffic, errors and saturation | A first look at any service |
| RED | Rate, errors and duration of each request-driven service | SLIs: errors give availability, duration gives latency |
| USE | Utilisation, saturation and errors of each resource, such as CPU, disk or a pool | Finding the cause. Not SLIs: users do not feel a busy CPU, they feel a slow answer |

In OpenTelemetry, one request is one entry span of the service (span kind
`server`). The attribute `http.route` names the operation and
`http.response.status_code` gives the result. The histogram
`http.server.request.duration` counts the same requests. See
[Send telemetry](send-telemetry.md) to bring them into Tumult.

For storage, test durability with a DR run that measures the data lost, see
[Measure the RPO](objectives.md#measure-the-rpo).

## Let Tumult propose SLIs

Do you not know where to start? Let Tumult read the telemetry it already
holds. For the busiest operations of each service, it proposes an
availability SLI and a latency SLI, each as an SLO with a target the service
meets today. A proposal is a draft: review it before you save it. Tumult
stores nothing.

```mermaid
flowchart LR
    accTitle: How Tumult proposes SLIs
    accDescr: Tumult reads the entry spans or the request histogram of each service. It leaves out health checks and keeps the busiest operations. For each one it proposes an availability SLI and a latency SLI with a target the service meets today. A person reviews each proposal before saving it as an SLO.
    telemetry[Entry spans or request histogram] --> operations[Busiest operations, no health checks]
    operations --> slis[Availability and latency SLIs]
    slis --> target[A target met today]
    target --> review[A person reviews and saves]
```

Ask from the command line, or call `GET /api/slo/suggest` (a viewer may):

```sh
tumult slo suggest --service demo-app --range 7d
```

```text
Proposed SLIs from the telemetry of the last 7d. Each is an SLO to review before you save it.

demo-app in demo
  /orders availability: target 99.5 %, from 9962 good of 10000 events in 7 days
    SLO id: demo-app-demo-orders-availability
    Good: entry spans of service "demo-app" in environment "demo" with operation "/orders" whose status is not Error and whose HTTP status, when set, is below 500
    Valid: entry spans of service "demo-app" in environment "demo" with operation "/orders"
  /orders latency at most 250 ms: target 94 %, from 9530 good of 10000 events in 7 days
    SLO id: demo-app-demo-orders-latency
    Good: entry spans of service "demo-app" in environment "demo" with operation "/orders" that took at most 250 ms
    Valid: entry spans of service "demo-app" in environment "demo" with operation "/orders"
```

With `--json`, each proposal also has its SLO in the `slo` field, in the
shape of the SLO file. The rules:

| Step | Rule |
|---|---|
| Events | The entry spans of each service: spans of kind `server` or `consumer`. On a day when a service sent neither, its root spans count instead, but not the root of a Tumult run. A service that sends the histogram `http.server.request.duration` with an `http.route` is read from the histogram instead |
| Operations | The `http.route` of a span or point, else the span name. Each service and environment is proposed apart |
| Health checks | Left out: an operation with the word `health`, `healthz`, `healthcheck`, `livez`, `readyz`, `liveness`, `readiness` or `ping` in it, in any case |
| Busiest | The operations with the most events, until they carry 90 % of the events of the service |
| Availability | Good: the span status is not an error, and the HTTP status, when set, is below 500. A 404 is the fault of the client, so it is good |
| Latency | Good: the request took at most a threshold. The threshold is the 95th percentile rounded up to 100, 200, 250, 300 or 500 ms, 1, 2, 2.5, 3 or 5 s, and so on up to 50 s. For a histogram it is the bound of a bucket. Above 50 s, or above the last bucket, there is no latency SLI |
| Target | The SLI of each UTC day. Take the day at the 10th percentile and round it down to 99.9 %, 99.5 % or 99 %, else to a whole percent. Below 1 % there is no SLI |
| Window | 28 days, with no alert yet. Add the alerts when you review it |
| Notes | `few_days` when the events cover fewer than 7 days, `few_events` when there are fewer than 1,000. Check the target again later |

The events of a proposal are counted the way the daemon counts the days of
a saved SLO, so the numbers do not change when you save it. Spans and
histogram points that name an environment are proposed in that
environment. A caller with environment scopes gets the proposals of its own
environments only.

Tumult keeps the `service.name` of a metric point from version 3.0.10 on.
Points stored before name no service, so the proposer reads the spans of
that time.

## Pick a target and a window

- Use a rolling window of 28 days. Four whole weeks hold each weekday four
  times, so the quiet weekends do not move the result.
- Set a target you meet today. Look at the SLI of each day in the last weeks
  and pick a value at or below a normal bad day. Raise it later.
- Each extra nine costs a lot. The budget below is in minutes of full
  outage in 28 days, when traffic is even.

| Target | Error budget in 28 days | One outage of 2 h uses |
|---|---|---|
| 99 % | 6 h 43 min | 30 % of the budget |
| 99.5 % | 3 h 22 min | 60 % |
| 99.7 % | 2 h 1 min | 99 % |
| 99.9 % | 40 min | 3 budgets |

## Spend the error budget

The budget is there to be used: for releases, maintenance and experiments.
Agree in advance what the team does when it runs low, for example stop risky
releases and fix reliability first. This is the error budget policy.

A chaos experiment spends budget on purpose. Keep its blast radius small,
and stop it when the service suffers too much, with a
[guard](experiment-format.md#guards-and-controls).

## Alert on the burn rate

The burn rate is the error share seen divided by the budget (1 minus the
target). An alert fires when the burn rate is above its limit over both of
its windows. The long window shows the problem is real. The short window
shows it is still going on.

| Alert | Budget used | Long window | Short window | Burn rate |
|---|---|---|---|---|
| Page | 2 % | 1 h | 5 min | 14.4 |
| Page | 5 % | 6 h | 30 min | 6 |
| Ticket | 10 % | 3 days | 6 h | 1 |

These rates are for a 30-day window. For another window, the burn rate is
the budget used times the SLO window, divided by the long window.

The rate sets how soon you know. At 99.9 %, a full outage burns at 1,000 and
pages in about 1 minute. When 2 % of the requests fail, it burns at 20 and
pages after about 43 minutes.

Burn-rate alerts are the alert thresholds of DORA Art. 10(2) and the early
warning indicators of Art. 17(3)(a). The [DORA score](dora-score.md#slo-rows-and-pillar-s)
has a row for each, and its pillar S reads how each active SLO met its
target. The evidence drawer of each row lists the SLOs it read and links
their pages.

## How Tumult counts the events of a day

The daemon counts the events of each SLO one UTC day at a time and keeps
each day in the lake. A window adds up its days, so it does not depend on
how long the lake keeps the spans.

```mermaid
flowchart LR
    accTitle: How a day of an SLO is counted
    accDescr: The daemon reads the spans or the histogram of the service for each UTC day of the window on a read-only connection. It counts the valid events and the good ones, and the writer stores a day the lake does not hold, or a day that now has more valid events. The window of the SLO adds up its days, and the evaluation gives the attainment, the budget left and the burn rates.
    telemetry[Spans or histogram of the service] --> count[Count one UTC day]
    count --> day[(One row a day in slo_daily)]
    day --> window[The window adds up its days]
    window --> result[Attainment, budget left, burn rates]
```

| What | How |
|---|---|
| Valid events from spans | The entry spans of the service: spans of kind `server` or `consumer`. On a day when the service sent neither, its root spans count instead |
| Valid events from a histogram | The requests each point of the histogram counts, for the `service.name` of the SLO. A point is read on its own, not as a running total |
| Operation | The `http.route` of the span or point, else the span name. With `operations` in the file, only those count |
| Environment | With `environment` in the file, only the events of that environment count |
| Good, availability | The span status is not an error, and the HTTP status code, when there is one, is below `http_status_below` |
| Good, latency | The span took at most `threshold_ms`. For a histogram, the requests of each bucket whose upper bound is at most the threshold. The bounds are in seconds, as OpenTelemetry measures durations |
| When | At start, 10 minutes after each UTC midnight, so late spans are in, and once an hour. Each pass counts every day of the window. A save or a decision in Krönika that adds a version counts its window at once |
| Which SLOs | The newest version of each SLO, a draft or active. A retired SLO is no longer counted |

The lake keeps one row a day for each version of an SLO. A day without
events is kept as 0 of 0. A new version counts its window again from the
spans still in the lake.

Telemetry can come late: a collector sends a backlog, you import old
spans, or you save an SLO before its service sends telemetry. Each pass
counts the days of the window again. A day that now has more valid events
than the lake holds takes the new count, within the hour. A count with the
same or fewer valid events changes nothing, so a day keeps its events when
its spans are gone. You never need to recount by hand.

## How attainment and burn are computed

Over the valid events of a window:

| Number | Sum | Example: 995 good of 1,000, target 99 % |
|---|---|---|
| Attainment | good / valid | 99.5 % |
| Error budget | (1 - target) x valid: the bad events the target allows | 10 bad events |
| Budget left | 1 - bad / error budget, from 100 % down to 0 % | 5 bad of 10: 50 % |
| Burn rate | (bad / valid) / (1 - target) | 0.5 |

- The SLO window is the last `window_days` days. When the data is shorter
  than the window, the sums use the days there are.
- A budget that is spent more than once shows 0 % left, never less.
- A window with no valid event has no attainment and no budget. It is never
  a met SLO.
- An alert fires when the burn rate of its long window and that of its
  short window are both at or above its `burn_rate`. A window with no event
  burns nothing.
- Days cannot tell a window shorter than a day. On the daily counts of the
  lake, an alert with a short window of 6 h cannot be read. On the samples
  of a run, every window can.

## Define and follow SLOs in Krönika

Krönika has a page for the SLOs of the lake. An operator defines an SLO,
an approver activates it, and everyone follows it.

![The SLOs page: each SLO with its attainment, error budget left and burn rate](../images/3.0/screenshots/slos.png)

The demo of `make demo` has three SLOs of the service `api-worker` to look
at, on 14 days of made-up requests with one bad day:

| SLO | Status | What it shows |
|---|---|---|
| Jobs are accepted | active | Met, with about a quarter of the error budget left |
| Jobs are accepted within 300 ms | active | Met, but the bad day spent nearly all of the budget |
| The status of a job answers | draft | Its target is stricter than the service meets. Sign in as `bob` to activate or retire it |

### Define an SLO

Open **SLOs** in the sidebar and choose **New SLO**. The page walks the
method of this guide in five steps:

1. **Start from.** Pick a proposal of the telemetry, as in
   [Let Tumult propose SLIs](#let-tumult-propose-slis), or a blank SLO.
2. **SLI.** The service, the environment, the kind (availability or
   latency), where the events come from, the operations and what makes an
   event good.
3. **Target and window.** The page shows the error budget as a time, so
   you see what a target costs.
4. **Alerts and DORA.** The criticality, the function the service supports,
   the user journey, and the two alerts this guide teaches: a page and a
   ticket.
5. **Name and review.** Give the SLO an id and a name, then **Check the
   SLO**. The page shows the file, or the rule the SLO breaks. When the
   lake keeps an SLO of the same id, the check says so: a save adds a new
   draft version of it. **Save as draft** saves the file as it stands at
   the check.

![The new SLO page, with a proposal picked and the file checked](../images/3.0/screenshots/slos-new.png)

To change a saved SLO, choose **Edit** on its page. The flow opens with
the fields of the SLO, and a save adds a new draft version. To use a
retired SLO again, choose **Bring back as draft** on its page.

### The SLO file

The flow writes this file, and `POST /api/slos` takes the same keys as
JSON:

```yaml
id: orders-availability     # lower-case groups joined by '-', at most 63 characters
name: Orders answer
service: demo-app           # the service.name of the telemetry
environment: demo           # optional: else every environment
function: cif-0042          # optional: the ict.entity.id of the function it serves
journey: place an order     # optional
sli:
  kind: availability        # availability or latency
  source: spans             # spans or metric
  metric: http.server.request.duration  # with source: metric only
  operations: [/orders]     # the http.route, else the span name; none means every entry operation
  good:
    http_status_below: 500  # availability; latency takes threshold_ms
objective:
  target: 0.995             # above 0 and below 1
  window_days: 28           # 1 to 90
criticality: major          # blocking, major or minor
alerting:
  - name: page
    long: 1h
    short: 5m
    burn_rate: 14.4         # at most 1 / (1 - target)
```

An operation is the `http.route` of a span, such as `/orders`, and not
the method with it. A span without a route counts by its name, such as
`GET /orders`. So `GET` and `POST` of one route share one operation, and an
SLO of that route counts both. The proposals of the New SLO page show the
operations of the telemetry as Tumult reads them. When the operations of
an SLO match no event of its window, its page says so.

### Export and import OpenSLO

[OpenSLO](https://github.com/OpenSLO/OpenSLO) is a file format for SLOs.
`tumult slo export` writes an SLO file as one OpenSLO v1 document, and
`tumult slo import` reads one back as an SLO file:

```bash
tumult slo export orders.slo.yaml --openslo --out orders.openslo.yaml
tumult slo import orders.openslo.yaml --openslo --out orders.slo.yaml
```

The document has a `ratioMetric` indicator of type `Tumult`. The parts
OpenSLO has no field for (environment, function, journey, criticality and
alerts) are annotations under `tumult.rs/`. An import reads that subset
and nothing more: it refuses any other part, and names it. Neither command
opens the lake or asks the daemon.

### Activate an SLO

A saved SLO is a draft. An approver activates it, so it counts for DORA.
Every step that changes the SLO or its status is a new version, and the
lake keeps them all.

| Request | From a draft | From an active SLO | From a retired SLO |
|---|---|---|---|
| Save the same SLO | no change | no change | a new draft |
| Save a changed SLO | a new draft | a new draft | a new draft |
| Activate | active | no change | refused: save it again first |
| Retire | retired | retired | no change |

- The person who saved a draft may not activate it. Another approver does.
  While the daemon has no user, one open identity saves and activates.
- A change to an active SLO is a draft until an approver activates it
  again. Until then the SLO does not count for DORA.
- A step that changes nothing adds no version, so a retry is safe.

The newest version is the SLO. What each part of Tumult reads:

| Part | Draft | Active | Retired |
|---|---|---|---|
| The day job counts its days | yes | yes | no |
| A run the daemon starts may name it | yes | yes | no |
| The [DORA score](dora-score.md) counts it | no | yes | no |
| The Star Map shows it | yes | yes | no |

### Follow an SLO

The window of an SLO is its `window_days` days up to the last complete UTC
day. The list shows, for each SLO, its status, its target, the attainment
over the window, the error budget left, the burn rate of the last day and
the [test advice](#test-advice). The advice is a chip with the band in
words. Point at it to read the reason.

<!-- Screenshot to come: docs/images/3.0/screenshots/slos-advice.png, the
list of SLOs with the column Test advice. -->

The page of one SLO adds:

- the error budget as a time, and the burn rate of the whole window;
- the test advice under the numbers: the band and its reason. The button
  **Test this SLI** opens the experiments whose objectives named the SLO.
  When no run named it yet, the button opens
  [Name the SLO in an objective](#name-the-slo-in-an-objective);
- **Tests of this SLO**: the runs that named the SLO, newest first. Each
  row has the date, the experiment, the verdict with how the run ended,
  the band at start and the budget the run burned. A row opens its run.
  With no run, the panel says to name the SLO in an experiment objective
  with `slo: <id>`, and links this guide. You see only the runs of the
  environments of your scopes;
- the good and valid events of each day of the window;
- its alerts, and what each says now. An alert fires when both of its
  windows burn at its rate. Days cannot tell a window under a day, so the
  page reads the long window. When it burns below the rate, the alert is
  quiet. When it burns at the rate or faster, the page says the alert may
  fire, with the burn rate of the long window. An alert whose long window
  is under a day, such as a page of 1h and 5m, needs counts finer than a
  day;
- the file, and every version with who saved it and when;
- a warning when the SLO names operations and no event of its window has
  one of them, with the entry spans the service sent with other
  operations.

An approver activates or retires the SLO on its page. An operator edits
it, or brings a retired SLO back as a draft.

![The page of one SLO: its numbers, its days, its alerts and its versions](../images/3.0/screenshots/slo-detail.png)

<!-- Screenshot to come: docs/images/3.0/screenshots/slo-tests.png, the
page of one SLO with its test advice, the button Test this SLI and the
table Tests of this SLO. -->

<!-- Screenshot to come: docs/images/3.0/screenshots/slo-no-tests.png, the
page of an SLO that no run named, with the panel that says how to name it.
-->

On the [Star Map](star-map.md), each SLO in use is a node that measures
its service, and the service counts its SLOs. The drawer of an SLO node
shows its status, its objective, the attainment and the error budget left,
as its page does, and links the page.

## Test advice

The error budget tells you how hard you may test an SLO now. Tumult reads
the budget left of the window of the SLO and the burn rate of its last
day, and gives a band with a reason in plain words.

| Band | When, by default | What to do |
|---|---|---|
| room | 50 % or more of the budget is left, and the last day burns at 1 or less | Chaos and load tests on this SLI are affordable |
| care | Under 50 % is left, or the last day burns at over 1 | Test with care: a small blast radius, off peak |
| protect | Under 20 % is left | Run only safe tests, and fix reliability first |
| freeze | The budget is spent, or the last day burns at 14.4 or more | Inject no fault in this environment, and only verify fixes |

The burn rate is that of the last whole day, because the lake counts the
events of an SLO by the day. So a bad day freezes the SLO even when most
of the budget of the window is left. A last day with no event burns
nothing. The burn rate of the whole window does not set the band: the
budget left already says what it says. `tumult slo check` reads the
events of one run, and the last day holds the whole run.

Freeze wins over protect, and protect wins over care. A window with no
event has no budget to read, so it has no band. A retired SLO is no
longer in use, so it has no band either, and the reason says it is
retired.

Where you find the advice:

- The list of SLOs in Krönika shows the band of each SLO, and the page of
  one SLO shows the band with its reason. See
  [Follow an SLO](#follow-an-slo).
- `GET /api/slos` and `GET /api/slos/{id}` give `test_advice` for each
  SLO: `band`, `reason`, `budget_left` and `burn_rate`.
- `tumult slo check` prints a line `Test advice:`, and `--json` gives the
  same `test_advice`. The check reads the events of one run, so its advice
  is what that run alone says.
- A run that names an SLO keeps the band the SLO had when the run started,
  so the evidence says why the test ran then. The journal keeps it as
  `advice_at_start` in the `slo_impacts` entry, and the lake as
  `run_slo_impacts.band_at_start`. With `TUMULT_DAEMON_URL` set,
  `tumult run` asks that daemon for the band before its first step, on
  `GET /api/slos/{id}` with the token of `TUMULT_DAEMON_TOKEN`. This is how
  a run of the learn labs keeps the band Krönika gives. Without a daemon,
  it reads the lake at `TUMULT_LAKE_PATH`. When it cannot, because the
  daemon does not answer or keeps no such SLO, or there is no lake, the run
  keeps no band, says why in a notice, and runs. The MCP tool
  `tumult_run_experiment` asks the daemon of `TUMULT_DAEMON_URL` for the
  band the same way, and without a daemon it reads the lake of its store
  path. When it cannot, it logs why, and the run runs.
- A GameDay does the same for each of its runs. `tumult gameday run` and
  the MCP tool `tumult_gameday_run` read the band of each SLO a run of the
  day names before the first step of the day, and the journal of each run
  keeps it.
- When the daemon refuses the token, the notice names
  `TUMULT_DAEMON_TOKEN`. When it answers that it has no such SLO, the SLO
  is missing, or it is outside the scopes of the token.

### Set your own thresholds

Each key of the `policy` block of the SLO file is optional:

```yaml
policy:
  room_budget_left: 0.5     # room from this budget left
  protect_budget_left: 0.2  # protect under this budget left
  care_burn_rate: 1         # care over this burn rate
  freeze_burn_rate: 14.4    # freeze from this burn rate
  freeze_holds: false       # hold a scheduled or autopilot run in freeze
```

- A budget threshold is a share above 0 and at most 1.
  `protect_budget_left` is below `room_budget_left`.
- A burn rate is above 0. `care_burn_rate` is below `freeze_burn_rate`.
- An export to OpenSLO keeps the block in the annotation
  `tumult.rs/policy`.

### A run in freeze

A run that a person starts is never held: from the CLI, Krönika, the API
or MCP. In freeze, `tumult run` warns, and then runs:

```text
warning: the SLO orders-availability is in freeze: The error budget is spent: inject no fault in this environment and only verify fixes. The run starts: a run you start is never held.
```

A scheduled run is held when an SLO it names is active, in freeze, and the
policy of that SLO sets `freeze_holds: true`. The daemon does not start it,
moves the schedule to its next time, and logs the event `schedule.run.held`
with the SLO and its budget left. Without `freeze_holds`, the scheduled run
starts. A draft SLO holds no run.

The autopilot gate holds a run the same way. A tier T3 run runs that gate
again when it is approved. When an SLO the run names holds it, the approval
is refused with the rule `slo.no_freeze_hold` and a `reason` that names the
SLO, and the run keeps waiting. The daemon logs the event
`approval.run.held`. Only break-glass starts the run then. An MCP autopilot
playbook is never held: it takes no SLO, so one that names an SLO is refused
before its first step.

### An example

The SLO `orders-availability` has a target of 99.5 % over 28 days. Its
window holds 100,000 events, and 450 of them were bad. The target allows
500, so 10 % of the budget is left. Its last day held 4,000 events, and 18
of them were bad, so the burn rate of the last day is 0.9:

```json
{
  "band": "protect",
  "reason": "10 % of the error budget is left, under 20 %: run only safe tests and fix reliability first.",
  "budget_left": 0.1,
  "burn_rate": 0.9
}
```

So run only safe tests on it for now, such as a run with probes and no
fault, and fix what spends the budget first.

To follow the advice step by step in the demo, from the band of an SLO to
the DORA evidence of the run, do the tour lesson
[From SLO to DORA](../get-started/tour-slo-to-dora.md). The whole path,
with an example in the demo and one in the lab, is on
[From SLO to DORA evidence](../concepts/slo-to-dora-evidence.md).

## Use an SLO in a run

A run lasts minutes and an SLO weeks. A run never shows that an SLO is met.
It shows what a fault costs. Write the SLO as an [objective](objectives.md)
of the run:

| SLO | Objective of the run |
|---|---|
| Availability of 99.5 % | `during.error_rate`, `lte`, `0.005` |
| Latency of 300 ms | `probe.<name>.p95_ms`, `lte`, `300`. Under load: `load.latency_p95_ms` |
| Durability | `probe.<name>.lost_s`, `lte`, the RPO |

### Name the SLO in an objective

Give the objective the id of the SLO in `slo`, and give the run the SLO
file with `--slo`:

```toon
nfr[1]:
  - id: orders-up
    kind: error_rate
    metric: probe.orders.error_rate
    operator: lte
    threshold: 0.005
    slo: orders-availability
```

```sh
tumult run orders-down.toon --slo orders.slo.yaml
```

A run that names an SLO that no `--slo` file holds stops before its first
step. It says which objective names which SLO. An SLO file that is not
valid stops the run too. An SLO file that no objective names gets a
notice, and the journal says nothing about it.

### Which runs take an SLO

Each way to run gets its SLOs in one place. Each checks every SLO its
objectives name before the first step, or before the first experiment of a
GameDay.

| Run | Where its SLOs come from | An SLO it does not have |
|---|---|---|
| `tumult run` | `--slo <file>`, once for each SLO | Refused before the first step |
| `tumult gameday run` | `--slo <file>`, for every experiment of the GameDay | Refused before the first experiment |
| MCP `tumult_run_experiment` and `tumult_gameday_run` | `slo_paths`, a list of SLO files in the workspace | Refused before the first step or experiment |
| A daemon run from Krönika, the API or a schedule, and a daemon GameDay | The SLOs the lake keeps, a draft or active | Refused by validate, by the dry run and by `POST /api/runs`, and when the run or the GameDay starts |
| An MCP autopilot playbook | None | Refused before the first step |

The daemon has its own words for a retired SLO: save it again as a draft to
use it in a run. For an id the lake does not keep, save the SLO first.

A run on your machine reads SLO files, not the lake: the daemon holds the
lake while it runs. To use an SLO saved in Krönika, copy its file from the
page of the SLO.

### What the run cost the SLO

The run reads its probe samples as the events of the SLO, by the same rule
as `tumult slo check`. It reads the samples of the probes of the
objectives that name the SLO (`probe.<name>.p95_ms` reads `<name>`).
Without one, it reads the probes the operations of the SLO name, and
without those every sample. The journal keeps a block `slo_impacts` with
one entry for each SLO:

| Field | What it says |
|---|---|
| `bad_events`, `valid_events` | The samples read, and how many of them were bad |
| `burn_rate` | How fast the run spent the budget, compared with the speed the target allows |
| `budget_burned` | The share of the budget of one window the run spent: the burn rate, times the time the samples cover, divided by the window. Above 100 % when the run alone spent more than a window allows |
| `downtime_seen_s` | From the first bad sample to the first good one after the last bad one. It counts only when the share of bad samples in that time is above what the target allows, so a lone error is no outage |
| `rts` | The outage read against RTS 2024/1772, see below |
| `advice_at_start` | The [test advice](#test-advice) of the SLO when the run started, when the run could read it |

For example, a 10-minute run with 5 minutes of full outage burns a 99.9 %
SLO at 500. Over a 28-day window that spends 12 % of the budget.

The summary that `tumult run` prints has one line for each SLO, such as
`SLO orders-availability: 6 of 7 events bad, budget burned 0.02 %`. The
[report](cli-reference.md#tumult-report) of the run has a section
"SLO budget", and the page of the run in Krönika has a panel of the same
name. When the run kept the test advice of an SLO, the panel has the
column "Band at start". A journal without it shows the panel as before.
The lake keeps one row of `run_slo_impacts` for each SLO, with the band at
the start in `band_at_start`, and `nfr_verdicts.slo_id` names the SLO of
each objective. A purge of the run removes them with it. The page of the
SLO lists the run among its tests, and `GET /api/slos/{id}/runs` gives
them.

![The panel SLO budget of a run page with the column Band at start](../images/3.0/screenshots/run-slo-band.png)

## Check an SLO against a run

`tumult slo check` judges the target of an SLO file on the probe samples of
one run. It needs no daemon and opens no lake, so it works in a CI job or a
lab.

```sh
tumult slo check orders.slo.yaml --journal run.journal.toon
```

```text
SLO orders-availability: availability, target 90 % over 28 days
Read 10 samples of the probes orders
Attainment: 90 % (9 good of 10)
Error budget left: 0 %
Burn rate: 1
Test advice: freeze. The error budget is spent: inject no fault in this environment and only verify fixes.
Alert page: burn rate 1 over the last 1h and 0 over the last 5m, fires at 5: not firing
Target met by this run: 90 % is at or above 90 %
```

With `--json`, the check prints the same numbers as one JSON object, with
`test_advice` as the SLO API gives it.

- Each probe sample of the run is one event. An availability event is good
  when the sample passed. A latency event is good when the sample took at
  most `threshold_ms`.
- A run has no routes, so the probe stands in for the operation. The check
  reads the probes by the same rule as the run:
  1. the probes you name with `--probe`, once for each;
  2. else the probes of the objectives that name the SLO, as the journal
     keeps them;
  3. else the probes with the names of the `operations` of the file;
  4. with no `operations` in the file, every probe.

  So an SLO saved in Krönika, whose operations are routes such as
  `/orders`, reads the same samples in the check as in the run that named
  it.
- The windows end at the end of the run. A run is shorter than the SLO
  window, so the result is what this run did, not the SLO over its window.

| Exit code | When |
|---|---|
| `0` | The events of the run meet the target |
| `1` | They miss the target, or a file cannot be read or is not valid |
| `4` | The run has no sample of the probes the SLO reads |

### SLOs in the learn labs

Each lab target has one SLO file, and the labs check each run against it
with `tumult slo check`. The verdict of the run shows the result in words,
and the checks of a lesson can read it (`slo_check.result`). A lesson that
breaks a promise on purpose misses the SLO too; its own checks decide
whether it is done.

| Lab | SLO file | Probe of each event |
|---|---|---|
| Chaos lab | `chaos-lab/agent/slos/teaching-api.slo.yaml` | `steady` |
| Performance lab and resilience lab | `perf-lab/perflab/slos/checkout.slo.yaml` | `checkout` |
| DR lab | `dr-lab/drlab/slos/orders.slo.yaml` | `orders-app` |

The demo stack saves the three in Krönika, in the environment `lab`, for
the functions of Tumult Learning Lab, and the user `reviewer` activates
them. To set the SLO of the shop
step by step, from its journey to what a run costs it, do the lesson
[Set an SLO and spend its budget](../get-started/perf-lesson-slo.md).

## Read an outage against RTS 2024/1772

Under DORA, a financial entity classifies its ICT incidents with the rules
of RTS 2024/1772 (Commission Delegated Regulation (EU) 2024/1772). It must
report a major incident. An SLO helps you see how close an outage comes to
the thresholds. It does not classify the incident: that stays with the firm.

An incident is major when it affected critical services and one of two
conditions holds (Art. 8(1)):

- (a) the threshold of Art. 9(5)(b) is met: a successful, malicious and
  unauthorised access that may lead to data losses, or
- (b) the thresholds of two or more other criteria of Art. 9(1) to (6) are
  met.

Critical services are ICT services that support critical or important
functions (Art. 6(a)). The criteria and their thresholds:

| Article | Criterion | The threshold is met when, in short |
|---|---|---|
| 9(1) | Clients, financial counterparts and transactions | Over 10 % of the clients of the service, or over 100,000 clients, are affected, or another limb such as the transactions holds |
| 9(2) | Reputation | For example, the media report it or clients complain again and again |
| 9(3) | Duration and service downtime | The incident lasts over 24 h, or a service that supports critical or important functions is down over 2 h |
| 9(4) | Geographical spread | It has an impact in two or more Member States |
| 9(5) | Data losses | It harms the availability, authenticity, integrity or confidentiality of data in a way that hurts the business or its compliance, or (b) the malicious access above |
| 9(6) | Economic impact | Costs and losses are over EUR 100,000 |

**Downtime over 2 hours and duration over 24 hours are one criterion.**
Both are limbs of Art. 9(3), and meeting both still counts once. So a long
outage alone is not a major incident. Art. 8(1)(b) needs a second
criterion, such as the clients of Art. 9(1).

Downtime counts from when the service is fully or partially unavailable to
its users until it is back at its level before the incident (Art. 3(2)). One
way to read partial: the error share is above what the target allows.

A run gives the times to add up:

| Time | Where it comes from |
|---|---|
| Time to detect | When the first burn-rate alert of the SLO would fire at the error share of the outage: the burn rate of the alert, times its long window, divided by the burn rate of the outage |
| Time to act | The time your team needs to start the fix. The reading takes 15 minutes and always shows it |
| Time to recover | The downtime the run saw on the samples the SLO reads, from the outage seen to the recovery seen |

When the sum passes 2 hours, say it like this: handled as fast as in this
run, the fault would meet the duration and downtime criterion, which is 1
of the 2 criteria Art. 8(1)(b) needs. Never call a run a major incident.
Whether a real incident is major also depends on the clients, data, costs
and spread, and a run measures none of them. Client numbers come from the
business: mark a guess as an estimate.

### The RTS 2024/1772 preset

A run that [names an SLO](#name-the-slo-in-an-objective) reads each outage
it saw against the preset. The preset is data in Tumult: each limb of Art.
9(3) with its paragraph, its limit and the services it holds for.

| Limb | Met when the time is longer than | Holds for |
|---|---|---|
| Art. 9(3)(a), duration | 24 hours | Every service |
| Art. 9(3)(b), service downtime | 2 hours | A service that supports critical or important functions: the target of the run has `criticality: critical` or `criticality: important` |

For each limb the reading gives the time left to act: the limit, less the
time to detect and the time to recover. The limb is met when the team
needs longer than that. The criterion is met when one limb is met.

For example, a run takes the orders database of a critical service down
for 1 h 50 min. The page alert of a 99.9 % SLO would fire after 52 s. With
15 minutes to act the outage lasts 2 h 6 min, so the downtime limb is met:
the team had 9 min 8 s to act, not 15 minutes.

The reading cannot always tell:

- When no alert of the SLO would fire at the error share of the outage,
  nothing detects it, so the run cannot tell how long it would last.
- When the target of the run names no criticality, the downtime limb may
  not hold. An outage shorter than both limits still meets neither.

The report and the page of the run show the reading below the SLO budget,
with the sentence above. The block `rts` of `slo_impacts` in the journal,
and `rts_json` in the lake, keep it.

## Sources

- Google SRE book: [Service level objectives](https://sre.google/sre-book/service-level-objectives/)
  and [Monitoring distributed systems](https://sre.google/sre-book/monitoring-distributed-systems/)
- Google SRE workbook: [Implementing SLOs](https://sre.google/workbook/implementing-slos/),
  [Alerting on SLOs](https://sre.google/workbook/alerting-on-slos/) and
  [Error budget policy](https://sre.google/workbook/error-budget-policy/)
- [The RED method](https://grafana.com/blog/2018/08/02/the-red-method-how-to-instrument-your-services/)
  and [the USE method](https://www.brendangregg.com/usemethod.html)
- [OpenSLO](https://github.com/OpenSLO/OpenSLO), a file format for SLOs
- [RTS 2024/1772](https://eur-lex.europa.eu/eli/reg_del/2024/1772/oj) and
  [DORA](https://eur-lex.europa.eu/eli/reg/2022/2554/oj) on EUR-Lex

## Next

- [Objectives](objectives.md): the numbers a run must meet.
- [DORA score](dora-score.md): coverage per article and a 1 to 5 level.
- [Disaster recovery](disaster-recovery.md): test that a system comes back
  in time.
- [Set an SLO and spend its budget](../get-started/perf-lesson-slo.md): a
  lesson of the performance lab that walks the method on a small shop.
- [From SLO to DORA in the tour](../get-started/tour-slo-to-dora.md): read
  the advice, run the test and find it in the DORA evidence.
- [From SLO to DORA evidence](../concepts/slo-to-dora-evidence.md): the
  whole path from the error budget to the DORA rows, OSCAL and the testing
  year report.

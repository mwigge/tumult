---
title: SLIs and SLOs
parent: Run experiments
grand_parent: Guides
nav_order: 3.5
has_children: true
summary: "Find the numbers users feel, set targets for them, and read an outage against DORA"
---

# SLIs and SLOs

An SLI (service level indicator) measures how a service behaves for its
users. An SLO (service level objective) is a target for that SLI over a
window of days. This part of the guide is the reference: the data, the
rules and the numbers. To walk the path one step a page, follow
[From SLI to DORA](../sli-to-dora/index.md).

## The data of an SLO

![The data of an SLO: the SLO file is saved as a version in slo_definitions. The day job counts the telemetry of each day into slo_daily. The window sums give the attainment, the budget and the burn rate, and the test advice. A run that names the SLO stores what it cost in run_slo_impacts, which the DORA evidence cites](../images/3.0/diagrams/model-slo.svg)

| Thing | Where it lives | One row or entry is | Read more |
|---|---|---|---|
| SLO file | YAML file, or the JSON of `POST /api/slos` | One SLO | [Write and activate an SLO](slo-define.md#the-slo-file) |
| `slo_definitions` | Lake table | One version of one SLO | [Write and activate an SLO](slo-define.md#the-tables-of-an-slo) |
| `slo_daily` | Lake table | The good and valid events of one SLO version on one UTC day | [How an SLO is counted](slo-counting.md) |
| Test advice | Worked out on each read, never stored for an SLO | A band (room, care, protect, freeze) and a reason | [Read the test advice](slo-test-advice.md) |
| `slo_impacts` | Journal of a run | What the run cost one SLO | [Use an SLO in a run](slo-in-a-run.md#what-the-run-cost-the-slo) |
| `run_slo_impacts` | Lake table | The same, one row a run and SLO | [Use an SLO in a run](slo-in-a-run.md#what-the-run-cost-the-slo) |
| `nfr_verdicts.slo_id` | Lake column | The SLO an objective of a run names | [Objectives](objectives.md) |

## The words

| Word | What it is | Example (the demo SLO `api-worker-jobs-availability`) |
|---|---|---|
| SLI | Good events divided by valid events, from 0 to 100 % | Requests to `/jobs` that did not fail, of all requests to `/jobs` |
| SLO | A target for an SLI over a rolling window | 99.5 % over 28 days |
| Error budget | The bad events the target allows: 100 % minus the target | 0.5 % of the requests in the window |
| Burn rate | How fast the budget goes, compared with the speed the target allows | 0.67 on the last day: the budget lasts longer than the window |
| Test advice | How hard you may test the SLO now | `care` |
| SLA | A promise to a customer, with a penalty. Tumult does not keep it | Keep the SLO stricter than the SLA |

![The SLOs page of the demo: three SLOs of api-worker with their attainment, budget left, burn rate of the last day and test advice](../images/3.0/screenshots/slos.png)

## Alert on the burn rate

An alert fires when the burn rate is at or above its limit over both of
its windows. The long window shows the problem is real. The short window
shows it is still going on. These are the alerts of the Google SRE
workbook, for a 30-day window:

| Alert | Budget used | Long window | Short window | Burn rate |
|---|---|---|---|---|
| Page | 2 % | 1 h | 5 min | 14.4 |
| Page | 5 % | 6 h | 30 min | 6 |
| Ticket | 10 % | 3 days | 6 h | 1 |

For another window, the burn rate is the budget used times the SLO window,
divided by the long window. The rate sets how soon you know:

| SLO | What goes wrong | Burn rate | The page alert (14.4 over 1 h) fires after |
|---|---|---|---|
| 99.9 % | Every request fails | 1,000 | 52 s |
| 99.9 % | 2 % of the requests fail | 20 | 43 min |
| 99.5 % | 1 % of the requests fail | 2 | never: 2 is under 14.4. The ticket fires |

Burn rate alerts are the alert thresholds of DORA Art. 10(2) and the early
warning indicators of Art. 17(3)(a). The [DORA score](dora-slo-rows.md#slo-rows-and-pillar-s)
has a row for each, and its pillar S reads how each active SLO met its
target.

## The pages of this guide

| Task | Page |
|---|---|
| <a id="find-the-slis"></a><a id="let-tumult-propose-slis"></a>Find the SLIs, and let Tumult propose them from your telemetry | [Find and propose SLIs](slo-propose-slis.md) |
| <a id="define-and-follow-slos-in-krönika"></a><a id="define-an-slo"></a><a id="the-slo-file"></a><a id="export-and-import-openslo"></a><a id="activate-an-slo"></a><a id="follow-an-slo"></a>Write the SLO file, save it, activate it, follow it, move it to OpenSLO | [Write and activate an SLO](slo-define.md) |
| <a id="how-tumult-counts-the-events-of-a-day"></a><a id="how-attainment-and-burn-are-computed"></a>See how a day is counted and how the attainment, the budget and the burn rate come out | [How an SLO is counted](slo-counting.md) |
| <a id="spend-the-error-budget"></a><a id="test-advice"></a><a id="set-your-own-thresholds"></a><a id="a-run-in-freeze"></a><a id="an-example"></a>Know how hard you may test an SLO now, and when a run is held | [Read the test advice](slo-test-advice.md) |
| <a id="use-an-slo-in-a-run"></a><a id="name-the-slo-in-an-objective"></a><a id="which-runs-take-an-slo"></a><a id="what-the-run-cost-the-slo"></a><a id="check-an-slo-against-a-run"></a><a id="slos-in-the-learn-labs"></a>Name an SLO in a run, read what the run cost it, check a run with `tumult slo check` | [Use an SLO in a run](slo-in-a-run.md) |
| <a id="read-an-outage-against-rts-20241772"></a><a id="the-rts-20241772-preset"></a>Read the outage of a run against the major incident rules of RTS 2024/1772 | [Read an outage against RTS 2024/1772](slo-rts-outage.md) |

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
- [Set an SLO and spend its budget](../get-started/perf-lesson-slo.md): a
  lesson of the performance lab on a small shop.
- [From SLO to DORA in the tour](../get-started/tour-slo-to-dora.md): read
  the advice, run the test and find it in the DORA evidence.

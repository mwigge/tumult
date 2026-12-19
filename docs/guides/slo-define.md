---
title: Write and activate an SLO
parent: SLIs and SLOs
grand_parent: Run experiments
nav_order: 2
summary: "The SLO file, its versions in the lake, activation by an approver, and OpenSLO"
---

# Write and activate an SLO

An SLO is a small file. An operator saves it as a draft, an approver
activates it, and from then on it counts for DORA. Every save and every
change of status is a new version, and the lake keeps them all. The steps
with pictures are in [2. Set an SLO and its budget](../sli-to-dora/2-set-an-slo.md).

![The data of an SLO: the file is saved as a version in slo_definitions, then counted day by day](../images/3.0/diagrams/model-slo.svg)

## The SLO file

The SLO of the checkout of the lab shop, as shipped with the performance
lab:

```yaml
id: lab-checkout-availability
name: Checkouts of the lab shop work
service: shop
environment: lab
function: lab-0001
journey: buy in the shop
sli:
  kind: availability
  source: spans
  operations: [checkout]
  good:
    http_status_below: 500
objective:
  target: 0.995
  window_days: 30
criticality: major
alerting:
  - name: page
    long: 1h
    short: 5m
    burn_rate: 14.4
  - name: ticket
    long: 3d
    short: 6h
    burn_rate: 1
```

`POST /api/slos` takes the same keys as JSON. Any other key is refused.

| Field | Type | What it means | Example |
|---|---|---|---|
| `id` | text | Lower-case groups joined by `-`, at most 63 characters | `lab-checkout-availability` |
| `name` | text | The name people read | `Checkouts of the lab shop work` |
| `service` | text | The `service.name` of the telemetry | `shop` |
| `environment` | text, optional | Only the events of this environment count. Else every environment | `lab` |
| `function` | text, optional | The function it serves, as `ict.entity.id` | `lab-0001` |
| `journey` | text, optional | The user journey, in words | `buy in the shop` |
| `sli.kind` | `availability` or `latency` | What the SLI measures | `availability` |
| `sli.source` | `spans` or `metric` | Entry spans, or a request histogram | `spans` |
| `sli.metric` | text | The histogram, with `source: metric` only | `http.server.request.duration` |
| `sli.operations` | list | The `http.route`, else the span name. None means every entry operation | `[checkout]` |
| `sli.good.http_status_below` | number | Availability: good below this HTTP status | `500` |
| `sli.good.threshold_ms` | number | Latency: good at most this long | `300` |
| `objective.target` | number | Above 0 and below 1 | `0.995` |
| `objective.window_days` | number | 1 to 90 | `30` |
| `criticality` | `blocking`, `major` or `minor` | How much a miss matters. Default `major` | `major` |
| `alerting[]` | list | Burn rate alerts: `name`, `long`, `short`, `burn_rate` | `page`, `1h`, `5m`, `14.4` |
| `policy` | block, optional | The thresholds of the test advice | see [Read the test advice](slo-test-advice.md#set-your-own-thresholds) |

The rules a save checks:

| Rule | Example of a refusal |
|---|---|
| Each alert has its own name, and `short` is shorter than `long` | `alerting 'page': short (1h) must be shorter than long (5m)` |
| `long` fits in the window | `alerting 'ticket': long (40d) must fit in the window of 30 days` |
| `burn_rate` is above 0 and at most 1 / (1 - target) | With a target of 0.995 the highest burn rate is 200 |
| `sli.metric` only with `source: metric` | `sli.metric is required with source: metric` |

An operation is the `http.route` of a span, such as `/orders`, and not
the method with it. So `GET` and `POST` of one route share one operation.
A span without a route counts by its name, such as `GET /orders`. When the
operations of an SLO match no event of its window, its page says so.

## Save it in Krönika

Open **SLOs** in the sidebar and choose **New SLO**. The flow has five
steps: **1 · Start from**, **2 · SLI**, **3 · Target and window**, **4 ·
Alerts and DORA** and **5 · Name and review**. **Check the SLO** shows the
file, or the rule it breaks. **Save as draft** saves it.

<!-- Screenshot to come: docs/images/3.1.2/screenshots/slo-new-review.png, the step 5 · Name and review of New SLO with the checked file of api-worker-jobs-availability. -->

To change a saved SLO, choose **Edit** on its page. A save adds a new draft
version. To use a retired SLO again, choose **Bring back as draft**.

## The tables of an SLO

`slo_definitions` keeps every version. The newest version of an id is the
SLO.

| Column | Type | What it means | Example |
|---|---|---|---|
| `slo_id` | text | The `id` of the file | `api-worker-jobs-availability` |
| `version` | number | 1, 2, 3, ... a new one for each change | `2` |
| `status` | text | `draft`, `active` or `retired` | `active` |
| `spec_json` | text | The SLO as Tumult checked it | `{"id":"api-worker-jobs-availability",...}` |
| `content_hash` | text | SHA-256 of `spec_json` | |
| `created_by` | text | Who saved this version | `bob` |
| `created_at_ns` | number | When, in nanoseconds since 1970 | |

In the demo, `admin` saves `api-worker-jobs-availability` as version 1, a
draft. `bob` activates it, and that is version 2, active.

## Activate an SLO

| Request | From a draft | From an active SLO | From a retired SLO |
|---|---|---|---|
| Save the same SLO | no change | no change | a new draft |
| Save a changed SLO | a new draft | a new draft | a new draft |
| Activate | active | no change | refused: save it again first |
| Retire | retired | retired | no change |

- The person who saved a draft may not activate it. Another approver does.
  While the daemon has no user, one open identity saves and activates.
- A change to an active SLO is a draft until an approver activates it
  again. Until then it does not count for DORA.
- A step that changes nothing adds no version, so a retry is safe.

| Part of Tumult | Draft | Active | Retired |
|---|---|---|---|
| The day job counts its days | yes | yes | no |
| A run the daemon starts may name it | yes | yes | no |
| The [DORA score](dora-score.md) counts it | no | yes | no |
| The Star Map shows it | yes | yes | no |

<!-- Screenshot to come: docs/images/3.1.2/screenshots/slo-activate-versions.png, the panel Versions of api-worker-jobs-availability with version 1 draft by admin and version 2 active by bob. -->

## Follow an SLO

The window is the last `window_days` days up to the last complete UTC day.
The list of SLOs and the page of one SLO show how it stands:

![The SLOs page of the demo with the attainment, budget left, burn rate of the last day and test advice of each SLO](../images/3.0/screenshots/slos.png)

<!-- Screenshot to come: docs/images/3.1.2/screenshots/slo-jobs-availability.png, the page of api-worker-jobs-availability on a fresh demo: attainment 99.62 %, 23 % of the budget left, days of the window, alerts, file and versions. -->

`GET /api/slos` gives the same numbers for each SLO. For the demo SLO
`api-worker-jobs-availability` on a fresh demo (rounded; some fields left
out):

```json
{
  "id": "api-worker-jobs-availability",
  "kind": "availability",
  "target": 0.995,
  "window_days": 28,
  "status": "active",
  "evaluation": {
    "good": 8368,
    "valid": 8400,
    "attainment": 0.99619,
    "budget_left": 0.23810,
    "met": true,
    "burn_rate": 0.76190,
    "burn_rate_last_day": 0.66667
  },
  "test_advice": {
    "band": "care",
    "reason": "23.81 % of the error budget is left, under 50 %: test with care, with a small blast radius and off peak.",
    "budget_left": 0.23810,
    "burn_rate": 0.66667
  }
}
```

How these numbers come out is worked in
[How an SLO is counted](slo-counting.md#worked-example-the-demo-slo).
**Tests of this SLO** on the page lists the runs that named it: see
[5. See the budget and the score move](../sli-to-dora/5-see-budget-and-score-move.md).
On the [Star Map](star-map.md), each SLO in use is a node that measures
its service.

## Export and import OpenSLO

[OpenSLO](https://github.com/OpenSLO/OpenSLO) is a file format for SLOs.
Neither command opens the lake or asks the daemon.

```bash
tumult slo export perf-lab/perflab/slos/checkout.slo.yaml --openslo --out checkout.openslo.yaml
tumult slo import checkout.openslo.yaml --openslo --out checkout.slo.yaml
```

The export of the checkout SLO above:

```yaml
apiVersion: openslo/v1
kind: SLO
metadata:
  name: lab-checkout-availability
  displayName: Checkouts of the lab shop work
  annotations:
    tumult.rs/alerting: '[{"name":"page","long":"1h","short":"5m","burn_rate":14.4},{"name":"ticket","long":"3d","short":"6h","burn_rate":1.0}]'
    tumult.rs/criticality: major
    tumult.rs/environment: lab
    tumult.rs/function: lab-0001
    tumult.rs/journey: buy in the shop
spec:
  service: shop
  indicator:
    metadata:
      name: lab-checkout-availability
    spec:
      ratioMetric:
        counter: true
        good:
          metricSource:
            type: Tumult
            spec:
              kind: availability
              source: spans
              operations:
              - checkout
              good:
                http_status_below: 500
        total:
          metricSource:
            type: Tumult
            spec:
              source: spans
              operations:
              - checkout
  timeWindow:
  - duration: 30d
    isRolling: true
  budgetingMethod: Occurrences
  objectives:
  - target: 0.995
```

| SLO file | OpenSLO |
|---|---|
| `id`, `name`, `service` | `metadata.name`, `metadata.displayName`, `spec.service` |
| `sli` | `ratioMetric` with a `metricSource` of type `Tumult` |
| `objective` | `objectives[0].target` and `timeWindow` |
| `environment`, `function`, `journey`, `criticality`, `alerting`, `policy` | Annotations under `tumult.rs/` |

An import reads that subset and nothing more: it refuses any other part,
and names it.

## Next

- [How an SLO is counted](slo-counting.md)
- [Read the test advice](slo-test-advice.md)

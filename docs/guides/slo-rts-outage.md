---
title: Read an outage against RTS 2024/1772
parent: SLIs and SLOs
grand_parent: Run experiments
nav_order: 6
summary: "How close the outage of a run comes to the duration and downtime criterion of a major incident"
---

# Read an outage against RTS 2024/1772

Under DORA, a financial entity classifies its ICT incidents with the rules
of RTS 2024/1772, and reports a major one. A run that names an SLO reads
each outage it saw against those rules: how close the outage comes to the
duration and downtime criterion. It never classifies an incident: that
stays with the firm.

![The data of an SLO: the run impact keeps the RTS reading in the journal and in run_slo_impacts](../images/3.0/diagrams/model-slo.svg)

## The rules, in short

An incident is major when it affected critical services and one of two
conditions holds (Art. 8(1)): (a) the malicious access of Art. 9(5)(b),
or (b) the thresholds of two or more other criteria of Art. 9(1) to (6).

| Article | Criterion | The threshold is met when, in short | A run measures it |
|---|---|---|---|
| 9(1) | Clients, financial counterparts and transactions | Over 10 % of the clients of the service, or over 100,000 clients, or another limb | no |
| 9(2) | Reputation | The media report it, or clients complain again and again | no |
| 9(3) | Duration and service downtime | The incident lasts over 24 h, or a service of critical or important functions is down over 2 h | **yes** |
| 9(4) | Geographical spread | Impact in two or more Member States | no |
| 9(5) | Data losses | Harm to the availability, authenticity, integrity or confidentiality of data | no |
| 9(6) | Economic impact | Costs and losses over EUR 100,000 | no |

Downtime and duration are two limbs of one criterion, Art. 9(3). Meeting
both still counts once, so a long outage alone is never a major incident.
Downtime counts from when the service is fully or partly unavailable
until it is back at its level before (Art. 3(2)). Tumult reads "partly"
as an error share above what the target allows.

## The reading

| Time | Where it comes from |
|---|---|
| Time to detect | When the first burn rate alert of the SLO would fire at the error share of the outage: the burn rate of the alert x its long window / the burn rate of the outage |
| Time to act | The time your team needs to start the fix. Always 15 minutes |
| Time to recover | The downtime the run saw on the samples the SLO reads |
| Projected downtime | The sum of the three |

| Limb | Met when the projected downtime is longer than | Holds for |
|---|---|---|
| `rts1772.art9.3.a`, duration | 24 hours | Every service |
| `rts1772.art9.3.b`, service downtime | 2 hours | A service of critical or important functions: the target of the run has `criticality: critical` or `important`. Unknown (`null`) when it names none |

For each limb the reading gives the time left to act: the limit, less the
time to detect and the time to recover. The criterion is met when one
limb is met.

## The fields of the reading

The `rts` block of the SLO lesson run of the performance lab:

```toon
rts:
  critical_service: null
  time_to_detect_s: 304.2782608695655
  detected_by: page
  time_to_act_s: 900
  time_to_recover_s: 30.670112859
  projected_downtime_s: 1234.9483737285655
  limbs[2]{limb,over_s,applies,time_left_to_act_s,met}:
    rts1772.art9.3.a,86400,true,86065.05162627142,false
    rts1772.art9.3.b,7200,null,6865.0516262714345,false
  criterion_met: false
```

| Field | Type | What it means | Example |
|---|---|---|---|
| `critical_service` | yes, no or null | Whether the target supports critical or important functions | `null`: the lab names no criticality |
| `time_to_detect_s` | number | See the table above | `304.28` |
| `detected_by` | text | The alert that would fire first | `page` |
| `time_to_act_s` | number | Always 900 | `900` |
| `time_to_recover_s` | number | The downtime seen | `30.67` |
| `projected_downtime_s` | number | Detect + act + recover | 304.28 + 900 + 30.67 = 1,234.95 |
| `limbs[].limb` | text | The limb of Art. 9(3) | `rts1772.art9.3.b` |
| `limbs[].over_s` | number | Its limit | `7200` |
| `limbs[].applies` | yes, no or null | Whether it holds for this service | `null` |
| `limbs[].time_left_to_act_s` | number | Limit - detect - recover | 7,200 - 304.28 - 30.67 = 6,865.05 |
| `limbs[].met` | yes, no or null | Projected downtime over the limit. Null when no alert would detect the outage | `false` |
| `criterion_met` | yes, no or null | One limb met | `false` |

The lake keeps the block as `run_slo_impacts.rts_json`, and the projected
downtime as `projected_downtime_s`. The report and the run page show the
reading below the SLO budget.

<!-- Screenshot to come: docs/images/3.1.2/screenshots/run-slo-rts.png, the panel SLO budget of the run page of the SLO lesson of the performance lab, with the RTS 2024/1772 reading below it. -->

## Worked example: a long database outage

A run takes the orders database of a critical service down for 1 h 50 min.
The SLO has a target of 99.9 %, so a full outage burns at 1,000.

| Step | Sum | Result |
|---|---|---|
| Time to detect | 14.4 x 3,600 s / 1,000 | 52 s |
| Time to act | | 15 min |
| Time to recover | | 1 h 50 min |
| Projected downtime | 52 s + 15 min + 1 h 50 min | 2 h 6 min |
| Downtime limb (2 h) | 2 h 6 min is over 2 h | met |
| Time left to act | 2 h - 52 s - 1 h 50 min | 9 min 8 s, not 15 min |

Say it like this: handled as fast as in this run, the fault would meet the
duration and downtime criterion, which is 1 of the 2 criteria Art.
8(1)(b) needs. Never call a run a major incident. Client numbers, data,
costs and spread come from the business, and a run measures none of them.

## When the reading cannot tell

| Case | What the reading says |
|---|---|
| No alert of the SLO would fire at the error share of the outage | Nothing detects it, so it cannot tell how long the outage would last: `met` is null |
| The target names no criticality | The downtime limb may not hold (`applies: null`) |
| The run saw no outage | No `rts` block |

## Next

- [Use an SLO in a run](slo-in-a-run.md)
- [4. Read the evidence](../sli-to-dora/4-read-the-evidence.md)

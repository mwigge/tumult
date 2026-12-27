---
title: Use an SLO in a run
parent: SLIs and SLOs
grand_parent: Run experiments
nav_order: 5
summary: "Name an SLO in an objective, read what the run cost its budget, and check a run with tumult slo check"
---

# Use an SLO in a run

A run lasts minutes and an SLO weeks, so a run never shows that an SLO is
met. It shows what a fault costs. Name the SLO in an
[objective](objectives.md) of the run, and the journal says how much of
the error budget the run burned.

![The data of an SLO: an objective names the SLO, the run stores what it cost in run_slo_impacts, and the DORA evidence cites it](../images/3.0/diagrams/model-slo.svg)

## Write the SLO as an objective

| SLO | Objective of the run |
|---|---|
| Availability of 99.5 % | `during.error_rate` or `probe.<name>.error_rate`, `lte`, `0.005` |
| Latency of 300 ms | `probe.<name>.p95_ms`, `lte`, `300`. Under load: `load.latency_p95_ms` |
| Durability | `probe.<name>.lost_s`, `lte`, the RPO |

## Name the SLO in an objective

The SLO lesson of the performance lab names the checkout SLO like this:

```toon
nfr[1]:
  - id: checkouts-work
    kind: error_rate
    metric: probe.checkout.error_rate
    operator: lte
    threshold: 0.005
    criticality: blocking
    slo: lab-checkout-availability
```

```bash
tumult run perf-lab/perflab/experiments/slo.toon --var shop=http://shop:5000 \
  --slo perf-lab/perflab/slos/checkout.slo.yaml
```

`--var shop=` gives the address of the shop, which the file names as
`${shop}`. In the lab it is `http://shop:5000`.

| Case | What happens |
|---|---|
| An objective names an SLO that no `--slo` file holds | The run stops before its first step, and says which objective names which SLO |
| An SLO file is not valid | The run stops before its first step |
| An SLO file that no objective names | A notice; the journal says nothing about it |

## Which runs take an SLO

| Run | Where its SLOs come from | An SLO it does not have |
|---|---|---|
| `tumult run` | `--slo <file>`, once for each SLO | Refused before the first step |
| `tumult gameday run` | `--slo <file>`, for every experiment of the GameDay | Refused before the first experiment |
| MCP `tumult_run_experiment` and `tumult_gameday_run`, over stdio | `slo_paths`, a list of SLO files in the workspace | Refused before the first step or experiment |
| A daemon run from Krönika, the API, a schedule or MCP `tumult_submit_run`, and a daemon GameDay | The SLOs the lake keeps, a draft or active | Refused by validate, by the dry run and by `POST /api/runs`, and when the run starts |
| An MCP autopilot playbook | None | Refused before the first step |

For a retired SLO, the daemon says to save it again as a draft. A run on
your machine reads SLO files, not the lake: to use an SLO saved in
Krönika, copy its file from the page of the SLO.

## What the run cost the SLO

The run reads its probe samples as the events of the SLO, by the same rule
as `tumult slo check` (see below). The journal keeps one entry of
`slo_impacts` for each SLO. The entry of the SLO lesson run of the
performance lab, at 48 users on build 1.0.0:

```toon
slo_impacts[1]:
  - slo_id: "lab-checkout-availability"
    objectives[1]: "checkouts-work"
    target: 0.995
    window_days: 30
    probes[1]: checkout
    valid_events: 29
    bad_events: 23
    burn_rate: 158.62068965517227
    budget_burned: 0.0019344655980417182
    downtime_seen_s: 30.670112859
    recovered: true
    rts:
      ...
```

| Field | Type | What it means | Example |
|---|---|---|---|
| `slo_id` | text | The SLO | `lab-checkout-availability` |
| `objectives` | list | The objectives that name it | `checkouts-work` |
| `target`, `window_days` | number | Of the SLO the run read | `0.995`, `30` |
| `probes` | list | The probes whose samples were read | `checkout` |
| `valid_events`, `bad_events` | number | The samples read, and the bad ones | `29`, `23` |
| `burn_rate` | number | (bad / valid) / (1 - target) | (23 / 29) / 0.005 = 158.62 |
| `budget_burned` | number | Burn rate x the time the samples cover / the window. Above 1 when the run alone spent more than a window allows | 158.62 x 31.6 s / 30 days = 0.19 % |
| `downtime_seen_s` | number | From the first bad sample to the first good one after the last bad one, when the bad share is above what the target allows. A lone error is no outage | `30.67` |
| `recovered` | yes or no | Whether the samples saw the service back | `true` |
| `rts` | block | The outage read against RTS 2024/1772 | see [Read an outage against RTS 2024/1772](slo-rts-outage.md) |
| `advice_at_start` | block | The [test advice](slo-test-advice.md) when the run started, when the run could read it | `band: care` |

The summary that `tumult run` prints has one line for each SLO:

```text
SLO lab-checkout-availability: 23 of 29 events bad, budget burned 0.19 %
```

A worked rule of thumb: a 10-minute run with 5 minutes of full outage
burns a 99.9 % SLO at 500. Over a 28-day window that spends 12 % of the
budget.

The lake keeps one row of `run_slo_impacts` for each run and SLO. A purge
of the run removes it.

| Column | Type | From the journal | Example |
|---|---|---|---|
| `experiment_id` | text | The run | `4841d574-6094-45b8-9068-004c51b6fd32` |
| `slo_id` | text | `slo_id` | `lab-checkout-availability` |
| `bad_events` | number | `bad_events` | `23` |
| `budget_burned` | number | `budget_burned` | `0.00193` |
| `downtime_seen_s` | number | `downtime_seen_s` | `30.67` |
| `projected_downtime_s` | number | `rts.projected_downtime_s` | `1234.95` |
| `rts_json` | text | `rts`, as JSON | |
| `band_at_start` | text | `advice_at_start.band`, NULL when none | |

`nfr_verdicts.slo_id` names the SLO of each objective. The page of the SLO
lists the run under **Tests of this SLO**, and `GET /api/slos/{id}/runs`
gives the same list.

![The panel SLO budget of a run page with the column Band at start](../images/3.0/screenshots/run-slo-band.png)

## Check an SLO against a run

`tumult slo check` judges the target of an SLO file on the probe samples
of one run. It needs no daemon and opens no lake, so it works in a CI job
or a lab. On the journal of the run above:

```bash
tumult slo check perf-lab/perflab/slos/checkout.slo.yaml --journal slo.journal.toon
```

```text
SLO lab-checkout-availability: availability, target 99.5 % over 30 days
Read 29 samples of the probes checkout
Attainment: 20.69 % (6 good of 29)
Error budget left: 0 %
Burn rate: 158.62
Test advice: freeze. The error budget is spent: inject no fault in this environment and only verify fixes.
Alert page: burn rate 158.62 over the last 1h and 158.62 over the last 5m, fires at 14.4: firing
Alert ticket: burn rate 158.62 over the last 3d and 158.62 over the last 6h, fires at 1: firing
Target missed by this run: 20.69 % is below 99.5 %
```

![tumult slo check of the checkout SLO on the journal of the SLO lesson of the performance lab, with the lines above and exit code 1](../images/3.1.2/screenshots/terminal-slo-check.png)

With `--json` it prints one object with `slo_id`, `target`,
`window_days`, `probes`, `good`, `valid`, `attainment`, `budget_left`,
`burn_rate`, `met`, `alerts` and `test_advice`.

| Rule | What it means |
|---|---|
| One event | One probe sample. Availability: good when the sample passed. Latency: good when it took at most `threshold_ms` |
| Which probes | 1. those you name with `--probe`; 2. else the probes of the objectives that name the SLO; 3. else the probes named as the `operations` of the file; 4. with no `operations`, every probe |
| Windows | End at the end of the run. The result is what this run did, not the SLO over its window |

| Exit code | When |
|---|---|
| `0` | The events of the run meet the target |
| `1` | They miss it, or a file cannot be read or is not valid |
| `4` | The run has no sample of the probes the SLO reads |

How to read the result in Krönika is in
[4. Read the evidence](../sli-to-dora/4-read-the-evidence.md).

## SLOs in the learn labs

Each lab target has one SLO file, and the labs check each run against it
with `tumult slo check`. The verdict of the run shows the result in words,
and the checks of a lesson can read it (`slo_check.result`).

| Lab | SLO file | Probe of each event | Target |
|---|---|---|---|
| Chaos lab | `chaos-lab/agent/slos/teaching-api.slo.yaml` | `steady` | 99 % over 30 days |
| Performance lab and resilience lab | `perf-lab/perflab/slos/checkout.slo.yaml` | `checkout` | 99.5 % over 30 days |
| DR lab | `dr-lab/drlab/slos/orders.slo.yaml` | `orders-app` | 99 % over 30 days |

The demo stack saves the three in Krönika, in the environment `lab`, and
the user `reviewer` activates them. To set the SLO of the shop step by
step, do the lesson [Set an SLO and spend its budget](../get-started/perf-lesson-slo.md).

## Next

- [Read an outage against RTS 2024/1772](slo-rts-outage.md)
- [Objectives](objectives.md)

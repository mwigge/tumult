---
title: Experiment format
parent: Run experiments
grand_parent: Guides
nav_order: 1
summary: "How to write an experiment file: its parts, their fields, and what a run makes of it"
---

# Experiment format

An experiment is one TOON file. It says what healthy looks like, which
fault to inject, and how to undo it. `tumult validate <file>` checks a file
without running it. `tumult new` asks for a fault and writes a valid file,
and `tumult init` writes a sample.

## The parts of a file

![The parts of an experiment file: the experiment has a target, objectives, a regulatory block, a steady-state hypothesis, guards, and the steps of its method and rollbacks. Each step has a provider and a tolerance. The hypothesis and each guard hold steps too](../images/3.0/diagrams/erd-experiment-file.svg)

- The **experiment** is the root. Only `method` is required.
- A **step** (`activity`) is the unit of work. Steps sit in `method`,
  `rollbacks`, `steady_state_hypothesis.probes`, and one in each guard.
- A step runs through its **provider** and, when it reads, checks its
  output against a **tolerance**.
- Not drawn: `estimate`, `controls`, `load`, `recovery`, `configuration`
  and `secrets`. They are in the tables below.

## A small experiment

`examples/container-pause-recovery.toon`, shipped with Tumult:

```toon
title: Container pause — verify a paused service recovers when unpaused
description: Confirm Redis is alive, pause its container, unpause it, confirm it responds again

tags[2]: containers, resilience
kind: chaos
target:
  system: redis
  technology: redis
  environment: lab

steady_state_hypothesis:
  title: Redis container responds to ping
  probes[1]:
    - name: redis-ping
      activity_type: probe
      provider:
        type: process
        path: sh
        arguments[2]: "-c", "docker exec docker-redis-1 redis-cli ping"
        timeout_s: 5.0
      tolerance:
        type: regex
        pattern: "PONG"

method[3]:
  - name: pause-container
    activity_type: action
    provider:
      type: process
      path: sh
      arguments[2]: "-c", "docker pause docker-redis-1 && echo paused"
      timeout_s: 10.0
  - name: unpause-container
    activity_type: action
    provider:
      type: process
      path: sh
      arguments[2]: "-c", "docker unpause docker-redis-1 && echo unpaused"
      timeout_s: 10.0
  - name: verify-recovered
    activity_type: probe
    provider:
      type: process
      path: sh
      arguments[2]: "-c", "docker exec docker-redis-1 redis-cli ping"
      timeout_s: 5.0
    tolerance:
      type: regex
      pattern: "PONG"

rollbacks[1]:
  - name: ensure-unpaused
    activity_type: action
    provider:
      type: process
      path: sh
      arguments[2]: "-c", "docker unpause docker-redis-1 2>/dev/null || true"
      timeout_s: 10.0
```

A run reads the file in this order:

```mermaid
flowchart TD
    accTitle: How a run reads an experiment file
    accDescr: The hypothesis probes run first, then the method, then the hypothesis again, then the rollbacks.
    before[steady_state_hypothesis: every probe must pass] -->|a probe fails: aborted| rollbacks
    before --> method[method: the steps, in order]
    method --> after[steady_state_hypothesis again]
    after -->|a probe fails: deviated| rollbacks[rollbacks: undo the fault]
```

What the run of this file writes is in [What a run writes](#what-a-run-writes).

## The sections

| Section | Type | What it holds | Example |
|---|---|---|---|
| `version` | text | Must be `v1`, the default | `v1` |
| `title`, `description`, `tags` | text, text, list | The name and the labels of the run | `tags[2]: containers, resilience` |
| `kind` | text | `chaos` (default), `performance` (`load` is the same), `robustness`, `dr`, `security` | `chaos` |
| `target` | object | The system under test: `system` (required), `technology`, `environment`, `criticality`, `namespace`, `version` | `system: redis` |
| `steady_state_hypothesis` | object | A `title` and at least one probe in `probes`: what healthy is | |
| `method` | list of steps | Required. The steps that inject and observe the fault | |
| `rollbacks` | list of steps | The steps that undo the fault | |
| `guards` | list | Probes read during the method. See [Guards and controls](#guards-and-controls) | |
| `controls` | list | Hooks called at each event of the run. See [Guards and controls](#guards-and-controls) | |
| `configuration`, `secrets` | map | Values for the steps. See [Variables and secrets](variables-and-secrets.md) | |
| `nfr` | list | [Objectives](objectives.md) the run is checked against | see [Objectives](#objectives) |
| `rto_target_s`, `rpo_target_s` | seconds | Recovery targets. A `dr` run needs `rto_target_s` | `30` |
| `recovery` | object | How long the run watches for recovery after the method: `window_s` (default 30, at most 3600) and `interval_s` (default 1) | `window_s: 40` |
| `load` | object | Traffic during the method: `tool`, `script`, `vus`, `duration_s`, `thresholds`, `profile`. See [Load testing](load-testing-guide.md) | |
| `estimate` | object | Your guess before the run. See [The estimate](#the-estimate) | |
| `blast_radius` | text | A note for the audit | `single container` |
| `max_concurrent_faults` | number | A cap on background steps at once. At least 1 | `2` |
| `regulatory` | object | The evidence the run gives. See [Regulatory block](#regulatory-block) | |
| `baseline` | object | Kept so old files stay valid. A run does not use it | |

`target.version` is the build the run measures. `tumult run
--target-version` sets it too. Without either, the run reads it from the
spans of the target.

A key that Tumult does not know is an error, and so is a key written twice
in one object.

## Steps

Each entry of `method`, `rollbacks` and `steady_state_hypothesis.probes`
is a step, and so is the `probe` of a guard.

| Field | Type | What it does | Example |
|---|---|---|---|
| `name` | text | The name the journal shows. Give each step its own name: Tumult does not check that names differ | `pause-container` |
| `activity_type` | text | `action` changes the system, `probe` reads it | `action` |
| `provider` | object | How the step runs, see the next table | |
| `tolerance` | object | What a probe must read. Without one, the exit status decides | `type: regex` |
| `pause_before_s`, `pause_after_s` | seconds | Wait before or after the step | `2.0` |
| `background` | boolean | In `method` only: start the step and go on at once. See [Background steps](#background-steps) | `true` |
| `label_selector` | map | Labels kept with the step. No provider reads it: to pick pods by label, pass `label_selector` as an argument of the plugin function | |

| Provider `type` | Fields | Runs | Example |
|---|---|---|---|
| `process` | `path`, `arguments` (list), `env` (map), `timeout_s` | A program on this machine. Use `curl` to probe an HTTP endpoint | `path: sh` |
| `script` | `plugin`, `function`, `arguments` (map), `timeout_s` | An action or probe of a script plugin, through `/bin/sh` (not on Windows) | `plugin: tumult-db-postgres` |
| `native` | `plugin`, `function`, `arguments` (map) | A function built into Tumult: `tumult-ssh`, `tumult-net`, `tumult-kubernetes`, `tumult-cloud`, `tumult-windows` | `plugin: tumult-kubernetes` |

- An `env` value of a `process` step may be a number or `true`: it is
  passed as text, so `WORKERS: 4` needs no quotes.
- A script plugin is found in `./plugins/`, then `~/.tumult/plugins/`,
  then each folder of `TUMULT_PLUGIN_PATH`. `tumult discover` lists what
  it finds. Each argument reaches the script as an environment variable:
  `dns_domain` becomes `TUMULT_DNS_DOMAIN`.
- A step runs on the machine that runs Tumult. To reach a remote host, use
  [tumult-ssh](../plugins/tumult-ssh.md) (function `execute`). For a pod,
  use [tumult-kubernetes](../plugins/tumult-kubernetes.md).

### Background steps

The method runs its steps in list order, each when the steps before it
have ended. A step with `background: true` starts at its place, and the
next step starts at once, so the two run at the same time.

| Rule | Effect |
|---|---|
| Put a background step first | It runs for the whole method, such as load |
| Its pauses | Delay only that step |
| `max_concurrent_faults` | Caps how many background steps run at once. A step over the cap waits for a free place |
| The end of the method | When every step has ended, background steps too. Then the run measures recovery |
| A guard breach or a stop | Ends a background step as it ends the others, see [How a run ends](execution-flow.md#how-a-run-ends) |
| The journal | Lists the other steps first, then the background steps, each in list order |
| In `rollbacks` and the hypothesis | `background` does nothing: those steps run one after another |

## Tolerances

| `type` | Fields | Passes when the output | Example |
|---|---|---|---|
| `exact` | `value` | equals the value, compared as JSON | `value: true` |
| `range` | `from`, `to` | is a number from `from` to `to`. `from` may not be above `to` | `from: 0`, `to: 250` |
| `regex` | `pattern` | matches the pattern. The pattern must compile | `pattern: "PONG"` |
| `number` | none | is one finite number. The journal keeps it, see [Measure the RPO](objectives.md#measure-the-rpo) | |

A probe outside its tolerance is a failed step, with the error `the output
is outside the tolerance`. What that does depends on where the probe is:

| The probe is in | The run |
|---|---|
| The hypothesis, before the method | ends `aborted` |
| The method | ends `deviated`; rollbacks run and recovery is measured |
| The hypothesis, after the method | ends `deviated` |
| The rollbacks | counts a failed rollback |

A failed action in the method ends the run `failed`: the fault was not
applied as written. The steps after it still run, and so does the steady
state after the method.

## Guards and controls

| Guard field | Type | What it means | Example |
|---|---|---|---|
| `name` | text | | `checkout-answers` |
| `probe` | step | Read once a second while the method runs. It must have a tolerance: the safe range | |
| `min_breaches` | number | How many reads in a row outside the tolerance stop the run. Default 1, at least 1 | `3` |

When a guard breaches, the run stops the method, runs the rollbacks and
ends `halted`.

| Control field | Type | What it means |
|---|---|---|
| `name` | text | |
| `provider` | object | A provider, as for a step. It is called at each event of the run |

```toon
title: Checkout holds while its cache restarts
target:
  system: checkout

guards[1]:
  - name: checkout-answers
    min_breaches: 3
    probe:
      name: checkout-health
      activity_type: probe
      provider:
        type: process
        path: curl
        arguments[2]: "-fsS", "http://localhost:8080/health"
      tolerance:
        type: regex
        pattern: "ok"

controls[1]:
  - name: event-log
    provider:
      type: process
      path: sh
      arguments[2]: "-c", "echo $TUMULT_CONTROL_EVENT $TUMULT_CONTROL_ACTIVITY >> events.log"

method[1]:
  - name: restart-cache
    activity_type: action
    provider:
      type: process
      path: docker
      arguments[2]: "restart", "checkout-cache-1"
```

The events of a control, in order: `before_experiment`,
`before_hypothesis`, `after_hypothesis`, `before_method`,
`before_activity`, `after_activity`, `after_method`, `before_rollback`,
`after_rollback` and `after_experiment`.

| Provider of the control | Gets the event as | Gets the step name (at `before_activity`, `after_activity`) as |
|---|---|---|
| `process` | `TUMULT_CONTROL_EVENT` | `TUMULT_CONTROL_ACTIVITY` |
| `script` or `native` | the argument `control_event` | the argument `control_activity` |

A value the file sets for one of these names wins. A control that fails is
logged, and the run goes on.

## Rollbacks

`tumult run --rollback-strategy` says when `rollbacks` run:

| Strategy | Rollbacks run |
|---|---|
| `on-deviation` (default) | When the run deviated, aborted or halted, or failed or was stopped after a fault started |
| `always` | After every run |
| `never` | Never |

An aborted run started no fault, yet its rollbacks run. So write rollbacks
that are safe to run on a healthy system.

## Objectives

`nfr`, `rto_target_s` and `rpo_target_s` set the numbers a run must meet.
Each entry of `nfr`:

| Field | Type | What it means | Example |
|---|---|---|---|
| `id` | text | Unique in the file | `p95-under-250` |
| `kind` | text | `latency`, `availability`, `throughput`, `error_rate`, `rto`, `rpo`, `capacity`, `recovery`, `data_integrity` | `latency` |
| `metric` | text | A measurement of the run | `load.latency_p95_ms` |
| `operator` | text | `lte`, `gte` or `eq` | `lte` |
| `threshold` | number | | `250` |
| `criticality` | text | `blocking` fails the run, `major` (default) is a deviation, `minor` is a note | `blocking` |
| `window_s` | seconds | Kept as a note. The run reads the metric over the phase that made it | |
| `description` | text | | |
| `slo` | text | The id of an SLO the objective checks | `api-worker-job-status-availability` |

An objective whose metric the run did not measure is `inconclusive`, never
met. The metrics and verdicts are in [Objectives](objectives.md).

## The estimate

The `estimate` block is your guess before the run. After the run, Tumult
compares it with what the run measured and writes the result to `analysis`
in the journal.

| Field | Type | Judged | Example |
|---|---|---|---|
| `expected_outcome` | text | Yes: `recovered`, `deviated` or `unaffected` | `recovered` |
| `expected_recovery_s` | seconds | Yes, against the measured RTO | `5` |
| `expected_data_loss` | boolean | Yes, against the measured RPO | `false` |
| `expected_degradation` | text | No: `none`, `minor`, `moderate`, `severe` | |
| `confidence` | text | No: `low`, `medium`, `high` | `medium` |
| `rationale`, `prior_runs` | text, number | No | |

```toon
estimate:
  expected_outcome: recovered
  expected_recovery_s: 5
  expected_data_loss: false
  confidence: medium
```

The run measured one of three outcomes:

```mermaid
flowchart LR
    accTitle: The outcome a run measured
    accDescr: A run that deviated is deviated. Otherwise a run whose probes saw no outage is unaffected. A run that saw an outage is recovered when it came back, and deviated when it did not.
    run[The run ends] -->|deviated| deviated[deviated]
    run -->|completed| seen{Did a probe see an outage?}
    seen -->|no| unaffected[unaffected]
    seen -->|yes| back{Back before the watch ended?}
    back -->|yes| recovered[recovered]
    back -->|no| deviated
```

| `analysis` field | How the run judges it |
|---|---|
| `estimate_accuracy` | `1` when `expected_outcome` is the outcome the run measured, else `0`. Empty when the method failed, the run was stopped, or no steady-state probe watched |
| `estimate_recovery_delta_s` | The measured RTO minus `expected_recovery_s`. Above 0 means slower than you guessed. Empty when the run measured no RTO |
| `estimate_data_loss_correct` | Whether `expected_data_loss` is what the run measured: data is lost when the measured RPO is above 0. Empty when the run measured no RPO |

Worked example, the payday failover of the resilience lab GameDay:

| | Value |
|---|---|
| The guess | `expected_outcome: recovered`, `expected_recovery_s: 15` |
| What the run measured | An outage, then back: `recovered`. `post_result.mttr_s` is `10.43` |
| `estimate_accuracy` | `recovered` is `recovered`: `1` |
| `estimate_recovery_delta_s` | 10.43 minus 15 = `-4.57`: 4.57 s faster than the guess |

The HTML report shows the result under **Analysis**. The lake keeps
`estimate_accuracy` in `experiments`, and
`tumult trend <journals> --metric estimate_accuracy` follows it over runs.

## Regulatory block

| Field | Type | What it means | Example |
|---|---|---|---|
| `frameworks` | list | Required | `DORA` |
| `requirements` | list | Required. Each has an `id`, a `description` and an `evidence` | `rts1774.art26` |
| `tester` | object | `name`, and `kind` `internal` or `external` | |
| `scenarios` | list | Plan scenarios of RTS 2024/1774 the run tests | `power_outage` |

See [Regulatory mapping](../regulatory-mapping.md#tag-an-experiment).

## Plan scenarios

A DR or continuity test can name the plan scenarios of the DORA ICT risk
RTS (2024/1774) it tests. The DORA score tracks them for each critical or
important function.

```toon
regulatory:
  frameworks[1]: DORA
  requirements[1]:
    - id: rts1774.art26
      description: Response and recovery plan tested
      evidence: The journal of the run
  scenarios[2]: premises_loss,power_outage
```

`tumult validate` refuses an id that is not a plan scenario and names the
nearest one. The lake keeps the scenarios with the run. The ids, and the
rows they count for, are in [Plan scenarios](dora-score.md#plan-scenarios).

## What a run writes

A run of the small experiment above writes a journal. Its start, cut
short:

```toon
experiment_title: Container pause — verify a paused service recovers when unpaused
experiment_id: "87a48a0d-b7c4-48d6-8b72-b5d5fd911b8a"
status: completed
duration_ms: 200
steady_state_before:
  title: Redis container responds to ping
  met: true
  probe_results[1]{name,activity_type,status,started_at_ns,duration_ms,output,trace_id,span_id}:
    "redis-ping",probe,succeeded,1794852712389512537,39,PONG,"",""
method_results[3]{name,activity_type,status,started_at_ns,duration_ms,output,trace_id,span_id}:
  "pause-container",action,succeeded,1794852712429406170,22,"docker-redis-1\npaused","",""
  "unpause-container",action,succeeded,1794852712452008099,19,"docker-redis-1\nunpaused","",""
  "verify-recovered",probe,succeeded,1794852712471937709,39,PONG,"",""
rollback_results[0]:
kind: chaos
probe_samples[2]{probe,phase,ts_ns,duration_ms,ok}:
  "redis-ping",during,1794852712429445510,24,false
  "redis-ping",post,1794852712511385054,40,true
```

The run `completed`, so with the default strategy `on-deviation` its
rollback `ensure-unpaused` did not run: `rollback_results` is empty. The
probe read during the pause failed (`ok: false`) and the read after it
passed.

When the journal is stored, the lake keeps it like this:

| File or journal | Lake table | Rows from this run |
|---|---|---|
| `title`, `status`, `duration_ms`, `kind`, the counts of steps | `experiments` | 1: `status = completed`, `duration_ms = 200`, `method_step_count = 3`, `rollback_count = 0`, `hypothesis_before_met = true`, `hypothesis_after_met = true`, `test_kind = chaos` |
| Each step result, with its phase | `activity_results` | 5: one `hypothesis_before`, three `method`, one `hypothesis_after` |
| `probe_samples` | `probe_samples` | 2: one `during`, one `post` |
| `objectives.verdicts` | `nfr_verdicts` | 0: the file has no objectives |

<!-- Screenshot to come: docs/images/3.1.2/screenshots/terminal-validate.png, tumult validate examples/container-pause-recovery.toon in a terminal, and the line that says the file is valid. -->

## Write it in the web UI

The **Author** page builds the file for you from a fault of the plugin
catalog, then validates and registers it.

![The Author page with the generated TOON](../images/3.0/screenshots/author-new.png)

## Next

- [Load testing](load-testing-guide.md): add traffic to a run.
- [Write a DR test](dr-write-a-test.md): a run of kind `dr`.
- [Examples](https://github.com/mwigge/tumult/tree/main/examples): one file
  per fault, such as `examples/api-saturation.toon` for a robustness run.

---
title: Experiment format
parent: Run experiments
grand_parent: Guides
nav_order: 1
summary: "How to write an experiment file"
---

# Experiment format

An experiment is one TOON file. It says what healthy looks like, which fault
to inject, and how to undo it. This page shows a small file, then each part.

## A small experiment

```toon
title: Redis comes back after a restart
description: Restart the Redis container and check that it answers again
kind: chaos
target:
  system: redis
  environment: lab

steady_state_hypothesis:
  title: Redis answers a ping
  probes[1]:
    - name: redis-ping
      activity_type: probe
      provider:
        type: process
        path: docker
        arguments[4]: "exec", "docker-redis-1", "redis-cli", "ping"
        timeout_s: 5.0
      tolerance:
        type: regex
        pattern: "PONG"

method[1]:
  - name: restart-redis
    activity_type: action
    provider:
      type: process
      path: docker
      arguments[2]: "restart", "docker-redis-1"

rollbacks[1]:
  - name: start-redis
    activity_type: action
    provider:
      type: process
      path: docker
      arguments[2]: "start", "docker-redis-1"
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

`tumult validate <file>` checks a file without running it. To start one,
`tumult new` asks for a fault and writes a valid file, and `tumult init`
writes a sample.

## The sections

Only `method` is required.

| Section | What it holds |
|---|---|
| `title`, `description`, `tags` | The name and the labels of the run |
| `kind` | `chaos` (default), `performance` (`load` is the same), `robustness`, `dr`, `security` |
| `target` | The system under test: `system` (required), `technology`, `environment`, `criticality`, `namespace`, `version` |
| `steady_state_hypothesis` | A `title` and the `probes` that say what healthy is |
| `method` | The steps that inject and observe the fault |
| `rollbacks` | The steps that undo the fault |
| `guards` | Probes read during the method. A breach stops the method, runs the rollbacks and ends the run `halted`. See [Guards and controls](#guards-and-controls) |
| `configuration`, `secrets` | Values for the steps, see [Variables and secrets](variables-and-secrets.md) |
| `controls` | Hooks called at each event of the run. A failing hook is logged and the run goes on. See [Guards and controls](#guards-and-controls) |
| `nfr`, `rto_target_s`, `rpo_target_s` | [Objectives](objectives.md) the run is checked against. A `dr` run needs `rto_target_s` |
| `recovery` | How long the run watches for recovery after the method: `window_s` (default 30) and `interval_s` (default 1). See [Objectives](objectives.md) |
| `load` | Traffic during the method, see [Load testing](load-testing-guide.md) |
| `estimate` | Your guess before the run: `expected_outcome` (`recovered`, `deviated`, `unaffected`), `expected_recovery_s`, `confidence` and more. See [The estimate](#the-estimate) |
| `blast_radius`, `max_concurrent_faults` | A note for the audit, and a cap on background faults at once |
| `regulatory` | The `frameworks` and `requirements` the run gives evidence for, both required. Each requirement has an `id`, a `description` and an `evidence`. Also the `tester` (`name`, and `kind` `internal` or `external`), and the plan `scenarios` the run tests, such as `power_outage`. See [Regulatory mapping](../regulatory-mapping.md#tag-an-experiment) and [Plan scenarios](dora-score.md#plan-scenarios) |
| `version` | `v1`, the default |
| `baseline` | Kept so old files stay valid. A run does not use it |

`target.version` is the build the run measures. `tumult run --target-version`
sets it too. Without either, the run reads it from the spans of the target.

A key that Tumult does not know is an error, and so is a key written twice in
one object.

## Steps

Each entry of `method`, `rollbacks` and `steady_state_hypothesis.probes` is a
step.

| Field | What it does |
|---|---|
| `name` | The name of the step. The journal shows it. Give each step its own name: Tumult does not check that names differ |
| `activity_type` | `action` changes the system, `probe` reads it |
| `provider` | How the step runs, see the next table |
| `tolerance` | What a probe must read |
| `pause_before_s`, `pause_after_s` | Seconds to wait before or after the step |
| `background` | In `method` only. `true` runs the step while the next steps run, see [Background steps](#background-steps) |

| Provider `type` | Fields | Runs |
|---|---|---|
| `process` | `path`, `arguments`, `env`, `timeout_s` | A program on this machine. Use `curl` to probe an HTTP endpoint |
| `script` | `plugin`, `function`, `arguments`, `timeout_s` | An action of a script plugin, through `/bin/sh` (not on Windows) |
| `native` | `plugin`, `function`, `arguments` | A function built into Tumult: `tumult-ssh`, `tumult-net`, `tumult-kubernetes`, `tumult-cloud`, `tumult-windows` |

A script plugin is found in `./plugins/` of the current directory, then in
`~/.tumult/plugins/`, then in each folder of `TUMULT_PLUGIN_PATH`.
`tumult discover` lists what it finds. Each argument reaches the script as an
environment variable: `dns_domain` becomes `TUMULT_DNS_DOMAIN`.

A step runs on the machine that runs Tumult. To reach a remote host, use
[tumult-ssh](../plugins/tumult-ssh.md) (function `execute`). For a container,
use `docker exec` or the `tumult-containers` plugin, and for a pod,
[tumult-kubernetes](../plugins/tumult-kubernetes.md).

### Background steps

The method runs its steps in list order. Each step starts when the steps
before it have ended. A step with `background: true` starts the same way, at
its place in the list. The run does not wait for it: the next step starts at
once, and the two run at the same time.

- To run a step for the whole method, such as load, put it first.
- The pauses of a background step delay only that step.
- `max_concurrent_faults` caps how many background steps run at once. A step
  over the cap waits for a free place.
- The method ends when every step has ended, background steps too. Then the
  run measures recovery.
- A guard breach or a stop ends a background step as it ends the others, see
  [How a run ends](execution-flow.md#how-a-run-ends).
- The journal lists the other steps of the method first, then the background
  steps, each in list order.
- In `rollbacks` and in the probes of the steady state, `background` does
  nothing: those steps run one after another.

## Guards and controls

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

A guard has a `name`, a `probe` and `min_breaches` (default 1). The run
reads the probe once a second while the method runs. The tolerance of the
probe is the safe range. When the probe is outside it `min_breaches` times
in a row, the run stops the method, runs the rollbacks and ends `halted`.

A control has a `name` and a `provider`. The run calls it at each event:
`before_experiment`, `before_hypothesis`, `after_hypothesis`,
`before_method`, `before_activity`, `after_activity`, `after_method`,
`before_rollback`, `after_rollback` and `after_experiment`.

- A `process` control gets the event in `TUMULT_CONTROL_EVENT`. At
  `before_activity` and `after_activity` it gets the step name in
  `TUMULT_CONTROL_ACTIVITY`.
- A `script` or `native` control gets them as the arguments
  `control_event` and `control_activity`. A script reads them as
  `TUMULT_CONTROL_EVENT` and `TUMULT_CONTROL_ACTIVITY`.
- Only Tumult sets these values. A step or a control that sets one of
  them is refused before it starts.
- A control that fails is logged, and the run goes on.

## Tolerances

| `type` | Fields | Passes when the output |
|---|---|---|
| `exact` | `value` | equals the value |
| `range` | `from`, `to` | is a number in the range |
| `regex` | `pattern` | matches the pattern |
| `number` | none | is one number. The journal keeps it, see [Measure the RPO](objectives.md#measure-the-rpo) |

A probe outside its tolerance is a failed step, with the error `the output is
outside the tolerance`. What that does depends on where the probe is:

| The probe is in | The run |
|---|---|
| The hypothesis, before the method | ends `aborted` |
| The method | ends `deviated`; rollbacks run and recovery is measured |
| The hypothesis, after the method | ends `deviated` |
| The rollbacks | counts a failed rollback |

A failed action in the method ends the run `failed`: the fault was not
applied as written. The method does not stop there: the steps after it
still run, and so does the steady state after the method.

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

`nfr`, `rto_target_s` and `rpo_target_s` set the numbers a run must meet,
such as a p95 latency under 250 ms. See [Objectives](objectives.md).

## The estimate

The `estimate` block is your guess before the run. After the run, Tumult
compares it with what the run measured and writes the result to `analysis`
in the journal.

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
| `estimate_recovery_delta_s` | The measured RTO minus `expected_recovery_s`, in seconds. Above 0 means slower than you guessed. Empty when the run measured no RTO: it saw no outage, did not recover, or its method failed |
| `estimate_data_loss_correct` | Whether `expected_data_loss` is what the run measured: data is lost when the measured RPO is above 0. Empty when the run measured no RPO, see [Measure the RPO](objectives.md#measure-the-rpo) |

The measured RTO is `post_result.mttr_s`, see
[Recovery targets](objectives.md#recovery-targets). `expected_degradation`,
`confidence`, `rationale` and `prior_runs` are kept with the run and not
judged. The HTML report shows the result under **Analysis**. The lake keeps
`estimate_accuracy` in `experiments`, and
`tumult trend <journals> --metric estimate_accuracy` follows it over runs.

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

## Write it in the web UI

The **Author** page builds the file for you from a fault of the plugin
catalog, then validates and registers it.

![The Author page with the generated TOON](../images/3.0/screenshots/author-new.png)

## Next

- [Load testing](load-testing-guide.md): add traffic to a run.
- [Examples](https://github.com/mwigge/tumult/tree/main/examples): one file
  per fault, such as `examples/api-saturation.toon` for a robustness run.

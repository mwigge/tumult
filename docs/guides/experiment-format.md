---
title: Experiment format
parent: Run experiments
grand_parent: Guides
nav_order: 1
summary: "How to write an experiment file: its parts, their fields, and what a run makes of it"
---

# Experiment format

An experiment is one TOON file: what healthy looks like, the fault, and how
to undo it. `tumult validate <file>` checks it; `tumult new` and
`tumult init` write one.

## The parts of a file

![The parts of an experiment file: the experiment has a target, objectives, a regulatory block, a steady-state hypothesis, guards, and the steps of its method and rollbacks. Each step has a provider and a tolerance. The hypothesis and each guard hold steps too](../images/3.0/diagrams/erd-experiment-file.svg)

Not drawn: `estimate`, `controls`, `load`, `recovery`, `configuration` and
`secrets`; they are in the tables below.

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
        type: script
        plugin: tumult-db-redis
        function: redis-ping
        arguments:
          container_id: docker-redis-1
        timeout_s: 5.0
      tolerance:
        type: regex
        pattern: "PONG"

method[3]:
  - name: pause-container
    activity_type: action
    provider:
      type: script
      plugin: tumult-containers
      function: pause-container
      arguments:
        container_id: docker-redis-1
      timeout_s: 10.0
  - name: unpause-container
    activity_type: action
    provider:
      type: script
      plugin: tumult-containers
      function: unpause-container
      arguments:
        container_id: docker-redis-1
      timeout_s: 10.0
  - name: verify-recovered
    activity_type: probe
    provider:
      type: script
      plugin: tumult-db-redis
      function: redis-ping
      arguments:
        container_id: docker-redis-1
      timeout_s: 5.0
    tolerance:
      type: regex
      pattern: "PONG"

rollbacks[1]:
  - name: ensure-unpaused
    activity_type: action
    provider:
      type: script
      plugin: tumult-containers
      function: unpause-container
      arguments:
        container_id: docker-redis-1
        if_not: not-paused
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
| `rollbacks_only_after_method` | true or false | Run the rollbacks only once the method started. Default `false` | `true` |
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
| `baseline` | object | Read the probes for `duration_s` before the fault, every `interval_s`, after `warmup_s`. The journal says what was normal, and `anomaly_detected` when the target did not look normal. `method` is `static`, `percentile`, `mean_stddev` (with `sigma`) or `iqr`. No tolerance changes. An hour at most | See [the post on baselines](../blog/08-statistical-baselines.md) |

`target.version`, or `tumult run --target-version`, is the build the run
measures; else the run reads it from the spans. An unknown key, or a key
written twice, is an error.

## Steps


| Field | Type | What it does | Example |
|---|---|---|---|
| `name` | text | The name the journal shows. Give each step its own name: Tumult does not check that names differ | `pause-container` |
| `activity_type` | text | `action` changes the system, `probe` reads it | `action` |
| `provider` | object | How the step runs, see the next table | |
| `tolerance` | object | What a probe must read. Without one, the exit status decides | `type: regex` |
| `pause_before_s`, `pause_after_s` | seconds | Wait before or after the step | `2.0` |
| `background` | boolean | In `method` only: start the step and go on at once. See [Background steps](#background-steps) | `true` |
| `label_selector` | map | Labels kept with the step. No provider reads it: to pick pods by label, pass `label_selector` as an argument of the plugin function | |
| `layer` | text | On a probe only: where it looks from, when Tumult can not know. See [Where a probe looks from](#where-a-probe-looks-from) | `grey` |

| Provider `type` | Fields | Runs | Example |
|---|---|---|---|
| `process` | `path`, `arguments` (list), `env` (map), `timeout_s` | A program on this machine. It runs only under an `allow_steps` entry of the tool policy. To probe an HTTP endpoint, use `tumult-http` | `path: sh` |
| `script` | `plugin`, `function`, `arguments` (map), `timeout_s` | An action or probe of a script plugin, through `/bin/sh` (not on Windows) | `plugin: tumult-db-postgres` |
| `native` | `plugin`, `function`, `arguments` (map) | A function built into Tumult: `tumult-agentic`, `tumult-cloud`, `tumult-hold`, `tumult-http`, `tumult-kubernetes`, `tumult-net`, `tumult-ssh`, `tumult-windows` | `plugin: tumult-kubernetes` |

| Note | Detail |
|---|---|
| `env` of a `process` step | A number or `true` is passed as text: `WORKERS: 4` needs no quotes |
| Where a script plugin is found | In the binary, or in a folder an admin allows with `tumult tools allow-plugin`. `tumult discover` lists them |
| Script arguments | Environment variables: `dns_domain` becomes `TUMULT_DNS_DOMAIN` |
| Where a step runs | On the machine that runs Tumult. Use [tumult-ssh](../plugins/tumult-ssh.md) (`execute`) or [tumult-kubernetes](../plugins/tumult-kubernetes.md) to reach further |

### Where a probe looks from

Each bundled probe already says it, so most files need no `layer`.

| `layer` | Word on the page | The probe |
|---|---|---|
| `black` | Outside (black box) | Uses the service as a user or a neighbour does |
| `grey` | Told (grey box) | Reads what the service, or the platform below it, says about itself: status, health, metrics, logs |
| `white` | Inside (white box) | Sees the work inside the code, through traces |
| `none` | Nothing | Does not look at the service, such as a wait |

Write it for a `process` step, for `tumult-ssh`, for a plugin that does not
say it, and where the plugin is wrong for your step: a `query-scalar` that
asks `connection-count`, or `tumult-http` on a Prometheus server. The word
of the step wins. Without one, Tumult says "Not said" and does not guess.

```toon
  - name: queue-length
    activity_type: probe
    layer: grey
    provider:
      type: process
      path: /usr/local/bin/queue-length
```

An action has no layer: it acts, and does not look. `tumult validate` says
where your checks look from, see
[tumult validate](cli-reference.md#tumult-validate).

A Tumult older than 3.2.0 refuses a file with `layer`, as a key it does not
know. Take the line out for such a version.

### Background steps

A step with `background: true` starts at its place in the list, and the
next step starts at once.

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

A probe outside its tolerance fails with `the output is outside the
tolerance`:

| The probe is in | The run |
|---|---|
| The hypothesis, before the method | ends `aborted` |
| The method | ends `deviated`; rollbacks run and recovery is measured |
| The hypothesis, after the method | ends `deviated` |
| The rollbacks | counts a failed rollback |

A failed action in the method ends the run `failed`, yet the steps after
it still run, and so does the steady state after the method.

## Guards and controls

| Guard field | Type | What it means | Example |
|---|---|---|---|
| `name` | text | | `checkout-answers` |
| `probe` | step | Read once a second while the method runs. It must have a tolerance: the safe range | |
| `min_breaches` | number | How many reads in a row outside the tolerance stop the run. Default 1, at least 1 | `3` |
| `back_within_s` | number | For a method whose first step takes the target down by design: the seconds from the start of the method in which it has to be healthy again. Above 0, at most 3600 | `10` |

A breach stops the method, runs the rollbacks and ends the run `halted`.

With `back_within_s`, a failed read before that time is the planned outage. At
that time the guard reads once more, and a target that is still not healthy
halts the run. Such a read may take one and a half times the pause between two
reads. The outage is over with the first healthy read: from then on
`min_breaches` counts as in any other guard. When no read saw the outage, the
run ends `failed`: it shows nothing. It is no recovery target, so
the run does not become a DR test. For that, set `rto_target_s`. The journal
keeps when the target was back in `planned_outages`, and so do the summary of
the run, its report and its page.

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
        type: native
        plugin: tumult-http
        function: check
        arguments:
          url: "http://localhost:8080/health"
          body_contains: ok
      tolerance:
        type: regex
        pattern: "\"status\":2[0-9][0-9]"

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
      type: script
      plugin: tumult-containers
      function: restart-container
      arguments:
        container_id: checkout-cache-1
```

The control `event-log` is a program of your own. `tumult validate` and a run
refuse the file until an admin allows that step:
`tumult tools allow-step <file> event-log`. See
[tumult tools](cli-reference.md#tumult-tools).

Events, in order: `before_experiment`, `before_hypothesis`,
`after_hypothesis`, `before_method`, `before_activity`, `after_activity`,
`after_method`, `before_rollback`, `after_rollback`, `after_experiment`.

| Provider of the control | Gets the event as | Gets the step name (at `before_activity`, `after_activity`) as |
|---|---|---|
| `process` | `TUMULT_CONTROL_EVENT` | `TUMULT_CONTROL_ACTIVITY` |
| `script` or `native` | the argument `control_event` | the argument `control_activity` |

Only Tumult sets these values. A step or a control that sets one of
them is refused before it starts. A failing control is logged and the
run goes on.

## Rollbacks

`tumult run --rollback-strategy` says when `rollbacks` run:

| Strategy | Rollbacks run |
|---|---|
| `on-deviation` (default) | When the run deviated, aborted or halted, or failed or was stopped after a fault started |
| `always` | After every run |
| `never` | Never |

An aborted run started no fault, yet its rollbacks run: make them safe on
a healthy system.

Set `rollbacks_only_after_method: true` when an undo would change a target
that was already down. Then a run whose check before fails runs no
rollback, whatever the strategy. Nor does a run that a guard or a stop ends
before its first step started. A run that started a step runs them as the
strategy says, also when that step was stopped at once. On the daemon this holds for a stop that comes after
the run ended, and for a run found after a crash: before the first method
step, the daemon writes `method_started` to the audit of the run. A run
found after a crash with no such event gets no rollback; with it, the run
is rolled back.

## Objectives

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

An objective whose metric was not measured is `inconclusive`. See
[Objectives](objectives.md).

## The estimate

Your guess before the run. Tumult compares it with what the run measured,
in `analysis` of the journal.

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

The payday failover of the resilience lab GameDay:

| | Value |
|---|---|
| The guess | `expected_outcome: recovered`, `expected_recovery_s: 15` |
| What the run measured | An outage, then back: `recovered`. `post_result.mttr_s` is `10.43` |
| `estimate_accuracy` | `recovered` is `recovered`: `1` |
| `estimate_recovery_delta_s` | 10.43 minus 15 = `-4.57`: 4.57 s faster than the guess |

The lake keeps `estimate_accuracy` in `experiments`;
`tumult trend <journals> --metric estimate_accuracy` follows it.

## Regulatory block

| Field | Type | What it means | Example |
|---|---|---|---|
| `frameworks` | list | Required | `DORA` |
| `requirements` | list | Required. Each has an `id`, a `description` and an `evidence` | `rts1774.art26` |
| `tester` | object | `name`, and `kind` `internal` or `external` | |
| `scenarios` | list | Plan scenarios of RTS 2024/1774 the run tests | `power_outage` |

See [Regulatory mapping](../regulatory-mapping.md#tag-an-experiment).

## Plan scenarios


```toon
regulatory:
  frameworks[1]: DORA
  requirements[1]:
    - id: rts1774.art26
      description: Response and recovery plan tested
      evidence: The journal of the run
  scenarios[2]: premises_loss,power_outage
```

`tumult validate` refuses an unknown id and names the nearest one. The
ids: [Plan scenarios](dora-plan-scenarios.md#plan-scenarios).

## What a run writes

The journal of a recorded run of the small experiment, cut short:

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

The run `completed`, so `on-deviation` skipped the rollback. The read
during the pause failed (`ok: false`); the read after passed.

| File or journal | Lake table | Rows from this run |
|---|---|---|
| `title`, `status`, `duration_ms`, `kind`, the counts of steps | `experiments` | 1: `status = completed`, `duration_ms = 200`, `method_step_count = 3`, `rollback_count = 0`, `hypothesis_before_met = true`, `hypothesis_after_met = true`, `test_kind = chaos` |
| Each step result, with its phase | `activity_results` | 5: one `hypothesis_before`, three `method`, one `hypothesis_after` |
| `probe_samples` | `probe_samples` | 2: one `during`, one `post` |
| `objectives.verdicts` | `nfr_verdicts` | 0: the file has no objectives |

![tumult validate examples/container-pause-recovery.toon in a terminal, and the line that says the file is valid](../images/3.1.2/screenshots/terminal-validate.png)

## Write it in the web UI

The **Author** page builds, validates and registers the file.

![The Author page with the generated TOON](../images/3.0/screenshots/author-new.png)

## Next

- [Load testing](load-testing-guide.md): add traffic to a run.
- [Write a DR test](dr-write-a-test.md): a run of kind `dr`.
- [Examples](https://github.com/mwigge/tumult/tree/main/examples): one file
  per fault, such as `examples/api-saturation.toon` for a robustness run.

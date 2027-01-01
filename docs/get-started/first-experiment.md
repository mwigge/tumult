---
title: Your first experiment
parent: Get started
nav_order: 2
---

# Your first experiment

Write an experiment for your own service: check that it is healthy, break
one thing, and undo it. You need `tumult` from [Get started](index.md).

```mermaid
flowchart TD
    accTitle: The parts of an experiment file
    accDescr: The steady-state hypothesis is checked first. The method breaks something. The steady state is checked again. The rollbacks undo the fault when needed.
    hyp[steady_state_hypothesis: the probes that must hold] --> method[method: the fault]
    method --> again[steady_state_hypothesis: checked again]
    again --> rb[rollbacks: undo the fault]
```

## Start from a template

```bash
tumult templates
tumult new --from container-pause --set container=my-redis --out my-experiment.toon
```

`tumult templates` lists the starters and their values. `tumult new` with no
flags asks you step by step. The Author page of the web UI has the same
wizard:

![The Author wizard writes the file for one fault](../images/3.0/screenshots/author-new.png)

## Or write it by hand

This file checks a health URL, stops a dependency, and starts it again.

```toon
title: My service health check
description: Verify my-service handles connection loss

steady_state_hypothesis:
  title: Service responds 200
  probes[1]:
    - name: health-check
      activity_type: probe
      provider:
        type: native
        plugin: tumult-http
        function: check
        arguments:
          url: "http://localhost:8080/health"
          expect_status: 200
          timeout_s: 5

method[1]:
  - name: kill-dependency
    activity_type: action
    provider:
      type: script
      plugin: tumult-containers
      function: stop-container
      arguments:
        container_id: my-dependency-container
      timeout_s: 10.0
    pause_after_s: 5.0

rollbacks[1]:
  - name: restart-dependency
    activity_type: action
    provider:
      type: script
      plugin: tumult-containers
      function: start-container
      arguments:
        container_id: my-dependency-container
      timeout_s: 10.0
```

| Part | Here |
|---|---|
| `steady_state_hypothesis` | The health URL answers 200, before and after. |
| `tumult-http` | Tumult's own HTTP tool: `expect_status` is the status that passes. |
| `method` | Stop the dependency, then wait 5 seconds. |
| `rollbacks` | Start the dependency again. |

This test asks only what the service says about itself. Later, also ask for what
a user asks for: [add an outside check](../guides/add-an-outside-check.md).

Arrays carry their length: `probes[1]` has one item.

## Check it, then run it

```bash
tumult validate my-experiment.toon         # check the file
tumult run my-experiment.toon --dry-run    # show the plan, run nothing
tumult run my-experiment.toon --rollback-strategy always
```

By default the rollbacks run only when the steady state fails. This file
stops the dependency, so `--rollback-strategy always` starts it again after
every run, also a run that passes.

`tumult discover` lists every action and probe you can use.

## Bring your file into Krönika

1. Open **Author**, then **Open or paste your experiment file**.
2. Choose your file and click **Validate & register**. The page saves it, or
   lists what stops it. Nothing starts.
3. Click **Dry run it now**, name the environment and read the plan.
4. Click **Start run**. The page says who has to approve it.

## Next

- [Your own server](your-own-server.md): run the same file in the web UI,
  where a person approves it and the evidence stays.
- [How a run works](../guides/execution-flow.md): what happens, step by
  step, and when the rollbacks run.
- [Experiment format](../guides/experiment-format.md): every field.
- [Plugins](../plugins/index.md): the faults for databases, Kafka,
  containers, Kubernetes, the network and more.

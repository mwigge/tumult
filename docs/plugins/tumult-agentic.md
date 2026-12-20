---
title: tumult-agentic
parent: Plugins
nav_order: 18
---

# tumult-agentic

Run the bundled agentic packs as steps of an experiment. This native tool
is inside the `tumult` binary. It runs the same local fixtures as
`tumult agentic smoke` and `tumult agentic trajectory`: no model, no
network, no MCP server and no secret. It writes no file: the journal of
the run keeps the output of the step.

| Function | Kind | What it does |
|---|---|---|
| `smoke` | action or probe | Runs the malformed-output smoke and passes when the fault is seen and the contract fires |
| `trajectory` | action or probe | Runs one trajectory pack and says which contract failed |

| Argument | Function | Type | Meaning | Example |
|---|---|---|---|---|
| `pack` | `trajectory` | text, required | A bundled trajectory pack, as `tumult agentic list-packs` names it | `reflection-loop` |

`smoke` takes no argument. A step fails when the pack does not pass, or
when it gives an argument the function does not take.

## Example

```toon
title: The agent recovers from a reflection loop
description: The loop is found and the contract says so

method[1]:
  - name: observe-reflection-loop-detected
    activity_type: probe
    provider:
      type: native
      plugin: tumult-agentic
      function: trajectory
      arguments:
        pack: reflection-loop
    tolerance:
      type: regex
      pattern: "actual: trajectory_contract_failed:loop_detected"
rollbacks[0]:
```

The output has one line for each fact, such as `actual:` and `result:`.

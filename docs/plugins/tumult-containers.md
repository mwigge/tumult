---
title: tumult-containers
parent: Plugins
nav_order: 9
---

# tumult-containers

Kill, stop, pause or limit a Docker or Podman container. This script
plugin needs `docker` or `podman` on the machine that runs Tumult.

Every function takes `container_id` (a name or an ID, required) and
`runtime` (`docker` or `podman`, default `docker`).

```mermaid
flowchart LR
    accTitle: Where a container step acts
    accDescr: Tumult runs the script on its own machine. The script calls docker or podman, which acts on the named container.
    tumult[tumult] -->|script step| script[Plugin script]
    script -->|docker or podman| container[(container_id)]
```

## Faults

| Action | What it does | More arguments |
|---|---|---|
| `kill-container` | Sends a signal to the container | `signal` (`KILL`), `if_not` |
| `stop-container` | Stops it, with a grace period | `timeout` in seconds (10), `if_not` |
| `start-container` | Starts a stopped container | `if_not` |
| `restart-container` | Stops and starts it, with a grace period | `timeout` in seconds (10, at most 3600) |
| `pause-container` | Freezes every process in it | |
| `unpause-container` | Lets it run again | `if_not` |
| `limit-cpu` | Sets a CPU limit while it runs | `cpu_quota` (50000), `cpu_period` (100000), both in microseconds |
| `limit-memory` | Sets a memory limit while it runs | `memory_limit` (`128m`) |

## Probes

| Probe | Result |
|---|---|
| `container-status` | The state, such as `running` or `paused`, or `not_found` |
| `container-health` | `healthy`, `unhealthy`, `starting`, `none` (no health check) or `not_found` |
| `container-state` | The state, such as `running`, `paused` or `exited`, or `absent`. Another error of the runtime fails the probe. |

## When the container is in that state already

`if_not` says what a step does when there is nothing to do:

| `if_not` | The container is in that state already | The container is not there |
|---|---|---|
| `fail` (default) | The runtime runs the command; most fail | The step fails |
| `ok` | The step passes and says so | The step fails |
| `ok-or-absent` | The step passes and says so | The step passes and says so |

Two more values act on one state only:

| `if_not` | Function | The step acts when the container is | Any other state, or not there |
|---|---|---|---|
| `not-paused` | `unpause-container` | paused | The step passes and says so |
| `not-running` | `kill-container` | running | The step passes and says so |

A rollback that starts a container again uses `ok`: it passes when the
method did not stop the container. A rollback that cleans up uses
`ok-or-absent`. A rollback that must leave no container paused uses
`not-paused`: a container that stopped or is gone passes too.

```toon
rollbacks[1]:
  - name: start-the-api-again
    activity_type: action
    provider:
      type: script
      plugin: tumult-containers
      function: start-container
      arguments:
        container_id: api-server
        if_not: ok
```

## Example

```toon
title: The API comes back after a pause

steady_state_hypothesis:
  title: The API container is healthy
  probes[1]:
    - name: api-health
      activity_type: probe
      provider:
        type: script
        plugin: tumult-containers
        function: container-health
        arguments:
          container_id: api-server
      tolerance:
        type: exact
        value: healthy

method[2]:
  - name: pause-api
    activity_type: action
    provider:
      type: script
      plugin: tumult-containers
      function: pause-container
      arguments:
        container_id: api-server
    pause_after_s: 10.0
  - name: unpause-api
    activity_type: action
    provider:
      type: script
      plugin: tumult-containers
      function: unpause-container
      arguments:
        container_id: api-server
```

The Author page of Krönika asks for the same arguments in a form and writes the experiment for you:

![The Author page with the arguments of pause-container](../images/3.0/screenshots/author-new.png)

---
title: tumult-stress
parent: Plugins
nav_order: 8
---

# tumult-stress

Load the CPU, the memory or the disk of the machine that runs Tumult with
[stress-ng](https://github.com/ColinIanKing/stress-ng), and read how busy
it is. Install `stress-ng` first (`apt install stress-ng` or
`brew install stress-ng`).

```mermaid
flowchart LR
    accTitle: A stress step and its probes
    accDescr: The stress action runs stress-ng for a set time and returns when it ends. The utilization probes read the load of the machine before and after.
    before[Probe: CPU in use] --> stress[cpu-stress runs stress-ng for timeout seconds] --> after[Probe: CPU in use again]
```

## Faults

Each action runs `stress-ng` for `timeout` seconds (30) and returns when it
ends.

Each action loads the machine that runs it. On the daemon or the MCP
server that is the host of the service, so a run starts one only when the
operator lists it, such as `tumult tools allow-function tumult-stress/cpu-stress`.

| Action | What it loads | Arguments |
|---|---|---|
| `cpu-stress` | CPU | `workers` (0 means one per CPU), `load` in percent (100) |
| `memory-stress` | Memory | `workers` (1), `bytes` per worker (`256m`) |
| `io-stress` | Disk | `workers` (1), `hdd_bytes` (`1g`) |
| `combined-stress` | All three | `cpu_workers` (2), `cpu_load` (80), `vm_workers` (1), `vm_bytes` (`256m`), `hdd_workers` (1) |

## Probes

| Probe | Result |
|---|---|
| `cpu-utilization` | CPU in use, 0 to 100 |
| `memory-utilization` | Memory in use, 0 to 100 |
| `io-utilization` | Time waiting for IO, 0 to 100 |
| `spawn-latency` | Milliseconds to start and end one small program (`sh -c true`): it grows when the host is under load |

The probes read `/proc` on Linux, and `top`, `vm_stat` and `iostat` on
macOS. `spawn-latency` is Linux only: it needs a `date` that prints
nanoseconds, and elsewhere it fails with a message.

## Example

```toon
title: The host recovers from CPU load

steady_state_hypothesis:
  title: CPU below 90 percent
  probes[1]:
    - name: cpu-in-use
      activity_type: probe
      provider:
        type: script
        plugin: tumult-stress
        function: cpu-utilization
      tolerance:
        type: range
        from: 0.0
        to: 90.0

method[1]:
  - name: load-the-cpu
    activity_type: action
    provider:
      type: script
      plugin: tumult-stress
      function: cpu-stress
      arguments:
        workers: 4
        load: 80
        timeout: 60
      timeout_s: 90.0
```

## Example: the host stays quick under memory and IO load

```toon
method[3]:
  - name: load-memory-and-io
    activity_type: action
    background: true
    provider:
      type: script
      plugin: tumult-stress
      function: combined-stress
      arguments:
        timeout: 30
      timeout_s: 60.0
  - name: memory-in-use
    activity_type: probe
    pause_before_s: 5.0
    provider:
      type: script
      plugin: tumult-stress
      function: memory-utilization
    tolerance:
      type: range
      from: 0.0
      to: 95.0
  - name: a-program-still-starts-quickly
    activity_type: probe
    provider:
      type: script
      plugin: tumult-stress
      function: spawn-latency
    tolerance:
      type: range
      from: 0
      to: 200
```

`spawn-latency` times one start of `sh -c true`; on Linux only.

To load another host, run `stress-ng` there with
[tumult-ssh](tumult-ssh.md). To load one container, use
`stress-container` of [tumult-pumba](tumult-pumba.md).

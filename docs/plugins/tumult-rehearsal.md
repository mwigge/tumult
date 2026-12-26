---
title: tumult-rehearsal
parent: Plugins
nav_order: 19
---

# tumult-rehearsal

Rehearse a fault without a real system. This script plugin works on files
and on one stand-in worker, all in the folder that Tumult gives the run.
Use it to learn an experiment, to show a demo, or to test a GameDay plan
before it meets a real service.

```mermaid
flowchart TD
    accTitle: Where tumult-rehearsal works
    accDescr: Each step names an area. The area is a folder inside the folder of the run. Files, folders and the stand-in worker all live there. Tumult removes the folder when the run ends, and the worker stops on its own.
    step[A step names an area] --> area[rehearsal/area in the folder of the run]
    area --> files[Files and folders]
    area --> worker[The stand-in worker and its beat file]
    run[The run ends] --> gone[Tumult removes the folder]
    gone --> stop[The worker stops on its own]
```

## Safe by design

| Rule | Detail |
|---|---|
| Only its own folder | Every step but `burn-cpu` names an `area`, a folder inside the folder of the run. A file name is a plain name, never a path |
| Only its own worker | The plugin starts one program in the background: its stand-in worker. No step can name another program |
| The worker ends | Its watchdog ends the beat after `life_s`, or when its area is gone, even when the freeze step was killed. At the end of every run, Tumult ends any worker the run started |
| A freeze stops only the beat | The watchdog goes on |
| The files of the worker are safe | No step writes, moves or removes `worker.pid` or `beat` |
| Only in a run | A step that names an `area` fails outside a run: there is no folder for it |
| Two steps at once | Each step that adds a byte, a file or a folder checks the bounds and writes under one lock of the run. A file is never moved into a folder |

One run holds at most this. A step that would pass a bound fails and names
it:

| Areas | Workers | Size of the files | Files and folders, at any depth |
|---|---|---|---|
| 32 | 4 | 1024 MiB | 1000 |

On the daemon or the MCP server, six steps run only when the operator lists
each one, because they use the disk, a CPU or a process of the service:
`fill`, `make-files`, `burn-cpu`, `start-worker`, `freeze-worker` and
`kill-worker`. The CLI needs no entry.

```bash
tumult tools allow-function tumult-rehearsal/fill
```

## Linux and macOS

| Step | Linux | macOS |
|---|---|---|
| The steps on files | Run | Run |
| `start-worker` | Runs | Needs `setsid`, which macOS does not have |
| `burn-cpu` | Runs | Needs `timeout`, which macOS does not have |

Tumult names the missing program before the first step. On macOS a step that
is killed while it writes can leave the lock of the run behind. The next
step that writes then fails after 60 seconds, and says so.

## Faults

| Action | What it does | Arguments |
|---|---|---|
| `write-file` | Writes a file | `area`, `name`, `text`, `at` |
| `copy-file` | Copies a file to another name, such as a backup | `area`, `from`, `to`, `at` |
| `move-file` | Moves a file, such as an endpoint out of reach | `area`, `from`, `to`, `if_present` (false) |
| `make-folder` | Makes a folder | `area`, `name`, `at` |
| `remove` | Removes a file or an empty folder | `area`, `name`, `fail_after` (false) |
| `clear-files` | Removes the files whose names start with a prefix | `area`, `prefix`, `at` |
| `set-line` | Sets the line `key=value` of a file, such as a bad setting | `area`, `name`, `key`, `value` |
| `fill` | Writes zeros to a file: disk pressure | `area`, `name`, `mebibytes` (1 to 512) |
| `make-files` | Makes files `prefix1` to `prefixN` at once, as batch jobs | `area`, `prefix`, `count` (1 to 100), `delay_ms` (0) |
| `start-worker` | Starts the stand-in worker; it writes the time to `beat` | `area`, `beat_ms` (300), `life_s` (300), `at` |
| `freeze-worker` | Stops the worker for some seconds, then lets it go on | `area`, `seconds` (1 to 60) |
| `kill-worker` | Kills the worker and waits until it is gone | `area`, `signal` (term) |
| `stop-worker` | Stops the worker if it runs; safe to run twice | `area`, `at` |
| `burn-cpu` | Keeps one CPU busy for some seconds | `seconds` (1 to 30) |
| `write-markers` | Writes markers (the time in ms) to a store, and each one to a ledger | `area`, `name`, `ledger`, `marker_count` (1, at most 120), `interval_ms` (500, 100 to 1000), `at` |

`fail_after: true` makes `remove` fail after it removes the file, as a
restart that does not come back.

## Probes

| Probe | Result | Arguments |
|---|---|---|
| `file-state` | `present` or `missing` | `area`, `name`, `kind` (file), `writable` (false) |
| `read-file` | The text of the file, or `missing` | `area`, `name` |
| `line-value` | The value of the line `key=...`, or `missing` | `area`, `name`, `key` |
| `count-files` | How many files start with a prefix | `area`, `prefix` |
| `disk-used` | Percent in use of the disk that holds the run | `area` |
| `worker-state` | `running` or `missing` | `area` |
| `markers-lost` | Seconds of confirmed markers the store no longer has, such as `2.01`. Fails while the store is gone | `area`, `name`, `ledger` |
| `heartbeat-age` | Time since the last beat, in `s` or `ms` | `area`, `unit` (s), `within`, `tries` (1), `interval_ms` (100) |

With `within`, `heartbeat-age` asks again until the age is at most
`within`, up to `tries` times. It then prints the last age, so a tolerance
decides.

A store that loses its newest markers, such as a restore from an old
backup, makes `markers-lost` rise. An `rpo` objective reads it as
`probe.<name>.lost_s`.

## As a control

A step with an `at` argument can be a control. A control runs at every
event of the run, so the step acts only at the event `at` names:
`before_experiment` (the default), `after_experiment` or `both`. As a
method step it always acts.

## Example

```toon
title: The worker beats again after a freeze

controls[1]:
  - name: worker
    provider:
      type: script
      plugin: tumult-rehearsal
      function: start-worker
      arguments:
        area: jobs
        beat_ms: "300"

steady_state_hypothesis:
  title: The worker beats
  probes[1]:
    - name: heartbeat-age
      activity_type: probe
      provider:
        type: script
        plugin: tumult-rehearsal
        function: heartbeat-age
        arguments:
          area: jobs
      tolerance:
        type: range
        from: 0
        to: 1

method[1]:
  - name: freeze-the-worker
    activity_type: action
    provider:
      type: script
      plugin: tumult-rehearsal
      function: freeze-worker
      arguments:
        area: jobs
        seconds: "4"
```

Save it as `worker.toon` and run it with `tumult run worker.toon`. It ends
with `Status: Completed`. What each step printed is in the lake:

```bash
tumult analyze --query "SELECT name, phase, status, output FROM activity_results ORDER BY started_at_ns"
```

| name | phase | status | output |
|---|---|---|---|
| `heartbeat-age` | `hypothesis_before` | `succeeded` | `0` |
| `freeze-the-worker` | `method` | `succeeded` | `froze` |
| `heartbeat-age` | `hypothesis_after` | `succeeded` | `0` |

The age is in seconds, so `1` is good too.

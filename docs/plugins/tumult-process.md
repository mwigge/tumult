---
title: tumult-process
parent: Plugins
nav_order: 10
---

# tumult-process

Kill, freeze or resume a process on the machine that runs Tumult. The
scripts use `kill`, `pgrep` and `ps`, so they work on Linux and macOS.

Each function finds its process by one of three arguments: `pid`, `name`
or `pattern`. When you give more than one, the first in this list wins:

```mermaid
flowchart LR
    accTitle: How tumult-process finds the process
    accDescr: The script uses pid when it is set. Otherwise it uses name, the whole process name. Otherwise it uses pattern, a match on the whole command line.
    pid[pid: one process ID] -->|not set| name[name: the whole process name]
    name -->|not set| pattern[pattern: a match on the command line]
```

## Limits

- A step never signals pid 0 or 1.
- A step never signals Tumult, the parent of Tumult, or a process that
  Tumult started. Tumult starts each script itself, so the script knows
  the pid of Tumult as the pid of its own parent. Over
  [tumult-ssh](tumult-ssh.md) the parent is the shell of the SSH session.
- `name` is the whole name of the process, as `pgrep -x` matches it. A
  `.` in it is a dot. On Linux a process name holds at most 15
  characters.
- `pattern` holds at least 6 characters other than `.`: letters, digits,
  spaces and `_ . / : = @ -`, with 3 letters or digits in a row. In a
  pattern a `.` stands for any character.
- A `name` or a `pattern` that matches more than one process is refused.
  Give `count`, from 1 to 16, to signal up to that many.

What is not stopped: an experiment that may kill processes can stop any
process of the user that runs Tumult, by its name. That includes the
neighbours of the daemon, such as a database or a proxy of the same user.
Run the daemon as a user of its own, and allow the plugin only where that
is what you want.

## Functions

| Function | Kind | What it does | More arguments |
|---|---|---|---|
| `kill-process` | action | Sends a signal | `signal` (`KILL`), `count` (1) |
| `suspend-process` | action | Freezes the process (`SIGSTOP`) | `count` (1) |
| `resume-process` | action | Lets it run again (`SIGCONT`) | `count` (1) |
| `process-exists` | probe | `true` or `false` | |
| `process-resources` | probe | JSON: `cpu_percent`, `mem_percent`, `running` | |

## Example

```toon
title: The API restarts after a kill

steady_state_hypothesis:
  title: The API process runs
  probes[1]:
    - name: api-alive
      activity_type: probe
      provider:
        type: script
        plugin: tumult-process
        function: process-exists
        arguments:
          name: api-server
      tolerance:
        type: exact
        value: true

method[1]:
  - name: stop-the-api
    activity_type: action
    provider:
      type: script
      plugin: tumult-process
      function: kill-process
      arguments:
        name: api-server
        signal: TERM
    pause_after_s: 5.0
```

The check after the method passes only when something, such as systemd,
starts the process again within 5 seconds. To act on a process on another
host, run the script there with [tumult-ssh](tumult-ssh.md).

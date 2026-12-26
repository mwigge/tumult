---
title: Write a plugin
parent: Plugins
nav_order: 1
redirect_from:
  - /plugins/plugin-manifest-spec.html
---

# Write a plugin

A script plugin is a folder with a manifest and shell scripts. You need no
Rust. This page builds a small plugin for nginx, then tests it.

```mermaid
sequenceDiagram
    accTitle: How Tumult runs a plugin script
    accDescr: Tumult runs the script with /bin/sh and passes each argument as a TUMULT variable. The script prints its result and exits. Exit code 0 means the step succeeded, and the printed text becomes the result of the step.
    participant T as tumult
    participant S as Your script
    T->>S: /bin/sh script, arguments as TUMULT_ variables
    S-->>T: stdout, stderr and an exit code
    Note over T: exit 0 is success, stdout is the result
```

## 1. Make the folder

```
tumult-nginx/
├── plugin.toon              # the manifest
├── actions/
│   └── kill-worker.sh       # a fault
└── probes/
    └── connection-count.sh  # a reading
```

## 2. Write the manifest

`plugin.toon` names the plugin and lists its scripts:

```toon
name: tumult-nginx
version: 0.1.0
description: Nginx faults and probes

actions[1]:
  - name: kill-worker
    script: actions/kill-worker.sh
    description: Kill an nginx worker process
    programs[2]: head,pgrep
    arguments[1]:
      - name: worker_pid
        type: integer
        min: 2
        max: 4194304
        description: "The pid of the worker (default: the first worker)"

probes[1]:
  - name: connection-count
    script: probes/connection-count.sh
    description: Count active nginx connections
    programs[2]: awk,curl
```

| Field | What it holds |
|---|---|
| `name` | The plugin name, such as `tumult-nginx`. Give it a name of its own: a name of a plugin of Tumult is refused. Of two allowed folders with one name, only the first in the tool policy runs, and a warning names the other. |
| `version` | A version, such as `0.1.0` |
| `description` | One line about the plugin |
| `actions` | The faults. Each has a `name`, a `script` and a `description`. The list may be empty: `actions[0]:` |
| `probes` | The readings, with the same three fields. The list may be empty. |
| `arguments` | Of an action or a probe: each argument it takes, with its type. A step that gives another is refused. None declared means it takes none |
| `programs` | Of an action or a probe: the programs its script starts. None declared means it finds no program, only the builtins of the shell |
| `docker_socket` | Of an action or a probe: `true` when its script gives the socket of Docker to a container. The function then runs only where Docker is reached through a socket |

`name`, `version`, `description`, `actions` and `probes` are required. A
`script` path starts at the plugin folder and must stay inside it. Name an
action with a verb and a noun (`kill-worker`), and a probe with a noun
(`connection-count`). The fields of an argument, with a worked plugin, are
in [How to add a tool](../security/add-a-tool.md#the-fields-of-an-argument).

### Which programs a step finds

A step finds only the programs its function lists.

| The program | What happens |
|---|---|
| In a folder of the system path: `/usr/local/sbin`, `/usr/local/bin`, `/usr/sbin`, `/usr/bin`, `/sbin`, `/bin` | Found. On macOS the path starts with the two Homebrew folders, `/opt/homebrew/bin` and `/opt/homebrew/sbin`, which the user who installed Homebrew owns, not root |
| In a folder the operator lists under `step_path` in the tool policy | Found. The list takes the place of the system path, so it holds the system folders too |
| In another folder, such as `/snap/bin`, `/opt/<tool>/bin` or a Nix profile | Not found, and the step names it. Link it into a folder of the system path, or let the operator list its folder |
| In a folder that the group or others may write, or that another user owns (not root, not the user of Tumult) | Not found: the folder is left out. On macOS the group `admin` may write it, as Homebrew sets its folders up: its members may become root anyway |
| A wrapper that starts its own name again through `PATH`, in the same process | Stopped, with a message that names it and its path. In a new process it runs as usual |
| An interpreter, such as `sh` or `python3` | Found when listed. It can run any code, so an admin who allows the plugin trusts it in full |

A process step gets the same path. The entry of each program keeps a
`TUMULT_ENTRY_*` variable, and no step may set one.

## 3. Write the scripts

What a script gets, and what it gives back:

| | |
|---|---|
| In | Each argument of the step as `TUMULT_<NAME>`: `worker_pid` becomes `TUMULT_WORKER_PID`. Every value is text. |
| In | On the CLI only, `TUMULT_CONFIG_<NAME>` and `TUMULT_SECRET_<GROUP>_<KEY>` from the `configuration:` and `secrets:` of the experiment. On the daemon and MCP, pass a value as an argument |
| In | `TRACEPARENT` of the step, so a tool the script calls can join the trace |
| Out | stdout is the result of the step. stderr is kept as the error text. |
| Out | Exit code `0` means success. Any other code fails the step. |

| Rule | Detail |
|---|---|
| The shell | Tumult runs each script with `/bin/sh`, whatever its first line names. Write plain POSIX shell |
| Argument names | A valid variable name. Two names that differ only in case are refused |
| Checked before a run | `tumult validate` checks the argument names, and that each script is in the plugin folder |
| Time | The `timeout_s` of the step, 300 seconds when it gives none, and never more than 3600 |
| Output | At most 8 MiB of each stream is kept |
| The end | On a timeout or a stop, Tumult kills the process group of the script: the script and every process it started there |
| What the script leaves | A step ends when its script exited and its output is closed. A process that stays must not hold that output: start it with `>/dev/null 2>&1`, or send its output to a file in `TUMULT_RUN_DIR`. Else the step runs until its `timeout_s` and fails |

A process that leaves the group, with `setsid`, lives on. There are two ways to
end it. Do both, as `entropy-drain` and `stop-entropy-drain` of
tumult-timewarp do:

| Who ends it | What the script does |
|---|---|
| The stop function of the plugin | Write the pid to a file in `TUMULT_RUN_DIR`, the folder of the run of the plugin. The stop function reads it, checks that the process is its own, and ends it |
| Tumult, at the end of the run | Name the session in `sessions/` of that folder. The name of the file is the pid of the session leader, and the file holds the start time of the leader, the 22nd field of `/proc/<pid>/stat` |

```bash
# In the script that leads the session; its program name holds no blank.
mkdir -p "${TUMULT_RUN_DIR}/sessions"
cut -d ' ' -f 22 "/proc/$$/stat" > "${TUMULT_RUN_DIR}/sessions/$$"
```

Keep `TUMULT_RUN_DIR` in the environment of the process: Tumult signals only a
process that shows it. Always claim the session of a program that sets its
title, such as `sshd`, nginx, PostgreSQL or Redis: the title writes over the
environment, and without a claim nothing shows that it comes from the run. With
the claim the run waits for a person, and its stop function must end it. A run with a process that Tumult can not end waits in
`rollback_pending`: see
[When a run says that it is done](../architecture/runs-and-approvals.md#when-a-run-says-that-it-is-done).

An action, `actions/kill-worker.sh`:

```bash
#!/bin/sh
set -eu

WORKER_PID="${TUMULT_WORKER_PID:-$(pgrep -f 'nginx: worker' | head -1)}"
if [ -z "$WORKER_PID" ]; then
    echo "no nginx worker process found" >&2
    exit 1
fi

kill -9 "$WORKER_PID"
echo "killed nginx worker pid=$WORKER_PID"
```

A probe, `probes/connection-count.sh`. It prints one number that a
tolerance can check:

```bash
#!/bin/sh
set -eu

CONNECTIONS=$(curl -s http://localhost:8080/nginx_status | awk '/Active connections/ {print $3}')
if [ -z "$CONNECTIONS" ]; then
    echo "failed to read nginx status" >&2
    exit 1
fi
echo "$CONNECTIONS"
```

### Take values as data

A value can hold any text: a space, a quote, a `;` or a new line. Use it
as data, never as shell code:

- Quote every expansion: `"$TUMULT_HOST"`, not `$TUMULT_HOST`.
- Give a value to a tool as one argument of its own. Never put it in a
  string that a second shell reads, such as `sh -c "..."`, `eval`, `ssh`
  or `docker exec ... sh -c "..."`. When you need a second shell, give it
  the value as an argument: `sh -c 'nslookup "$1"' sh "$TARGET"`.
- Build a list of arguments with `set --`, never in one string.
- Check a value that has a known form before you use it, such as a host
  name, a port, a number or a duration. The checks in
  `plugins/lib/validate.sh` refuse any other text. They also refuse a `-`
  first where a tool would read the value as an option. Check with a
  `case` pattern, not with `echo | grep`: `grep` reads a value line by
  line, so it takes a value whose first line alone is good.
- Put a value in SQL, a config file or a `sed` program only after such a
  check.
- Never start a program, an image or a command that a `TUMULT_*` value
  names: an experiment sets those values. Read such a name from a variable
  with another first word, such as `NGINX_TOOL`. Only the operator can set
  that one.

## 4. Test it

Allow the folder in your tool policy, then run `tumult`. Allow it again
after each change: a run refuses a plugin whose files changed. The script
kills the pid it gets, so test it on a process you started yourself. See
[where Tumult finds plugins](index.md#where-tumult-finds-script-plugins).

```bash
tumult tools allow-plugin plugins/tumult-nginx  # the admin allows the folder
tumult discover --plugin tumult-nginx       # Tumult sees the plugin
sleep 600 &                                 # a process of your own to kill
TUMULT_WORKER_PID=$! sh plugins/tumult-nginx/actions/kill-worker.sh
tumult init --plugin tumult-nginx           # experiment.toon that reads your first probe
tumult validate experiment.toon
```

`tumult init --plugin` writes a starter experiment whose first step reads
the first probe of your plugin. Add a step that calls your action, then
`tumult run experiment.toon`. Each step shows its output in the journal
and on the run page of Krönika:

![The steps of a run, each with its result](../images/3.0/screenshots/run-detail.png)

## 5. Share it

There is no central registry. Pack the folder as a `.tar.gz`, keep it in a
git repository that people clone, or copy it into a container image next
to `tumult`. Each admin allows the folder with
`tumult tools allow-plugin`. Add a `README.md` that names the arguments of
each script.

Tips:

- Start each script with `set -eu`.
- Make an action safe to run twice where you can.
- Add a rollback action for each fault that does not end by itself.
- An undo may run more than once. A run rolls back again when a process of it
  ended while the rollback ran, and a retry runs every rollback step again.
  Make an undo succeed when there is nothing to undo, and make it remove every
  copy of the fault. `unpause-container` and `start-container` do so with
  `if_not: ok`.
- Name the plugin `tumult-<technology>`.

## Shared checks

The bundled script plugins check their inputs with the functions in
`plugins/lib/validate.sh`, such as `validate_integer` and `validate_enum`.
A script in `actions/` or `probes/` loads the file from two folders up:

```sh
. "$(dirname "$0")/../../lib/validate.sh"
```

A bundled plugin is in the binary with the `lib` folder, and a run
copies both. A plugin an admin allows is its own folder only: a run can
not load a file outside it. Keep the checks of your plugin in its own
folder.

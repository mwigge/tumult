---
title: What an experiment may run
parent: Security
nav_order: 1
summary: "An experiment runs only the tools Tumult provides; an admin adds anything else in one policy file"
---

# What an experiment may run

An experiment runs only the tools Tumult provides: its native actions and
its bundled script plugins. Anything else, such as a free `process` step,
runs only when an admin lists it in the [tool policy file](tool-policy-file.md).
No switch turns this off.

![What decides a step: two seats, one judge](../images/3.0/diagrams/flow-tool-policy.svg)

## Two seats

The same experiment can run on two seats. The rules are stricter on a
service, because the caller does not own the host.

| | Person at the terminal | A service |
|---|---|---|
| Programs | `tumult run`, `tumult validate`, `tumult gameday run`, `tumult autopilot` | `tumultd`, `tumult mcp serve`, `tumult-mcp` (stdio and HTTP) |
| Who owns the host | You | The operator |
| Policy file | `/etc/tumult/tools.toon`, else `~/.tumult/tools.toon`; both there is an error | `/etc/tumult/tools.toon`, else the file of the operator; both there stops the start |
| Reads values of the host | Your environment and files | Only what `env_names` and `secret_sources` list |

## What decides each kind of step

| Kind of step | Example | Person at the terminal | A service |
|---|---|---|---|
| Native action | `tumult-hold` `hold` | Runs | Runs |
| HTTP request | `tumult-http` `check` | Any host but a link-local or metadata address. A step that carries a secret needs its host in `http_hosts` | Its host in `http_hosts`. No loopback or site-local address unless the host is an exact entry |
| Bundled script plugin | `tumult-containers` `pause-container` | Runs | Runs. Each argument that names a target matches `targets` |
| A marked function: it drops data on purpose or acts on the host of the service | `tumult-db-redis` `flush-all`, `tumult-rehearsal` `fill` | Runs | A [`service_functions`](tool-policy-file.md#service_functions) entry |
| Your own script plugin | `acme-queue` `drain` | An `allow_plugins` entry with its digest | The same |
| `process` step | `path: sh` | An exact `allow_steps` entry | The same |
| SSH command | `tumult-ssh` `execute` | An exact `allow_remote` entry | The same |
| A bundled tool over SSH | `tumult-ssh` `run_tool` | Runs with the agent key and known hosts | An `allow_remote` entry for its host, user and port |
| Kubernetes | `tumult-kubernetes` `delete_pod` | Runs | Its namespace in `targets` as `namespace:<name>`. A step of a node, or of no namespace, does not run |
| Cloud | `tumult-cloud` `aws_ec2_stop_instance` | Runs with your account | A `cloud` entry such as `aws/ec2_stop_instance` |
| An image the operator sets | `TUMULT_PUMBA_IMAGE` | Its name in `images` | The same |
| Load | `load:` with `tool: k6` | k6 or oha. A k6 script in the working folder or the folder for files | A bundled k6 script, or one in a `load_scripts` folder. An `oha` URL in `http_hosts` |
| Any other load tool | `tool: jmeter` | Refused | Refused |

On both seats a step may not set `PATH`, a variable of the loader or of a
shell, or a variable that changes how a tool behaves (such as `HOME`,
`KUBECONFIG` or a proxy). The admin passes such a variable to every step
with `step_env`.

## The order of the checks on a service

| Order | The judge checks | A refused step learns |
|---|---|---|
| 1 | The form of the step: no placeholder in a name, only declared arguments, each value in its form | Which argument is wrong |
| 2 | The `service_functions` entry of a marked function | The entry it needs, and the command that adds it |
| 3 | The other lists: `targets`, `http_hosts`, `cloud`, `allow_plugins`, `images` | Which list and which argument |

A caller without the entry of a marked function learns only that entry. It
never learns whether its target is in `targets`.

## The check runs twice

1. Before the first step, Tumult fills in the values and judges the whole
   plan: the method, the rollbacks, the steady-state probes, the guards,
   the controls and the load. It names every refused step at once. A run
   whose rollback is refused does not start.
2. When each step starts, Tumult judges it again. A script plugin runs from
   a private copy of the files that were checked.

`tumult validate` and `tumult run --dry-run` print the verdict without
running a step.

## A refused step, from start to fix

This old step checks a URL with `curl` in a shell:

```toon
title: The shop answers
method[1]:
  - name: shop-health
    activity_type: probe
    provider:
      type: process
      path: sh
      arguments[2]: "-c", "curl -sf -m 5 http://shop.internal:8080/health"
```

`tumult validate` names the step, the rule and the command that allows it.
Nothing runs:

```console
$ tumult validate check-shop.toon
error: Tumult starts nothing, because 1 step may not run:
  step 'shop-health' starts a program of its own. Tumult runs only the tools it provides and the programs an admin allowed. Use a tool of Tumult, such as tumult-http for a health check. tumult discover lists them. Or ask an admin, who can allow this step with: tumult tools allow-step check-shop.toon shop-health
On a machine of your own, you are the admin.
```

There are two fixes. The first is better.

**Use a tool Tumult provides.** The same check as a native step:

```toon
title: The shop answers
method[1]:
  - name: shop-health
    activity_type: probe
    provider:
      type: native
      plugin: tumult-http
      function: check
      arguments:
        url: "http://shop.internal:8080/health"
        body_contains: ok
        timeout_s: 5
```

```console
$ tumult validate check-shop.toon
...
Tool policy: every step is a tool Tumult provides

Validation passed.
```

A check of `tumult-http` passes on a 2xx answer. `curl -f` also passed a
3xx one.

**Or let the admin allow this exact step.** Only when no tool does the job:

```console
$ tumult tools allow-step check-shop.toon shop-health --reason "shop health check until it moves to tumult-http"
The tool policy ~/.tumult/tools.toon now allows step 'shop-health' of check-shop.toon.
It is for the runs you start with tumult. A server (tumultd, tumult-mcp) does not read this file: for its runs, run this command again with --policy <the file of the server>.
```

The entry holds the whole command, so any change to the step needs a new
entry:

```toon
allow_steps[1]:
  - program: sh
    arguments[2]: "-c","curl -sf -m 5 http://shop.internal:8080/health"
    added_by: "ops-admin"
    reason: "shop health check until it moves to tumult-http"
```

```console
$ tumult run --dry-run check-shop.toon
...
Tool policy: 1 step runs under an entry of the admin:
  step 'shop-health' runs under an allow_steps entry of the tool policy, added by ops-admin
```

A run that uses such an entry warns in its log, and its journal names the
step and the entry.

<!-- Screenshot to come: docs/images/3.1.2/screenshots/run-refused-tool-policy.png, the run page of Krönika for a run the daemon refused before its first step, with the error that names the refused step and its rule. -->

## Rehearse a fault in the folder of the run

A fault on files or on a process used to be a `process` step that wrote
under `/tmp` or killed a process by name. The bundled
[`tumult-rehearsal`](../plugins/tumult-rehearsal.md) plugin does the same
in the folder of the run, and runs with no entry on the CLI.

| What it holds | Where | Bound of one run |
|---|---|---|
| Areas | `rehearsal/<area>` in the folder of the run | 32 |
| Stand-in workers | One in each area, started by `start-worker` | 4 running |
| Files | Written by `write-file`, `fill`, `make-files`, `write-markers` | 1024 MiB in all |
| Files and folders | At any depth of the areas | 1000 |

A step that would pass a bound fails, and its message names the bound.
The eleventh `make-files` step of 100 files in one run gave:

```text
error: the areas of a run hold at most 1000 files and folders
```

The areas go with the folder of the run, so no file lasts from one run to
the next. On a service, `fill`, `make-files`, `burn-cpu`, `start-worker`,
`freeze-worker` and `kill-worker` need a `service_functions` entry each:
they use the disk, a CPU or a process of the service.

## Processes a run started end with the run

Some bundled scripts start a process that outlives its step. Each one
starts it in a session of its own and names that session in `sessions/`
of the folder of the run. When the run ends, Tumult ends every process of
each such session.

| Function | Starts | Ends with the run, or before |
|---|---|---|
| `tumult-rehearsal` `start-worker` | The stand-in worker of an area | `stop-worker`, `kill-worker`, its `life_s`, or when its area is gone |
| `tumult-timewarp` `entropy-drain`, `rng-pressure` | A reader of the random source | `stop-entropy-drain`, or when its seconds are up |
| `tumult-net` `start_proxy` and each fault of `tumult-net` | The proxy, a program of Tumult | `stop_proxy` of the same run |
| `tumult-loadtest` `k6-start` | k6, under a small wrapper that leads the session | `k6-stop` |

A session file says where to look, never whom to end: a step can write any
file it likes. On Linux, a process gets a signal only when all of this holds:

- It is in a claimed session, and it started no earlier than the file says.
- Its own environment names a path in the private folder of this run. Each
  step gets that folder, and every program it starts inherits it.
- It is not process 1, Tumult itself, or a parent of Tumult.

Tumult takes hold of the process, checks it, and then signals that same one,
so a pid that the system gave again is never signalled. `k6-stop` checks the
same facts before it signals.

Then Tumult looks for what is left: a process that names a folder of the run,
and one that may come from the run and does not show it. It sends those no
signal. The run then waits in `rollback_pending`, and the log of the service
names them.

After a crash of the daemon, its next start does the same, and it uses the
session files only on the same boot of the host and in the same container. The
daemon claims the k6 or the oha of a `load:` block the same way while it runs.
See [When a run says that it is done](../architecture/runs-and-approvals.md#when-a-run-says-that-it-is-done).

## What the journal records

| Field of `tool_policy` | What it holds | Example |
|---|---|---|
| `digest` | The SHA-256 of the policy file | `9b2f...` |
| `admin_steps` | Each step that ran under an entry of the admin | `step 'check-health' runs under an allow_steps entry of the tool policy` |
| `plugins` | Each script plugin: name, origin and digest of its files | `tumult-containers`, `bundled` |
| `host_variables` | The variables of the host the run read | `CHAOS_DB_HOST` |
| `secret_files` | The secret files the run read, as written | `/run/secrets/db/password` |
| `step_env` | The `step_env` variables the steps got | `DOCKER_HOST` |
| `packages` | Each package Tumult installed for the run: name, version, package manager and who asked | `stress-ng`, `0.17.8`, `apt`, `setting` |

It holds names only, never a value.

Krönika shows the steps of `admin_steps` on the page of the run and in
**Approvals**, before the run and once it started. See
[Steps the operator allowed](../architecture/runs-and-approvals.md#steps-the-operator-allowed).

## Limits

These are true, and the policy does not change them:

- A tool Tumult provides can still do harm with a bad argument, such as a
  stop of the wrong container. Approvals and [execution bindings](../guides/execution-bindings.md)
  guard what a run may touch.
- Access to Docker is root on that host. A tool that starts a container can
  reach what root can.
- A person with a shell on the host does not need Tumult to run a command.
- The private copy of a plugin is not a sandbox. A script can read any file
  its user can read.
- A step finds its programs only on the fixed system path, or on the
  folders of `step_path`.
- `HOME` of a step is a folder of its run. A tool that reads its settings
  from the home folder, such as `docker`, `psql` or `kubectl`, needs its
  variable under `step_env`, such as `DOCKER_CONFIG`, `PGPASSFILE` or
  `KUBECONFIG`.

What Tumult can see of the processes of a run has limits too:

| Where | What Tumult can do |
|---|---|
| Linux 5.3 or later | It ends the claimed sessions of the run, and finds what is left |
| An older Linux | It finds what is left, and signals nobody |
| macOS | It asks whether a claimed session may still run, and signals nobody |

- Where Tumult signals nobody, a run whose session may still run says that it
  can not tell. A k6 or a reader of the random source
  runs until its own stop step or its own time. The rehearsal worker still
  ends when its area is gone.
- Tumult can not see that a process comes from a run when nothing in its
  environment names the run and it is in no claimed session. A program that
  sets its title writes over its environment, with no intent to hide: `sshd`
  does, and by their documents nginx, PostgreSQL and Redis do too. A script
  that starts such a program must [claim its
  session](../plugins/authoring-guide.md).

| What a step or a person starts | What the look does |
|---|---|
| A process that hides its environment in a control group of its own | It misses it |
| A program that starts its successor and ends, again and again within about a millisecond | It can miss it every time |
| A program that hides its environment, as `sudo` does, started by hand in the terminal of `tumult run`, from a shell that is newer than the run | It can not tell it from one of the run, and the run says so |

- Tumult removes the folders of a run at its end, and enters nothing that a
  step mounted there. On macOS it sees only a mount of another file system.
- With `/proc` mounted with `hidepid`, a process that a step starts as another
  user, as with `sudo`, can not be seen after its run. The daemon warns of it
  once in its log when it starts (`run.left_behind.proc_hides`).
- Of the native plugins only `tumult-net` starts a program that outlives its
  step. The others work through an API, or end with their step.
- A daemon or MCP server that ran before 3.1.2 must list its entries after
  the upgrade: see [Set up a daemon after the upgrade](daemon-after-the-upgrade.md).

## Next

- [The tool policy file](tool-policy-file.md): every list and its command
- [How to add a tool](add-a-tool.md)
- [What only the operator names](../plugins/index.md#what-only-the-operator-names)

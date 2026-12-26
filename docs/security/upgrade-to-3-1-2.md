---
title: Upgrade from 3.1.1 to 3.1.2
parent: Security
nav_order: 0.5
summary: "Every change of 3.1.2 that asks something of you: what changes, who it touches and what to do"
---

# Upgrade from 3.1.1 to 3.1.2

3.1.2 is stricter about what may run and who may ask for it. The lake
moves from schema v34 to v37 when the new build opens it. Some files and
settings need a change from you. This page has one row for each.

```mermaid
flowchart LR
    accTitle: The upgrade in five steps
    accDescr: Check your experiments with the new CLI. List what they need in the tool policy file. Back up the lake. Replace the services and start them. Run one experiment in a test environment. A refused run names what to list, so you go back to the list.
    check[Check your experiments] --> list[List what they need]
    list --> backup[Stop and back up]
    backup --> replace[Replace and start]
    replace --> try[Run one test]
    try -->|refused| list
```

## Find your rows

| You | Read |
|---|---|
| Run `tumult` in a terminal or in CI | [Experiments](#experiments) |
| Run the daemon `tumultd` (Krönika) | [Experiments](#experiments), [The daemon](#the-daemon) |
| Run the MCP server | [Experiments](#experiments), [The daemon](#the-daemon) for the tool policy, [The MCP server](#the-mcp-server) |
| Use the Docker images or a clone | [Images and compose files](#images-and-compose-files) too |

## Before you start the new daemon

| You have | What happens | What to do first |
|---|---|---|
| `TUMULT_ENVIRONMENT` set already, or [bindings](../guides/execution-bindings.md), with a name such as `eu-west-1` or `customer-a` | The name does not say whether it is production, so 3.1.2 takes it for a test place. People may then approve the runs they asked for. 3.1.1 refused that | Is it production? List the name before you start 3.1.2: `TUMULT_PRODUCTION_ENVIRONMENTS=eu-west-1,customer-a` |

The daemon warns of each such name at its start, with the event
`environment.not_clear`, and an admin reads it on the page **Approvals**. See
[who may approve a run](../architecture/runs-and-approvals.md#who-may-approve-a-run).

## Do it

1. Install the new `tumult` CLI, and check each experiment with it. It
   runs nothing:

   ```bash
   for file in experiments/*.toon; do tumult validate "$file" || echo "refused: $file"; done
   ```

2. Do what your rows below say.
3. Wait until no run is active. Stop `tumultd` and the MCP server.
4. Back up the lake: `tumult store backup --output <dir>`. The first open
   also copies the lake to `lake.duckdb.v34-to-v37.bak` beside it, so keep
   as much disk free as the lake takes.
5. Replace the services or their images, and start them.
6. Check `GET /readyz` of the daemon: `"schema": 37`. With sign-in on it
   needs a token, see [health endpoints](../operate/daemon-settings.md#health-endpoints).
7. Run one experiment in a test environment. A refused run starts no step,
   and its error names what to list.

## Experiments

These rows touch everyone who writes or runs an experiment, on every seat.

| What changes | Who it touches | What to do |
|---|---|---|
| A `process` step runs only when an admin listed that exact step | Experiments with `type: process`, such as `sh` or `curl` | Use a tool of Tumult, such as [`tumult-http`](../plugins/tumult-http.md). Or `tumult tools allow-step <experiment> <activity>` |
| An SSH command runs only when an admin listed it | Steps of `tumult-ssh` `execute` | `tumult tools allow-step <experiment> <activity>` |
| Your own plugins load only from a listed folder. `./plugins`, `~/.tumult/plugins` and `TUMULT_PLUGIN_PATH` are no longer read | Anyone with a plugin of their own | [Declare its arguments and programs](#a-plugin-of-your-own) in its manifest, then `tumult tools allow-plugin <folder>`. Again after each change of its files |
| A plugin of your own can not have the name of a plugin of Tumult | Anyone who replaced a plugin of Tumult with a changed copy | Give your copy its own name, and use that name in your experiments |
| An experiment can not name a program or an image that a plugin starts | Steps with `k6_binary`, `kafka_dir`, `faketime_cmd`, `target_cmd`, `pumba_image`, `stress_image`, or `image` of a Kubernetes fault | Remove the argument. For an image, set [its variable](../plugins/index.md#what-only-the-operator-names) and list the image under `images`. For a program outside the system path, list its folder under [`step_path`](tool-policy-file.md) |
| A plugin refuses an argument it does not declare, or a value outside its limits | Steps with old or misspelled arguments, such as `broker_host`, `tw_state_dir`, `k6_pidfile` | Remove or mend the argument the refusal names. `tumult discover --plugin <name>` lists the right ones |
| A file that a step names stays in one folder, `~/.tumult/files` | `backup_path`, `ledger_path`, `k6_out`, `k6_results` | Use a plain file name, or set `TUMULT_FILES_DIR` to your folder. See [Files of a step](../plugins/index.md#files-of-a-step) |
| A step starts with a small environment, and `HOME` is a folder of its run | Steps that need `DOCKER_HOST`, `KUBECONFIG`, `PGPASSFILE` or a file of your home | `tumult tools allow-step-env <NAME>`. See [the table by tool](../guides/variables-and-secrets.md#after-the-upgrade) |
| k6 no longer downloads another k6 for a script that needs an extension | k6 scripts that import an extension | Build a k6 with the extension. For a `load:` block, name it in `TUMULT_K6_BINARY`. For a `k6-start` step, install it as `k6` in the system path. See [Load testing](../guides/load-testing-guide.md) |
| A script step runs 3600 seconds at most | Steps with a longer `timeout_s` | Lower it, or split the step |
| `tumult-process` takes a `name` as the whole name, wants 6 characters in a `pattern`, and signals one process | Steps that kill or freeze by name | Write the whole name. For more than one process, set `count` |
| `tumult run`, its `--dry-run` and `tumult gameday run` refuse a plan when a program of a step is missing | CI jobs that dry-run on a machine without the tools | Use `tumult validate` there: it warns and goes on. To get the program: `tumult tools install <tool>`. See [Install the programs of a tool](install-programs.md) |
| A `run_tool` step is refused before the run when its remote host answers and lacks a program | Steps of `tumult-ssh` `run_tool` | Run the command of the refusal on that host |
| Four templates have other parameters: `cpu-stress` and `memory-stress` take `seconds`, `net-latency` takes `delay_ms`, `clock-skew` takes no `plugins_dir` | Scripts that call `tumult new --from` | Change the parameter |
| The scaffold takes a URL to probe, not a command | Callers that send `probe_command` | Send `probe_url` |
| A TOON file is read by a stricter reader | Files written by hand | `tumult validate <file>` names the line and what to write. See [Older TOON files](#older-toon-files) |

### Older TOON files

3.1.2 moves to version 0.7 of the TOON library. The files and journals of
3.1.1 are still read. Some forms go away in a later release, and a few
files are refused.

| In your file | What 3.1.2 does | What to write |
|---|---|---|
| A blank line inside a list, a quoted text over two lines, or a level that is not two spaces deep | Reads it, with a warning | What the warning says |
| Something other than the number in the brackets, or a space beside them: `rows[2,]: 1,2` or `rows[1] {x}:` | Reads it, with a warning | `rows[2]: 1,2` or `rows[1]{x}:` |
| A table row whose first value starts with `#` or has a colon | Reads it, with a warning. A line that starts with `#` is a comment now | Put that value in quotes: `"#alerts",5` or `"http://shop",5` |
| A value that 3.1.1 read otherwise: `1.` as a number, a tab at the end of a value, a number of 20 digits or more, or a key that starts with `#` | Refuses the experiment or GameDay, so an approved run never gets another value | The value the error shows |
| A key written twice in a GameDay, a journal or a plugin manifest | Refuses the file. 3.1.1 used the last one | Keep one of the two |
| Very long field names of a table in a file of many lines | Refuses the file, as it could take much memory. The longest line with such names counts for every line | Shorter names, or each row as `- name: value` lines |

A journal that Tumult wrote gives no warning. A run of 3.1.1 that the
upgrade cut off is rolled back with the values it ran with.

A quoted key with a dot, such as `"app.kubernetes.io/name"`, now gets to its
step as you wrote it. 3.1.1 put a hidden character in front of it when it was
not the first key. The rollback of a run that was cut off uses the right name
too, when that run stored no plan of its own.

### A plugin of your own

A manifest of 3.1.1 names neither the arguments nor the programs of a
function. From 3.1.2 a step that gives an undeclared argument is refused. A
script that starts an undeclared program does not find it, and fails in
the middle of its work.

Before:

```toon
actions[1]:
  - name: pause-queue
    script: actions/pause-queue.sh
    description: Pause a queue
```

After:

```toon
actions[1]:
  - name: pause-queue
    script: actions/pause-queue.sh
    description: Pause a queue
    programs[2]: curl,date
    arguments[1]:
      - name: queue
        type: text
        required: true
        pattern: "[a-z][a-z0-9-]{0,62}"
        description: "The queue to pause"
```

- `arguments`: one entry for each `TUMULT_` variable the script reads as an
  argument. `TUMULT_QUEUE` is `queue`.
- `programs`: each program the script starts. The builtins of the shell,
  such as `echo`, need no entry.

`tumult tools allow-plugin` warns about each function that lacks one:

```text
warning: the function 'pause-queue' declares no program, so its script finds only the builtins of the shell: name each program it starts under `programs`
warning: the function 'pause-queue' reads TUMULT_QUEUE, which its manifest does not declare: a step that gives one is refused until it is under `arguments`
```

It reads the script of the function, not the files that script sources.
Every field is in [How to add a tool](add-a-tool.md).

## The daemon

| What changes | Who it touches | What to do |
|---|---|---|
| More names of an environment count as production or staging, such as `eu-prod`, `prd`, `prod1` and `eu-staging` | Runs in such an environment: they get a higher risk tier, and need an approval | Nothing, or rename the environment. See [which names count](../architecture/runs-and-approvals.md#which-names-count-as-production) |
| A dry run with no `env` answers for `dev`, as the run does | Scripts that read a `null` tier | Send `env` |
| An admin [allows a test](../guides/execution-bindings.md) in Krönika, in place of a line in the bindings file | Servers with a bindings file | Nothing: old files still work, and their lines mean what they did. The daemon now writes the file next to the database, and keeps your lines. 3.1.1 does not read a file with a line that a click made: to go back, take those lines out first |
| Outside production a run of a bound plan starts without an approval, when its fault ends by itself or the test undoes it: tier T1 and T2, staging too, also from a schedule or a GameDay. The run says who allowed it | Servers with a bindings file and `TUMULT_ENVIRONMENT` set to a name that does not say production. Without `TUMULT_ENVIRONMENT` such a run waits, as in 3.1.1 | Is one of the names production? List it in `TUMULT_PRODUCTION_ENVIRONMENTS` before you start 3.1.2. To keep an approval of each run, take the line out of the file |
| A plan that calls a fault a `probe` no longer counts as one that only measures, also with a line in the bindings file. So does one that names another environment under `target` than its run | Plans with an action of a plugin, such as `tumult-ssh` `execute`, under `activity_type: probe` | Write `activity_type: action`. Until then a person approves each run |
| An upgrade of Tumult changes its built-in tools, so a test that an admin allowed in Krönika waits for a person again | Servers with [allowed tests](../guides/execution-bindings.md), at each later upgrade | Make the dry run and allow the test again. A line you wrote in the file stays |
| An agent makes no schedule of a fault any more. Nothing marks the ones that an agent made in 3.1.1 | Servers where an agent with an API token made schedules | Look through the page **Schedules**, and delete what no person wants |
| A run reaches only the hosts, containers, namespaces and cloud functions you list. A function that drops data or loads the host needs an entry too | Every daemon and every MCP server | Follow [Set up a daemon after the upgrade](daemon-after-the-upgrade.md): four steps, with each list and its command |
| There is one tool policy file. The system file beside a named file is an error, and nothing starts | A host with a system file and a file named by `--tool-policy` or `TUMULT_TOOL_POLICY`. For the CLI, a file in the home folder counts too | Keep one, and move the other away. The error names both. See [The tool policy file](tool-policy-file.md) |
| One person approves a run. For tier T3 that person is an admin. The one who asked may approve it outside production, when `TUMULT_ENVIRONMENT` of the daemon or a binding says that it is not production | Teams that had two approvers for T3, and a server where nobody set `TUMULT_ENVIRONMENT` | Set `TUMULT_ENVIRONMENT` on `tumultd`: `production`, or the real name of a test server. With sign-in off there is one user, who counts as the one who asked: such a daemon needs `TUMULT_ENVIRONMENT=dev` to run a fault. List the names of your production that Tumult can not know in `TUMULT_PRODUCTION_ENVIRONMENTS`. See [who may approve a run](../architecture/runs-and-approvals.md#who-may-approve-a-run). In production, have two people: one asks, an admin approves. A run that waits from 3.1.1 needs one approval now. When a step of it is refused by the new tool policy, it can not be approved, and the answer names the step. Reject it, change the experiment and ask again |
| A schedule whose plan the tool policy refuses makes a run that has failed at once, with the step and the rule as its error. No step starts | A schedule of a definition you registered before the upgrade | Do a dry run of the definition of each row of the Schedules page in **New run**, for its environment: it names each refused step. After the upgrade, the last run of such a schedule is `failed`. List the step or change the plan, and make the schedule again |
| A plan with a rollback that acts, a control or a load is no longer tier T0, also when its method only probes | A plan of probes with one of these that you bound to an environment. It started with no approval, also from a schedule or a GameDay | One person approves each run of it now: an admin in production, else an approver. To start it with no approval, take out what acts. See [risk tiers](../architecture/runs-and-approvals.md#risk-tiers) |
| An approval holds for one exact plan: its steps, environment, target and tools. A change to any of them voids it | Teams that change a plugin while a run waits. After an upgrade of the daemon, a waiting run may ask again | Approve the run again. The page of the run says what changed |
| The daemon checks each step of a plan before it takes the request | Callers of the API that sent a plan the policy refuses, or whose program is missing. They get a 422 now, where the run failed later | Read `refusals` in the answer. `POST /api/runs/dry-run` gives them without a request |
| One person verifies a manual record. `manual_required_signoffs` has no effect | Org files with that setting | Remove it. `tumult org check` warns while it is there |
| Krönika tells the browser to run its own scripts only, and to show it in no frame | A proxy that adds a script to a page, or a page of yours with Krönika in a frame | See [Behind a proxy](what-a-browser-is-told.md#behind-a-proxy) |
| The import of a topology refuses an empty name, a hidden character, a text of more than 255 characters and a file over 2 MiB, 5000 services or 20000 dependencies | Topology files that hold one | Change what the error names. The stored topology stays as it is |

## The MCP server

| What changes | Who it touches | What to do |
|---|---|---|
| Over HTTP the server answers only to host names it knows | Clients that call it by any name but `localhost` | Name each host in `TUMULT_MCP_ALLOWED_HOSTS`. See [Host names](../guides/mcp-guide.md#host-names) |
| The tools read and write files in one folder, the workspace | Everyone who keeps experiments beside the server | Copy them to the workspace, and change the paths your clients send. See [the MCP server in production](../guides/production-deployment.md#mcp-server) |
| Over HTTP a shared token only reads, and goes in the next release | Callers with `TUMULT_MCP_TOKEN` or a token of `TUMULT_MCP_AUTH_CONFIG` | Set `TUMULT_DAEMON_URL` on the server. Each user makes a [token for MCP](../guides/mcp-guide.md#tokens-for-agents) and puts it in their client |
| With `TUMULT_DAEMON_URL` set, every HTTP request needs a token, on loopback too | A server beside a daemon that had no token | The same: a token for MCP for each user |
| `tumult_topology_import` needs the role `admin`, and `tumult_autopilot_respond` needs `approver` | Agents that call them as an operator | Use the token for MCP of a user with that role |
| Over HTTP no tool runs a step on the host of the server. `tumult_run_experiment`, `tumult_gameday_run`, `tumult_autopilot_run`, and `tumult_autopilot_respond` with `approve=true`, are refused | Every agent that runs experiments over HTTP | Set `TUMULT_DAEMON_URL`. The agent calls `tumult_dry_run`, then `tumult_submit_run`. Another person approves the run, unless it only measures (tier T0). See [Ask for a run](../guides/mcp-guide.md#ask-for-a-run). Over stdio nothing changes |
| Without `TUMULT_DAEMON_URL` a server over HTTP reads and validates only | A server over HTTP with no `tumultd` | Start one and name it, or use the server over stdio |
| The MCP server over HTTP needs no `TUMULT_DAEMON_TOKEN` | Your own compose, Kubernetes and systemd files | Remove it, and revoke that token. Over stdio it stays: it is your own token |
| `tumult_validate` judges the tool policy and the filled values too, as the CLI and the daemon do | Callers that read `Valid` as "it may run" | Read the refusal: it names the step and the rule |
| A tool refuses an argument it does not know | Clients that send extra arguments | Remove the argument the error names |
| `tumult_report` writes a new file only | Callers that wrote over an old report | Give each report a new name |
| The server takes one request in a message, and some error codes are new | Clients of your own that send batches or read error codes | Send requests one by one. The codes are in the [changelog](https://github.com/mwigge/tumult/blob/main/CHANGELOG.md) |

## Images and compose files

| What changes | Who it touches | What to do |
|---|---|---|
| `tumult` and `tumult-mcp` run as user 10001, not root | Your own compose files and `docker run` lines | Mount the lake at `/home/tumult/.tumult`, not `/root/.tumult`, and give the volume to 10001. The compose files of the repository do both |
| The compose files give `tumult-mcp` no Docker socket and no key of a target. In the demo stack `tumultd` has the key, and reaches Docker through [a proxy](../guides/production-deployment.md#the-docker-proxy-of-the-demo) | Your own compose files, scripts that run `tumult run` on a container in `demo-mcp`, and Pumba steps in the demo stack | Give the daemon a proxy, or the socket with `group_add` set to its group. Run Pumba steps with the CLI on your machine. Ask for a run with `tumult_submit_run`, or run the CLI in `tumult-kronika-tumultd` |
| The tour asks for its runs, and you approve them | Everyone who takes the tour, and scripts that call its API | Sign in to Krönika as `admin` and approve. See [Approve the run](../get-started/take-the-tour.md#4-approve-the-run) |
| The `tumult` image is slim: no compiler, and only the programs its tools start | Images built on top of it, and runs that use k6, oha or the Kafka tools | Add what you need in your own image. See [which image runs which tools](../plugins/index.md#which-image-runs-which-tools) |
| The images run on Debian 13, not 12, and hold the Docker client only. `wget` is gone | Images built on top of them, and scripts that call `wget` or start a Docker server in the image | Build your image again. Use `curl` in place of `wget` |
| The MySQL of the test targets is 8.4, not 8.0 | Data in the volume of `make up-targets` | Nothing: 8.4 opens the data of 8.0. After that, 8.0 can not open it any more |
| The demo stack no longer reads `TUMULT_MCP_TOKEN` | Your own client of the MCP server of the demo | `make mcp-token` prints a token for your agent. You may delete the old line from `.env` |
| `deploy/k8s/tumult-mcp.yaml` and `deploy/systemd/tumult-mcp.service` name the daemon, and no shared token | Deployments made from these files | Give each user a token for MCP. The server has no token of its own. See [the MCP server in production](../guides/production-deployment.md#mcp-server) |
| The test targets are the compose project `tumult-targets`, not `docker` | Scripts that call `docker compose -p docker` | Use the new name. `make up-targets` stops the old project and keeps its data |
| The test targets, the MCP server, SigNoz and the Grafana stack of `docker/`, and the stack of `collector/`, publish their ports on 127.0.0.1 | Who reaches these stacks from another machine, or from a container through the address of the host | Set `TUMULT_BIND_ADDRESS` to an address of the host, and a strong `TUMULT_MCP_TOKEN` first. A container joins the network `tumult-e2e` instead |
| `make demo` and `install.sh` show the passwords on a terminal only | Scripts that read a password from their output | Read `KRONIKA_BOOTSTRAP_ADMIN_PASSWORD` from `.env` |

## Go back

A 3.1.1 build refuses a lake of schema v37. Stop Tumult, copy
`lake.duckdb.v34-to-v37.bak` to a new name and point `TUMULT_LAKE_PATH` at
it. Then put the old binaries or images and the old settings back. Runs
made after the upgrade are not in that copy. If you moved the volume of
the lake, 3.1.1 looks for it in `/root/.tumult`.

## Next

- [What an experiment may run](what-an-experiment-may-run.md)
- [Set up a daemon after the upgrade](daemon-after-the-upgrade.md)
- [The tool policy file](tool-policy-file.md)

---
title: CLI reference
parent: Reference
nav_order: 1
summary: "Every command of tumult and its flags"
---

# CLI reference

`tumult` is one binary with one command per task. This page lists every
command and every flag; `tumult <command> --help` prints the same list.

```mermaid
flowchart TD
  accTitle: The commands of tumult, grouped by task
  accDescr: You write an experiment, run it, then keep and read the results. From the store you ask the daemon to gate a pipeline, to keep manual records or to propose SLIs, and you plan the next run.
  W["Write an experiment<br/>init, new, templates, validate, discover"] --> R["Run it<br/>run, gameday, agentic"]
  R --> S["Keep the results<br/>store, import, export"]
  R --> A["Read the results<br/>analyze, report, trend, compliance, slo, tui"]
  S --> G["Ask the daemon<br/>gate, perf, manual, change, incident, slo"]
  S --> P["Plan the next run<br/>recommend, agents, chaosgraph, topology, autopilot, mcp"]
  A --> C["Connect your tools<br/>connector"]
```

| Command | What it does |
|---|---|
| [`run`](#tumult-run) | Run an experiment |
| [`validate`](#tumult-validate) | Check an experiment file and its plugin references |
| [`discover`](#tumult-discover) | List the plugins, actions and probes |
| [`analyze`](#tumult-analyze) | SQL over journal files or the store |
| [`export`](#tumult-export) | Turn a journal into Parquet, Arrow, CSV or JSON |
| [`compliance`](#tumult-compliance) | Evidence summary for one regulation |
| [`report`](#tumult-report) | HTML, JSON or JUnit report of a journal |
| [`trend`](#tumult-trend) | One metric across many runs |
| [`init`](#tumult-init) | Write a starter `experiment.toon` |
| [`new`](#tumult-new) | Pick a fault and get a ready experiment |
| [`templates`](#tumult-templates) | List the starter templates of `new` |
| [`import`](#tumult-import) | Read a Parquet directory into the store |
| [`store`](#tumult-store) | Back up, restore, export and clean the store |
| [`tools`](#tumult-tools) | Allow what an experiment may run besides the tools of Tumult |
| [`recommend`](#tumult-recommend) | Suggest the next useful experiment |
| [`agents`](#tumult-agents) | List the agent command lines Tumult can use |
| [`agentic`](#tumult-agentic) | Fault scenarios for AI agents |
| [`gameday`](#tumult-gameday) | Run many experiments as one campaign |
| [`mcp`](#tumult-mcp-serve) | Start the MCP server |
| [`chaosgraph`](#tumult-chaosgraph) | Query the graph of runs, faults and services |
| [`topology`](#tumult-topology) | Service map and compliance lineage |
| [`connector`](#tumult-connector) | List and check the tools Tumult connects to, such as SigNoz and Grafana |
| [`org`](#tumult-org) | Check an org file before the daemon reads it |
| [`roi`](#tumult-roi) | Write the functions as template B_06.01 of the DORA register of information, import the register you file, or reconcile it with the peers the functions reach |
| [`slo`](#tumult-slo) | Check an SLO against the samples of a run, propose SLIs from the telemetry of the daemon, or export and import OpenSLO |
| [`dora`](#tumult-dora-export) | Write the DORA exports: catalogue, OSCAL, results and register |
| [`autopilot`](#tumult-autopilot) | Decide and record the next faults, by policy |
| [`gate`](#tumult-gate) | Pass or fail a target in CI |
| [`perf`](#tumult-perf) | Performance regression verdict in CI |
| [`manual`](#tumult-manual) | Manual records and planned exercises in the daemon |
| [`change`](#tumult-change) | Record and list the changes of a service in the daemon |
| [`rollback`](#tumult-rollback) | Run the pending rollback of a run of the daemon once more |
| [`incident`](#tumult-incident) | Import and read incident reports in the daemon, and link them |
| [`tui`](#tumult-tui) | Dashboard of the store in the terminal |

Every command also takes `-h, --help` and `-V, --version`. A flag or a
value that a command does not take exits `2`, with the usage or the known
values, and runs nothing.

When a command fails on a terminal, it prints one line on stderr:
`error: <message>`. A message of many lines shows as lines. A run that
deviated or was not stored, and a GameDay below its bar, print nothing
more than their summary. The exit code says how they ended. Off a
terminal, stderr is a log: the error is one `process.fatal` JSON line, as
[Logging](logging.md#when-a-process-ends-badly) says. The OTLP export gets
that event in both cases.

## tumult run

`tumult run <EXPERIMENT> [OPTIONS]` runs an experiment, writes its journal
and stores the run.

| Flag | Default | What it does |
|---|---|---|
| `--journal-path <JOURNAL_PATH>` | `journal.toon` | Where the journal is written. Folders that are not there are made |
| `--force` | off | Overwrite a journal that exists |
| `--dry-run` | off | Check the file and print the plan; run nothing |
| `--rollback-strategy <ROLLBACK_STRATEGY>` | `on-deviation` | `always`, `on-deviation` (alias `deviated`) or `never` |
| `--baseline-mode <BASELINE_MODE>` | `full` | `full` measures what is normal before the fault when the file has a `baseline:` block; `skip` leaves that out; `only` reads the steady-state probes once, runs no fault, load, control or rollback, and is not stored |
| `--no-ingest` | off | Do not store the run |
| `--output-format <OUTPUT_FORMAT>` | none | `json`: print the journal as JSON on stdout when the run ends; the summary goes to stderr. Not with `--dry-run` |
| `--var <KEY=VALUE>` | none | Fill `${KEY}` in every string of the file. Repeat for more |
| `--target-version <VERSION>` | none | The version of the target this run measures, kept as `declared` |
| `--recovery-window <SECONDS>` | none | How many seconds the run watches for recovery after the method. It sets `recovery.window_s` of the file, at most `3600` |
| `--slo <FILE>` | none | An SLO file. An objective names its SLO with `slo: <id>`, and the journal says what the run cost it. Repeat for more. See [SLIs and SLOs](slo-in-a-run.md) |
| `--load <LOAD>` | none | `k6` or `oha` runs this load with the method; `none` drops the load of the file |
| `--load-script <LOAD_SCRIPT>` | `load.js` | The k6 script, or the URL that oha calls |
| `--load-vus <LOAD_VUS>` | `10` | Virtual users of the load |
| `--load-duration <LOAD_DURATION>` | `30s` | How long the load runs, such as `30s` or `5m` |

The load defaults apply only with `--load k6` or `--load oha`.
`--load-script`, `--load-vus` and `--load-duration` need one of them. Without
it, or with `--load none`, the run refuses them with exit code `2` and runs
nothing. To change the load block of the file, edit the file.

Before its first step, a run makes every check that
[`tumult validate`](#tumult-validate) makes. A file that fails one stops
with the same error as `validate` and exit code `1`, and no step runs.
The flags `--load`, `--target-version` and `--recovery-window` change the
file before the checks, so the file that is checked is the one that runs.
Then the run reads the values of `configuration` and `secrets`. A value
that is not there stops the run too. So does an objective that names an
SLO that no `--slo` file holds, and an SLO file that is not valid.
`--dry-run` makes all these checks,
then prints the plan: the hypothesis, guards, controls, method and
rollbacks. It runs nothing and writes no journal.

A `${KEY}` that no `--var`, `configuration` or `secrets` entry fills
stops the run before it starts. A file with none of them leaves a
placeholder in the arguments of a process step to the shell. Without
`--target-version` and `target.version`, a stored run asks the daemon or
the store which `service.version` the target's spans carried, and keeps it
as `observed`. When a run ends, it prints a summary:

```text
Running experiment: Checkout answers while a slow job runs
Status: Completed
Duration: 3169ms
Method steps: 1 executed
Hypothesis: met before, met after
Objectives: 3 met, 1 breached, 1 inconclusive
Load (oha): 10611 requests, 3531.4 requests/s, p50 0.5 ms, p95 0.8 ms, p99 1.4 ms, error rate 0.00 %, thresholds met
Journal written to: journal.toon
Journal SHA-256: e97edc233991dfdebf733d0af92a92e83b29c9710320016b7e814cfc2c80f474
Ingested into persistent analytics store
```

The summary ends with
[where the checks looked from](read-the-evidence.md#what-the-test-looked-at),
such as `Looked from: Outside (1 check), Told (1 check)`. When Tumult can not
know it for a check, a line names the check and says what to add to the step.

A load that measured no request prints `no requests measured` in place
of its numbers. A load that a guard or an interrupt ended early adds
`cut before its planned end`.

When the method ends and the run starts to watch for recovery, one line
on stderr says so, with the longest it waits:
`Watching for recovery for at most 30 s`. When the steady state did not
come back, the summary says so after the hypothesis line:
`Recovery: the steady state did not come back in the 30.0 s the run watched`.

A guard with [`back_within_s`](experiment-format.md#guards-and-controls) that
saw its outage has a line too, counted from the start of the method:
`Guard orders-db-guard: back after 5.1 s, of 10 s allowed`.

A run that did not complete ends with why, and with one thing to do next.
It names at most three steps, with the reasons that the journal keeps:

```text
Why: 1 step did not go as the experiment expects.
  step 'shop-health': the request could not connect
Next: see each step of the run: tumult analyze journal.toon
```

A run never replaces a journal that is there without `--force`. It stops
before its first step, and the error gives both ways on:

```text
error: 'journal.toon' holds the result of an earlier run, and Tumult does not write over it.
To replace it: tumult run mine.toon --force
To keep it: tumult run mine.toon --journal-path runs/<name>.journal.toon
```

It exits `0` when the run completed and was stored, and `1` when it
deviated, failed, halted, was interrupted or aborted, was not stored, may
have left a process of a step, or the command failed. The run is stored in `~/.tumult/lake.duckdb`
(`TUMULT_LAKE_PATH` moves it). With `TUMULT_DAEMON_URL` set, the journal
goes to the daemon instead (`POST /api/import/journal`, with
`TUMULT_DAEMON_TOKEN` as the bearer token). The CLI first asks the daemon
who the token is. When it would refuse the journal, as with no token or for a
viewer, the run does not start, and the error says how to
[get a token](../get-started/your-own-server.md#8-send-the-runs-of-your-terminal-to-the-server).
When no daemon answers at that
address, the CLI writes the store itself. It does not write the store when
the daemon refuses the journal, or when the CLI cannot trust the daemon over
TLS. The file format is in [Experiment format](experiment-format.md).

A run that was meant to be stored and was not still writes its journal.
One line on stderr says why, and where the journal is:

```text
the run was not stored: failed to open analytics store: /dev/null/lake.duckdb: io error: File exists (os error 17). Its journal is at journal.toon
```

A deviation and a run that was not stored both exit `1`, and that line
tells them apart. A run that deviated and was not stored ends as a
deviation, and the line still says that it was not stored.
`--no-ingest` and `--baseline-mode only` store nothing on purpose, so the
exit code is that of the run.

A run that may have left a process says so on stderr, with the pid and the
program, and exits `1` whatever its verdict is:

```text
error: Checkout under load: a fault may still be active: a step of the run started a process that still runs: 4242 (sleep). End it, and undo its fault by hand
```

## tumult validate

`tumult validate <EXPERIMENT> [--var <KEY=VALUE>]` checks an experiment
file. It reads files only and runs no step. It does not read
`.gameday.toon` files; `tumult gameday run` checks those.

| Flag | What it does |
|---|---|
| `--var <KEY=VALUE>` | The value the run gives `${KEY}`. Repeat for more |

It checks:

- The syntax and the structure of the file.
- Each objective metric, and that it measures the kind of its objective.
- That every `${...}` has a value, see
  [Variables and secrets](variables-and-secrets.md#check-the-placeholders).
- The DORA requirement ids and the plan scenarios of the `regulatory` block.
- That every plugin, function and action of a step, guard or control is
  there.
- For a script step: that the script of the action is in its plugin
  folder, and that each argument name can be a variable name. Two names
  that become the same variable are refused. The script also gets each
  `configuration` and `secrets` value of the file, so an argument
  `CONFIG_REGION` beside a `region` value is refused too.

It exits `0` when the file passes and `1` when it does not.
[`tumult run`](#tumult-run) makes the same checks before its first step,
also in a dry run, with the same error and exit code.
[`tumult gameday run`](#tumult-gameday) makes them for every experiment of
the GameDay before the first one starts, and the error names the file of
the experiment. So do the MCP tools and the daemon, see
[How a run works](execution-flow.md#the-same-check-everywhere). A
`configuration` or `secrets` value that is not set is only a warning here,
as it may be set when the run starts. A run stops on it.

A fault with no guard, no rollback, no environment or no blast radius is a
warning: you may run the file, and the daemon refuses it
[from an agent](../architecture/runs-and-approvals.md#what-an-agent-has-to-give-a-fault).

A program that a step or the load needs and that is not on this machine is
a warning too, as another machine may run the file:

```text
Programs: WARNING, a run on this machine is refused: the function tumult-loadtest/k6-start needs the program k6, ...
```

`tumult run`, also in a dry run, and `tumult gameday run` refuse it, before
the first step of the run or of the first experiment of the day.

It also says [where the checks look from](experiment-format.md#where-a-probe-looks-from).
This is advice, and the file still passes:

```text
Looks from: Told (1 check)
  No check looks from outside, as a user does: a health page is what the service says about itself. Add a check of a page or a request that a user makes
```

## tumult discover

`tumult discover [--plugin <PLUGIN>]` lists the script plugins a run may
use and the native plugins built into the binary, with their actions and
probes.
`--plugin` shows one plugin in detail, with the description of each script
action and probe, and [where each probe looks from](experiment-format.md#where-a-probe-looks-from):
`[Outside]`, `[Told]`, `[Inside]`, `[Nothing]` or `[Not said]`. A name it does not know gets the list of known names.

```bash
tumult discover --plugin tumult-http
```

The bundled script plugins are in the binary. An admin adds a plugin with
`tumult tools allow-plugin <folder>`. Each script plugin shows where it
comes from (bundled, or its admin folder) and the digest of its tree. No
folder is searched: not `./plugins/`, not `~/.tumult/plugins/`, and not
`TUMULT_PLUGIN_PATH`, which gets a warning when it is set. When an admin
plugin has the name of a bundled plugin, the bundled plugin runs and the
admin plugin gets a warning. An admin plugin whose tree changed is left
out, with a warning that says how to allow the new tree. A script plugin
with the name of a native plugin gets a warning too. The native plugins are
`tumult-agentic`, `tumult-cloud`, `tumult-hold`, `tumult-http`,
`tumult-kubernetes`, `tumult-net`, `tumult-ssh` and `tumult-windows`. `tumult discover --plugin <name>` lists the
arguments of each function of a native plugin that declares them.

## tumult analyze

`tumult analyze [JOURNALS] [OPTIONS]` runs SQL over journal files, or over
the store when no folder is given. The tables are in the
[Analytics guide](analytics-guide.md).

| Flag | What it does |
|---|---|
| `--query <QUERY>` | Run this SQL. Only one `SELECT` or `WITH` statement is accepted |
| `--last <LAST>` | Summary of the last N runs (1 when there is no `--query`) |
| `--all` | Summary of the whole store |

The first line says what the command reads: `Reading the store: 8 run(s)`,
or `Loaded 5 journal(s) into analytics store` for journal files.

`--query` prints the names of the columns, the rows split by tabs, and the
number of rows. A number prints its digits. A date and a time print in ISO
form, such as `2026-01-02` and `2026-01-01 10:00:00`; a time with a zone
prints in UTC. A list prints as `[1, 2]` and a struct as `{'a': 1}`. A
text inside a list or a struct is quoted.

The query only reads. It runs on the store opened read-only, or on the
journal files loaded into memory, and it can read no file of the host and
no network. A query that writes, changes the schema or a setting, or holds
more than one statement is refused. A word inside a string, a quoted name
or a comment does not count, so `WHERE probe_name = 'load.latency_p95_ms'`
works. A `;` counts even inside a string: it reads as a second statement.
A query with a Unicode space, such as a no-break space, is refused.

The summary of more than one run and the summary of the store give the
pass rate: the share of the runs that passed among the runs that passed or
failed. An aborted or interrupted run proves nothing, so it is in neither
part. The Overview page, the MCP tool `tumult_coverage` and the signals
of `tumult recommend` count the runs the same way. So do
[`tumult compliance`](#tumult-compliance) and the GameDay score, which
read journal files.

## tumult export

`tumult export <JOURNAL> [--format <FORMAT>]` turns one journal into files
in the working directory.

| Flag | Default | What it does |
|---|---|---|
| `--format <FORMAT>` | `parquet` | `parquet`, `csv`, `json` or `arrow` |

`json` writes the whole journal to `<journal>.json`. The other formats
write two tables: `<journal>.<ext>` holds the run (one row) and
`activities/<journal>.<ext>` its steps. Both have the column
`experiment_id`.

## tumult compliance

`tumult compliance <JOURNALS> --framework <FRAMEWORK>` sums up the evidence
in journal files for one regulation. The mapping is in
[Regulatory mapping](../regulatory-mapping.md).

| Flag | What it does |
|---|---|
| `--framework <FRAMEWORK>` | `dora`, `nis2`, `pci-dss`, `iso-22301`, `iso-27001`, `soc2` or `basel-iii` |
| `--sources` | List each mapped control with its source URL and the date it was checked. Needs no journals |

The summary gives the pass rate and the recovery share. Neither is the
[compliance score](../reference/kronika-pages.md#the-scores). The pass rate is
the share of the runs that passed among the runs that passed or failed.
An aborted or interrupted run proves nothing, so it is in neither part.
The line says how many runs passed, failed or prove nothing. When no run
passed or failed, the pass rate is `none`. The recovery share: of the runs that measured a
recovery, the share that came back within their own `rto_target_s`, or
within 30 seconds when they declare none. A run that measured no recovery is left out. With no run
left, the recovery is `not measured`. How each run counts is in
[Objectives](objectives.md#recovery-over-many-runs).

The summary is evidence, not a compliance decision: it gives the numbers
and no verdict. `tumult compliance` exits `0` when it read at least one
journal, whatever the numbers say. It exits `1` when the folder holds no
journal it can read, and when it cannot read the journals. Each line is
in [What the summary counts](../regulatory-mapping.md#what-the-summary-counts).

## tumult report

`tumult report <JOURNAL> [OPTIONS]` writes a report of one journal.

| Flag | Default | What it does |
|---|---|---|
| `--output <OUTPUT>` | `<journal>.<ext>` in the working directory | Where the report is written |
| `--format <FORMAT>` | `html` | `html`, `pdf`, `json` or `junit` |
| `--trace-ui-base <TRACE_UI_BASE>` | `TUMULT_TRACE_UI_BASE` | Base URL of a trace UI, such as Jaeger; each `trace_id` becomes a link |

![The HTML report of one run](../images/3.0/screenshots/report-html.png)

The HTML report is one file with every table and up to five charts, and
needs no network. Its tables have a column for
[where each check looked from](../concepts/where-the-test-looked-from.md).

<!-- Screenshot to come: docs/images/3.2.0/screenshots/report-looked-from.png, the part What this test looked at of the HTML report: where the checks looked from, and that the report knows the checks only. -->

In a chart, `✓`, `×` or `–` stands before the name of what
succeeded, failed or was skipped, and a legend says so. Its header names the target system and the environment
of the run, when the definition declares them. `pdf` writes the HTML and
prints how to turn it into a PDF. `junit` has one test case per step, per
steady-state check and per objective, so a deviated run fails in CI. A
breached blocking objective, such as the RTO, is a failure. An objective the
run did not measure is skipped. `SOURCE_DATE_EPOCH` (seconds) fixes the date
the report shows. The folder of `--output` must exist: when it does not,
the command fails with `cannot write the report to <file>: the folder
<folder> does not exist` and writes nothing.

## tumult trend

`tumult trend <JOURNALS> [OPTIONS]` follows one metric across the runs in
journal files. It reads the files, not the store.

| Flag | Default | What it does |
|---|---|---|
| `--metric <METRIC>` | `resilience_score` | `resilience_score`, `duration_ms`, `estimate_accuracy`, `method_step_count`, `rto_measured_s`, `rto_margin_s`, `rpo_measured_s` or `rpo_margin_s` |
| `--last <LAST>` | all runs | Only runs that started in this window, such as `30d` |
| `--target <TARGET>` | all runs | Only runs on this target: the system or technology the journal names, whole name, any case |
| `--format <FORMAT>` | `text` | `text`, or `json`: the points with their flags, and the counts |

The text is a table with one row per run, oldest first: when the run
started (UTC), the first 8 characters of its run id, its status, the
value and its title. The table fits 100 columns, so a long title is cut
and ends with `…`. The JSON has the whole run id and the start in
nanoseconds (`started_at_ns`).

The RTO and RPO metrics come from the objectives of each run. A margin is
the target minus what the run measured, so a margin below zero is a
breach.

| The run | In the output | Count in the JSON |
|---|---|---|
| Did not recover | A point that says `not recovered`, with a bound: `at least` the time it watched, or `at most` the margin. The summary leaves it out | |
| Saw no outage | No point. The last lines count it | `runs_without_outage` |
| Measured no RTO or RPO | No point. The last lines count it | `runs_not_measured` |
| Has no RTO or RPO objective | No point. The last line counts it | `runs_without_objective` |

A margin needs the target, so a run without `rto_target_s` or
`rpo_target_s` has no margin. So, as in the pass rate, every run is
counted once.

## tumult init

`tumult init [--plugin <PLUGIN>]` writes `experiment.toon` in the working
directory from the starter template: a steady state, a fault, a probe
during the fault, the repair and a rollback. The fault takes away a file
in the folder of the run, with [tumult-rehearsal](../plugins/tumult-rehearsal.md).
So the file runs on Linux with no Docker, no network, no root
and no tool policy file. The command does not overwrite a file. `--plugin`
starts the method with the first probe of that script plugin; a native
plugin gets the plain starter, and a plugin that is not installed is
refused.

```bash
tumult init
tumult run experiment.toon
```

## tumult new

`tumult new [OPTIONS]` asks you to pick a fault step by step (domain,
action, arguments, target, probe, title) and writes a checked experiment.
It asks for the arguments the script of the action stops without, and a
step sets only arguments its script reads. The target names the
experiment and its probe; it is not a step argument. The probe is a
`tumult-http` check of a health URL, `http://<target>/health` unless you
give another. With `--from` it fills a starter template and asks nothing.

| Flag | Default | What it does |
|---|---|---|
| `--from <FROM>` | none | The template to fill |
| `--set <KEY=VALUE>` | none | A parameter of the template. Repeat for more |
| `--out <OUT>` | `<template>.toon`, or `<action>.toon` when you pick | Where the experiment is written |

```bash
tumult new --from pg-kill-connections --set container=db-1 --out pg-kill.toon
```

## tumult templates

`tumult templates` lists the starter templates that `tumult new` fills,
with their parameters and defaults. It has no flags. `starter` and
`dr-starter`, a first disaster recovery test, need nothing but Tumult.

The MCP server and the daemon serve the same templates. A template step
that starts a [marked function](production-deployment.md) runs there only
when the operator lists it. Each such template and its entry:

| Template | Entry the operator adds |
|---|---|
| `clock-skew` | `tumult tools allow-function tumult-timewarp/skew-clock` |
| `cpu-stress` | `tumult tools allow-function tumult-stress/cpu-stress` |
| `memory-stress` | `tumult tools allow-function tumult-stress/memory-stress` |
| `net-latency` | `tumult tools allow-function tumult-network/add-latency`, in its form [for every address](../security/tool-policy-file.md#service_functions) |
| `net-latency` | `tumult tools allow-function tumult-network/reset-tc` |
| `redis-flush` | `tumult tools allow-function tumult-db-redis/flush-db` |

A template step that names a target, such as a host or a container, also
needs its `targets` entry (`tumult tools allow-target`).

On the CLI every template but one runs with no entry. `ssh-stress` runs
commands on another host, so [allow each one first](../plugins/tumult-ssh.md#allow-a-command-first).
`net-latency` changes the network of the machine with `tc`: run it on Linux
with `sudo`.

## tumult import

`tumult import <PARQUET_DIR>` reads the directory that `tumult store
export` writes into the store: runs and steps, and the load samples and
version history when the directory holds them. A row the store already
has is skipped, and each pair of files is committed only when both load.

## tumult store

`tumult store <SUBCOMMAND>` looks after the store, `~/.tumult/lake.duckdb`
(`TUMULT_LAKE_PATH` moves it).

| Subcommand | Flags | What it does |
|---|---|---|
| `stats` | | Count runs and steps, show the file size |
| `backup` | `--output <OUTPUT>` (default `tumult-backup`) | Copy the whole database with a checksum manifest. Stop every writer first; the copy holds credentials |
| `restore` | `--input <INPUT>`, `--output <OUTPUT>` | Check a backup and restore it into a new database file. Never overwrites |
| `export` | `--output <OUTPUT>` (default `tumult-export`) | Write the Parquet directory that `tumult import` reads. Refuses a directory that already holds one |
| `purge` | `--older-than-days <OLDER_THAN_DAYS>` | Delete runs older than N days, with their steps, load results, probe samples, verdicts and graph rows. Telemetry, the run registry, the audit trail, manual records, forecasts, sightings and the autopilot tables stay |
| `path` | | Print the path of the store |
| `migrate` | | Copy the store to ClickHouse (deprecated; a later release removes it) |
| `import-legacy` | `--analytics-db <ANALYTICS_DB>`, `--kronika-db <KRONIKA_DB>`, `--store <STORE>` | Read the databases of older installs into the store; rows already there are skipped |

`restore` refuses a backup of a newer schema than this build knows, and
restores nothing:

```text
the backup holds a lake at schema v45, newer than this build supports (v44); restore it with the build that made it, or a later one
```

An older backup restores. The first open of the restored lake copies it and
then upgrades it; see
[a copy before an upgrade](data-portability.md#a-copy-before-an-upgrade).

A backup and a Parquet export are not the same thing; read
[Data portability and recovery](data-portability.md) before you rely on
one. With `TUMULT_CLICKHOUSE_URL` set, `tumult run` writes to ClickHouse
and not to the store, and warns that ClickHouse is deprecated.

## tumult tools

`tumult tools <SUBCOMMAND>` looks after the tool policy: what an experiment
may run. Without a policy file, a run uses only the tools Tumult provides.
The CLI reads `/etc/tumult/tools.toon`, else `~/.tumult/tools.toon`.
While the system file is there, the CLI does not read the file in the home
folder, so the `allow` commands refuse to write it and name the system file.
When both files are there, each command that reads the policy stops with an
error that names both, so no one thinks the rules of the home file apply.

| Subcommand | Flags | What it does |
|---|---|---|
| `allow-step` | `--var <KEY=VALUE>`, `--reason <REASON>`, `--policy <POLICY>`, `--store-values-in-clear <KEY>` | Allow one exact process step of an experiment (its program, its arguments and its environment) or one SSH command (its host, user, port, command, key file and host key check), as the run fills them in. A value from the environment or `--var` goes into the file only when `--store-values-in-clear` names it: `config.<key>` for a configuration value of type env, or the name of a var. A secret never goes into the file |
| `allow-host` | `--policy <POLICY>` | Allow HTTP steps to reach one host. On the daemon and MCP every HTTP step needs its host here; on the CLI a step that carries a secret or a configuration value of type env does. An exact host may be reached at any address, loopback and metadata too; a name under a wildcard may not. The host is a name, `*.` and a suffix of two labels or more, an IPv4 address or an IPv6 address in brackets, with `:port` or without (every port). A daemon or MCP server refuses an entry of this machine without a port, such as `localhost`: `allow-host` refuses to write one into the system file or the file `TUMULT_TOOL_POLICY` names, and warns of one in any other file. See [tumult-http](../plugins/tumult-http.md#where-a-request-may-go) |
| `check-host` | `--policy <POLICY>`, `--seat <SEAT>` | Say whether the tool policy the CLI reads, or the file `--policy` names, lists one host for HTTP steps. `--seat` is `cli` (the default) or `service`: with `service` it judges with the rules of the daemon and MCP, so an operator can check the file of a service. It takes the file as a run on that seat does. `--seat service` without `--policy` reads the system file, never the file in the home, and is an error when there is no system file. It writes nothing, and ends with an error that names the `allow-host` command when the host is missing. A lab asks it when the system has a policy file it may not write |
| `allow-plugin` | `--reason <REASON>`, `--policy <POLICY>` | Allow the script plugin in a folder: write the folder and the digest of its tree. A run takes the plugin only from that folder and only while its tree has that digest. A tree with a link, a device or a FIFO is refused, and so is a plugin that takes the name of a plugin of Tumult, native or bundled |
| `allow-env` | `--policy <POLICY>` | Let the runs of a service (the daemon or MCP) read one variable of the host, by its exact name. The value may fill only a step argument or a step env entry. A `TUMULT_*`, `TUMULTD_*` or `KRONIKA_*` variable (but `TUMULT_ENVIRONMENT`) and a header, a key or a certificate file of the OTLP export are never read |
| `allow-load-folder` | `--policy <POLICY>` | List a folder of k6 scripts in `load_scripts`. On a service, a run starts a load script only from a listed folder, or a bundled one. The folder and each folder above it must belong to root or to you, and no one else may write them. A k6 script is code: list a folder only when you trust every script in it. The root, a system folder such as `/etc` or `/usr`, a folder of the kernel, and a folder that holds, lies above or lies in a file or folder of Tumult (the policy file, `.tumult` of the home, the lake, a path a `TUMULT_*` setting names) are refused. The workspace of the MCP server is not such a folder here: its k6 scripts are what you list. No tool of the server writes a file in a listed folder, and on a service a script runs only while it and its folders are read-only to the service (a service that runs as root needs a read-only mount). The command shows how many files the folder holds and each one a user other than root owns: check that the folder holds only your own scripts before you list it or make it read-only. At a terminal it asks before it writes; see [Load testing](load-testing-guide.md#where-a-k6-script-may-be) |
| `allow-function` | `--for <VALUE>`, `--policy <POLICY>` | Let a run on a service start one marked function, written as `plugin/function` under `service_functions`: a bundled one, or one of a plugin in an `allow_plugins` folder of the file. These functions drop data on purpose or act on the host of the service, such as `tumult-db-redis/flush-all`, `tumult-rehearsal/fill` or a proxy of `tumult-net`. `--for <database>` names the one database of `drop-database` or `restore`, which need it. `--for every-address` lets a step leave out a target that reaches every address. The CLI starts them with no entry. A pattern, an unknown function and a function that needs no entry are refused; see [Production deployment](production-deployment.md) |
| `allow-secret-folder` | `--policy <POLICY>` | Let the runs of a service read the secret files in one folder. The folder may not be `/`, `/proc`, `/sys`, `/dev` or another file system of the kernel. Root or the user of the service owns it and each folder on the way to it, and no other user may write them. A file must be a regular file with one name, owned by root or the user of the service, that no other user may write, of at most 64 KiB |
| `allow-step-env` | `--policy <POLICY>` | Pass one variable of the environment of Tumult to every step and to the load drivers. PATH, a variable of the loader, a variable Tumult sets itself and a variable `allow-env` never reads are never passed |
| `allow-target` | `--policy <POLICY>` | Let a step of the daemon or MCP name one target: write a `targets` entry. The target is a name or an address with `:port` or without (every port), an IPv6 address in brackets, a range of `/8` or longer (IPv6: `/32`) such as `10.0.0.0/8`, the start of container names and `*`, or `namespace:<name>` for Kubernetes. A fault that reaches every address without its target needs no target entry: `allow-function --for every-address` lists the function. An entry of this machine (`localhost`, a loopback or unspecified address) names one port. A range never holds a loopback, link-local, metadata or unspecified address, and `allow-target` warns of one that holds only those. See [targets a service may reach](../plugins/index.md#targets-a-service-may-reach) |
| `allow-cloud` | `--policy <POLICY>` | Let a step of the daemon or MCP call one function of `tumult-cloud` with the cloud account of the service: write a `cloud` entry `<provider>/<function>`. A function that destroys needs a `!` at the end, such as `aws/ec2_terminate_instance!`. A function that starts a stored template names the one it may start, such as `aws/fis_start_experiment:<template id>` or `azure/chaos_start:<subscription>/<resource group>/<experiment>`. See [cloud functions](../plugins/index.md#cloud-functions) |
| `install` | `--yes`, `--dry-run` | Install the packages that hold the programs one tool needs and this machine lacks. The tool is a bundled plugin, `<plugin>/<function>`, `k6` or `oha`. It shows the packages and the command, asks, and starts the package manager of the system. `--yes` does not ask, `--dry-run` only shows. It needs root, never starts `sudo`, and ends with an error when a program is still missing. See [Install the programs of a tool](../security/install-programs.md) |

```bash
tumult tools install tumult-stress/cpu-stress --dry-run
```

```bash
tumult tools allow-step experiment.toon restart-worker --reason "the worker has no native action"
tumult tools allow-host api.shop.test:8443
```

```bash
tumult tools allow-plugin /srv/tumult/plugins/acme-queue --reason "the queue of the shop"
```

```bash
tumult tools allow-load-folder /srv/tumult/load --policy /etc/tumult/tools.toon
```

```bash
tumult tools allow-target demo-postgres --policy /etc/tumult/tools.toon
tumult tools allow-target namespace:shop --policy /etc/tumult/tools.toon
tumult tools allow-target localhost:5432 --policy /etc/tumult/tools.toon
tumult tools allow-cloud aws/fis_start_experiment:EXT1a2b3c4d --policy /etc/tumult/tools.toon
tumult tools allow-cloud aws/ec2_stop_instance --policy /etc/tumult/tools.toon
```

A run that uses an entry warns in its log, and the journal records the
digest of the policy file and the origin and digest of each plugin it
uses. A run copies each plugin it uses to a private folder and runs the
steps from that copy.

A policy file is taken only when it is a regular file, root or the user
that reads it owns it and each folder on the way to it, and no one else may
write them. `allow-step` and `allow-plugin` read the file with the same checks, write it under
a lock beside it (`tools.toon.lock`), and keep the mode and the owner of a
file they write again.

`allow-step` keeps a value from outside the experiment in clear only when
`--store-values-in-clear` names it. When it refuses, it says where each
value comes from (the config key and the environment variable it reads, or
the var), the file it would go into, and who can read that file. A system
file is readable by every user of the machine.

```bash
tumult tools allow-step experiment.toon restart-worker --var region=north --store-values-in-clear config.zone,region
```

A run of the daemon or of MCP reads no variable and no secret file of its
host unless the policy lists it. The CLI reads them as before.

```bash
tumult tools allow-env SHOP_ZONE --policy /etc/tumult/tools.toon
tumult tools allow-secret-folder /etc/tumult/secrets --policy /etc/tumult/tools.toon
tumult tools allow-step-env KUBECONFIG --policy /etc/tumult/tools.toon
```

Every step starts with a small environment, and nothing else of the
environment of Tumult:

| Name | Value |
|---|---|
| `PATH` | The folders of the system that no other user may write, or the folders the policy lists under `step_path`, each owned by root or the user of the service. A script step gets a private folder with an entry for each program its plugin declares, found on that path |
| `HOME`, `TMPDIR` | Folders of the run, removed when it ends |
| `LANG`, `LC_ALL` | `C.UTF-8` |
| Settings of the bundled plugins | Each one the process has, such as `TUMULT_PUMBA_IMAGE` and `TUMULT_K6_BINARY` |
| The names of `step_env` | Each one the process has |
| `TUMULT_RUN_DIR` | A script step only: its folder in the private copy of the plugins of the run, removed when the run ends |
| The values of the step | Its `env`, or its arguments as `TUMULT_<NAME>` |

k6 and oha start the same way, without the settings of the plugins, plus the
`K6_*` values the run sets for k6. The journal names the variables and the
secret files a run read, and the `step_env` names it passed, never a value.

A policy file that lists a name under `step_env` that no step may get is
refused, with its line. The `env` of a step may not set these names, in any
case. The operator passes such a variable with `allow-step-env`:

| Refused in the `env` of a step | Such as |
|---|---|
| A name that changes how a shell, a runtime, a tool, the C library, TLS or a proxy behaves | `HOME`, `NODE_OPTIONS`, `PYTHON*`, `GIT_*`, `SSH_*`, `DOCKER_*`, `KUBECONFIG`, `PGPASSFILE`, `SSL_CERT_*`, `REQUESTS_CA_BUNDLE`, the proxy variables |
| A name of a load driver, of the export or of an entry | `K6_*`, `OTEL_*`, `TUMULT_ENTRY_*` |
| A variable of a service of Tumult | `TUMULT_DAEMON_TOKEN` |
| On a daemon or MCP server, even under an `allow_steps` entry | A setting of the operator such as `TUMULT_K6_BINARY`, `TUMULT_RUN_DIR`, `TUMULT_FILES_DIR`, a `TUMULT_CONFIG_*` or `TUMULT_SECRET_*` name |

The settings of a bundled plugin, such as `TUMULT_KAFKA_BOOTSTRAP`, stay open
to an experiment. `allow-step` still writes an entry for the CLI and says so.

`allow-step` finds the step by its name as the run fills it in. A step whose
name takes a value from the environment, `--var` or a secret is refused:
give it a name written in the experiment.

## tumult recommend

`tumult recommend [OPTIONS]` reads the store and suggests what to do next.
It gives one item for each finding, in this order:

1. Untested actions: one item for each plugin with actions that no stored
   run injected. These are the script plugins a run may use and the
   native plugins, the faults `tumult discover` lists. A probe is no fault.
2. Failing experiments: one item for each experiment whose last judged run
   deviated, failed or halted. An aborted or interrupted run is not judged.
3. Stale experiments: one item for each experiment whose last run started
   more than 30 days ago. This is the window of the risk scan and the
   compliance score.

```bash
tumult recommend --format json
```

Each item says what it is about, why, and the next step. A store with no
runs gets one item: run a first experiment. A store path that does not
exist is an error, and the command exits `1`. The items come from rules over
the store, not from a model, and a note says so. When discovery finds no
script plugin, a `hint:` note names the folders it looked in.

An item that suggests a new experiment carries a draft of it in TOON, which
`tumult validate` accepts. The next step names every argument the script of
the action reads. A script runs on the host that runs tumult: with no
argument set, it acts there, with the defaults of the script. The draft sets
only the arguments the script needs, each to `demo-target`, or to
`demo_target` where the plugin takes no `-`. Set the real
values before you run it. A native plugin lists no arguments, so its item has
no draft, and a note says so.
The text output prints the first draft. With `--format json`, each item has
its draft in `draft_toon`, and its `kind` is `first_run`, `coverage_gap`,
`failing` or `stale`.

An agent command line can add its own ideas; see
[Agentic recommendations](agentic-recommendations.md).

| Flag | Default | What it does |
|---|---|---|
| `--goal <GOAL>` | none | What you want to improve |
| `--store-path <STORE_PATH>` | the store | Store to read |
| `--model <MODEL>` | none | Model label put in the output |
| `--no-draft` | off | Leave out the draft experiment |
| `--format <FORMAT>` | `text` | `text` or `json` |
| `--agent <AGENT>` | none | Agent command line to ask: `claude-code` or `codex` |
| `--agent-model <AGENT_MODEL>` | none | Model the agent uses. Needs `--agent` |
| `--agent-timeout <AGENT_TIMEOUT>` | `120` | Seconds the agent may take |
| `--generate-experiments <DIR>` | none | Write the agent's experiments that pass validation to this folder; never overwrites. Needs `--agent` |
| `--limit <LIMIT>` | `10` | How many suggested experiments to build, 1 to 50, the most urgent first. See [Suggested experiments](../concepts/suggested-experiments.md) |

## tumult agents

`tumult agents` lists the agent command lines (`claude-code`, `codex`):
installed or not, and the version, with an install hint when one is
missing. It has no flags. `CLAUDE_CODE_BIN` and `CODEX_BIN` point at a
binary that is not on the `PATH`.

It does not ask an agent whether you are signed in, as that is slow. The
`DETAIL` column says `Authenticated via ANTHROPIC_API_KEY` (for
`claude-code`) or `Authenticated via OPENAI_API_KEY` (for `codex`) when
that key is set. Otherwise it says the sign-in state was not probed, and
the first call to the agent shows it.

## tumult agentic

`tumult agentic <SUBCOMMAND>` runs fault scenarios for AI agents: on fixed
local fixtures, or through a proxy on live model traffic. See the
[Agentic quickstart](agentic-quickstart.md).

| Subcommand | Flags (default) | What it does |
|---|---|---|
| `list-packs` | | List the bundled scenario packs |
| `smoke` | `--journal` (`target/agentic/smoke-journal.toon`) | Run the local smoke test |
| `run` | `--scenario` (`malformed-json-recovery`), `--journal` (`target/agentic/run-journal.toon`) | Run a scenario pack on local fixtures |
| `trajectory` | `--pack` (`rag-grounding-failure`), `--journal` (`target/agentic/trajectory-journal.toon`) | Fault one step of a multi-turn trajectory and check its contracts. No network |
| `replay` | `--fixture` (`examples/agentic/malformed-json-recovery.fixture.json`), `--journal` (`target/agentic/replay-journal.toon`) | Check a replay fixture |
| `proxy` | `--listen` (`127.0.0.1:8080`), `--upstream` (`https://api.anthropic.com`), `--scenario` (`malformed-json-recovery`), `--journal`, `--seed` (`1`), `--client` (`unknown`) | Stand between an agent and its model, and inject the pack's faults |
| `run-live` | `--prompt`, `--scenario` (`malformed-json-recovery`), `--base-url` (`http://127.0.0.1:8080`), `--otlp`, `--client` (`claude-code`) | Run `claude -p` through the proxy with Tumult as the trace root, and check the pack's contracts |

The default paths of `--journal` and `--fixture` are relative to the
folder you run in. The `--fixture` default is a file of the Tumult
repository, so outside a clone pass `--fixture`.

`smoke`, `run` and `replay` write their journal first, then store the run
in the lake. `trajectory`, `proxy` and `run-live` write no lake. The
`next:` line of the output is a `cargo test` command, for a clone of the
Tumult repository.

## tumult gameday

`tumult gameday <SUBCOMMAND>` runs many experiments as one campaign under a
shared load, and scores it. A schedule of the daemon runs registered
experiments only. To run a GameDay on a timer, use cron or a systemd timer
([Scheduling](scheduling.md#without-the-daemon)).

| Subcommand | Flags | What it does |
|---|---|---|
| `create <NAME>` | `--experiments <EXPERIMENTS>` (comma-separated), `--load` (`k6`, `oha` or `none`), `--load-script <LOAD_SCRIPT>`, `--load-vus <LOAD_VUS>`, `--framework` (`dora`, `nis2`, `pci-dss`, `iso-22301`, `iso-27001`, `soc2` or `basel-iii`) | Write a `.gameday.toon` file from experiment files |
| `run <GAMEDAY>` | `--force`, `--no-ingest`, `--slo <FILE>` | Run every experiment of the GameDay and store each run. `--force` overwrites the journal of an earlier run. `--no-ingest` stores no run. `--slo` gives an SLO file that an objective names, as for `tumult run`; repeat it for more. See [SLIs and SLOs](slo-in-a-run.md#which-runs-take-an-slo) |
| `analyze <GAMEDAY>` | | Sum up a finished GameDay from its journal. Takes the `.gameday.toon` file or its `.gameday.journal.toon` |

`tumult gameday run` writes its journal, then exits `0` when the GameDay
score is `0.90` or more. It exits `1` when the score is below `0.90`, when
the GameDay stopped before its last experiment, when a run or the GameDay
was not stored, when a run may have left a process, and when the GameDay
could not run. The summary says which, for example
`Status:  3/4 PASS (score 0.86 is below 0.90)`. That bar is the one
threshold of `gameday run`, and it is no compliance verdict.

An experiment that fails to run, such as one whose load does not start,
stops the GameDay. The GameDay fails, whatever its score. The summary says
where and why, for example `Status:  failed, stopped at experiment 3
(failover.toon): ...`, and lists each experiment that did not run as
`[SKIP]`. The journal keeps the same in `stopped`.

A GameDay may hold the plan of its day in an optional `plan` section. It is
for the people who play: it changes nothing of a run or the score. Krönika
shows it on the page of the GameDay, and its **Plan a GameDay** form writes
it. `gameday run` and `POST /api/gamedays/validate` refuse a plan that does
not hold, and say why.

```toon
plan:
  starts_at: "2026-12-17T09:00:00+01:00"
  duration_min: 120
  location: "Room 4, and the drill call"
  aim: gold
  teams[2]: runtime-team, data-team
  roles[2]:
    - role: facilitator
      who: Morgan
    - role: scribe
      who: Kim
  agenda[3]:
    - at_min: 0
      title: Briefing
    - at_min: 15
      title: Play
    - at_min: 90
      title: Debrief
```

| Field | What it is |
|---|---|
| `starts_at` | When the day starts, RFC 3339 with an offset |
| `duration_min` | How long the day lasts, in minutes, 1 or more |
| `location` | Where the teams meet: a room or a call |
| `aim` | The medal the teams aim for: `gold` (0.90), `silver` (0.75) or `bronze` (0.50) |
| `teams` | The teams that play, as the org file names them |
| `roles` | Who does what: a `role` and a `who` each |
| `agenda` | What happens when: `at_min` minutes from the start, in order and before the end of the day, and a `title` |

`tumult gameday create` also writes `scoring.pass_threshold: 0.75`.
`gameday run` does not read it. Only a campaign on the GameDays page of
Krönika does: there it is the share of runs that must pass for the
campaign to read `passed`.

`gameday run` keeps its runs in the GameDay journal, next to the GameDay
file. Then it stores each run as [`tumult run`](#tumult-run) stores a run:
in the lake, or through the daemon when `TUMULT_DAEMON_URL` is set. So
Krönika, the DR counts and the DORA rows see each run. Beside a daemon
that holds the lake, the GameDay stops before its first step, as `run`
does. A run that was not stored gets its own line on stderr. The GameDay
journal and its score stay in the file.

When every run is stored, the GameDay goes the same way, as a campaign:
`GameDay stored in persistent analytics store`. The **GameDays** page of
Krönika then shows it with its score, its medal and the source `CLI`, and
its steps score for the teams on the board. When Krönika holds the same
GameDay file and experiment files already, word for word, the campaign
joins that GameDay. Else the GameDay is added to the list. The same
journal is stored once. A GameDay stored in the lake
shows when `tumultd` opens that lake. A campaign of the command line is in
the environment that every experiment of the GameDay names in
`target.environment`, so a user scoped to that environment sees it. When
the experiments name no environment, or different ones, the campaign names
none, and only a user with no environment scope sees it.

The GameDay score is a weighted mean of four parts.

| Part | Weight | What it is |
|---|---|---|
| Pass rate | 0.30 | The share of the runs that passed among the runs that passed or failed. An aborted or interrupted run is in neither part |
| Recovery | 0.25 | The recovery share, see below |
| Load impact | 0.25 | The share of requests of the shared load without an error; 1 with no load. A campaign of the daemon runs no shared load, so a declared load is `not measured` there |
| Compliance | 0.20 | The share of the `compliance_maps` articles with a completed run; 1 with none. An experiment that did not run meets none of its articles |

The recovery share judges each run against its own `rto_target_s`, and a
run that declares none against `scoring.mttr_target_s` (default `30`). A
run that measured no recovery (no outage seen, method failed, watch cut
short) is left out. With `scoring.recovery_required: true` it counts as
late. `tumult gameday create` writes `recovery_required: false`. How each
run counts is in [Objectives](objectives.md#recovery-over-many-runs).

A part that was not measured gives its weight to the parts that were:

| Case | Score |
|---|---|
| No run is left for the recovery | The other three parts over `0.75` |
| A campaign of the daemon declares a load (it runs no shared load) | The load is `not measured`; the other parts share its weight, so a campaign that passes every step in time can reach `1.00` and gold |
| No load is declared | The load part is `1`; the four weights stay |
| Neither the load nor the recovery was measured | The pass rate and the compliance over `0.50` |
| No run passed or failed | The pass rate is `none` and the score is `0`: the GameDay proves nothing |

A campaign of the daemon that stopped gets the part of its score that it
reached. It stopped when it was aborted, or when fewer of its steps ran
than its plan holds. A step ran when its run left a journal. The share
reached is the steps that ran over the steps of the plan, and the score of
the campaign is the score of its steps times that share. The medal comes
from that score with the usual bars. So two of three steps that each pass
in time score `0.67`, bronze. The scoreboard shows the reason beside the
score and the medal, such as `stopped after 2 of 3 steps`.

| Where | A campaign that stopped |
|---|---|
| The change, the best campaign, **Comeback**, **Personal best**, **Over the bar** | Use the same score |
| **First GameDay**, **Regular** | Count it when it ran at least half of its steps |
| The team board | A passed step keeps its point for a verdict and for a recovery in time; the pass points of each team are times the share, rounded down |
| `gameday run` | Fails, whatever its score |

A GameDay journal written before 3.0.7 keeps the score it was stored with. In that
score an aborted or interrupted run counted as a run that did not pass.

A GameDay journal written before 3.0.9 also holds a `compliance_status`
word. Tumult still reads such a journal, and `gameday analyze` shows its
score against `0.90` instead of the word. A new journal does not write
the field.

## tumult mcp serve

`tumult mcp serve [OPTIONS]` starts the MCP server, so an AI agent can call
Tumult as tools. The release archives ship this command. Roles, TLS and
the service files are in [Production deployment](production-deployment.md).

| Flag | Default | What it does |
|---|---|---|
| `--transport <TRANSPORT>` | `stdio` | `stdio` for a local agent, `http` (Streamable HTTP at `/mcp`) for the network |
| `--host <HOST>` | `127.0.0.1` | Bind address. An address that other machines reach needs `TUMULT_DAEMON_URL` |
| `--port <PORT>` | `3100` | Port of the HTTP transport |
| `--health-port <HEALTH_PORT>` | port + 1 | Port of `GET /health` |
| `--token <TOKEN>` | none | Over stdio only: require this bearer token, with the `operator` role. Over HTTP the server does not start with it |
| `--auth-config <AUTH_CONFIG>` | none | Over stdio only: TOML file that gives each token a role (`viewer`, `operator`, `approver` or `admin`); wins over `--token`. Over HTTP the server does not start with it |
| `--workspace <WORKSPACE>` | `TUMULT_MCP_WORKSPACE`, else the start folder | Folder the tools read and write files in, links included. A path that is not a folder stops the start |
| `--tool-policy <TOOL_POLICY>` | `TUMULT_TOOL_POLICY` | Tool policy file of the operator, read when `/etc/tumult/tools.toon` is not there. When both are there, the server does not start. A run, a game day and an autopilot playbook use only the tools Tumult provides and the entries of these files. A tool call cannot name a file |

## tumult-mcp

`tumult-mcp [OPTIONS]` is a separate binary with the same server and the
same flags as `tumult mcp serve`. It is in the container images and in a
build from source, not in the release archives. It offers 56 tools; the
[MCP guide](mcp-guide.md) explains each one.

| Area | Tools |
|---|---|
| Facts | `tumult_risks`, `tumult_due`, `tumult_run_findings`, `tumult_compare_runs`, `tumult_evidence` |
| Draft | `tumult_suggest_experiments`, `tumult_draft_experiment`, `tumult_draft_text`, `tumult_backlog` |
| Ask for a run | `tumult_dry_run`, `tumult_submit_run`, `tumult_run_status` |
| Experiments | `tumult_run_experiment`, `tumult_validate`, `tumult_discover`, `tumult_create_experiment`, `tumult_list_experiments` |
| Journals and analytics | `tumult_read_journal`, `tumult_list_journals`, `tumult_analyze`, `tumult_analyze_store`, `tumult_store_stats`, `tumult_query_traces`, `tumult_report`, `tumult_compliance`, `tumult_trend` |
| GameDays | `tumult_gameday_run`, `tumult_gameday_analyze`, `tumult_gameday_create`, `tumult_gameday_list` |
| Intelligence | `tumult_recommend`, `tumult_coverage`, `tumult_agents`, `tumult_fault_catalog`, `tumult_scaffold_experiment` |
| Agentic testing | `tumult_agentic_list_scenarios`, `tumult_agentic_smoke`, `tumult_agentic_run_experiment` |
| ChaosGraph | `tumult_chaosgraph_query`, `tumult_chaosgraph_neighbors`, `tumult_chaosgraph_coverage_gaps`, `tumult_chaosgraph_cypher` |
| Topology | `tumult_topology_import`, `tumult_topology_map`, `tumult_compliance_lineage`, `tumult_recommend_injection` |
| Autopilot | `tumult_autopilot_run`, `tumult_autopilot_status`, `tumult_autopilot_respond`, `tumult_autopilot_export`, `tumult_autopilot_notify` |
| Manual registry | `tumult_manual_list`, `tumult_manual_get`, `tumult_manual_create_draft`, `tumult_manual_plans_list` |
| Access | `tumult_whoami` |

## tumult chaosgraph

`tumult chaosgraph <SUBCOMMAND>` queries the graph of experiments, faults,
services and journals in the store. Each subcommand takes `--format`
(`text` or `json`, default `text`) and `--store <STORE>`. See
[ChaosGraph](chaosgraph.md).

| Subcommand | Flags (default) | What it does |
|---|---|---|
| `query` | `--kind <KIND>`, `--filter <FILTER>` | List the nodes of one kind; the filter matches the label, any case. The kinds are `experiment`, `fault`, `service`, `journal`, `deviation`, `compliance_article`, `coverage_gap`, `fault_domain`, `recommendation`, `org_unit`, `ict_entity`, `system`, `component`, `workload`, `external` and `slo`. Another kind exits `2` with this list |
| `neighbors` | `--node <NODE>`, `--rel <REL>`, `--depth` (`1`) | Show the nodes around one node, such as `exp:My experiment`, along one relation when `--rel` is given |
| `coverage-gaps` | `--framework <FRAMEWORK>`, `--domain <DOMAIN>`, `--refresh` | List the faults of the catalog, script and native, that no tested run has used. With no script plugin found, a hint names the folders looked in. `--refresh` also writes the gaps into the store, which takes the write lock |

## tumult topology

`tumult topology <SUBCOMMAND>` handles the declared service topology, the
compliance lineage and the next faults to inject. Each subcommand except
`discover-k8s` takes `--store <STORE>`. See
[ChaosGraph and topology](chaosgraph.md).

| Subcommand | Flags (default) | What it does |
|---|---|---|
| `import <PATH>` | `--source` (`file`) | Read a topology TOML (services and `depends_on`) into the store. It replaces what this source declared: a service the file leaves out is no longer declared by it. What other sources declared stays. A key it does not know is an error that names the key, its line and the keys allowed |
| `list` | `--format` (`text`, or `json`) | Show each source of the declared topology, and which source declares which service, with its owner and tier |
| `remove <SOURCE>` | | Take away what one source declared. A service that another source declares stays |
| `discover-k8s` | `--namespace` (repeat; all but `kube-system`), `--output <OUTPUT>` | Propose a topology TOML from the Services of a live cluster. Never writes the store |
| `suggest` | `--range` (`7d`, or `15m`, `1h`, `6h`, `24h`, `14d`, `30d`), `--output <OUTPUT>`, `--source` (`file`), `--daemon-url <DAEMON_URL>` | Propose a topology TOML from the calls between services: what the source declares, plus each call that no source declares with its counts. Asks the daemon when one is set, else reads a stopped lake. Never writes the store |
| `map` | `--framework`, `--control`, `--format` (`text`, or `mermaid`, `json`), `--no-recommend`, `--limit` (`3`) | Draw the service map with its compliance state |
| `lineage` | `--framework`, `--control`, `--service`, `--format` (`text`, or `json`) | Show which service gives evidence for which article |
| `recommend` | `--framework`, `--limit` (`3`), `--format` (`text`, or `json`) | Rank the next fault injections, with reasons. Each names a fault that fits its service and says why; a service that no fault fits is listed apart |

A suggestion is never evidence. An edge is declared only after a person
reads the file and imports it with `topology import`, which replaces what
its source declared. So the file keeps every service and edge of that
source. Calls to external peers, such as a database, are left out: an
import would make each one a service.

```bash
export TUMULT_DAEMON_URL=http://localhost:4318
export TUMULT_DAEMON_TOKEN=kro_...   # an operator token
tumult topology suggest --range 7d --output suggested.toml
```

## tumult connector

`tumult connector` lists and checks the tools of the connectors file, such as
a SigNoz or a Grafana. [Connect Tumult to your tools](../operate/connect-your-tools.md)
describes the file and how to keep the key.

| Subcommand | Flags (default) | What it does |
|---|---|---|
| `list` | `--file <FILE>` (the file `TUMULT_CONNECTORS_FILE` names, else `~/.tumult/connectors.toml`) | Show each connector: its address, its environment, what it reads and whether it may write back. Sends nothing |
| `check <NAME>` | `--file <FILE>` (as `list`) | Reach the tool, sign in, and say what the key may do and which role is enough. Changes nothing in the tool. Exits `1` when the tool cannot be used as the file says |

## tumult org

`tumult org check <FILE>` reads an org file with the two parsers of the
daemon, the org tree and the function register, and prints how many units,
assignments and functions it declares. It opens no lake, so it works next
to a running daemon. A file with an error exits `1` with the reason. A
warning, such as a licensed activity that Annex II does not list for the
type of the legal entity, goes to stderr, and the file is still valid. An
admin loads a checked file at once with `POST /api/org`. See
[Star Map data](star-map-files.md#check-a-file-and-load-it-at-once).

| Subcommand | Flags (default) | What it does |
|---|---|---|
| `check <FILE>` | | Check an org file and print what it declares |

## tumult roi

`tumult roi export <FILE>` reads an org file with the parser of the daemon
and writes its functions as template B_06.01 of the register of
information: the CSV file `b_06.01.csv` of an EBA report package. It
opens no lake. When the authority would reject the file, such as for a
function with no `roi_code`, the command lists every fault, writes
nothing and exits `1`. A rounded RTO or RPO and a function never assessed
are warnings on stderr. `tumult dora export roi` is the same command.

The other three talk to the daemon, so they need its URL and a token:

| Command | Role of the token | More on the DORA score page |
|---|---|---|
| `roi export` | none, no daemon | [Export template B_06.01](dora-register.md#export-template-b_0601) |
| `roi import` | Operator | [Import the register of information](dora-register.md#import-the-register-of-information) |
| `roi remove` | Operator | [The register in force](dora-register.md#the-register-in-force) |
| `roi reconcile` | Viewer | [Reconcile the register](dora-register.md#reconcile-the-register-with-what-tumult-sees) |

`tumult roi import <PATH>` sends the register of information you file to
the daemon, which keeps it in the lake. `<PATH>` is the report package as
a zip, the folder it unpacks to, or one table file such as `b_06.01.csv`.
The command packs a folder into a zip first, with the limits and rules of
the daemon. It prints the rows of each template, the warnings, whether the
file was imported before, and which import is the register in force. A
refused file exits `1` with the reason.

`tumult roi remove <IMPORT ID>` removes a wrong import from the lake of
the daemon, with each of its rows, and prints which import is the register
in force after it. An unknown id exits `1`.

`tumult roi reconcile` prints how the daemon sets the register in force of
each legal entity against the external peers its functions reach: each
peer with its provider, as your own, or not in the register with the id
of its risk.

| Subcommand | Flags (default) | What it does |
|---|---|---|
| `export <FILE>` | `--lei <LEI>`, `--out <OUT>` (stdout) | Write B_06.01 of the org file, for one legal entity or for all |
| `import <PATH>` | `--lei <LEI>`, `--json`, `--daemon-url <URL>` (`TUMULT_DAEMON_URL`) | Import the register of information into the lake of the daemon |
| `remove <IMPORT ID>` | `--json`, `--daemon-url <URL>` (`TUMULT_DAEMON_URL`) | Remove an import and print the register in force after it |
| `reconcile` | `--lei <LEI>`, `--json`, `--daemon-url <URL>` (`TUMULT_DAEMON_URL`) | Print the peers the functions reach and whether the register covers each |

```bash
tumult roi export org.yaml --out b_06.01.csv
tumult roi import 529900T8BM49AURSDO55.IND_SE_DORA010100_DORA_2026-12-31.zip
tumult roi import b_06.01.csv --lei 529900T8BM49AURSDO55
tumult roi reconcile --lei 529900T8BM49AURSDO55
```

## tumult slo

`tumult slo check <SLO> --journal <JOURNAL>` judges the target of an SLO
file on the probe samples of one run. Each sample is one event. It reads
the probes by the same rule as a run that names the SLO. It prints
the attainment, the error budget left, the burn rate, the test advice and
each alert of the SLO, or with `--json` one JSON object. It opens no lake
and needs no daemon. A run that misses the target
exits `1`, and a run with no sample of the probes the SLO reads exits `4`.
A file that is not valid exits `1` with the reason. See
[SLIs and SLOs](slo-in-a-run.md#check-an-slo-against-a-run).

`tumult slo suggest` asks the daemon (`GET /api/slo/suggest`) which SLIs
the telemetry of a window proposes. For the busiest operations of each
service it proposes an availability SLI and a latency SLI, each as an SLO
with a target the service meets today. Health checks are left out. It
stores nothing: review each one before you save it. See
[SLIs and SLOs](slo-propose-slis.md#ask-for-proposals).

`tumult slo export <SLO> --openslo` writes an SLO file as an OpenSLO v1
document, and `tumult slo import <FILE> --openslo` reads one back as an SLO
file. Each prints the file, or writes it to `--out` and says where. A file
that is not valid, or an OpenSLO part Tumult does not read, exits `1` with
the reason. Neither opens a lake or asks a daemon. See
[SLIs and SLOs](slo-define.md#export-and-import-openslo).

| Subcommand | Flags (default) | What it does |
|---|---|---|
| `check <SLO>` | `--journal <JOURNAL>`, `--probe <PROBE>` (may be repeated; default: the probes the objectives of the run that name the SLO measure, else the probes the operations of the SLO name, else every probe) | Judge an SLO on the samples of one run |
| `suggest` | `--service <SERVICE>`, `--range` (`7d`, or `15m`, `1h`, `6h`, `24h`, `14d`, `30d`), `--json`, `--daemon-url <DAEMON_URL>` | Propose SLIs for each service, as text, or with `--json` as the answer of the daemon |
| `export <SLO>` | `--openslo` (needed), `--out <OUT>` (stdout) | Write an SLO file as an OpenSLO v1 document |
| `import <FILE>` | `--openslo` (needed), `--out <OUT>` (stdout) | Read an OpenSLO v1 document as an SLO file |

```bash
export TUMULT_DAEMON_URL=http://localhost:4318
export TUMULT_DAEMON_TOKEN=kro_...   # a viewer token is enough
tumult slo suggest --service demo-app --range 7d
```

## tumult dora export

`tumult dora export <EXPORT>` writes one DORA export: the file the daemon
serves at `GET /api/dora/export/<EXPORT>`. It prints the file, or writes it
to `--out` and says where. See
[Exports for auditors and authorities](dora-exports.md).

| Subcommand | Flags (default) | What it does |
|---|---|---|
| `catalog` | `--out <OUT>` (stdout) | Write the DORA catalogue of Tumult as Tumult JSON. Opens no lake and asks no daemon |
| `oscal` | `--profile <PROFILE>` (none: the catalog), `--out <OUT>` | Write the catalogue as an OSCAL 1.2.1 catalog, or its profile `core` (rows of weight 3 or more) or `full` (the rows of an entity under the full framework with no flags set: a row that needs a flag, TLPT, CSD or CCP, or that binds a microenterprise only, is left out). Opens no lake and asks no daemon |
| `results` | `--lei <LEI>`, `--profile <PROFILE>`, `--env <ENV>`, `--year <YEAR>`, `--daemon-url <DAEMON_URL>`, `--out <OUT>` | Ask the daemon for the DORA view of a legal entity as OSCAL assessment results. The flags are the query of `GET /api/dora`. The daemon is `--daemon-url`, else `TUMULT_DAEMON_URL`, with the token of `TUMULT_DAEMON_TOKEN` |
| `roi <FILE>` | `--lei <LEI>`, `--out <OUT>` | The same command as `tumult roi export` |

```bash
tumult dora export catalog --out tumult-dora-catalogue.json
tumult dora export oscal --profile full
export TUMULT_DAEMON_URL=http://localhost:4318
tumult dora export results --lei 529900T8BM49AURSDO55 --year 2025 --out results.json
```

## tumult autopilot

`tumult autopilot <SUBCOMMAND>` decides the next faults by policy and
records each decision before anything runs. Nothing is injected without
`--execute`. Each subcommand takes `--store <STORE>`. `<ID>` is the full
id of a decision, or its first characters when they start one id only, such
as the 8 that `status` shows. See [Autopilot](autopilot.md).

| Subcommand | Flags (default) | What it does |
|---|---|---|
| `once` | `--policy <POLICY>`, `--execute`, `--limit` (`3`, at most `10`) | One pass: gate the candidates and record each decision |
| `status` | `--verdict` (`enact`, `downgrade`, `propose` or `veto`), `--limit` (`20`), `--format` (`text`, or `json`) | List the decisions with their latest event |
| `approve <ID>` | `--policy <POLICY>` | Approve a proposal. It is gated again first, and runs only if that answers enact |
| `deny <ID>` | `--reason <REASON>` | Deny a proposal and record why |
| `notify-change` | `--service <SERVICE>`, `--source` (`manual`), `--detail <DETAIL>` | Record a deploy or config change; the next pass treats that service's evidence as out of date |
| `export <DIR>` | | Write the decision and event tables as Parquet |

## tumult gate

`tumult gate <TARGET> [OPTIONS]` asks the daemon whether a target may be
promoted (`GET /api/gate/{target}`). Use it as a pipeline step; CI
templates are in `deploy/ci/`.

```bash
export TUMULT_DAEMON_URL=https://tumultd.internal:4318
export TUMULT_DAEMON_TOKEN=kro_...   # a viewer token is enough
tumult gate payments-api --min-score 70 --max-age-days 30 --env prod
```

| Flag | Default | What it does |
|---|---|---|
| `--min-score <MIN_SCORE>` | `70` (daemon) | Lowest score that passes, 0 to 100 |
| `--max-age-days <MAX_AGE_DAYS>` | `30` (daemon) | Evidence older than this is stale |
| `--env <ENV>` | none | One environment only |
| `--daemon-url <DAEMON_URL>` | `TUMULT_DAEMON_URL` | The daemon |
| `--fail-on <FAIL_ON>` | `fail` | `fail`, `warn` or `never`: which verdicts exit non-zero |
| `--retest <RETEST>` | `warn` (daemon) | `off`, `warn` or `fail`: what an open re-test after a change does to the verdict |
| `--service-version <SERVICE_VERSION>` | none | A new `service.version` of the target: say whether it would ask for a re-test |
| `--format <FORMAT>` | `text` | `text`, `json` or `markdown` |
| `--json` | off | Print the daemon's JSON answer, as `--format json` |

The score is the [compliance score](../reference/kronika-pages.md#the-scores)
of the target, the number the drawer of the Star Map and the digest R1
show for it.
The verdict is `fail` below the score or with no run, `warn` on stale
evidence or a failed experiment, and `pass` otherwise. The command exits
`0` when the verdict passes `--fail-on`, and `1` when it does not or when
the daemon answers with an error, such as for an unknown target.

The answer also names the functions behind the target, the evidence
status of their DORA rows and each
[re-test after a change](dora-retest-rows.md#re-test-after-a-change) that no
test answered yet. An open re-test makes the verdict `warn`. With
`--retest fail` it makes the verdict `fail`, and with `--retest off` it
leaves the verdict alone. A re-test whose finding is accepted on the
Resilience page holds nothing. The DORA rows never change the verdict.

`--format markdown` prints the answer for the summary of a CI job: the
verdict and its reasons, the functions, a table of the open re-tests and
the DORA rows below their expected status.

```bash
tumult gate payments-api --env prod --service-version 1.6.0 \
  --fail-on never --format markdown >> "$GITHUB_STEP_SUMMARY"
```

## tumult perf

`tumult perf <TARGET> [OPTIONS]` asks the daemon whether the latest build
of a target is slower than the one before (`GET /api/perf/{target}`). Use
it after a build is deployed and under load. The rules are in
[Performance regression](performance-regression.md).

```bash
tumult perf checkout --quantile p95 --margin-pct 5 --env staging --store
```

| Flag | Default | What it does |
|---|---|---|
| `--probe <PROBE>` | `load.latency_p95_ms` (daemon) | The probe series compared |
| `--quantile <QUANTILE>` | `p95` (daemon) | `p50`, `p95` or `p99` |
| `--min-samples <MIN_SAMPLES>` | `20` (daemon) | Fewer samples on a side is inconclusive |
| `--min-runs <MIN_RUNS>` | `3` (daemon) | Fewer runs on a side is inconclusive; 1 to 1000 |
| `--seed <SEED>` | fixed (daemon) | Seed of the resampling; the same runs and seed give the same answer |
| `--margin-pct <MARGIN_PCT>` | `5` (daemon) | Noise margin, in percent of the baseline |
| `--env <ENV>` | none | The environment. Needed when the target has versions in more than one |
| `--baseline <BASELINE>` | the version before the candidate | The version compared against |
| `--candidate <CANDIDATE>` | the version deployed last | The version judged |
| `--store` | off | Save the verdict in the daemon (operator role) |
| `--daemon-url <DAEMON_URL>` | `TUMULT_DAEMON_URL` | The daemon |
| `--range <RANGE>` | `30d` (daemon) | How far back samples are read, such as `12h` |
| `--include <INCLUDE>` | none | `partial` also counts aborted and cut runs |
| `--fail-on <FAIL_ON>` | `regressed,inconclusive` | Which verdicts exit non-zero, comma-separated; `never` alone always exits 0 |
| `--json` | off | Print the daemon's JSON answer |

| Exit code | Meaning |
|---|---|
| `0` | `improved` or `unchanged`, or a verdict `--fail-on` lets pass |
| `1` | The command failed, or `--store` did not store |
| `2` | Wrong flags |
| `3` | `regressed` |
| `4` | `inconclusive` |

## tumult manual

`tumult manual <SUBCOMMAND>` works with the manual registry of the daemon:
DR exercises, drills, tabletops and other manual tests, and the plans for
them. Every subcommand is a request to the daemon API, which checks the
roles and the rules. The CLI never opens the lake. Each subcommand takes
`--daemon-url <DAEMON_URL>` (default `TUMULT_DAEMON_URL`) and sends
`TUMULT_DAEMON_TOKEN`. A read takes `--format` (`text`, or `json`, default
`text`). See [Krönika pages](../reference/kronika-pages.md#from-the-command-line).

```bash
tumult manual create --file failover.toon
tumult manual submit 01KAQ...
tumult manual sign-off 01KAQ... --approve --note "Checked the restore log"
tumult manual verify 01KAQ...
```

| Subcommand | Flags (default) | What it does |
|---|---|---|
| `list` | `--status`, `--type <TYPE>`, `--target`, `--from`, `--to`, `--format` | List the records, newest entry first. `--status` is `draft`, `submitted`, `verified` or `rejected`. `--from` and `--to` take a date (`YYYY-MM-DD`, UTC) or an RFC 3339 time; a date as `--to` counts its whole day |
| `show <ID>` | `--format` | Show a record with its steps, actions, links, attachments and sign-offs, and how many sign-offs are still needed |
| `create` | `--file <FILE>`, `--by` | Create a draft from a TOON or JSON file (JSON when the name ends in `.json`) with the record body the API takes. A field the API does not know is refused, with its name |
| `submit <ID>` | `--attestation`, `--by` | Submit a draft for sign-off |
| `sign-off <ID>` | `--approve` or `--reject`, `--note`, `--by` | Approve or reject a submitted record. A reject needs `--note` |
| `attach <ID> [FILE]` | `--link <LINK>`, `--label`, `--by` | Attach a file (PDF, PNG, JPEG, text, CSV or JSON, at most 25 MB), or a link with `--link` |
| `verify <ID>` | `--format` | Check the seal, the audit trail, the sign-offs and the files of a record. Prints each problem and exits `1` when it is not ok |
| `plans list` | `--status`, `--target`, `--format` | List the plans, the soonest due first. `--status` is `planned`, `fulfilled` or `cancelled` |
| `plans show <ID>` | `--format` | Show a plan with its audit trail |
| `plans create` | `--file <FILE>`, `--by` | Create a plan from a TOON or JSON file with the plan body the API takes |
| `plans cancel <ID>` | `--reason`, `--by` | Cancel a planned plan |

While the daemon runs without auth (no user yet), `--by` names who acts. A
write without it is refused, and the error asks for `--by`. With auth on, the
user of the token acts and `--by` is not used. The command exits `1` when the
daemon refuses a request, and shows what it said. A value of `--status` that
is not in the list, or a missing argument, exits `2` with the known values or
the usage.

### The record body

`create --file` takes one object of fields. These are needed:

| Field | What it holds |
|---|---|
| `experiment_name` | The name of the exercise |
| `exercise_type` | `failover`, `restore`, `backup`, `drill`, `tabletop`, `gameday`, `pentest`, `tlpt` or `other` |
| `executed_at` | When it ran: a time such as `2026-11-18T09:00:00Z`, or a date |
| `hypothesis` | What the exercise was to show |
| `method` | How it was run |
| `outcome_status` | `passed`, `partial`, `failed` or `inconclusive` |
| `attestation` | The statement the person who enters it stands by |

Other fields are optional, such as `target_system`, `target_environment`,
`hypothesis_met`, `findings`, `recovery_time_s`, `rto_target_s`,
`rpo_target_s`, `rpo_measured_s`, `data_verified`, `participants`, `steps`,
`actions`, `links`, `framework_refs` and `plan_id`. A sample file:

```toon
experiment_name: Payments database failover
exercise_type: failover
executed_at: 2026-11-18T09:00:00Z
hypothesis: The replica takes over within five minutes
method: Stop the primary and promote the replica
outcome_status: passed
target_system: payments-db
target_environment: production
recovery_time_s: 240
rto_target_s: 300
attestation: I attest this record is the exercise as it was run.
steps[2]{title,actor,result}:
  Stop the primary,bob,done
  Promote the replica,bob,done
```

Each time in the file, such as `executed_at` or the `started_at` of a step,
is a date (`YYYY-MM-DD`, midnight UTC) or an RFC 3339 time. The command sends
it to the API as `executed_at_ns`, in nanoseconds since 1970. You can also
write that name and number yourself.

### The plan body

`plans create --file` needs `name`, `exercise_type`, `owner` and
`due_at`. It can also take `target_system`, `target_environment`,
`function_id`, `scope`, `planned_at`, `interval_days`, `rto_target_s` and
`rpo_target_s`. A sample file:

```toon
name: Payments failover next year
exercise_type: failover
target_system: payments-db
target_environment: production
owner: alice
due_at: 2027-01-15
rto_target_s: 300
```

## tumult change

`tumult change <SUBCOMMAND>` records and lists the changes of a service in
the daemon (`/api/changes`), such as a new version deployed. A CI job
records each deploy, so that Tumult knows when a critical or important
function may need a test after a change. Each subcommand is a request to
the daemon. It takes `--daemon-url <DAEMON_URL>` (default
`TUMULT_DAEMON_URL`) and sends `TUMULT_DAEMON_TOKEN`. A token with the
operator role can record a change; a viewer can list them.

```bash
tumult change record --service payments-api --service-version 1.5.0 \
  --previous-version 1.4.2 --env prod --source ci --reference "$GITHUB_SHA"
tumult change list --service payments-api --from 2026-12-01
```

| Subcommand | Flags (default) | What it does |
|---|---|---|
| `record` | `--service <SERVICE>`, `--service-version <SERVICE_VERSION>`, `--previous-version`, `--env`, `--at` (now), `--source` (`manual`), `--reference`, `--substantive`, `--by`, `--json` | Record a change. `--source` is `ci`, `deploy`, `manual` or `webhook`. `--at` takes a date (`YYYY-MM-DD`, UTC) or an RFC 3339 time. `--substantive` is `true` or `false`; without it, the house rule decides |
| `list` | `--service`, `--env`, `--from`, `--to`, `--limit` (`100`, at most `1000`), `--json` | List the recorded changes, newest first. `--from` and `--to` take a date or an RFC 3339 time; a date as `--to` counts its whole day |

A service, an environment, a reference and `--by` are at most 256 bytes.
A version is at most 128 bytes. A change goes live after 2000-01-01 and at
most 5 minutes ahead of the clock of the daemon. A user with environment
scopes must name one of them with `--env`. While the daemon runs without
auth, `--by` names who records the change. With auth on, the user of the
token does. The command exits `1` when the daemon refuses a request, and
shows what it said.

## tumult rollback

`tumult rollback retry <RUN_ID>` asks the daemon to run the stored rollback
of a run in `rollback_pending` once more, after you fixed what kept it from
running. It is a request to `POST /api/runs/{id}/retry-rollback` with
`--daemon-url <DAEMON_URL>` (default `TUMULT_DAEMON_URL`) and
`TUMULT_DAEMON_TOKEN`. Only an admin token may ask. In Krönika, the page of
the run has [a button for it](../architecture/runs-and-approvals.md#settle-a-failed-rollback-in-krönika).

```bash
tumult rollback retry 7f3c2a
```

| Subcommand | Flags (default) | What it does |
|---|---|---|
| `retry` | `--close`, `--json` | Run the pending rollback of the run once more. Exits `0` when it ran to its end, and `1` when it is still pending (a fault may still be active; the log of the daemon says why) or the daemon refuses the request. With `--close`, a run whose rollback can still not complete ends as it is, and says who closed it |

## tumult incident

`tumult incident <SUBCOMMAND>` imports the reports of major ICT-related
incidents into the lake of the daemon, and reads them back. Every
subcommand is a request to the daemon API (`/api/incidents*`). The CLI
never opens the lake. Each subcommand takes `--daemon-url <DAEMON_URL>`
(default `TUMULT_DAEMON_URL`) and sends `TUMULT_DAEMON_TOKEN`. With
`--json` it prints the JSON the daemon answered.

```bash
tumult incident import initial.json --format fi-se-v2 \
  --link function=cif-0001 --link test=db-failover
tumult incident list
tumult incident show 529900T8BM49AURSDO55 INC-2026-042
tumult incident link 529900T8BM49AURSDO55 INC-2026-042 test=db-failover
tumult incident unlink 529900T8BM49AURSDO55 INC-2026-042 test=db-failover
```

| Subcommand | Flags (default) | What it does |
|---|---|---|
| `import <FILE>` | `--format <FORMAT>`, `--lei <LEI>`, `--submitted-at`, `--reference`, `--link <KIND=TARGET>`, `--json` | Import a file of incident reports. Prints per incident `created`, `updated` or `duplicate` |
| `list` | `--lei <LEI>`, `--json` | List the incidents of a legal entity. By default, of the first legal entity of the register |
| `show <LEI> <REFERENCE>` | `--json` | Show one incident with each report of it |
| `link <LEI> <REFERENCE> <KIND=TARGET>` | `--json` | Link a kept incident to a function, service, workload or test. Prints `linked` or `linked already` |
| `unlink <LEI> <REFERENCE> <KIND=TARGET>` | `--json` | Remove a link of a kept incident. Prints `unlinked` or `was not linked` |

`--format` is one of these. The formats are in
[Incident files](../schemas/incidents.md).

| Format | The file |
|---|---|
| `tumult` | A file of `tumult.incidents/v1` |
| `fi-se-v2` | A report to Finansinspektionen (Sweden), DORA schema version 2 |
| `cssf-dictir-v1` | A DICTIR report to the CSSF (Luxembourg), version 1.0.0 |

A report to an authority may need more:

| Flag | What it gives |
|---|---|
| `--lei` | The affected entity. A report that names several needs it once for each. The report is then imported for each entity |
| `--submitted-at` | When the report was sent, in RFC 3339. A report to FI gives only the day. Without the flag it counts as sent by the last second of that day, and is never called late, as its time is not given |
| `--reference` | The incident (field 2.1), for a CSSF report of only later sections |

A file of `tumult.incidents/v1` states all three itself, so they are
refused with it. `--link` links each incident of the file to a function,
service, workload or test, such as `function=cif-0001` or
`test=db-failover`. Give it once per link. `link` and `unlink` add or
remove one link of a kept incident.

A link is checked as the [file format](../schemas/incidents.md#links)
checks it. A function must be a function of the legal entity in the
register, else the daemon refuses it and names the functions it has. A test
names an experiment by its title, exactly as the `title` of the experiment
file. Quote a title with spaces, as `"test=db failover keeps the orders"`.
A test that no run or manual record names yet is kept, with a `warning:`
line: the incident closes once a run of that title passes.

The import and the links need the operator role. The legal entity must be
in `legal_entities` of the org file. The contact persons and the indicators of compromise are not
kept, and the import says so. The text of an incident is for the operator
role and up. To a viewer, `show` prints the ids, stages, dates and links
only.

| The import prints | When |
|---|---|
| `duplicate` | The same file was imported before. Nothing changes |
| `updated` | The file is a new report of a kept incident |

The command exits `1` when the daemon refuses a request, and shows what
it said.

## tumult tui

`tumult tui [OPTIONS]` opens a read-only dashboard of the store in the
terminal. `tumult dashboard` is the same command.

| Flag | Default | What it does |
|---|---|---|
| `--store <STORE>` | the store | Store to read |
| `--refresh-secs <REFRESH_SECS>` | `2` | Seconds between refreshes, at least 1 |

It needs a terminal. Run with its output sent to a file or a pipe, it
exits `2` and says so.

## One writer per lake

A lake has one writer at a time. The process that writes it holds a lock on
a file next to it: the lake path with `.lock` added, such as
`~/.tumult/lake.duckdb.lock`. A running `tumultd` holds the lock as long as
it runs. The system drops the lock when the process ends, also after a
crash or a kill, so a lock file that is left behind blocks nothing.

A command that opens the lake for one write, such as `import`, says so in
that file. Another command that writes waits up to a minute for it, and up to
40 seconds for processes that read the lake. New reads let a writer that waits go first, for 2
seconds at most: it says that it waits in the file `lake.duckdb.turn`. A process that holds the
lake for longer says that too, and waits 10 seconds for readers when it starts. While a holder says nothing, such as a `tumultd` of an older
version, a command tries for 3 seconds before it stops.

These commands write the lake. While a process holds it for longer, such as
`tumultd`, each one stops within a second, before it changes the lake. Only the `agentic` commands
have written their journal file by then:

| Command | Through the daemon |
|---|---|
| `run` and `gameday run`, without `--no-ingest` and `TUMULT_DAEMON_URL`. They stop before the first step | Set `TUMULT_DAEMON_URL`: each journal goes to `POST /api/import/journal` |
| `import`, `chaosgraph coverage-gaps --refresh` | None: stop the daemon first |
| `topology import`, `topology remove` | An admin sends the file to `POST /api/topology`, or takes a source away with `DELETE /api/topology/sources/{source}` |
| `store backup`, `store purge`, `store import-legacy`, `store migrate`, and `store restore` for the lake it writes | None: stop the daemon first |
| `autopilot once`, `approve`, `deny` and `notify-change` | None: stop the daemon first |
| `agentic smoke`, `run` and `replay` | None: stop the daemon first |
| The `tumult_run_experiment` tool of `tumult mcp serve` over stdio, without `no_ingest` and `TUMULT_DAEMON_URL`. It stops before the first step | Set `TUMULT_DAEMON_URL` for the server: the journal goes to `POST /api/import/journal` |
| The other tools of `tumult mcp serve` that write | None: stop the daemon first |
| `tumultd import` and `tumultd create-admin` | An admin creates a user with `POST /api/users` |

The error names the lake:

```text
the lake at ~/.tumult/lake.duckdb is in use by another Tumult process, most often a running tumultd: a lake has one writer. Stop that process, or send the change through the daemon
```

Every other command only reads the lake, and works beside the daemon:
`store stats`, `store export`, `analyze`, `chaosgraph query`, the views of
`topology`, `autopilot status`, `autopilot export`, `recommend` and `tui`.

`topology suggest` is the one read that wants a stopped lake: the daemon
may hold calls that the file does not show yet. Beside a running daemon it
stops with the error above and names `TUMULT_DAEMON_URL`. Set it, and the
command asks the daemon (`GET /api/topology/suggest`) instead.

## Environment variables

| Variable | What it does |
|---|---|
| `TUMULT_LAKE_PATH` | Path of the store. Default `~/.tumult/lake.duckdb` |
| `TUMULT_DAEMON_URL` | Daemon for `run`, `gameday run`, `gate`, `perf`, `manual`, `topology suggest` and `slo suggest`, such as `http://localhost:4318` |
| `TUMULT_DAEMON_TOKEN` | `kro_` API token sent to that daemon |
| `TUMULT_DAEMON_CA_FILE` | PEM file of the CA of a daemon on `https://` with a private CA. Trusted as well as the system store; see [Clients of a TLS daemon](production-deployment.md#clients-of-a-tls-daemon) |
| `TUMULT_TRACE_UI_BASE` | Default of `report --trace-ui-base` |
| `SOURCE_DATE_EPOCH` | Seconds since 1970. Fixes the date that `report` shows |
| `TUMULT_K6_BINARY`, `TUMULT_OHA_BINARY` | Path of the load tool. Default `k6` and `oha`; see [Load testing](load-testing-guide.md) |
| `TUMULT_K6_OUT` | An output of k6 for [tumult-loadtest](../plugins/tumult-loadtest.md) that an experiment may not name |
| `TUMULT_FILES_DIR` | The folder for the files that a step names. Default `~/.tumult/files`; see [Files of a step](../plugins/index.md#files-of-a-step) |
| `TUMULT_PUMBA_IMAGE`, `TUMULT_STRESS_IMAGE`, `TUMULT_K8S_NETEM_IMAGE`, `TUMULT_K8S_STRESS_IMAGE` | What a plugin starts; see [What only the operator names](../plugins/index.md#what-only-the-operator-names) |
| `TUMULT_OHA_REQUEST_TIMEOUT_S` | Seconds one oha request may take. Default the length of its window, at most 30 |
| `TUMULT_CONTROL_EVENT`, `TUMULT_CONTROL_ACTIVITY` | Set by the run for a control: the event, and the step of a step event; see [Guards and controls](experiment-format.md#guards-and-controls) |
| `OTEL_EXPORTER_OTLP_ENDPOINT` | Where traces, metrics and logs go. Unset: they are not sent |
| `OTEL_EXPORTER_OTLP_CERTIFICATE` | PEM file of the CA of an `https://` endpoint. Trusted in place of the system store |
| `OTEL_EXPORTER_OTLP_HEADERS` | Headers sent with the telemetry, such as `authorization=Bearer <token>` |
| `OTEL_SERVICE_NAME` | Service name of the telemetry. Default `tumult` |
| `OTEL_RESOURCE_ATTRIBUTES` | More attributes of the telemetry, such as `deployment.environment.name=staging` |
| `TUMULT_ENVIRONMENT` | The environment of the log lines when `OTEL_RESOURCE_ATTRIBUTES` sets none; see [Logging](logging.md). On the CLI it is also the environment that [`install_in`](../security/install-programs.md#in-a-run) of the tool policy is read for |
| `TUMULT_OTEL_ENABLED` | `false` or `0` turns telemetry off. Default `true` |
| `TUMULT_OTEL_CONSOLE` | `true` also prints spans to the console. Default `false` |
| `RUST_LOG`, `TUMULT_LOG_FORMAT` | Log level and format; see [Logging](logging.md) |
| `TUMULT_MCP_TOKEN`, `TUMULT_MCP_AUTH_CONFIG` | Shared tokens of the MCP server; `--token` and `--auth-config` set them. For stdio only: a server over HTTP does not start with one; see [Tokens for agents](mcp-guide.md#tokens-for-agents) |
| `TUMULT_DAEMON_URL` for `mcp serve` | Over HTTP the server asks this daemon who each token for MCP names, and every request needs a token. A daemon not over HTTPS must be on loopback, unless `TUMULT_DAEMON_INSECURE=1` |
| `TUMULT_MCP_RATE_LIMIT_RPS`, `TUMULT_MCP_RATE_LIMIT_BURST`, `TUMULT_MCP_CALLS_AT_ONCE`, `TUMULT_MCP_SESSIONS_PER_USER`, `TUMULT_MCP_SESSIONS`, `TUMULT_MCP_LOOKUPS_AT_ONCE`, `TUMULT_MCP_LOOKUPS_PER_SOURCE`, `TUMULT_MCP_BAD_TOKENS_PER_SOURCE` | Limits of each caller of the MCP server, and of the questions to the daemon; see [Refusals and limits](mcp-guide.md#refusals-and-limits) |
| `TUMULT_MCP_WORKSPACE` | Folder the tools of the MCP server read and write files in. Default the folder the server starts in; see [The workspace](mcp-guide.md#the-workspace) |
| `TUMULT_MCP_KRONIKA_URL` | Krönika as a browser reaches it. The answer about a run [asked for over MCP](mcp-guide.md#ask-for-a-run) then links its page. Every caller sees it: with a user, a password or a query in it the server does not start. Without it, a server over HTTP gives the path of the page, and one over stdio uses `TUMULT_DAEMON_URL` |
| `TUMULT_MCP_ALLOWED_HOSTS` | More host names the MCP server answers to over HTTP, separated by commas; see [Host names](mcp-guide.md#host-names) |
| `TUMULT_MCP_ALLOWED_ORIGINS` | More browser origins the MCP server takes over HTTP, separated by commas; see [Clients and origins](mcp-guide.md#clients-and-origins) |
| `CLAUDE_CODE_BIN`, `CODEX_BIN` | Path of an agent binary for `recommend` and `agents` |
| `TUMULT_CLICKHOUSE_URL` | Deprecated: `run` writes to ClickHouse instead of the store |
| `TUMULT_ANALYTICS_PATH` | Deprecated: the old path of the store. Used as the store, with a warning, when `TUMULT_LAKE_PATH` is not set. `store import-legacy` with no flag merges it |
| `KRONIKA_DB` | The old Kronika lake. `store import-legacy` with no flag merges it |
| Your own names | Read by the `configuration` and `secrets` blocks of an experiment |

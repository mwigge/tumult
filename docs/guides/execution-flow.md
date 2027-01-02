---
title: How a run works
parent: Concepts
nav_order: 1
summary: "The steps of a run, what the journal records, and where the data goes"
redirect_from:
  - /data-lifecycle.html
---

# How a run works

A run takes one experiment file through a fixed order of steps and writes a
journal: the record of every check, fault and cleanup. The order is the same
from the CLI, the MCP server and the daemon.

![How a run executes: check the run, tell the controls, steady state, start load, run the method, measure recovery, steady state again, status and rollback, return the journal, save the evidence](../images/3.0/diagrams/flow-execution.svg)

## The steps

| Step | What happens | If it goes wrong |
|---|---|---|
| 1. Check the run | Tumult reads the file and checks it, see [the same check everywhere](#the-same-check-everywhere). Then it fills in its values. On the daemon a run also waits for the approval it needs. A run of an [allowed test](execution-bindings.md) may need none | Nothing runs |
| 2. Tell the controls | Controls hear that the run starts. They run code of their own, so treat them as part of the experiment | |
| 3. Steady state | The probes of the steady-state hypothesis must hold | No fault runs, and the run ends as `aborted` |
| 4. Start load | A declared load starts (k6 or oha) | The run fails before any fault |
| 5. Run the method | The faults and probes run in order. Meanwhile the steady-state probes are sampled every second (at most 300 times) and the guards are watched | A guard breach ends the method at once: `halted` |
| 6. Measure recovery | Right after the method, before any cleanup, the probes are sampled until they all pass, for at most 30 seconds. The [recovery window](objectives.md#set-the-recovery-window) of the file can change that | `tumult run` says on stderr when the watch starts, and its summary says when the steady state did not come back |
| 7. Steady state again | The load stops. Each objective gets a verdict, then the probes must hold once more | `deviated` |
| 8. Status and rollback | Tumult sets the status, then runs the rollbacks that the [rollback strategy](#rollback-strategy) asks for | |
| 9. Return the journal | The journal gets every result | |
| 10. Save the evidence | The journal goes to a file and into the lake. See [where the data goes](#where-the-data-goes) | |

A rollback is a step you write. Tumult does not guess how to undo a fault.

## The same check everywhere

Before the first step, every way to run an experiment makes one check, with
the same error. The check looks at:

- The syntax and the structure of the file.
- The DORA requirement ids and the plan scenarios of the `regulatory` block.
- That every `${...}` has a value.
- That every plugin, function and action of a step, guard or control is
  there.
- For a script step: that its script is in its plugin folder, and that each
  argument name can be a variable name.
- That the [tool policy](../security/what-an-experiment-may-run.md) lets
  every step run.
- That the programs of the script steps and of the load are on the machine.
  For `tumult validate` a missing one is a warning.
- That the run has every [SLO](slo-in-a-run.md#which-runs-take-an-slo) an
  objective names. Each way to run gets its SLOs in one place:

| Way to run | Its SLOs |
|---|---|
| `tumult run`, `tumult gameday run` | The files of `--slo` |
| MCP `tumult_run_experiment`, `tumult_gameday_run`, over stdio | The files of `slo_paths` |
| A daemon run, also one of MCP `tumult_submit_run`, or a daemon GameDay | The SLOs the lake keeps, a draft or active. Validate, the dry run and `POST /api/runs` check them too, and say when an SLO is retired |
| MCP autopilot playbooks | None |

| Way to run | When it checks | Where the error goes |
|---|---|---|
| `tumult validate`, `tumult run`, `tumult run --dry-run` | Before the first step | The terminal, exit code `1` |
| `tumult gameday run` | Every experiment, before the first one starts | The terminal, with the file of the experiment |
| MCP `tumult_validate`, `tumult_run_experiment`, `tumult_gameday_run` and autopilot playbooks | Before the first step | The error of the tool |
| A daemon run from Krönika or the API | At validate, the dry run, the request and the approval, and again when the run starts | The answer, with each refusal and its rule. After the start, the run: state `failed`, the error, and `execution_failed` in its audit trail |
| A scheduled run | At its approval when it needs one, and when it starts, before any step | The run, in the same way |
| A daemon GameDay | Every experiment, at validate and at the start of the campaign, before the first one starts | The answer, or the GameDay run |

So a GameDay with one bad experiment runs nothing, and its error names that
experiment. An experiment that fails while a GameDay of the CLI or MCP runs,
such as one whose load does not start, stops the GameDay. The GameDay then
fails whatever its score, names each experiment it skipped and why, and an
article mapped only to a skipped experiment is not met. The daemon checks
with the plugins it finds when the run starts. A schedule stored while its
plugin was there fails at its next fire when the plugin is gone, and the
error is on the run of that fire.

## How a run ends

| Status | When |
|---|---|
| `completed` | Nothing went wrong. |
| `deviated` | After the method the steady state did not hold, a probe of the method did not hold, a blocking objective was breached, or the load missed its thresholds. |
| `aborted` | The steady state did not hold before the method. No fault ran. |
| `failed` | An action failed, or the load did not start or left no result. A failed action does not stop the method: the steps after it still run. |
| `halted` | A guard breached while the fault was on. |
| `interrupted` | You stopped the run. |

A guard breach or a stop ends the method at once. A `process` or `script`
step is killed with its process group, and its error ends in `stopped before
it finished`. A `native` step runs to its end. Rollbacks are never cut short.

A stop is a request: a step that runs may still finish or time out first.
Read the status and every rollback result before you call the target clean.
When the daemon restarts during a run, it tries the rollbacks of that run
again.

## Rollback strategy

Set it with `tumult run --rollback-strategy`.

| Strategy | Rollbacks run |
|---|---|
| `on-deviation` (default) | When the run deviated, aborted or halted, or failed or was stopped after a fault started. |
| `always` | After every run. |
| `never` | Never. You clean up. |

## Baseline mode

Set it with `tumult run --baseline-mode`.

| Mode | What runs |
|---|---|
| `full` (default) | Everything. With a `baseline:` block, the run first measures what is normal and records it. The probes are judged by the tolerances of the file. |
| `skip` | Everything but the baseline. |
| `only` | The steady-state probes, once. No controls, method, load or rollback. The journal is an observation and does not go into the lake. |

## What the journal records

| Field | What it holds |
|---|---|
| `steady_state_before`, `steady_state_after` | Each probe of the steady state, and whether it held. |
| `method_results`, `rollback_results` | Each step: status, output, error and time. |
| `during_result` | Samples per probe while the fault was on: count, mean, min and max duration, error rate, breaches. |
| `post_result` | Recovery: `full_recovery`, `recovery_time_s`, `mttr_s`, and the outage the probes saw: `impact_observed`, `outage_started_at_ns` and `recovered_at_ns`. |
| `load_result` | What the load tool measured. |
| `objectives` | A verdict per objective: met, breached or inconclusive. |
| `halt` | The guard that stopped the run, and when. |
| `planned_outages` | Each guard with [`back_within_s`](experiment-format.md#guards-and-controls): how long it gave the target, and after how many seconds the target was down and back. |
| `looks` | Each check that ran, and [where it looked from](#where-the-checks-looked-from). |
| `analysis` | Only with an `estimate`: whether your guess was right. See [The estimate](experiment-format.md#the-estimate). |

Read these with care:

- `mttr_s` runs from the first probe read that failed after the method
  started to the read where all probes were back. `recovery_time_s` runs
  from the end of the method, so it misses an outage inside the method.
- `mttr_s` is empty when recovery was not seen, when no read saw an
  outage, or when an action of the method failed.
- Recovery is measured before the rollbacks, so a fault that needs a
  rollback may still be on.
- The probe numbers are how long each probe took, not a value it printed.
- Tumult does not check your data for loss. Write a probe for that.
- Units are in the name: `_ns` is nanoseconds since 1970, `_ms`
  milliseconds, `_s` seconds.

### Where the checks looked from

`looks` lists the probes that ran, each once: those of the steady state, the
guards, then the probe steps of the method. An action is not in it.

```toon
looks[4]:
  - step: checkout-answers
    layer: black
  - step: orders-is-healthy
    layer: grey
  - step: run-my-script
  - step: my-trace-query
    layer: white
    by: step
```

| Key | Meaning |
|---|---|
| `step` | The name of the probe step |
| `layer` | `black` (outside), `grey` (told), `white` (inside) or `none` (it looks at nothing). Left out: not said, so nobody told Tumult what the check looks at. See [Where a probe looks from](experiment-format.md#where-a-probe-looks-from) |
| `by` | `step` when the test itself said it with `layer:`. Left out when the plugin said it |

`looks[0]:` is a run whose checks did not run. A journal without `looks` is
from a Tumult older than 3.2.0; it loads as before.

## Where the data goes

This is a run from the command line. The other ways to start a run are in
[How a run starts](how-a-run-starts.md).

```mermaid
flowchart TD
    accTitle: A run from the command line
    accDescr: A person, cron, a CI job or the Krönika seed starts tumult run or tumult gameday run. The check of tumult validate comes first, and a dry run stops after it. A run that would store into a lake that another process holds, with no TUMULT_DAEMON_URL, stops before any step. Then the engine runs and writes the journal file. With TUMULT_DAEMON_URL, tumultd stores the run rows. Without it, or when no daemon answers, the CLI writes them itself. With --no-ingest or --baseline-mode only, no rows are written. Spans, metrics and logs go out only with OTEL_EXPORTER_OTLP_ENDPOINT.
    who["A person, cron, a CI job<br/>or the Krönika seed"] --> cmd["tumult run<br/>tumult gameday run"]
    cmd --> check{"The check of<br/>tumult validate"}
    check -->|fails| bad["Exit 1. Nothing runs"]
    check -->|"tumult run --dry-run"| plan["Prints the plan. Nothing runs"]
    check -->|passes| held{"Would it store into a lake<br/>that another process holds,<br/>with no TUMULT_DAEMON_URL?"}
    held -->|yes| refused["Refused before any step"]
    held -->|no| engine["Engine: steps, load,<br/>recovery, rollbacks"]
    engine --> file["Journal file"]
    file --> store{"Store the run"}
    store -->|"TUMULT_DAEMON_URL"| daemon["tumultd takes it:<br/>POST /api/import/journal"]
    store -->|"no daemon URL,<br/>or no daemon answers"| self["The CLI writes the lake"]
    store -->|"--no-ingest or<br/>--baseline-mode only"| none["No lake rows"]
    daemon --> lake[("Lake: the run rows")]
    self --> lake
    engine -.->|"OTEL_EXPORTER_OTLP_ENDPOINT"| otlp["tumultd or a collector:<br/>spans, metrics, logs"]
```

| Start | Journal file | Lake rows |
|---|---|---|
| `tumult run` | `journal.toon` | The run rows |
| `tumult gameday run` | Next to the GameDay file, with `.journal.toon` in place of `.toon` | The run rows of each experiment. Then the GameDay as a campaign of the GameDays page: the GameDay and its experiments in `run_registry`, a parent run and a child run for each run. The GameDay journal file itself is not stored. |
| `--no-ingest`, or `tumult run --baseline-mode only` | Yes | None |
| `tumult run --dry-run` | None | None |

The run rows are what one run writes in one transaction:

![From a run to the lake: the engine writes the journal, and one import writes the run rows](../images/3.0/diagrams/model-run-journal.svg)

| Table | One row per | Holds |
|---|---|---|
| `experiments` | Run | Title, `status`, times, the hypothesis before and after, RTO and RPO targets and measures |
| `activity_results` | Step of the run | Name, `phase`, status, output, error and time |
| `probe_samples` | Reading of a probe, or of a load window | Probe name, `phase`, time, value, `ok` |
| `load_results` | Load test | Tool, throughput, p50, p95, p99, errors |
| `nfr_verdicts` | Objective | Target, observed value, `state` |
| `run_slo_impacts` | SLO an objective named | Bad events, budget burned, band at start |
| `graph_nodes`, `graph_edges` | The run in the ChaosGraph | The node `run:<experiment_id>` and its edges |

Every table is in [What the lake holds](../operate/lake-tables.md).

- The CLI writes `journal.toon` (`--journal-path` sets another name and
  makes its folders), then imports it into the lake. `--no-ingest` skips
  the import. A journal that is there is replaced only with `--force`.
- With `TUMULT_DAEMON_URL` set, the daemon does the import. Without it, the
  CLI opens the lake file itself (`TUMULT_LAKE_PATH`, by default
  `~/.tumult/lake.duckdb`). When no daemon answers at all, the CLI writes
  the lake itself. When the daemon refuses the journal, the run is not
  stored and the command ends with an error.
- With `TUMULT_CLICKHOUSE_URL` set, the run goes to ClickHouse instead.
  ClickHouse is deprecated.
- Only one process can write a lake. It holds a lock on the file next to
  the lake, `lake.duckdb.lock`, and a running daemon holds it all the time.
  A run that would import into a lake that another process writes stops
  before its first step, and the error says to set `TUMULT_DAEMON_URL` and
  `TUMULT_DAEMON_TOKEN` or to pass `--no-ingest`. So does a run whose daemon
  would refuse its journal. See [one writer per lake](cli-reference.md#one-writer-per-lake).
- Spans, metrics and logs go out only when `OTEL_EXPORTER_OTLP_ENDPOINT` is
  set. See [observability setup](observability-setup.md).

For example, the failed steps of each run:

```sql
SELECT e.title, a.name, a.phase, a.error
FROM experiments e
JOIN activity_results a ON a.experiment_id = e.experiment_id
WHERE a.status = 'failed'
ORDER BY a.started_at_ns DESC;
```

Run it with `tumult analyze --query "..."`. Backups and the Parquet archive
are in [data portability](data-portability.md).

## Next

- [Experiment format](experiment-format.md): write the file a run reads.
- [Architecture](../architecture/kronika-architecture.md): the parts that
  store and read the data.

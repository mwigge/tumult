---
title: How a run starts
parent: Guides
nav_order: 1.5
summary: "Every way to start a run, and the lake rows each one writes"
---

# How a run starts

One engine runs every experiment. Three programs run it: the CLI, the
daemon `tumultd` and the MCP server. Every other way to start a run goes
through one of them. Agentic runs are the one exception: they have an
engine of their own.

```mermaid
flowchart LR
    accTitle: Ways a run starts
    accDescr: A person, cron, a CI job or the Krönika seed starts a run with the tumult CLI. Krönika, a script, a schedule or a GameDay campaign starts a run in tumultd. So does an AI agent over HTTP, or the tour of the learn labs: the MCP server asks tumultd for it. An AI agent or an MCP client over stdio starts a run in the MCP server on your machine. All three run the same engine. The CLI and the MCP server write a journal file. The run rows go into the lake, written by the process itself or by tumultd.
    person["A person, cron, a CI job,<br/>the Krönika seed"] --> cli["tumult CLI"]
    kronika["Krönika, a script,<br/>a schedule, a GameDay"] --> daemon["tumultd"]
    agent["An agent over stdio,<br/>on your machine"] --> mcp["MCP server<br/>over stdio"]
    asks["An agent over HTTP,<br/>the tour of the labs"] --> http["MCP server<br/>over HTTP"]
    http -->|"asks for the run"| daemon
    cli --> engine["One engine"]
    daemon --> engine
    mcp --> engine
    cli --> file["Journal file"]
    mcp --> file
    cli -->|"run rows"| lake[("Lake")]
    mcp -->|"run rows"| lake
    daemon -->|"run rows, no file"| lake
```

The run rows are the rows of one run: see
[where the data goes](execution-flow.md#where-the-data-goes).

## Each way to start a run

| Way to start | Who starts it | What lands in the lake | How it flows |
|---|---|---|---|
| `tumult run` | A person, cron, a CI job, the Krönika seed | The run rows, written by the CLI, or by `tumultd` with `TUMULT_DAEMON_URL` | [From the command line](execution-flow.md#where-the-data-goes) |
| `tumult gameday run` | A person, cron | The run rows of each experiment, as for `tumult run`. Then the GameDay as a campaign: a parent run with its child runs, on the GameDays page | [From the command line](execution-flow.md#where-the-data-goes) |
| Krönika **New run**, `POST /api/runs` | An operator, a script | `runs`, `run_audit` and the run rows, written by `tumultd`. No journal file | [In the daemon](../architecture/runs-and-approvals.md) |
| An approval or break-glass | An approver, an admin | The approval rows, then as a daemon run | [The states of a run](../architecture/runs-and-approvals.md#the-states-of-a-run) |
| A schedule, a daemon GameDay | The daemon fires a schedule. An operator starts a GameDay campaign, and the daemon starts each of its experiments | `run_schedules`, or a parent run with its child runs, then as a daemon run | [Runs the daemon starts by itself](scheduling.md#how-a-schedule-fires) |
| MCP `tumult_submit_run` | An AI agent, as its user. A person approves the run, unless it is T0; in production another person than that user | As a daemon run, with the event `through_agent` on its trail | [Ask for a run](mcp-guide.md#ask-for-a-run) |
| MCP `tumult_run_experiment`, over stdio | An AI agent or an MCP client on your machine | The run rows, written by `tumultd` when `TUMULT_DAEMON_URL` is set, else by the MCP server | [Through MCP and autopilot](mcp-guide.md#how-a-run-flows) |
| MCP `tumult_gameday_run`, over stdio | An AI agent or an MCP client on your machine | The run rows of each experiment, written by `tumultd` when `TUMULT_DAEMON_URL` is set, else none: a GameDay journal file only | [Through MCP and autopilot](mcp-guide.md#how-a-run-flows) |
| Autopilot | A person with `tumult autopilot`, an AI agent | Its decisions and events, and the run rows, written by the autopilot process | [Through MCP and autopilot](mcp-guide.md#how-a-run-flows) |
| Agentic runs | A person, an AI agent | `agentic_runs` and three more tables, from the CLI only | [Agentic runs](agentic-quickstart.md) |
| A journal import, telemetry, a manual record | A script, any OTLP sender, an operator | See [runs that arrive without being run](#runs-that-arrive-without-being-run) | Below |
| The CI gate | A CI job | A row in `service_changes` from `tumult change record`. The gate runs nothing | [Re-test after a change](retest-after-change.md) |
| `tumult recommend` | A person | None. It prints drafts and runs nothing. With `--generate-experiments <DIR>`, it writes the drafts of an agent to that folder | [CLI reference](cli-reference.md#tumult-recommend) |
| A learn lab of the demo stack | A learner in a browser | The run rows in the environment `lab`, written by `tumultd`: the lab runs `tumult run` with the token of `lab-runner`. The tour asks for its runs with `tumult_submit_run`, in the environment `demo`. A person approves each one, and `tumultd` runs it | [Where a lab run goes](../get-started/learn-labs.md#where-a-lab-run-goes) |
| The chaos lab alone | A learner in a browser | None. The lab runs `tumult run --no-ingest` | [Chaos Lab README](https://github.com/mwigge/tumult/blob/main/chaos-lab/README.md) |

## What each path does not do

| Path | Does not | What it means for you |
|---|---|---|
| MCP `tumult_gameday_run` | Store its runs in the lake | Its runs show in Krönika only as spans, and only with OTLP to `tumultd`. `tumult gameday run` stores them. |
| A daemon run | Write a journal file | The lake rows are the evidence. There is no `.toon` file to hand over. |
| A daemon run | Send its telemetry to your collector | The daemon sends the spans and logs of its runs to its own lake only. |
| A daemon GameDay | Write a GameDay journal or a `resilience.gameday` span | The GameDay page shows the parent run and its children. |
| A run of the CLI, or of the MCP server over stdio | Ask for approval | Risk tiers and approvals hold for daemon runs only. |
| The MCP server over HTTP | Run a step itself | It asks the daemon for a run, or refuses. |
| Autopilot | Run beside `tumultd` on the same lake | It opens the lake for writing. |
| The chaos lab alone | Store its runs | Lab work does not show in Krönika. In the demo stack, the labs store their runs. |

## Runs that arrive without being run

A run can also reach the lake as a file, as telemetry or as a record of an
exercise done by hand.

```mermaid
flowchart LR
    accTitle: Runs that arrive without being run
    accDescr: A journal reaches the lake as JSON. tumult export with --format json turns a .toon journal file into JSON. The JSON goes through POST /api/import/journal, which tumultd writes, or through tumultd import while the daemon is stopped. A Parquet export reaches another lake through tumult import. Spans, logs and metrics from any OTLP sender reach tumultd on port 4317 or 4318. A manual record goes through draft, submit and a check by a second person, and tumultd writes it. The MCP tool tumult_manual_create_draft writes a draft into the lake itself, when no other process writes the lake. The view run_roots shows a run for each resilience.experiment span and for each run stored only as a journal. The view dr_tests joins the dr runs with the manual DR records.
    toon["A journal file, .toon"] -->|"tumult export<br/>--format json"| journal["The journal as JSON"]
    journal -->|"POST /api/import/journal"| writer["tumultd, the writer"]
    journal -->|"tumultd import,<br/>daemon stopped"| self["The command<br/>writes the lake"]
    parquet["Parquet from<br/>tumult store export"] -->|"tumult import"| self
    otlp["Spans, logs, metrics<br/>from any OTLP sender"] -->|"4317 or 4318,<br/>ingest token"| writer
    manual["A manual record"] -->|"draft, submit,<br/>verify by a second person"| writer
    draft["MCP tumult_manual_create_draft"] -->|"a draft, when no other<br/>process writes the lake"| self
    writer --> lake[("Lake")]
    self --> lake
    lake --> roots["run_roots: a run per<br/>resilience.experiment span,<br/>and per journal-only run"]
    lake --> dr["dr_tests: dr runs<br/>and manual DR records"]
```

| Way in | Who | Lake rows |
|---|---|---|
| `POST /api/import/journal` | `tumult run`, `tumult gameday run` and the run tools of the MCP server with `TUMULT_DAEMON_URL`, a script with the operator role | The run rows, written by `tumultd`. A run the lake has already is not stored again. |
| `POST /api/import/gameday` | `tumult gameday run` with `TUMULT_DAEMON_URL`, after the journals of its runs | The GameDay and its experiments in `run_registry`, a parent run and a child run for each run, written by `tumultd`. A campaign the lake has already is not stored again. |
| `tumultd import <file>` | On the daemon host, with the daemon stopped | A journal as JSON gives the run rows. It takes no `.toon` journal: turn one into JSON with `tumult export <journal> --format json`. A CSV file gives span rows. |
| `tumult import <dir>` | A person, on a lake that no other process writes | What `tumult store export` wrote: `experiments`, `activity_results`, `load_results`, `probe_samples`, the root span of each run in `spans`, and `service_version_sightings` |
| OTLP on 4317 or 4318 | Any sender with the ingest token | `spans`, `logs` and the metric tables. A `resilience.experiment` span is a run in `run_roots`, with no `experiments` row unless its journal arrives too. |
| A manual record | Krönika **Manual**, `tumult manual`, `POST /api/manual/import` | `manual_experiments`, with its audit and sign-off rows, written by `tumultd`. A backup, drill, failover or restore counts as a DR test. |
| A manual draft | MCP `tumult_manual_create_draft` | A draft in `manual_experiments`, written by the MCP server. It needs the lake to itself: beside a running `tumultd` it fails, so draft in Krönika then |

More: [data portability](data-portability.md),
[send telemetry](send-telemetry.md) and
[exercises run by hand](disaster-recovery.md#exercises-run-by-hand).

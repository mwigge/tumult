---
title: Autopilot
parent: Run experiments
grand_parent: Guides
nav_order: 6
summary: "Automatic fault injection behind a policy"
---

# Autopilot

Autopilot picks the next experiment for you and runs it only when your policy
allows. It looks for broken controls, controls that no run has tested, and
services that changed. A fixed safety gate decides each case. Every decision
is stored, with the reasons and the hash of the policy, before anything runs.

```mermaid
flowchart TD
    accTitle: How autopilot decides
    accDescr: Triggers make candidates. The safety gate checks 15 rules and answers veto, propose, downgrade or enact. Only enact runs the playbook, and only with execute.
    trigger[A broken or untested control, or a change] --> candidate[Candidate experiment]
    candidate --> gate{Safety gate: 15 rules}
    gate -->|a hard rule fails| veto[veto: recorded, never run]
    gate -->|cannot run as is| propose[propose: waits for a person]
    gate -->|a bounded rule fails| downgrade[downgrade: waits for a person]
    gate -->|every rule passes| enact[enact: with --execute, the playbook runs]
```

## Run it

```bash
tumult autopilot once --policy autopilot.toml             # decide and record only
tumult autopilot once --policy autopilot.toml --execute   # also run what the gate allows
tumult autopilot status --verdict propose                 # the queue and the history
tumult autopilot approve <decision-id> --policy autopilot.toml
tumult autopilot deny <decision-id> --reason "not this week"
tumult autopilot notify-change --service checkout --source deploy-webhook
tumult autopilot export <dir>                             # Parquet copy of the decisions
```

| Command | What it does |
|---|---|
| `once` | One pass. It gates each candidate, stores each decision and prints one line for it. It exits 0 even when the gate vetoes every candidate |
| `once --execute` | The same pass. The playbook of each `enact` decision also runs |
| `status` | The decisions, newest first, each with its latest event. The text shows the first 8 characters of each id. `--format json` shows the full ids. `--verdict` keeps one of [the verdicts](#the-verdicts); another word exits `2` with the list |
| `approve <decision-id>` | Runs the gate again on the current state. The playbook runs only if the answer is now `enact` |
| `deny <decision-id>` | Records that a person said no |
| `notify-change` | Records a deploy or a config change on a service |
| `export <dir>` | Writes `autopilot_decisions.parquet` and `autopilot_events.parquet` into the folder. It replaces files of those names |

`approve` and `deny` take the full id of a decision, or the first characters
of it, such as the 8 that `status` shows. When the characters you give start
more than one id, the command stops and lists those ids. Only a decision with
the verdict `propose` or `downgrade` takes `approve` or `deny`.

`--limit` caps the candidates from broken and untested controls: 3 by default,
10 at most. A changed service adds one candidate of its own.

Without `--execute` nothing is injected. The probe of the first guard of each
playbook still runs once against the target, to check that the gate can see
the blast. The MCP server has the same loop as `tumult_autopilot_run`,
`tumult_autopilot_status`, `tumult_autopilot_respond`,
`tumult_autopilot_export` and `tumult_autopilot_notify`.

Each command works on the lake: `--store`, else `TUMULT_LAKE_PATH`, else
`~/.tumult/lake.duckdb`. With no lake there, it stops with an error.

## The policy file

```toml
[autopilot]
enabled = true                 # false (the default) turns autopilot off
max_runs_per_day = 6           # runs started in the last 24 hours, then veto
cooldown_hours = 12            # hours from the last run started on a service
enact_tiers = ["service", "edge"]   # the only tiers that may enact
require_guard = true           # no guard, no enact
business_hours_only = false    # true: enact Monday to Friday, 09:00 to 17:00 local time
require_enrollment = false     # true: only enrolled_services may be hit
enrolled_services = []
autonomy_threshold = 0.8       # clean share a fault class needs
autonomy_min_samples = 3

[[autopilot.pretrusted]]       # trust this fault class from the start
plugin = "tumult-containers"
action = "kill-container"
tier = "data"

[[autopilot.playbook]]         # the experiment to run for a fault class
plugin = "tumult-containers"
action = "kill-container"
service = "demo-postgres"      # optional
experiment = "demo/experiments/demo-topo-recommended.toon"
```

- With `enabled = false`, `once` stops with the error `autopilot is disabled
  in policy` and stores nothing.
- An unknown key is an error, so a typo cannot make the policy looser.
- Only a run that started counts for `max_runs_per_day` and
  `cooldown_hours`. A run starts when `once --execute` or `approve` hands the
  playbook to the runner. A pass without `--execute` starts no run. The
  count comes from the events of each decision, so decisions that an older
  version stored count the same way.
- `evidence_ttl_days` and `[autopilot.evidence_ttl_days_by_framework]` are
  accepted, but autopilot does not use them yet.
- A relative `experiment` path is read from the folder you run the command in.
  Over MCP it starts at the workspace of the server, and the file must be in
  the workspace. One that is not is vetoed as unreadable.

## The verdicts

| Verdict | When | What happens |
|---|---|---|
| `veto` | The service is not enrolled, it has a broken control, the MCP server already runs an autopilot fault, the daily budget is spent, or the playbook cannot be read or cannot prove anything | Stored with the rule that fired. Never runs |
| `propose` | The validator found a blocker: no playbook, no rollback, or more than one fault | Waits for a person |
| `downgrade` | It would enact, but a bounded rule failed: tier, guard, guard telemetry, business hours, cooldown, confidence, or autonomy not earned | Waits for a person, with the exact blocker named |
| `enact` | All 15 rules pass | With `--execute`, the playbook runs with its guards armed. Its rollbacks run if it deviates |

A broken control on a service vetoes every other candidate on that service.
The candidate that checks the broken control again is the one exception.

`approve` needs the policy file the decision was made under. When the file
changed in any way, even in a comment, the approval is refused: run a new
pass and approve the new decision. Then the gate runs again on the current state. The playbook runs
only if the answer is now `enact`, so an approval clears a hold that has
passed, such as a cooldown or a guard probe that failed, but never a tier,
confidence, autonomy or validator blocker. A refusal is stored, and you may
approve again later.

A decision takes no other `approve` or `deny` once one of these events is
stored for it. The command stops and names the event.

| Event | State of the decision |
|---|---|
| `human_denied` | It was denied. `deny` is final |
| `re_gate_passed` | It was already approved, and the gate passed it again |
| `run_started` | It has run |

An approval that the gate refused (`re_gate_refused`) leaves the decision
open: you may approve or deny it again.

## Earned autonomy

A fault class is `plugin::action@tier`. A sample is an `enact` decision of
the class whose run started. A sample is clean when its run completed. A
class enacts on its own when it has at least `autonomy_min_samples` samples
and its clean share is at least `autonomy_threshold`. Without that, the gate
downgrades it.

- An `enact` decision that did not run, such as one from a pass without
  `--execute`, is no sample. It counts neither for the class nor against it.
- A run that started but did not complete is a sample that is not clean.
- A `deny`, and the run of an approved decision, do not change the samples.
- `[[autopilot.pretrusted]]` lets a class enact from the start. A class gets
  samples only from `enact` decisions, so in practice it earns autonomy while
  it is pretrusted.

## More inputs

- `notify-change` records a deploy or a config change. For 7 days each pass
  makes one candidate for that service, when a `[[autopilot.playbook]]` names
  the service and its experiment has a `regulatory` mapping. The candidate
  checks the first article of that mapping again. A service that already has
  a candidate in the pass gets no second one.
- A change that a CI job or a person records with `tumult change record` or
  `POST /api/changes` counts the same way. Its source, such as `ci`, is the
  source of the candidate, and its version, environment and reference are
  the detail. A change recorded with `--substantive false` gives no
  candidate. See [Re-test after a change](retest-after-change.md).
  Such a change is recorded through tumultd, and a pass cannot open the
  lake while tumultd runs: a lake has one writer. Record the change, stop
  tumultd, run `once`, then start tumultd again. See
  [one writer per lake](cli-reference.md#one-writer-per-lake).
- `TUMULT_CRITICALITY_FILE` names a JSON file of service to observed span
  rate, such as `{"checkout": 1200}`. Busier services rank higher.
  `scripts/demo-topology.sh 5` builds one from the span counts of SigNoz on
  the demo.
- `tumult topology discover-k8s` proposes a topology from a cluster, to review
  and import.

## Where decisions go

Decisions and their events are in two insert-only lake tables,
`autopilot_decisions` and `autopilot_events`. The events of a decision are:

| Event | When |
|---|---|
| `human_approved`, `human_denied` | A person used `approve` or `deny` |
| `re_gate_passed`, `re_gate_refused` | The gate ran again for an approval |
| `run_started` | The playbook went to the runner |
| `run_completed`, `run_failed` | The run ended. Only a run that ended `completed` is clean |

The journal of each run is `autopilot-journals/<decision id>.journal.toon`
in the folder of the lake. The run is stored in the lake like any other run.

Each decision is also a `recommendation` node in [ChaosGraph](chaosgraph.md),
and a decision that ran links to its run with an `enacted` edge, so
`tumult chaosgraph neighbors --node rec:<decision id>` answers "why did this
run happen?". `make demo-topology-4` shows the whole story on the demo stack.

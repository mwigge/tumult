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
`tumult_autopilot_export` and `tumult_autopilot_notify`. The pass and an
approval work over stdio only: over HTTP an agent
[asks for a run](mcp-guide.md#ask-for-a-run).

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
| `veto` | One of rules 1 to 7 fails | Stored with the rule that fired. Never runs |
| `propose` | Rule 8 fails | Waits for a person |
| `downgrade` | One of rules 9 to 15 fails | Waits for a person, with the exact blocker named |
| `enact` | All 15 rules pass | With `--execute`, the playbook runs with its guards armed. Its rollbacks run if it deviates |

### The 15 rules

The gate checks each rule, in this order. Each decision stores the answers
in `gate_rules`.

| # | Rule | Passes when | If not |
|---|---|---|---|
| 1 | `policy.enabled` | `enabled = true` | `veto` |
| 2 | `target.enrolled` | The service is in `enrolled_services`, or `require_enrollment` is off | `veto` |
| 3 | `ambient.no_open_deviation` | The service has no broken control. A candidate that checks the broken control again passes | `veto` |
| 4 | `ambient.no_concurrent_experiment` | The MCP server runs no other autopilot fault | `veto` |
| 5 | `budget.daily_runs_remaining` | Fewer than `max_runs_per_day` runs started in the last 24 hours | `veto` |
| 6 | `slo.no_freeze_hold` | Always, today: a playbook that names an SLO is refused before its first step | `veto` |
| 7 | `validator.not_hollow` | The playbook can be read, has a steady-state probe and injects a fault | `veto` |
| 8 | `validator.enactable` | There is a playbook, with a rollback and one fault only | `propose` |
| 9 | `tier.enact_allowed` | The tier of the service is in `enact_tiers` | `downgrade` |
| 10 | `guard.present` | The playbook has a guard, or `require_guard` is off | `downgrade` |
| 11 | `guard.telemetry_verified` | The probe of the first guard ran once and met its tolerance | `downgrade` |
| 12 | `schedule.business_hours` | It is Monday to Friday, 09:00 to 17:00, or `business_hours_only` is off | `downgrade` |
| 13 | `cooldown.clear` | No run started on the service in the last `cooldown_hours` | `downgrade` |
| 14 | `confidence.high` | The control is broken, or the score is 1.0 or more | `downgrade` |
| 15 | `autonomy.earned` | The fault class [earned it](#earned-autonomy), or is pretrusted | `downgrade` |

### Four passes over one service

The service `jobs` has the tier `service`, a recorded change and a playbook.
Its policy sets `enact_tiers = ["service"]` and keeps the other defaults.

| Pass | Command | Answer | Why |
|---|---|---|---|
| 1 | `once` | `downgrade` | `autonomy not earned for class tumult-rehearsal::freeze-worker@service` |
| 2 | `once`, after the class is in `[[autopilot.pretrusted]]` | `enact` | All 15 rules pass. Nothing runs without `--execute` |
| 3 | `once --execute` | `enact` | `ran jobs.toon -> completed` |
| 4 | `once --execute` again | `downgrade` | `cooldown active: 0.0h since the last autopilot run on svc:jobs, policy requires 12h` |

### Approve or deny a decision

`approve` runs the gate again on the current state.

| The hold | Can an approval clear it? |
|---|---|
| The cooldown, business hours or a guard probe that failed | Yes, once it has passed |
| The tier, confidence, autonomy or a blocker of the validator | No |
| The policy file changed in any way, even in a comment | No. Run a new pass and approve the new decision |

A decision takes no other `approve` or `deny` once one of the first three
events is stored for it. The command stops and names the event.

| Event | State of the decision |
|---|---|
| `human_denied` | It was denied. `deny` is final |
| `re_gate_passed` | It was already approved, and the gate passed it again |
| `run_started` | It has run |
| `re_gate_refused` | Still open: the gate refused the approval. You may approve or deny it again |

## Earned autonomy

A fault class is `plugin::action@tier`. A sample is an `enact` decision of
the class whose run started. It is clean when that run completed.

A class enacts on its own when it has enough samples and enough of them are
clean. With `autonomy_min_samples = 3` and `autonomy_threshold = 0.8`:

| Samples | Clean | Share | The class may enact |
|---|---|---|---|
| 2 | 2 | 1.00 | No: too few samples |
| 3 | 3 | 1.00 | Yes |
| 4 | 3 | 0.75 | No: too few are clean |
| 5 | 4 | 0.80 | Yes |

| What happened | Does it count? |
|---|---|
| An `enact` decision that did not run, such as one without `--execute` | No, neither for the class nor against it |
| A run that started but did not complete | Yes, as a sample that is not clean |
| A `deny`, or the run of an approved decision | No |

`[[autopilot.pretrusted]]` lets a class enact from the start. A class gets
samples only from `enact` decisions, so in practice it earns autonomy while
it is pretrusted.

## More inputs

| Input | What a pass does with it |
|---|---|
| `tumult autopilot notify-change` | For 7 days, makes one candidate for that service. It checks the first article of the `regulatory` mapping of the playbook again |
| `tumult change record`, or `POST /api/changes` | The same. The source, such as `ci`, is the source of the candidate; the version, environment and reference are its detail. A change with `--substantive false` gives no candidate |
| `TUMULT_CRITICALITY_FILE` | Ranks busier services higher. It names a JSON file of service to observed span rate, such as `{"checkout": 1200}`. `scripts/demo-topology.sh 5` builds one on the demo |
| `tumult topology discover-k8s` | Proposes a topology from a cluster, to review and import |

A change gives a candidate only when a `[[autopilot.playbook]]` names the
service and its experiment has a `regulatory` mapping. A service that has a
candidate in the pass gets no second one.

`tumult change record` goes through tumultd, and a pass cannot open the lake
while tumultd runs: a lake has one writer. Record the change, stop tumultd,
run `once`, then start tumultd again. See
[one writer per lake](cli-reference.md#one-writer-per-lake) and
[Re-test after a change](retest-after-change.md).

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

---
title: Experiments and runs
parent: Krönika pages
grand_parent: Reference
nav_order: 4
summary: "The Experiments, Runs, Author, GameDays, Approvals and Schedules pages: what each answers and where its data comes from"
---

# Experiments and runs

These pages show the runs in the lake, and start, approve, stop and plan
the runs of the daemon.

![The data model of the run pages: the registry, the run queue, approvals and schedules, the runs and their evidence, and the API of each page](../images/3.0/diagrams/model-kronika-runs.svg)

Two kinds of run meet here:

| Kind | Where it starts | Lake tables | Page |
|---|---|---|---|
| A run in the lake | `tumult run`, MCP, the daemon, an import, or a manual record | [`experiments`, `activity_results`, `nfr_verdicts`](../operate/lake-tables.md#a-run-and-its-evidence), [`spans`](../operate/lake-tables.md#telemetry), [`manual_experiments`](../operate/lake-tables.md#manual-records) | Experiments |
| A run of the daemon | **New run**, a schedule, a GameDay | [`run_registry`, `runs`, `run_audit`, `approval_requests`](../operate/lake-tables.md#runs-the-daemon-starts) | Runs |

Once a daemon run has run, it is in the lake too, by its `experiment_id`.

## Pages

### Experiments

Route `/experiments`. Which runs are in the lake?

![Experiments](../images/3.0/screenshots/experiments.png)

| Part | What it shows | Data from |
|---|---|---|
| Table | The newest 500 runs: status, experiment, ID, start, duration, faults and target | `GET /api/experiments`; [`run_roots`, `run_completions`](../operate/lake-tables.md#the-views), [`manual_experiments`](../operate/lake-tables.md#manual-records) |
| Filters | The values to filter on | `GET /api/dimensions`; [`run_roots`](../operate/lake-tables.md#the-views), [`spans`](../operate/lake-tables.md#telemetry) |
| The runs of an SLO | `/experiments?slo=<id>` keeps the runs whose objectives named the SLO. A chip names it; a click shows every run again | `GET /api/experiments`; [`run_slo_impacts`](../operate/lake-tables.md#slos) |

- A run of the CLI, MCP or the daemon, and a manual record, are on the
  list. A draft is not. A submitted record is, as waiting for review.
- A manual record opens on the Manual page:
  `/manual?tab=records&record=<id>`.

- **API:** `GET /api/experiments`, `GET /api/dimensions`.

### Experiment detail

Route `/experiments/{id}`. What happened in one run?

![Experiment detail: steady state, objectives and steps](../images/3.0/screenshots/run-detail.png)

| Part | What it shows | Data from |
|---|---|---|
| What this test looked at | Whether its checks looked from outside, listened to what the service says, or saw inside it; what the lake recorded besides; and what the run acted on. See [What the test looked at](../guides/read-the-evidence.md#what-the-test-looked-at) | `GET /api/experiments/{id}`; `experiments`, [`spans`, `logs`, `metric_sums`, `metric_gauges`, `metric_histograms`](../operate/lake-tables.md#telemetry) |
| Steady state, objectives, steps | The hypothesis before and after, each objective, each step | `GET /api/experiments/{id}`; [`experiments`, `activity_results`, `nfr_verdicts`](../operate/lake-tables.md#a-run-and-its-evidence) |
| Recovery | The RTO and RPO the run declares, against what it measured | `GET /api/experiments/{id}`; `experiments` |
| Detection | The [alerts](../guides/receive-alerts.md#alerts-during-a-test) on the service of the run after its fault, and the time to detect. Not shown when no tool sends alerts | `GET /api/alerts`; [`alert_events`](../operate/lake-tables.md#telemetry) |
| SLO budget | What the run cost each SLO its objectives name, and the band at its start | `GET /api/experiments/{id}`; [`run_slo_impacts`](../operate/lake-tables.md#slos) |
| Load and probes | Load charts, probe samples with the fault window marked | `GET /api/experiments/{id}`; [`load_results`, `probe_samples`](../operate/lake-tables.md#a-run-and-its-evidence) |
| Trace, logs, metrics | The waterfall, the logs and the metric points of the run | `GET /api/experiments/{id}`; [`spans`, `logs`, `metric_sums`, `metric_gauges`](../operate/lake-tables.md#telemetry) |
| Windows | The windows of other runs on the charts | `GET /api/experiments/windows`; [`experiment_runs`](../operate/lake-tables.md#the-views) |

| The run | The page shows |
|---|---|
| Did not recover | `at least N s, not recovered` |
| Measured no RTO | The reason, such as `no outage observed` |
| Is a journal only | That it sent no trace, and no spans |
| Kept no band at start | The SLO panel without it |
| Is not in the lake | The reason, and the link back to the list |

- **API:** `GET /api/experiments/{id}`, `GET /api/experiments/windows`,
  `GET /api/alerts`.

### Runs

Route `/runs`. Which runs did the daemon queue, and what state are they in?

![Runs](../images/3.0/screenshots/runs.png)

| Part | What it shows | Data from |
|---|---|---|
| Table | The daemon runs, with a state filter kept in the URL: `/runs?state=failed` | `GET /api/runs`; [`runs`, `run_registry`](../operate/lake-tables.md#runs-the-daemon-starts) |
| **Halt all** | A two-step stop of every active run (Operator) | `POST /api/runs/stop-all`; writes `runs`, `run_audit` |

- **API:** `GET /api/runs`, `POST /api/runs/stop-all`.

### New run

Route `/runs/new`. How do I start a run of a registered experiment?

![New run with a dry run](../images/3.0/screenshots/runs-new.png)

| Step | What it shows | Data from |
|---|---|---|
| Pick a definition | The experiments the run queue can run. A GameDay is not here: it starts on its own page. A [draft](#draft) says so and links its page | `GET /api/registry`, `GET /api/registry/{id}`; [`run_registry`](../operate/lake-tables.md#runs-the-daemon-starts) |
| Fill in parameters | The parameters of the definition | `GET /api/registry/{id}` |
| Dry run | The resolved plan, each rule that refuses it in plain words with what to do, and when no one could approve the run, why (Operator). **Start** stays off while a rule stops the run. [What a dry run tells you](../architecture/runs-and-approvals.md#what-a-dry-run-tells-you) | `POST /api/runs/dry-run`, `GET /api/starmap/dependants` |
| Allow this test | What a run waits for now, and what it waits for once an admin [allows the test](../guides/execution-bindings.md) there. The button is for an admin, and others read whom to ask (Admin) | `POST /api/bindings` |
| Start | Queues the run, or asks for an approval (Operator) | `POST /api/runs`; writes `runs`, `run_audit`, `approval_requests` |

See [when no approval can release a run](../architecture/runs-and-approvals.md#when-no-approval-can-release-a-run).

- **API:** `GET /api/registry`, `GET /api/registry/{id}`,
  `POST /api/runs/dry-run`, `GET /api/starmap/dependants`,
  `POST /api/bindings`, `POST /api/runs`.

### Draft

Route `/drafts/{id}`, and `?version=` for one version; without it, the one asked
for last. With the id of a candidate it shows a suggested test that has no draft
yet. What does this test do, why, and how do I start it?

![The page of a suggested test: when it passes, the button Start this test, why, and what it does step by step](../images/3.1.4/screenshots/suggested-test.png)

| Part | What it shows | Data from |
|---|---|---|
| The top | What the test does and when it passes. **Start this test** asks for the run once the dry run says that it may start (Operator). Of a suggested test it makes the draft first. Else the page says why it cannot start. It names each variable or file that the test [reads a secret from](../concepts/suggested-experiments.md#a-database-with-a-password), and the command when the tool policy does not list it | `GET /api/drafts/{id}` or `GET /api/candidates/{id}`; `POST /api/drafts`, `POST /api/runs`; [`experiment_drafts`](lake/daemon.md#experiment_drafts) |
| What came of it | One sentence, each run of each version, and the open risks that rest on them. Only once a run was asked for | `GET /api/drafts/{id}`; `runs` |
| Why this test | The reasons, in words | The same |
| What it does, step by step | What a run does, from the first check to the undo | The same |
| Planned blast radius | What the plan hits. A viewer reads the words of the draft | `POST /api/runs/dry-run` (Operator) |
| For a reviewer | Closed at first. A click, or Enter, opens it. "Drafted by an agent for olga", and the name the agent gave itself, which nothing checks. What a run that passes shows, and the rules that suggest the test. What it sets: each argument, its value and where it came from. The whole file, and a link that opens New run with the draft picked | `GET /api/drafts/{id}` |
| Versions | The hash of each version. An approval of one is none of the next | The same |

Only those who see the environment of a draft open its page. The page approves
nothing: a run that it asks for waits for its approval, as one of New run does.

- **API:** `GET /api/drafts/{id}`, `GET /api/candidates/{id}`, `POST /api/drafts`,
  `POST /api/runs/dry-run`, `POST /api/runs`, `GET /api/starmap/dependants`.

### Run detail

Route `/runs/{id}`. How is one daemon run going, and who approved it?

![A stopped run: aborted in grey, rollback completed](../images/3.0/screenshots/run-stopped.png)

![The panel Impact: the database was back in time, and what each check read before the fault, at its highest and at the end](../images/3.1.4/screenshots/story-impact.png)

| Part | What it shows | Data from |
|---|---|---|
| Header | The run and its state, with the stop button (Operator) | `GET /api/runs/{id}`, `POST /api/runs/{id}/stop`; [`runs`](../operate/lake-tables.md#runs-the-daemon-starts) |
| Why | For a run that did not pass: the steps that failed, at most three, each with its reason, and what to do next | `GET /api/experiments/{id}`; [`activity_results`](../operate/lake-tables.md#a-run-and-its-evidence) |
| What this test looked at | As on the [experiment](#experiment-detail), once the run ended | `GET /api/experiments/{id}` |
| Blast radius | The planned [blast radius](../architecture/runs-and-approvals.md#the-blast-radius-of-a-plan): the targets, and what may feel it, with a link to the Star Map. A plan, not a measure (Operator) | `POST /api/runs/dry-run`, `GET /api/starmap/dependants` |
| Live trace | The trace of the run as it runs | `GET /api/experiments/{id}`, `GET /api/experiments/windows` |
| Impact | After how long the target was back, of how long its guard gave it. Then what each check read before the fault, the highest since and the last. The chart has the usual range where there are readings enough; see [Forecasting](../guides/forecasting.md#read-the-impact) | `GET /api/runs/{id}/impact`; [`probe_samples`](../operate/lake-tables.md#a-run-and-its-evidence), the forecast sidecar |
| Detection | As on the [experiment](#experiment-detail) | `GET /api/alerts`; [`alert_events`](../operate/lake-tables.md#telemetry) |
| Approval chain | Approve and reject (Approver), break-glass (Admin) | `POST /api/runs/{id}/approve`, `POST /api/runs/{id}/reject`, `POST /api/runs/{id}/break-glass`; [`approval_requests`, `approval_decisions`](../operate/lake-tables.md#runs-the-daemon-starts) |
| Audit timeline | Each event of the run, with its actor | `GET /api/runs/{id}`; [`run_audit`](../operate/lake-tables.md#runs-the-daemon-starts) |

- **API:** `GET /api/runs/{id}`, `GET /api/runs/{id}/impact`,
  `GET /api/experiments/{id}`, `GET /api/experiments/windows`,
  `POST /api/runs/dry-run`, `GET /api/starmap/dependants`,
  `GET /api/alerts`, `POST /api/runs/{id}/stop`,
  `POST /api/runs/{id}/approve`, `POST /api/runs/{id}/reject`,
  `POST /api/runs/{id}/break-glass`.

### Author

Routes `/author` and `/author/new`. Which faults can I use, how do I
write an experiment from one, and how do I bring in a file of my own?

![Author: the fault catalog](../images/3.0/screenshots/author.png)

| Part | What it shows | Data from |
|---|---|---|
| Fault catalog | The actions of the mounted plugins, each with the arguments its script reads; a star marks the ones the script stops without. Native plugins are not here | `GET /api/authoring/catalog`; the plugin manifests |
| Wizard | Opens from an action of the catalog and writes a TOON experiment | `POST /api/authoring/scaffold` |
| Your own file | **Open or paste your experiment file** opens `/author/new` with no action. It takes a file or its text, and ends on **Dry run it now** | Your file |
| Check | Checks the experiment and saves it, or lists what stops it (Operator) | `POST /api/runs/validate` |

`POST /api/runs/validate` answers `{"valid": false, "error": ...}` for a
definition that does not hold up. The error starts with the stage that
failed:

| Stage | Is the fault named? |
|---|---|
| `parse`, `validate`, `template` | Yes, as `tumult validate` names it, such as `validate: the experiment has no steps`, or a placeholder with no value |
| `config`, `secrets` | No: the error says the definition could not be resolved |

The API looks for a fault on a copy where every secret and every value read
from the environment is `[REDACTED]`, so the error can only hold what you
sent. A fault that only shows once the real values are in place is not
named either.

- **API:** `GET /api/authoring/catalog`, `POST /api/authoring/scaffold`,
  `POST /api/runs/validate`.

### GameDays

Route `/gamedays`. Which GameDays are there, and which team leads?

![The GameDays list with the latest and best score of each GameDay, one stopped after 2 of 3 steps, and the team leaderboard](../images/3.0/screenshots/gamedays-board.png)

| Part | What it shows | Data from |
|---|---|---|
| List | Each GameDay: its latest and best score, the change since the campaign before, its achievements, its next day, and **Source** (`CLI` or `daemon`) | `GET /api/gamedays`, `GET /api/gamedays/board`; [`run_registry`, `runs`](../operate/lake-tables.md#runs-the-daemon-starts), [`experiments`, `activity_results`](../operate/lake-tables.md#a-run-and-its-evidence) |
| Team leaderboard | Points per team, from the steps of finished campaigns | `GET /api/gamedays/board`; `org.yaml` |
| Plan a GameDay | Five steps, then the GameDay as TOON; **Paste TOON instead** takes one as text (Operator) | `GET /api/registry`, `GET /api/registry/{id}`, `POST /api/gamedays/validate`; writes `run_registry` |

![Plan a GameDay filled in: the day and its goal, three experiments in order, the targets, the medals and the frame of the day](../images/3.0/screenshots/gameday-plan.png)

The five steps of **Plan a GameDay**:

| Step | What you fill in |
|---|---|
| 1 | The day and its goal |
| 2 | The registered experiments to play, in order, with the requirements each covers |
| 3 | The targets: pass threshold, recovery target, whether every step must show a recovery |
| 4 | The medals and achievements to win |
| 5 | The frame of the day, kept as its `plan`: start, length, place, the medal to aim for, the teams, the roles and the agenda |

A **Run sheet for the day** below says what to do before, on and after the
day.

How a team scores on the leaderboard, for each step of a finished campaign
of an experiment the team owns in the org file:

| The step | Points |
|---|---|
| Has a verdict | 1 |
| Passed | 2 more |
| Its target is back in time | 1 more |

- **API:** `GET /api/gamedays`, `GET /api/gamedays/board`,
  `POST /api/gamedays/validate`, `GET /api/registry`,
  `GET /api/registry/{id}` (the planner's step picker).

### GameDay

Route `/gamedays/{id}`. How did one GameDay score, and when is its next day?

![The page of one GameDay: its scoreboard, the steps and their teams, and the achievements](../images/3.0/screenshots/gameday-detail.png)

| Part | What it shows | Data from |
|---|---|---|
| The day | When, how far off, where, the aim, the teams, the roles and the agenda in clock time. The page opens here when the GameDay has a plan | `GET /api/gamedays/{id}`; [`run_registry`](../operate/lake-tables.md#runs-the-daemon-starts) |
| Scoreboard | The score of the latest finished campaign against 0.90, its medal, how far the next medal is, the change, whether it is the best yet, the four parts of the score and the team of each step | `GET /api/gamedays/{id}/scoreboard`; [`runs`](../operate/lake-tables.md#runs-the-daemon-starts), [`experiments`, `activity_results`](../operate/lake-tables.md#a-run-and-its-evidence) |
| Achievements | Earned and still to earn | `GET /api/gamedays/{id}/scoreboard` |
| Campaign history | Score, medal, change, achievements and source of each campaign | `GET /api/gamedays/{id}/scoreboard` |
| Campaigns and child runs | Each campaign with its runs and its **Environment** | `GET /api/runs` (with `gameday_id`), `GET /api/runs/{id}` |
| Start a campaign | (Operator) | `POST /api/gamedays/{id}/runs`; writes `runs`, `run_audit` |

![The day of a GameDay: when, where, the medal to aim for, the teams, the roles and the agenda in clock time](../images/3.0/screenshots/gameday-day.png)

| Medal | From a score of |
|---|---|
| Gold | 0.90 |
| Silver | 0.75 |
| Bronze | 0.50 |

The score is the one of `tumult gameday run`, computed by the daemon from
the runs of the campaign. The rules are in
[the GameDay score](../guides/cli-reference.md#tumult-gameday).

**Worked example.** A campaign of a plan of three steps is aborted after
two steps, both at a full score. It scores the share of its plan that ran:
2 of 3 is `0.67`, bronze. It shows `stopped after 2 of 3 steps` beside its
score, and its teams get the same share of their pass points. The campaign
line counts the steps that passed against every step of the plan, so a step
that waits for its turn counts too.

![The scoreboard of a GameDay: the latest score 0.92 and gold, the steps and their teams, the achievements and the campaign history with a campaign of the CLI that stopped](../images/3.0/screenshots/gameday-scoreboard.png)

A campaign of `tumult gameday run` shows here too. The CLI sends it to the
daemon through the import route of the [HTTP API](http-api.md); the page
only reads it. It is in the environment that every experiment of its
GameDay names, such as `lab` for the resilience lab. Else it names none,
and only a user with no environment scope sees it. Its score holds the
load impact its shared load measured.

- **API:** `GET /api/gamedays/{id}`, `GET /api/gamedays/{id}/scoreboard`,
  `POST /api/gamedays/{id}/runs`, `POST /api/runs/dry-run`,
  `GET /api/starmap/dependants`, `POST /api/bindings`,
  `GET /api/runs` (with `gameday_id`),
  `GET /api/runs/{id}`.

### Approvals

Route `/approvals`. Which runs wait for an approval?

![Approvals](../images/3.0/screenshots/approvals.png)

| Part | What it shows | Data from |
|---|---|---|
| Pending requests | Each request, pinned to the hash of its plan and its tools, with each tool and its digest in short form. An open row starts with what the test does. **Approver** says who gives it: one approver, or one admin for tier T3 | `GET /api/approvals`; [`approval_requests`, `approval_decisions`, `runs`](../operate/lake-tables.md#runs-the-daemon-starts) |
| Approve, Reject | One approval starts the run (Approver). The person who asked for it may give it [outside production](../architecture/runs-and-approvals.md#who-may-approve-a-run). In production the page says why they cannot, with no button. The line at the top says where the daemon runs | `POST /api/runs/{id}/approve`, `POST /api/runs/{id}/reject` |
| A request that changed | That it changed, and a link to what changed. When it changed while the page was open, **Approve** waits for **I read the change** | `GET /api/approvals` |
| No approval can release it | Why and what to do, with no **Approve** button. **Reject** stays. The run page says the same | `GET /api/approvals` |
| Allowed tests | The [tests an admin allowed](../guides/execution-bindings.md), each with its environment, its target, who and when. **Remove** (Admin) | `GET /api/bindings`, `POST /api/bindings/{id}/delete` |

Approve and reject take an optional `note`. Approve also sends what the page
showed, the pin and the binding of the request:

```json
{"note": "Checked with the payments team.", "pin": "5b1c...", "binding": 1}
```

- Any other field, such as `reason`, is refused with 422 and nothing is
  recorded.
- A rejection writes one `rejected` event to the audit trail of the run. It
  names the approver and holds the note.

- **API:** `GET /api/approvals`, `GET /api/runs/{id}`, `POST /api/runs/dry-run`,
  `POST /api/runs/{id}/approve`,
  `POST /api/runs/{id}/reject`, `GET /api/bindings`,
  `POST /api/bindings/{id}/delete`.

### Schedules

Route `/schedules`. Which runs start on their own, and how often? The
sidebar shows it to an operator and up.

![Schedules](../images/3.0/screenshots/schedules.png)

| Part | What it shows | Data from |
|---|---|---|
| Schedules | Each recurring run of a registered definition | `GET /api/schedules`; [`run_schedules`, `run_registry`](../operate/lake-tables.md#runs-the-daemon-starts) |
| New schedule | A definition and an interval. A GameDay is not in the list: it does not run on a schedule (Operator). When its runs would wait, the page says so first | `GET /api/registry`, `GET /api/registry/{id}`, `POST /api/runs/dry-run`, `POST /api/bindings`, `POST /api/schedules` |
| Enable, delete | (Operator) | `POST /api/schedules/{id}/enable`, `POST /api/schedules/{id}/delete` |

- **API:** `GET /api/schedules`, `GET /api/registry`, `GET /api/registry/{id}`,
  `POST /api/schedules`,
  `POST /api/runs/dry-run`, `POST /api/bindings`,
  `POST /api/schedules/{id}/enable`, `POST /api/schedules/{id}/delete`.

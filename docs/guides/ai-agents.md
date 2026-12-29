---
title: Work with AI agents
parent: Guides
nav_order: 4
has_children: true
summary: "Drive Tumult from an agent over MCP, and test AI agents with faults"
---

# Work with AI agents

AI agents meet Tumult in two ways. An agent can drive Tumult over MCP, and
Tumult can inject faults into an agent to see how it copes.

```mermaid
flowchart LR
    accTitle: Two ways AI agents meet Tumult
    accDescr: An agent asks Tumult for facts and drives it through the MCP server. Tumult tests an agent by injecting faults between the agent and its model.
    a1[Your AI agent] -->|MCP tools| t1[Tumult answers from its facts,<br/>and takes a request for a run]
    t2[Tumult] -->|faults, through a proxy| a2[The AI agent under test]
```

| | An agent drives Tumult | Tumult tests an agent |
|---|---|---|
| The agent is | The user of Tumult | The target of the test |
| Start with | `tumult-mcp`, or `tumult mcp serve` | `tumult agentic smoke`, on your machine with no model |
| What breaks | Your service, through an experiment | The answers of the model and its tools |
| What you get | A run in the lake, like any other | A score, and a verdict for each contract, such as `valid_json` |
| What limits it | The role of its token and the tool policy | The proxy listens on `127.0.0.1` by default |
| Read | [MCP guide](mcp-guide.md), [Agentic recommendations](agentic-recommendations.md) | [Agentic quickstart](agentic-quickstart.md), [live clients](agentic-live-clients.md), [observability](agentic-observability.md) |

## What an agent may start

Over HTTP an agent asks for a run as its user, and the daemon judges it.

- **A run that only measures** starts at once, with no approval, when an admin
  has [allowed](execution-bindings.md) its test in that environment and on that
  target, and the operator says that the server is
  [not production](execution-bindings.md#on-a-server-that-nobody-named):
  tier T0. [Nothing in such a plan can act](../architecture/runs-and-approvals.md#risk-tiers).
- **Every other run** waits until a person approves it in Krönika, also for a
  test that an admin allowed. In
  production that is another person than the user of the agent. Elsewhere it
  may be the same one: see
  [who may approve a run](../architecture/runs-and-approvals.md#who-may-approve-a-run).

| Step | Who | Tool |
|---|---|---|
| Look at the run | The agent | `tumult_dry_run` |
| Ask for it | The agent, as its user | `tumult_submit_run` |
| Approve it, unless it is T0 | A person, in production another one | The page of the run in Krönika |
| Follow it | The agent | `tumult_run_status` |

[Ask for a run](mcp-guide.md#ask-for-a-run) has the picture and an example.
Over stdio the server is you, on your own machine: there it runs an
experiment as `tumult run` does.

## From a question to a lesson

An agent proposes and a person decides. Olga is an operator and asks her
agent: "What should we test on the cache in staging?"

```mermaid
sequenceDiagram
    accTitle: From a question to a lesson
    accDescr: Olga asks her agent what to test. The agent calls tumult_suggest_experiments and shows her the candidates. She picks one, and the agent calls tumult_draft_experiment. The daemon keeps a draft that nothing runs. The agent makes a dry run of the draft and shows it to Olga. When she says yes, it asks for the run. An admin who did not ask reads the page of the draft and approves the run in Krönika. The daemon runs it, and the agent reads the findings and tells Olga the lesson.
    actor olga as Olga
    participant agent as Her agent
    participant daemon as tumultd
    actor admin as An admin
    olga->>agent: What should we test on the cache?
    agent->>daemon: tumult_suggest_experiments
    daemon-->>agent: candidates, each with its why
    olga->>agent: The second one, for 20 s
    agent->>daemon: tumult_draft_experiment
    daemon-->>agent: a draft: text, hash, tier T3, what comes next
    agent->>daemon: tumult_dry_run, and tumult_submit_run after a yes
    admin->>daemon: reads the draft, approves the run in Krönika
    daemon->>daemon: runs it
    agent->>daemon: tumult_run_status, tumult_run_findings
    agent-->>olga: what held, and the next test
```

| Step | Who decides | What Tumult keeps |
|---|---|---|
| Suggest | No one: fixed rules read your runs, SLOs and definitions | Nothing |
| Draft | Olga picks a candidate, and how long the fault lasts | The text, its hash, and why |
| Ask for the run | Olga says yes to the dry run | The request, with Olga as the requester |
| Approve | An admin, in production one who did not ask | The approval of that exact text |
| Learn | The team | The run and its evidence |

The answers below are real, and shortened.

**1. The candidate.** `tumult_suggest_experiments` with
`{"environment": "staging"}`:

```json
{ "id": "cand-4f35203171c0a993",
  "summary": { "does": "Freeze cache for 5 seconds",
               "passes": "It must answer again within 15 seconds." },
  "function": "tumult-db-redis::simulate-hang", "fits": ["redis"],
  "why": [{ "rule": "never-tested",
            "says": "No test of this kind ran on cache yet." }],
  "may_set": [{ "name": "duration", "min": 4, "max": 20,
                "means": "how long the server hangs, in seconds" }] }
```

**2. The draft.** `tumult_draft_experiment` with
`{"candidate": "cand-4f35203171c0a993", "values": {"duration": "20"}}`:

```json
{ "draft": "draft-a2114e9b9243041e", "version": 1, "content_hash": "b6024299...",
  "drafted_by": "olga", "client": "claude-code", "tier": "T3", "bound": false,
  "next": ["A person reads the draft and its reasons.",
           "Dry-run it and ask for the run, both by the id of the draft: it runs in staging only. It waits until an admin approves it: the dry run says whether that may be you."] }
```

The draft is named "Freeze cache for 20 seconds". The cache must be back within
30 s: 20 s of hang, 5 s to come back and 5 s of margin. Its page in Krönika has the
same title, shows the reasons, and says "Drafted by an agent for olga" under
**For a reviewer**. A user who does not see staging does not see the draft.

**3. The run.** `tumult_dry_run` with `{"draft": "draft-a2114e9b9243041e"}` says
`allowed: true` and gives the `execution_hash`. Olga says yes, and
`tumult_submit_run` answers `pending_approval`. An admin approves it.
`tumult_run_status` then says:

```json
{ "state": "passed", "requested_by": "olga", "approved_by": "admin",
  "experiment_id": "b2a6dc68-77e6-4f78-aee3-a04f1572cf60" }
```

**4. The lesson.** `tumult_run_findings` with that id:

```json
{ "hypothesis": { "before_met": true, "after_met": true },
  "recovery": { "impact_observed": true }, "steps_not_succeeded": [] }
```

The looks saw the cache hang, and it was healthy again within the 30 s of the
draft. The next test needs a probe on the service that reads the cache.

A server that refuses the command gives another answer. Redis 7 refuses
`DEBUG` until its configuration allows it, and nothing hangs. The run then ends
`failed`, `steps_not_succeeded` holds the words of Redis, and the backlog says
that the run shows nothing. A fault that no look saw never reads as "it held".

**5. Later: "did we test this?"** `tumult_backlog` with `{"target": "cache"}`
gives the draft, its runs, the risks they left open and the re-test, in one
answer:

```json
{ "draft": "draft-a2114e9b9243041e", "came_of_it": {
    "says": "Tested: it held in the run 20dadb1b-60de-8dbe-ba7e-e8ece1c10a9a.",
    "risks": [], "retest": null } }
```

The prompts `design-experiment` and `run-and-follow` walk an agent through
this. What an agent can not do: set a path, an address or a program, change
the text, bind, approve, or stop a run.

## Ask your agent

Connect the [MCP server](mcp-guide.md#start-the-server), then ask in your own
words. The agent answers from the lake and links each fact.

| You ask | What the agent calls | What you get |
|---|---|---|
| "What broke, what is due, and what should we test next?" | `tumult_risks`, `tumult_due` | Three short lists. See the [worked example](mcp-guide.md#a-worked-example) |
| "What did last night's run find?" | `tumult_run_findings` | The objectives it broke and what it cost each SLO |
| "Did the fix help?" | `tumult_compare_runs` | Each value that changed |
| "What proof do we have for Article 25?" | `tumult_evidence` | The runs, and what is missing |
| "Did we test this, and what came of it?" | `tumult_backlog` | The draft, its runs, the open risks and the re-test |
| "Draft our DR test", "a GameDay", "the text for Article 25" | `tumult_draft_text` | A text to finish. Nothing is kept |

The seven [prompts](mcp-guide.md#prompts) of the server start the common jobs.
No tool in this table starts, changes or approves anything. The agent sees
what you may see, in your environments only.

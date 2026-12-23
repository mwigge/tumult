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
  has [bound](execution-bindings.md) its plan to that environment and target:
  tier T0. [Nothing in such a plan can act](../architecture/runs-and-approvals.md#risk-tiers).
- **Every other run** waits until a person who did not ask approves it in
  Krönika.

| Step | Who | Tool |
|---|---|---|
| Look at the run | The agent | `tumult_dry_run` |
| Ask for it | The agent, as its user | `tumult_submit_run` |
| Approve it, unless it is T0 | Another person | The page of the run in Krönika |
| Follow it | The agent | `tumult_run_status` |

[Ask for a run](mcp-guide.md#ask-for-a-run) has the picture and an example.
Over stdio the server is you, on your own machine: there it runs an
experiment as `tumult run` does.

## Ask your agent

Connect the [MCP server](mcp-guide.md#start-the-server), then ask in your own
words. The agent answers from the lake and links each fact.

| You ask | What the agent calls | What you get |
|---|---|---|
| "What broke, what is due, and what should we test next?" | `tumult_risks`, `tumult_due` | Three short lists. See the [worked example](mcp-guide.md#a-worked-example) |
| "What did last night's run find?" | `tumult_run_findings` | The objectives it broke and what it cost each SLO |
| "Did the fix help?" | `tumult_compare_runs` | Each value that changed |
| "What proof do we have for Article 25?" | `tumult_evidence` | The runs, and what is missing |

The six [prompts](mcp-guide.md#prompts) of the server start the common jobs.
No tool in this table starts, changes or approves anything. The agent sees
what you may see, in your environments only.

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
    accDescr: An agent drives Tumult through the MCP server. Tumult tests an agent by injecting faults between the agent and its model.
    a1[Your AI agent] -->|MCP tools| t1[Tumult runs and reads experiments]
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

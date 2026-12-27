---
title: Upgrade from 3.1.2 to 3.1.3
parent: Security
nav_order: 0.4
summary: "Every change of 3.1.3 that asks something of you: what changes, who it touches and what to do"
---

# Upgrade from 3.1.2 to 3.1.3

Each row is one change. From an older version, read
[Upgrade from 3.1.1 to 3.1.2](upgrade-to-3-1-2.md) first.

## The MCP server

| What changes | Who it touches | What to do |
|---|---|---|
| Over HTTP the server does not start with a shared token, and says what sets it | A server over HTTP with `TUMULT_MCP_TOKEN`, `--token`, `TUMULT_MCP_AUTH_CONFIG`, `--auth-config`, or the file `~/.tumult/mcp-auth.toml` in its home | Take that setting away. Set `TUMULT_DAEMON_URL` to your `tumultd`. Each user makes a [token for MCP](../guides/mcp-guide.md#tokens-for-agents) and puts it in their client |
| `./start.sh tumult` needs a daemon, and `./start.sh all` leaves the MCP server out without one | Who starts the MCP server from `docker/docker-compose.tumult.yml` | Set `TUMULT_MCP_DAEMON_URL` to your `tumultd`. The fixed token `tumult-dev` is gone |

Over stdio nothing changes. When one home serves both, keep the file under
another name and give it to the stdio server alone, with
`TUMULT_MCP_AUTH_CONFIG`.

## The daemon

| What changes | Who it touches | What to do |
|---|---|---|
| Outside production a test that an admin allowed starts by itself in two more cases: its method undoes its fault and its rollbacks do too, or its steps only wait | Servers with `TUMULT_ENVIRONMENT` set, and tests on the list **Allowed tests**. A test that was allowed before and waited until now starts at once | Look through **Approvals**, **Allowed tests**, and remove what a person has to approve each time. See [When the undo is a step of the method](../guides/execution-bindings.md#when-the-undo-is-a-step-of-the-method) |

Production, a run that an agent asks for, and a test that nobody allowed stay
as they were.

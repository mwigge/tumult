---
title: Security
nav_order: 1.7
has_children: true
# The page links its pages, so no list of child pages at the end.
has_toc: false
summary: "Where to read how Tumult keeps runs, people, agents and secrets safe, and how each release is checked"
---

# Security

This section is the one place to start on security. Each page below says
what Tumult does, and what an operator does.

## What stops a run on a service

```mermaid
flowchart TD
  accTitle: The checks a run passes on the daemon
  accDescr: A person, an agent or a script asks the daemon for a run. First the token or the login gives the role. Then the risk tier says who must approve, and a binding can lower it. Then the tool policy judges every step. Then the server values say what the run may read. A run that fails one check does not start.
  ask["A person, an agent or a script<br/>asks for a run"] --> who["Who asks?<br/>The token or login gives the role"]
  who --> tier["May it run now?<br/>The risk tier, a binding, an approval"]
  tier --> steps["May each step run?<br/>The tool policy"]
  steps --> values["What may it read?<br/>The server values"]
  values --> run["The run starts"]
```

| The question | Page |
|---|---|
| Who asks, and who may approve? | [Runs, approvals and roles](../architecture/runs-and-approvals.md): run states, risk tiers and sign-in |
| What does each way to start a run check? | [How a run starts](../guides/how-a-run-starts.md) |
| Which targets may the daemon touch? | [Execution bindings](../guides/execution-bindings.md) |
| May each step run? | [What an experiment may run](what-an-experiment-may-run.md) |
| What may a run read of its host? | [Server values](server-values.md) |
| Which values may a file not set? | [What only the operator names](../plugins/index.md#what-only-the-operator-names) |

![The approver reviews the request](../images/3.0/screenshots/approvals.png)

## Upgrade

[Upgrade from 3.1.4 to 3.2.0](upgrade-to-3-2-0.md) has one row for each
change that asks something of you. From an older version, read
[3.1.1 to 3.1.2](upgrade-to-3-1-2.md) and
[3.1.3 to 3.1.4](upgrade-to-3-1-4.md) first.

## What an experiment may run

| Page | Read it to |
|---|---|
| [What an experiment may run](what-an-experiment-may-run.md) | See what decides each kind of step, on the terminal and on a service |
| [The tool policy file](tool-policy-file.md) | Look up every list of the file and the command that writes it |
| [Set up a daemon after the upgrade](daemon-after-the-upgrade.md) | List what the runs of a daemon need after 3.1.2 |
| [How to add a tool](add-a-tool.md) | Add a script plugin of your own, from nothing to a run |
| [Install the programs of a tool](install-programs.md) | Install `stress-ng` and the like, or let a test environment do it |
| [Server values](server-values.md) | See what a run on a service may read, and where a value may land |

## Agents, deployment and releases

| Page | Read it to |
|---|---|
| [MCP guide](../guides/mcp-guide.md) | See the tools, tokens and roles, the clients and origins, and the safety of the MCP server |
| [What a browser is told](what-a-browser-is-told.md) | See the headers of the pages and reports of Krönika, and how to frame it on purpose |
| [Production deployment](../guides/production-deployment.md) | Deploy the daemon and the MCP server safely |
| [Variables and secrets](../guides/variables-and-secrets.md) | Run one experiment file in many places, with no secret in it |
| [Security assessment](../security-assessment.md) | See what each release was scanned for, what CI checks on every change, and what was not checked |
| [SECURITY.md](https://github.com/mwigge/tumult/blob/main/SECURITY.md) | See the supported versions, and how to report a flaw |

## Report a flaw

Do not open a public issue for a security flaw. Use the
[private vulnerability reporting](https://github.com/mwigge/tumult/security/advisories/new)
of GitHub, as [SECURITY.md](https://github.com/mwigge/tumult/blob/main/SECURITY.md)
says.

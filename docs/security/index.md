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

![The approver reviews the request](../images/3.0/screenshots/approvals.png)

## Upgrade

- [Upgrade from 3.1.1 to 3.1.2](upgrade-to-3-1-2.md): one row for each
  change that asks something of you.

## How each release is checked

- [Security assessment](../security-assessment.md): what the source of
  Tumult does for security, what was scanned, what CI checks on every
  change, and what was not checked.
- [SECURITY.md](https://github.com/mwigge/tumult/blob/main/SECURITY.md):
  the supported versions, and how to report a flaw.

## Who may run what

- [Runs, approvals and roles](../architecture/runs-and-approvals.md): run
  states, risk tiers, who may approve a run, and how sign-in works.
- [How a run starts](../guides/how-a-run-starts.md): every way a run
  starts, and what each way checks.
- [Execution bindings](../guides/execution-bindings.md): which targets the
  daemon may touch.
- [What only the operator names](../plugins/index.md#what-only-the-operator-names):
  the parts of a step that an experiment file may not set.

## What an experiment may run

| Page | Read it to |
|---|---|
| [What an experiment may run](what-an-experiment-may-run.md) | See what decides each kind of step, on the terminal and on a service |
| [The tool policy file](tool-policy-file.md) | Look up every list of the file and the command that writes it |
| [Set up a daemon after the upgrade](daemon-after-the-upgrade.md) | List what the runs of a daemon need after 3.1.2 |
| [How to add a tool](add-a-tool.md) | Add a script plugin of your own, from nothing to a run |
| [Server values](server-values.md) | See what a run on a service may read, and where a value may land |

## Agents and MCP

- [MCP guide](../guides/mcp-guide.md): the tools, tokens and roles, the
  clients and origins, and the safety of the MCP server.

## Deploy and keep secrets

- [Production deployment](../guides/production-deployment.md): deploy the
  daemon and the MCP server safely.
- [Variables and secrets](../guides/variables-and-secrets.md): run one
  experiment file in many places, with no secret in it.

## Report a flaw

Do not open a public issue for a security flaw. Use the
[private vulnerability reporting](https://github.com/mwigge/tumult/security/advisories/new)
of GitHub, as [SECURITY.md](https://github.com/mwigge/tumult/blob/main/SECURITY.md)
says.

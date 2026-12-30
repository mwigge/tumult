---
title: Upgrade from 3.1.3 to 3.1.4
parent: Security
nav_order: 0.4
summary: "Every change of 3.1.4 that asks something of you: what changes, who it touches and what to do"
---

# Upgrade from 3.1.3 to 3.1.4

The lake moves from schema v37 to v43 when the new build opens it. Each row
below is one change that asks something of you. From 3.1.1 or older, read
[Upgrade from 3.1.1 to 3.1.2](upgrade-to-3-1-2.md) first.

## Do it

1. Do what your rows below say.
2. Wait until no run is active. Stop `tumultd` and the MCP server.
3. Back up the lake: `tumult store backup --output <dir>`. The first open also
   copies the lake to `lake.duckdb.v37-to-v43.bak` beside it, so keep as much
   disk free as the lake takes.
4. Replace the services or their images, and start them.
5. Check `GET /readyz` of the daemon: `"schema": 43`.

## Tumult on macOS

3.1.3 is the last release for macOS.

| What changes | Who it touches | What to do |
|---|---|---|
| 3.1.4 has no programs for macOS, and `install.sh` ends on a Mac before it changes anything | Who runs `tumult` or `tumultd` on a Mac, without a container | Stay on 3.1.3, use the container images, or use a Linux machine |
| `tumult tools install` does not use Homebrew | The same people | Install the program by hand |

The container images are built for Linux, on Intel and ARM. Docker runs them
on a Mac as before.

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
| A test that Tumult writes has a plain title, such as "Freeze cache for 5 seconds". Before, it was `simulate-hang on cache: back within 15 s` | Who made a draft with an older version, and allowed it or linked an incident to it by its title | Nothing for the old draft: it keeps its text, its title and its approvals. Ask for the test again, and its next version is a new text: allow it again, and link the incident to the new title. An open finding of a failed run is of the old title: start the old version again from its page to close it. See [Make a draft of a suggestion](../concepts/suggested-experiments.md#make-a-draft-of-a-suggestion) |
| Some scripts of the plugins changed, such as those of `tumult-network` | Who allowed a test that uses one. An allowed test is bound to the bytes of its tools | Its next run waits for an admin. Make a dry run in **New run** and allow it again. Try your schedules once after the upgrade |

Production, a run that an agent asks for, and a test that nobody allowed stay
as they were.

## The declared topology

The topology you have belongs to the source `file` after the upgrade.

| What changes | Who it touches | What to do |
|---|---|---|
| An import replaces what its own source declared, no longer the whole declared topology | Who imports the files of several teams or tools | Nothing, while no import names a source: each replaces the last, as before. To keep the teams apart, name each: `tumult topology import <file> --source <name>`. See [Declare your topology](../guides/chaosgraph.md#declare-your-topology) |
| `tumult topology import` ends its line with the source | Scripts that read that line | Read the new end of the line |
| `tumult topology suggest` writes what one source declares, `file` by default | Who writes the whole declared topology to a file with it | Run it once for each source, with `--source` |

## Connectors

No release before 3.1.4 reads another tool, so nothing changes until you write
a connectors file. See [Connect Tumult to your tools](../operate/connect-your-tools.md).

| What changes | Who it touches | What to do |
|---|---|---|
| `make demo` gives Krönika a key to read the SigNoz of the demo, and the demo sends its finished runs there | The demo | Nothing. `SIGNOZ=0` leaves SigNoz and the connector out |

## Images and compose files

| What changes | Who it touches | What to do |
|---|---|---|
| SigNoz moves from 0.87 to 0.157.2, and starts new: it cannot read its old data. Krönika keeps all its data | The demo, and the observe bundle | Nothing. `make demo` names the old volumes. See [how to delete them](https://github.com/mwigge/tumult/blob/main/docker/signoz/README.md#upgrade-from-tumult-313) |
| SigNoz has an account from the start: `admin@tumult.local` with the password `Tumult-local-1` | Who made an account of their own in SigNoz | Sign in with that one, or set `SIGNOZ_EMAIL` and `SIGNOZ_PASSWORD` in `.env`. Values that are there stay |
| `make demo` stops when `SIGNOZ_PASSWORD` of `.env` is one that SigNoz refuses | A password under 12 characters, or without an upper case letter, a lower case letter, a digit or a sign | Correct it, or delete the line |
| The profile `classic` and `make up-classic` are gone | Who runs Jaeger, Prometheus and Grafana from `docker/docker-compose.observability.yml` | Use `docker/docker-compose.grafana-full.yml`. See [the Grafana stack](../guides/grafana-stack.md) |
| The dashboards of `docker/signoz/dashboards` need SigNoz 0.157 or newer | Who imports them into a SigNoz of their own | Upgrade that SigNoz first |

## Go back

A 3.1.3 build refuses a lake of schema v43. Stop Tumult, copy
`lake.duckdb.v37-to-v43.bak` to a new name and point `TUMULT_LAKE_PATH` at it.
Then put the old binaries or images and the old settings back. Runs made after
the upgrade are not in that copy.

3.1.2 and 3.1.3 also refuse a bindings file that holds `vars`, and then no run
starts. 3.1.4 writes `vars` for a test that you allow with values.
Before you go back, take each `vars` out of
[the bindings file](../guides/execution-bindings.md), such as
`lake.execution-bindings.json`.

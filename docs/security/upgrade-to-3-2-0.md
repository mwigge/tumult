---
title: Upgrade from 3.1.4 to 3.2.0
parent: Security
nav_order: 0.3
summary: "Every change of 3.2.0 that asks something of you: what changes, who it touches and what to do"
---

# Upgrade from 3.1.4 to 3.2.0

The lake moves from schema v43 to v44 when the new build opens it. Each row
below is one change that asks something of you. From 3.1.3, read
[Upgrade from 3.1.3 to 3.1.4](upgrade-to-3-1-4.md) first.

```mermaid
flowchart LR
    accTitle: The upgrade in five steps
    accDescr: Read the rows below, stop Tumult, back up the lake, start the new version, and check the schema number.
    read[Read your rows] --> stop[Stop Tumult] --> copy[Back up the lake] --> start[Start 3.2.0] --> check[Check schema 44]
```

## Do it

1. Do what your rows below say.
2. Wait until no run is active. Stop `tumultd` and the MCP server.
3. Back up the lake: `tumult store backup --output <dir>`. The first open also
   copies the lake to `lake.duckdb.v43-to-v44.bak` beside it, so keep as much
   disk free as the lake takes.
4. Replace the services or their images, and start them.
5. Check `GET /readyz` of the daemon: `"schema": 44`.

## The daemon

| What changes | Who it touches | What to do |
|---|---|---|
| The bundled plugins say where their checks look from, so their files changed: containers, databases, Kafka, load test, network, process, pumba, rehearsal, stress and timewarp | Who allowed a test that uses one. An allowed test is bound to the bytes of its tools | Its next run waits for an admin. Make a dry run in **New run** and [allow it again](../guides/execution-bindings.md). Try your schedules once after the upgrade |
| **Metrics** needs the definitions of its new numbers | Servers with a metrics folder of their own | Copy `metrics/service_*.yaml` of this release into it. The folder that comes with Tumult has them |
| **Odd behaviour and limits** is on **Metrics**, no longer on **Performance** | Who has a link to it | Use the new page |
| The usual range on the page of a run is narrower | Who compares it with a run from before | Nothing. The forecast takes noise for noise now |

## Experiments

| What changes | Who it touches | What to do |
|---|---|---|
| A probe may have the line `layer:` | Who shares experiments with someone on an older Tumult, which refuses such a file | Leave the line out there. Files without it work in both |
| `tumult validate` says when no check looks from outside | Nobody has to act: the file still passes | [Add an outside check](../guides/add-an-outside-check.md) when it fits |
| A run from before 3.2.0 counts as "not recorded" under **By layer** | Everybody | Run the test again, or wait: after 30 days it is gone from the table |

## Go back

A 3.1.4 build refuses a lake of schema v44. Stop Tumult, copy
`lake.duckdb.v43-to-v44.bak` to a new name and point `TUMULT_LAKE_PATH` at it.
Then put the old programs or images back. Runs made after the upgrade are not in
that copy. Take each line `layer:` out of your experiments too.

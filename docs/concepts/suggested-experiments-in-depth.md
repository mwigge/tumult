---
title: Suggested experiments in depth
parent: Concepts
nav_order: 7.1
summary: "How a draft finds the server of its target, how big a suggested load is, and which suggestions a user sees"
---

# Suggested experiments in depth

The rules behind [How Tumult suggests an experiment](suggested-experiments.md),
for who wants to know why a suggestion looks as it does, or why there is none.

```mermaid
flowchart LR
    accTitle: The questions this page answers
    accDescr: A registered definition leads to the server of the target, when it is known whose it is. An HTTP service gets a load from its busiest minute. The environments of the user decide what the generator reads. The result is a draft, or a reason why there is none.
    D[Registered definition] --> W{Whose server is it?}
    B[Busiest minute] --> L[Size of the load]
    W -->|known| R[Draft]
    W -->|not clear| N[No draft, and why]
    L --> R
    U[Environments of the user] --> W
    U --> B
```

## How a draft reaches the target

A draft reaches the target as the registered steps do: by the same container or
host, port and database, as the same user, with the same container runtime. The
manifests of the plugins say which arguments these are: every function that
aims by the same argument takes them, a probe among them.

| The registered steps | What you get |
|---|---|
| One definition names no user, another of the same server does | The user of the other one, and the draft names its source |
| Two definitions name another user each | Each draft has the user of its own definition, and says who names another |
| A definition names none, and the others disagree | No draft of a fault that needs it, with the reason |
| One step gives the password as `${secrets.<group>.<name>}`, and its experiment declares it | The same reference and the same declaration, with the address, the port, the user and the database of that step |
| A step has the password written out, or with other text around the reference | No draft of a fault that needs it. The reason says how to [move it to a variable](suggested-experiments.md#a-database-with-a-password) |
| Another step or another definition gives the password than the one of the address | The same: a secret goes only where its own step sends it |
| They take the address or the user from the configuration or a secret | No draft of a fault that needs it: a person writes the file |

### Whose a server is

A definition can act on another system than its own. The one of an application
can pause its database, and the drill of a database can look at a client. So a
draft takes a container or a host only when it is known to be the target:

| What the registered definitions say | What you get |
|---|---|
| It has the name of the system, also with the number of a replica: `app`, `app-1` or `app_1` for `app`. The name of a host ends at its first dot: `app.lab` | A draft |
| A Docker Compose project is in front of that name, and a number behind: `shop-app-1` for `app` | A draft, when nothing else can be meant |
| Two projects have that name: `shop-app-1` and `pay-app-1` | No draft: it is not clear which one is `app` |
| Two replicas of one service: `shop-app-1` and `shop-app-2` | A draft for the first one that the experiment names |
| Another name is in front and no number behind: `payments-app` | It can be another service. No draft for `app` |
| The name has anything else behind it: `app-db-1` or `app-replica` | It is another service. No draft for `app` |
| A tool made for the technology of the system works in it, as a query does in a database | A draft, unless the experiment also names a server with the name of the system: then that one |
| Another system of the same environment has its name or works in it | No draft here. The reason names the other system |
| Two systems work in it | No draft for either: it is not clear whose it is |
| A step only acts on it or looks at it, and the name says nothing | No draft. Register an experiment whose target it is |

A container and a host are one server only when they have the same name. Two
ports of one host are two servers, and a step that names no port reaches the
default one.

What it takes to connect comes from one step: the server, the port, the
database and the user. When another step gives the same values and more, the
draft takes all of that step, also from another definition. It never puts the
values of two steps together.

## A load from the busiest minute

An HTTP service gets a load, not a fault. The generator reads the server
spans of the 30 days before its newest request and takes the busiest minute.
A minute in which a run of Tumult put a load on something does not count.

| Part of the load | Where it comes from |
|---|---|
| Address | The URL a registered definition puts a load on, else the one of the service that a step checks. No draft when it holds a user, a query, a fragment or a part that looks like a key: these can be a secret |
| Rate | The requests a second of that minute, rounded up: `max_rps`. The load tool never sends more |
| Users | The requests a second times the time one took on average, rounded up. 1 to 200 |
| Length | 120 s, or what the caller sets with `duration_s`: 60 to 600 s |
| Rise | 30 s, from one user |
| Objectives | At most 1 % errors, and a 95th percentile of at most twice that of the minute |

An example: 1200 requests in a minute are 20 a second. Each took 0.3 s, so six
users give about the same traffic, and never more than 20 requests a second.
One address gets all of it. In the minute itself the requests went to every
address of the service, so the load is no copy of it, and the blast radius says
so. The tool is `oha`, and the file passes the checks of any load profile.

## What a user with environments gets

A user who sees only some environments gets an answer that nothing else
changes:

| What the generator reads | What counts for this user |
|---|---|
| Runs, SLOs, busy minutes and loads | Those that name one of these environments |
| Definitions | The newest version for each of these environments |
| Declared dependencies | None. The declared topology names no environment, and the Star Map hides it from this user too |

Everyone who sees the environment of a draft may read it. So a draft is the one
that a user with this environment alone would get, with one exception. "Long ago"
compares the last run of the fault with the newest run in all the environments
its maker sees. The draft does not say when or where that newest run was. See
[From a question to a lesson](../guides/ai-agents.md#from-a-question-to-a-lesson).

## Who sees the suggestions

Suggestions read every registered definition in the lake. On the command
line, the person at the lake sees them all. Over MCP, `tumult_recommend`
needs the operator role, and an operator sees the suggestions for every
environment in the lake. `tumult_suggest_experiments` keeps them to the
environments of its user: a definition, a run or an SLO of another one
changes nothing in the answer. The declared topology names no environment,
so its dependencies count only for a user who sees every environment.

A run or an SLO that names another environment than the target is no reason
for a fault there.

## Text from the lake is data

A name in a definition or a run title, such as a system or a container,
is data. Where Tumult reads it, it removes escape sequences and every
hidden character: controls, format marks such as bidi and zero width,
line and paragraph separators, private and unassigned code points, and
variation selectors. It cuts each
name to 128 characters. A draft never carries a name that needed this, or
one with `${`, which a run would fill in.
The agent prompt puts the suggestions in a block marked as data. Each
value there is a quoted JSON string, one per line with its field name, so
no name can end the block.

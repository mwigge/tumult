---
title: Learn labs
parent: Get started
nav_order: 4
---

# Learn labs

A learn lab teaches resilience testing in your browser, with the real
Tumult engine. Each lab runs in Docker on your own machine, against a small
system made to be broken.

```mermaid
flowchart LR
  accTitle: The learn labs in 3.1.0 and 3.1.1
  accDescr: The lab kit holds what every lab shares. The chaos lab runs on it in 3.1.0. The DR, performance and resilience labs come in 3.1.1 and build on the kit and on the lab targets of 3.1.0.
  kit["Lab kit<br/>shared by every lab"] --> chaos["Chaos lab<br/>in 3.1.0"]
  kit --> next["DR, performance and<br/>resilience labs<br/>in 3.1.1"]
  targets["Lab targets<br/>in 3.1.0"] --> next
```

## The chaos lab

Four guided lessons with the real engine, and an optional AI tutor. You
need Docker with the Compose and buildx plugins: the lab image takes the
lab kit as a second build context.

1. From the root of a clone, run
   `cd chaos-lab && docker compose up -d --build --wait`.
2. Open <http://localhost:8089>.
3. Wait until the page says **✓ Tumult 2.22.0 ready** and **✓ Sandbox
   responding**, then start the first lesson. The lab brings its own
   Tumult release.

In 3.1.0 the chaos lab runs on the shared lab kit, and its lessons are
data in one file. It looks and works as before. More in the
[Chaos Lab README](https://github.com/mwigge/tumult/blob/main/chaos-lab/README.md).

```mermaid
flowchart LR
  accTitle: How the chaos lab works
  accDescr: Your browser talks to the lab on localhost. The lab runs the Tumult binary, which turns a fault on in the teaching API for a short time and measures it. The teaching API sits on an internal network. An optional AI tutor reads the results but cannot start a fault.
  browser["Your browser"] -->|"localhost:8089"| lab["Lab: web page, API, tumult"]
  lab -->|"turn a fault on, measure"| target["Teaching API<br/>internal network"]
  lab -.->|"optional, read only"| tutor["AI tutor"]
```

## What 3.1.0 adds for the next labs

These are parts of the coming labs. The chaos lab uses the kit; no lesson
uses the DR targets or the shop yet.

- **The lab kit** (`labs/kit`): the page shell, the sessions, the runs,
  the tutor hook and the lesson manifest. A lab lists its lessons, the
  values a learner may set and the checks of a run in one JSON file.
- **The DR lab targets** (`dr-lab/targets`): a Postgres primary and
  standby that the lab can stop, crash, start and copy again, and an
  orders app that writes an order every 200 ms and counts the orders a
  failover lost.
- **The shop of the performance lab** (`perf-lab/targets/shop`): a small
  service that acts like a real one under load. In downstream mode each
  checkout also calls another service, so a slow downstream fills the
  workers. Build 1.4.0 has a timeout and a fallback, and build 1.5.0 also
  a breaker.

```mermaid
flowchart LR
  accTitle: The DR lab targets
  accDescr: The orders app writes a numbered order every 200 ms to the Postgres server that takes writes. The standby copies the primary. The lab stops or crashes a server through a control API on the internal lab network, never through the Docker socket.
  orders["Orders app<br/>an order every 200 ms"] --> primary["Postgres primary"]
  primary -->|"replication"| standby["Postgres standby"]
  control["Lab control API<br/>internal network"] -.->|"stop, crash, start"| primary
  control -.-> standby
```

## Coming in 3.1.1

- The labs join the demo stack: one command starts the demo, Krönika and
  every lab.
- One page, the labs shell, opens every lab.
- New lessons for disaster recovery, for performance and load, and for
  resilience, on the targets above.
- Each lab run lands in Krönika as evidence, next to the runs of the demo.

Until then, the chaos lab is the lab to use. Read the
[release notes](../releases/index.md) when 3.1.1 is out.

## Next

- [Other ways to run](other-ways-to-run.md): the demo stack, the web UI
  and the Docker bundles.
- [What the install starts](https://github.com/mwigge/tumult#what-the-install-starts):
  each service of the demo stack, its address and its memory.

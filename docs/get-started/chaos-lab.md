---
title: The chaos lab
parent: Learn labs
nav_order: 3
has_children: true
# The table of the lessons links each lesson page.
has_toc: false
summary: "Predict what one fault of a small API does, turn it on, and see if you were right"
---

# The chaos lab

The chaos lab is a lab of the labs shell, at
<http://localhost:8088/chaos/>. Each lesson turns one fault on in a small
teaching API for a short time. You predict what the fault does, Tumult
measures it, and the lab compares the two.

```mermaid
flowchart LR
  accTitle: How the chaos lab works
  accDescr: You predict what a fault does. The lab runs tumult run, which turns the fault on in the teaching API for a short time and measures the API before, during and after it. The journal checks of the lesson judge the run, and the run is saved in Krönika.
  predict["Your prediction"] --> run["tumult run"]
  run -->|"fault on, measure"| api["Teaching API<br/>chaos-target"]
  run --> checks["Journal checks<br/>and your prediction"]
  run -->|"the journal"| kronika["Krönika<br/>environment lab"]
```

## The lessons

| # | Lesson | What you learn |
|---|---|---|
| 1 | [Slow responses](chaos-lesson-slow.md) | A service can return HTTP 200 while it breaks a latency objective |
| 2 | [HTTP failures](chaos-lesson-http-errors.md) | Compare availability with latency: fast failures are still failures |
| 3 | [Unavailable cache](chaos-lesson-cache.md) | How a service couples to what it depends on, and when graceful degradation could help |
| 4 | [Database timeout](chaos-lesson-db-timeout.md) | A slow dependency uses up time before it fails: timeout budgets and isolation |

Each lesson has a page with its steps. Start with
[Slow responses](chaos-lesson-slow.md): it shows the prediction, the run,
the journal checks and the SLO of the teaching API. The **Learning guide**
of the lab page says how to read each result, as does the
[learning guide](https://github.com/mwigge/tumult/blob/main/chaos-lab/docs/learning-guide.md)
in the repository.

![The chaos lab with its four lesson cards and the progress of each](../images/3.0/screenshots/labs-chaos.png)

Each run is saved in Krönika: see
[See your lab runs in Krönika](see-lab-runs-in-kronika.md). To set the
teaching API back, select **Reset the lab** in the **Your lab** box, or
see [Reset a lab](reset-a-lab.md).

## Run it alone

The chaos lab also runs without the demo stack, on
<http://localhost:8089>. It needs Docker with the Compose and buildx
plugins. From the root of a clone:

```bash
cd chaos-lab && docker compose up -d --build --wait
```

Alone, the lab saves no run in Krönika: it runs `tumult run` with
`--no-ingest`. Its runs, checks and downloads stay in the lab. Each
release from 3.1.1 on also has the lab as a bundle: see the
[Chaos Lab README](https://github.com/mwigge/tumult/blob/main/chaos-lab/README.md).

## Next

- [The performance lab](performance-lab.md): put a small shop under load.
- [When a lab does not work](fix-a-lab.md).

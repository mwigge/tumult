---
title: Open the learn labs
parent: Get started
nav_order: 6
summary: "Open the labs shell of the demo stack and run your first chaos lesson"
---

# Open the learn labs

The demo stack has a labs shell: one page on <http://localhost:8088/> with
every learn lab of Tumult. This page opens it and runs the first lesson of
the chaos lab.

```mermaid
flowchart LR
  accTitle: From make demo to the first journal checks
  accDescr: make demo starts the stack. The labs shell lists the labs. The chaos lab runs a lesson against its own small API, and the run panel shows the journal checks.
  start["make demo"] --> shell["Labs shell<br/>localhost:8088"]
  shell --> chaos["Chaos lab<br/>localhost:8088/chaos/"]
  chaos --> run["Run a lesson"]
  run --> checks["Journal checks"]
```

You need the clone of [Get started](index.md), and Docker with the memory
the [README](https://github.com/mwigge/tumult#what-the-install-starts)
names for the stack.

## 1. Start the demo stack

From the root of the clone:

```bash
make demo
```

The first build takes a long time. The output gives the addresses:

```text
  Krönika, the web UI of Tumult ... http://localhost:14318/
  Learn labs, the tour first ...... http://localhost:8088/
```

Its last lines say where to start: the labs shell, and the tour. New here?
Follow [Your first hour with Tumult](first-hour.md).

`install.sh` runs the same start, so after an install the stack is up.

## 2. Open the labs shell

Open <http://localhost:8088/>. The page has three parts: **The tour**, the
first step for a new learner, **The labs**, each card with what the lab
teaches, and **Krönika**, where every run is saved. New here? Take the
tour first: [Take the tour](take-the-tour.md).

<!-- Screenshot to come: docs/images/3.0/screenshots/labs-home.png, the home
page of the labs shell, taken from the live stack by scripts/docs-shots. -->

The page says "The labs did not answer" when the shell is up but cannot
list its labs. Reload it. If nothing answers on 8088, run `make demo` again:
it starts what is not running.

## 3. Open the chaos lab

Under **The labs**, select **Chaos lab**. It opens at <http://localhost:8088/chaos/>. The
**Your lab** box says which Tumult runs the lab and whether its small API
is ready. **All labs** at the top goes back to the labs shell.

Each lesson card says how far you got: **Not started**, **Tried** (a run
that did not pass), **Done** (a run that passed the checks of the lesson),
or **Locked**, with the lesson to finish first. The lab keeps your progress
when you reload the page or restart the stack.

<!-- Screenshot to come: docs/images/3.0/screenshots/labs-chaos.png, the
chaos lab with its four lesson cards and the progress of each. -->

## 4. Predict, then run the first lesson

1. Select **Slow responses**.
2. Read the hypothesis, then choose your prediction: **It holds: every
   request succeeds within 200 ms.** or **It breaks while the fault is
   on.**
3. Tick **I understand this changes only the bundled sandbox**.
4. Select **Run experiment**. It waits until you made a prediction.

<!-- Screenshot to come: docs/images/3.0/screenshots/labs-chaos-predict.png,
the lesson with the two predictions and the run button. -->

The run panel follows the baseline, the fault and the recovery. A run
takes less than a minute.

<!-- Screenshot to come: docs/images/3.0/screenshots/labs-chaos-run.png, a
run of the lesson with its three phases. -->

One experiment runs at a time, in any lab of the shell. When another lab
runs one, the lab says so and names that lab: wait until it ends, or stop
it there.

## 5. Compare your prediction with the result

The lab saves your prediction in the experiment of the run, as its
`estimate` block. Tumult keeps it in the journal and judges it. Next to the
verdict, **Your prediction** says what you predicted and whether Tumult
measured it:

- **Right**: the run measured what you predicted.
- **Not this time**: the run measured another outcome. Compare the fault
  window with your prediction.
- **Not judged**: the run stopped before Tumult could judge it.

<!-- Screenshot to come: docs/images/3.0/screenshots/labs-chaos-prediction.png,
the verdict of the run with your prediction next to it. -->

## 6. Read the journal checks

When the run ends, **Journal checks** lists each check of the lesson with
pass or fail, the rule and the value of the Tumult journal. A fault run
reads `deviated`: the fault broke the probe that ran during it. A failed
check fails the run. **Export evidence** and **Tumult journal** download
the run.

Above them, **The SLO lab-teaching-api-availability** says what the run
did to the SLO of the teaching API, from `tumult slo check` on its file
`chaos-lab/agent/slos/teaching-api.slo.yaml`. Each sample of the probe
`steady` is one event. A fault misses the SLO on purpose; the checks of
the lesson decide whether it is done.

<!-- Screenshot to come: docs/images/3.0/screenshots/labs-chaos-checks.png,
the journal checks of the run. -->

Below the checks, **Saved in Krönika** links to the run in Krönika, the
web UI of Tumult. The card of the lesson now reads **Done**.

Below the run, one button is the next step: **Next lesson: HTTP failures**
once the run passed its checks, or the same lesson again when it did not.
After the last lesson it is **Back to all labs**.

## Next

- Open the run in Krönika: [See your lab runs in Krönika](see-lab-runs-in-kronika.md).
- Run the other three lessons, and read the **Learning guide** of the lab.
- Set the lab back to its start: [Reset a lab](reset-a-lab.md).
- Put a small shop under load: [The performance lab](performance-lab.md),
  at <http://localhost:8088/perf/>.
- Go from an SLO to DORA evidence: read the test advice of an SLO, pick the
  test it allows, and find the run in the DORA view, in
  [From budget to evidence](resilience-lesson-budget-to-evidence.md).
- Stop the stack and keep its data: `make demo-stop`.
- Delete all the data of the stack and start again: `make demo-reset`.
- The chaos lab also runs alone, without the demo stack, on
  <http://localhost:8089>: see [Other ways to run](other-ways-to-run.md#chaos-lab-in-your-browser).

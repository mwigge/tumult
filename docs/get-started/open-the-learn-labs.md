---
title: Open the learn labs
parent: Get started
nav_order: 5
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

The first build takes a long time. The last lines give the addresses:

```text
  Krönika, the web UI of Tumult ... http://localhost:14318/
  Learn labs, the tour first ...... http://localhost:8088/
```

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
is ready.

<!-- Screenshot to come: docs/images/3.0/screenshots/labs-chaos.png, the
chaos lab with its four lessons. -->

## 4. Run the first lesson

1. Select **Slow responses**.
2. Tick **I understand this changes only the bundled sandbox**.
3. Select **Run experiment**.

The run panel follows the baseline, the fault and the recovery. A run
takes less than a minute.

<!-- Screenshot to come: docs/images/3.0/screenshots/labs-chaos-run.png, a
run of the lesson with its three phases. -->

One experiment runs at a time, in any lab of the shell. When another lab
runs one, the lab says so and names that lab: wait until it ends, or stop
it there.

## 5. Read the journal checks

When the run ends, **Journal checks** lists each check of the lesson with
pass or fail, the rule and the value of the Tumult journal. A failed check
fails the run. **Export evidence** and **Tumult journal** download the run.

<!-- Screenshot to come: docs/images/3.0/screenshots/labs-chaos-checks.png,
the journal checks of the run. -->

Below the checks, **Saved in Krönika** links to the run in Krönika, the
web UI of Tumult.

## Next

- Open the run in Krönika: [See your lab runs in Krönika](see-lab-runs-in-kronika.md).
- Run the other three lessons, and read the **Learning guide** of the lab.
- Put a small shop under load: [The performance lab](performance-lab.md),
  at <http://localhost:8088/perf/>.
- Stop the stack and keep its data: `make demo-stop`.
- Delete all the data of the stack and start again: `make demo-reset`.
- The chaos lab also runs alone, without the demo stack, on
  <http://localhost:8089>: see [Other ways to run](other-ways-to-run.md#chaos-lab-in-your-browser).

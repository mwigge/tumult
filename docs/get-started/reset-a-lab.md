---
title: Reset a lab
parent: Learn labs
nav_order: 8
summary: "Set a learn lab back to its start, from its page or from the command line"
---

# Reset a lab

A lesson breaks a target of its lab on purpose, and each run sets it back
when it ends. When a lab still looks broken, or you want a fresh start,
reset it. This page resets the chaos lab. The steps are the same for each
lab.

```mermaid
flowchart LR
  accTitle: Three resets, from light to heavy
  accDescr: The Reset the lab button of a lab page sets the target of the lab back through its API. make lab-reset starts the services of one lab again from new, and Krönika keeps every run. make demo-reset deletes all the data of the stack and starts it again.
  page["Reset the lab<br/>on the lab page"] -->|still broken| lab["make lab-reset LAB=chaos<br/>one lab from new"]
  lab -->|still broken| all["make demo-reset<br/>the whole stack from new"]
```

You need the demo stack of
[Your first hour with Tumult](first-hour.md#1-start-the-stack).

## 1. Reset the lab from its page

1. Open the chaos lab at <http://localhost:8088/chaos/>.
2. In the **Your lab** box, select **Reset the lab**.

The line below the button says **Reset done: chaos-target took the
reset.** The small API of the lab has no fault now, and the next lesson
starts from a clean API.

![The Your lab box with Reset the lab and its answer](../images/3.0/screenshots/labs-chaos-reset.png)

When the line says something else:

| The page says | What to do |
|---|---|
| The chaos lab is running an experiment | Wait until it ends, or stop it there, then select **Reset the lab** again |
| The DR lab is being reset | A reset of a lab is running. Wait until it ends, then start your lesson or reset again |
| chaos-target answered the reset with HTTP ... | Go to step 2 |
| dr-orders still does not work after the reset ... | The pair is back, and the orders app still cannot write. Go to step 2 |
| chaos-target did not answer at ... | Go to step 2 |
| Each lesson rolls its fault back, so there is nothing to reset here | This lab, such as the tour, has no target to set back from its page. Go to step 2 |

## 2. Start the lab again from new

From the root of the clone, name the lab:

```bash
make lab-reset LAB=chaos
```

It removes the services of the lab with their data, starts them again,
and waits until they are up:

```text
Resetting the chaos lab: chaos-setup and chaos-target start again from new.
The chaos lab is up again: chaos-setup exited 0, chaos-target healthy. Krönika keeps every run.
```

![make lab-reset LAB=chaos and its last line](../images/3.0/screenshots/lab-reset-terminal.png)

The other labs, the demo and Krönika keep running, and Krönika keeps every
run of the lab. What each lab starts again:

| Lab | `LAB=` | Starts again |
|---|---|---|
| Tour | `tour` | `demo-app`, `demo-postgres`, `demo-postgres-standby`, `demo-sshd` and `demo-traffic` |
| Chaos lab | `chaos` | `chaos-setup` and `chaos-target` |
| Performance lab | `perf` | `shop` |
| DR lab | `dr` | `dr-setup`, `lab-pg-primary`, `lab-pg-standby` and `dr-orders`, with the volumes `dr-primary-data` and `dr-standby-data` |
| Resilience lab | `resilience` | It has no target of its own, so it starts the targets of the performance lab, the DR lab and the chaos lab again |

The labs and their services are in one table, `labs/labs.json`. A name
that is not in it gets the list of the labs.

## 3. Start the whole stack again

When more than one lab is broken, or Krönika is:

```bash
make demo-reset
```

It deletes all the data of the stack, the runs in Krönika too, and starts
it again. At its end it prints the addresses, the password of `admin` and
where to start. The password shows on your terminal only.

![What make demo-reset prints at its end: the addresses and the user admin. Here the output is not a terminal, so no password shows](../images/3.0/screenshots/demo-reset-terminal.png)

## Next

- Run the lesson again: [Slow responses](chaos-lesson-slow.md#the-steps).
- See the runs of the labs: [See your lab runs in Krönika](see-lab-runs-in-kronika.md).

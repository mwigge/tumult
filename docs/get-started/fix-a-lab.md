---
title: When a lab does not work
parent: Learn labs
nav_order: 9
summary: "What the messages of the labs shell, a lab and Krönika mean, and what to do"
---

# When a lab does not work

Most problems of a lab have one of three fixes: wait for the run that is
running, reset the lab, or start the stack again. Try them in this order.

```mermaid
flowchart LR
  accTitle: What to try when a lab does not work
  accDescr: First read the message of the page and do what this page says for it. When the lab still does not work, reset the lab from its page. Then start the services of the lab again with make lab-reset. Last, start the whole stack again from nothing with make demo-reset, which deletes the runs in Krönika too.
  message["Read the message<br/>of the page"] -->|still broken| page["Reset the lab<br/>on its page"]
  page -->|still broken| lab["make lab-reset LAB=lab"]
  lab -->|still broken| all["make demo-reset<br/>deletes every run"]
```

## The labs shell

| What you see | What to do |
|---|---|
| Nothing answers on <http://localhost:8088/> | Run `make demo` again: it starts what is not running |
| The labs did not answer | The shell is up but cannot list its labs. Reload the page |
| `make demo` warns that Docker has less memory than the limits | Give Docker more memory, or leave SigNoz out with `SIGNOZ=0 make demo`. See [What the install starts](https://github.com/mwigge/tumult#what-the-install-starts) |
| `make demo` stops: a port it needs is taken, or Docker says a port is already allocated | Stop the container or program it names, or set another port in `.env`, then run it again. Nothing was deleted. See [A port is already allocated](https://github.com/mwigge/tumult/blob/main/demo/README.md#a-port-is-already-allocated) |

## A lab

| What you see | What to do |
|---|---|
| The ... is running an experiment | One experiment runs at a time, in any lab, and the message names the lab that runs it. Wait until it ends, or stop it in that lab |
| Tumult is not ready, or a target of the lab is not ready | Reload the page in a minute. If it stays, run `make lab-reset LAB=<lab>`, as the page says |
| A lesson card is **Locked** | The card names the lesson to do first |
| The lab still looks broken after a run | Select **Reset the lab** in the **Your lab** box. See [Reset a lab](reset-a-lab.md) |

The how-tos of the lessons say what to do for their own messages:

- [The DR lab](dr-lab.md), and the drill by hand:
  [when something goes wrong](dr-lesson-manual-drill.md#when-something-goes-wrong).
- The plan of a fix in the DR lab:
  [when something goes wrong](dr-lesson-auditor.md#when-something-goes-wrong).
- Art. 9 in the performance lab:
  [when the row does not show your runs](perf-lesson-art9.md#when-the-row-does-not-show-your-runs).
- The evidence of the resilience lab:
  [when a page does not show your runs](resilience-lesson-read-the-evidence.md#when-a-page-does-not-show-your-runs).
- The test advice in the resilience lab:
  [when the lab does not start your test](resilience-lesson-budget-to-evidence.md#when-the-lab-does-not-start-your-test).
- The test advice in the tour:
  [read the test advice](tour-slo-to-dora.md#2-read-the-test-advice).

## Krönika

| What you see | What to do |
|---|---|
| **Not saved in Krönika**, with a reason | See [See your lab runs in Krönika](see-lab-runs-in-kronika.md#2-read-what-the-lesson-page-says) |
| Krönika says the run is not found | Sign in as `admin`: the user `learner` sees the runs of the labs only |
| The sign-in says that the password is not right | It is `admin` for everyone, or `DEMO_PASSWORD` of `.env`. A demo of an older Tumult, or of another clone, keeps the passwords it had. Run `make demo-reset`: it deletes all the data of the stack, and `admin` signs in with `admin` again |
| Only `learner`, `reviewer` or `bob` can not sign in | Sign in as `admin` and set a password for them on the page **Users** |
| `make demo` stops, and says that Krönika does not take the token of `.env` | The data is of a demo whose user `admin` was changed. Run `make demo-reset`: it deletes all the data of the stack |

## Start again

- One lab: `make lab-reset LAB=<lab>`, with `tour`, `chaos`, `perf`, `dr`
  or `resilience`. Krönika keeps every run. See
  [Reset a lab](reset-a-lab.md#2-start-the-lab-again-from-new).
- The whole stack: `make demo-reset`. It deletes all the data of the stack,
  the runs in Krönika too.

## Next

- [Learn labs](learn-labs.md): every lab and what it teaches.

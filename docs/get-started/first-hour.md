---
title: Your first hour with Tumult
parent: Get started
nav_order: 0.5
summary: "One path from make demo to your first chaos lesson and its evidence in Krönika"
---

# Your first hour with Tumult

This page is one path through Tumult for a new user. You start the demo
stack, take the tour, approve your first run in Krönika, run your first chaos
lesson, reset the lab and pick what to learn next. Each step has one thing
to do. The whole path takes less than an hour.

```mermaid
flowchart LR
  accTitle: The first-time journey
  accDescr: make demo starts the stack. The labs shell on port 8088 starts with the tour. The first lesson of the tour asks for a run, you approve it in Krönika, and Krönika links back to the lab. Then the chaos lab runs its first lesson, its run is in Krönika too, and Reset the lab sets the lab back. The labs shell then shows where to go next.
  demo["make demo"] --> shell["Labs shell<br/>localhost:8088"]
  shell --> tour["Tour<br/>first lesson"]
  tour <-->|Approve the run, Back to the lab| kronika["Krönika<br/>localhost:14318"]
  tour --> chaos["Chaos lab<br/>first lesson"]
  chaos <-->|Open the run, Back to the lab| kronika
  chaos --> reset["Reset the lab"]
  reset --> next["All labs:<br/>what next"]
```

You need the clone of [Get started](index.md), and Docker with the memory
that the [README](https://github.com/mwigge/tumult#what-the-install-starts)
names for the stack.

## 1. Start the stack

From the root of the clone:

```bash
make demo
```

The first build takes a long time. The install runs the same start, so after
an install the stack is up. The last lines say where to start:

```text
Start here: open http://localhost:8088/ and select Take the tour.
```

Above them are the addresses and the password of `admin` for Krönika. Keep
the terminal open: you need the password in step 5.

<!-- Screenshot to come: docs/images/3.1.2/screenshots/terminal-make-demo.png,
the last lines of make demo in a terminal, with "Start here". -->

## 2. Open the labs shell

Open <http://localhost:8088/>. The page has three parts: **The tour**, **The
labs** and **Krönika**. Nothing runs yet.

![The labs shell with the tour first](../images/3.0/screenshots/light-1440-01-shell.png)

## 3. Take the tour

Under **The tour**, select **Take the tour**. The first lesson, **Run your
first experiment**, is open. The **Your tour** box says that tumult-mcp is
ready and that each run is saved in Krönika.

![The first lesson of the tour](../images/3.0/screenshots/light-1440-02-tour.png)

## 4. Run the first lesson

1. Tick **I understand this breaks a part of the demo app of this stack**.
2. Select **Run the lesson**.

**What happened** lists the four calls to tumult-mcp, each with **Pass**. The
last one asks for the run. Nothing broke yet: the page says **A person
approves this run**.

<!-- Screenshot to come: docs/images/3.0/screenshots/light-1440-03-tour-run.png,
the four calls and the panel A person approves this run. -->

## 5. Approve the run in Krönika

1. Select **Open the request in Krönika**. Krönika opens in a new tab and
   asks you to sign in.
2. Sign in as `admin` with the password that `make demo` showed. It is
   also in `.env`, as `KRONIKA_BOOTSTRAP_ADMIN_PASSWORD`.

<!-- Screenshot to come: docs/images/3.0/screenshots/light-1440-04-kronika-sign-in.png,
the sign-in page of Krönika. -->

3. The first sign-in asks for a new password of 12 characters or more. Set
   it, and keep it: it is not stored anywhere else.

![The form for a new password](../images/3.0/screenshots/light-1440-05-kronika-new-password.png)

4. Sign in with the new password. Krönika opens the page of the request:
   what the run does, and that `demo-tour` asked for it.
5. Select **Approve**. The run starts.

<!-- Screenshot to come: docs/images/3.0/screenshots/light-1440-06-kronika-run.png,
the run after its approval. -->

The tour asked as the user `demo-tour`, and you approve as `admin`.
The demo is not production, so you may also approve a run you asked for
yourself. The user `learner` sees the runs of the labs only,
not the runs of the tour.

## 6. Go back to the tour

Open the tab of the tour. It follows the run, which takes up to a minute.
Then it says that the run went as planned, and **Saved in Krönika** has the
link to its evidence. **Back to the lab** at the top of that page opens the
tour again.

<!-- Screenshot to come: docs/images/3.0/screenshots/light-1440-07-back-to-tour.png,
the tour with Saved in Krönika. -->

## 7. Open the chaos lab

Select **All labs** at the top of the tour, then **Chaos lab**. The **Your
lab** box says that Tumult is ready and that the sandbox is responding.

Each lesson card says how far you got: **Not started**, **Tried** (a run
that did not pass), **Done** (a run that passed the checks of the lesson),
or **Locked**, with the lesson to finish first. The lab keeps your
progress when you reload the page or restart the stack.

![The chaos lab with its lessons](../images/3.0/screenshots/light-1440-08-chaos.png)

## 8. Predict what the fault does

1. Select the first lesson, **Slow responses**.
2. Read the hypothesis. Then choose your prediction: **It holds: every
   request succeeds within 200 ms.** or **It breaks while the fault is on.**
3. Tick **I understand this changes only the bundled sandbox**.

![The two predictions and Run experiment](../images/3.0/screenshots/light-1440-09-chaos-predict.png)

## 9. Run the lesson

Select **Run experiment**. The run panel follows the baseline, the fault
and the recovery. A run takes less than a minute.

One experiment runs at a time, in any lab. While this one runs, the labs
shell says **The chaos lab is running an experiment**, and the tour waits.

<!-- Screenshot to come: docs/images/3.0/screenshots/light-1440-10-chaos-run.png,
the run while the fault is on. -->

## 10. Read the verdict

When the run ends you see:

- the verdict, such as **deviated**: the fault broke the objective;
- **Your prediction**, and whether Tumult measured it: **Right**, **Not
  this time**, or **Not judged** when the run stopped first;
- **Journal checks**: each check of the lesson, read from the Tumult
  journal of the run;
- **Saved in Krönika**, with the link to the run;
- one next step, such as **Next lesson: HTTP failures**.

![The verdict, the prediction and the journal checks](../images/3.0/screenshots/light-1440-11-chaos-verdict.png)

## 11. See the lesson run in Krönika

Select **Open the run in Krönika**. You are signed in already, so the page
of the run opens at once. Its name starts with `lab `, and it counts for
Tumult Learning Lab, not for Demo Firm. **Back to the lab** opens the chaos
lab again.

![The run of the lesson in Krönika](../images/3.0/screenshots/light-1440-12-chaos-kronika.png)

## 12. Reset the lab

In the **Your lab** box, select **Reset the lab**. The line below says
**Reset done: chaos-target took the reset.** The small API of the lab has
no fault now.

![The Your lab box after the reset](../images/3.0/screenshots/light-1440-13-reset.png)

## 13. Pick what to learn next

Select **All labs**. The labs shell lists every lab, and Krönika.

![The labs of the shell](../images/3.0/screenshots/light-1440-14-next.png)

- Run the other lessons of the chaos lab, one page each: [The chaos lab](chaos-lab.md).
- Put a small shop under load: [The performance lab](performance-lab.md).
- Read every lab run in Krönika: [See your lab runs in Krönika](see-lab-runs-in-kronika.md).
- Take the rest of the tour: [Take the tour](take-the-tour.md).
- Learn when to test by the error budget, and how a test reaches the DORA
  evidence: [From SLI to DORA](../sli-to-dora/index.md).
- See every lab, and what each one teaches: [Learn labs](learn-labs.md).
- Test your own service: [Your first experiment](first-experiment.md).

## When a step says something else

| The page says | What to do |
|---|---|
| The chaos lab is running the lesson ... | Wait until it ends, or stop it there |
| A person approves this run | Sign in to Krönika as `admin` and approve it: see [step 5](#5-approve-the-run-in-krönika) |
| Tumult is not ready, or The sandbox is not ready | Reload the page in a minute. If it stays, run `make lab-reset LAB=chaos` |
| Not saved in Krönika | The line below says why: see [See your lab runs in Krönika](see-lab-runs-in-kronika.md#2-read-what-the-lesson-page-says) |
| The labs did not answer | Reload the page. If nothing answers on 8088, run `make demo` again |
| Krönika says the run is not found | Sign in as `admin`: the user `learner` sees the runs of the labs only |

To set one lab back to its start, see [Reset a lab](reset-a-lab.md). To
start the whole stack again from new, run `make demo-reset`.

## The walk-through

`make lab-check` walks this path in a browser, in the light and the dark
theme, at 1440 and 390 pixels wide, and takes a picture of each step. To
walk it on a stack that is up, with a Python that has Playwright:

```bash
LAB_SHELL_URL=http://127.0.0.1:8088 KRONIKA_URL=http://127.0.0.1:14318 \
LAB_ENV_FILE=.env LAB_BROWSER_PYTHON=/path/to/python \
  sh labs/journey/run.sh
```

It signs in to Krönika as a user of its own, `lab-journey`, an admin who
approves the run of the tour on its page. It disables that user at the end, so the password of `admin` stays the one of `.env`.

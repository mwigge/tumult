---
title: See your lab runs in Krönika
parent: Learn labs
nav_order: 7
summary: "Open a run of a learn lab in Krönika, as admin or as the user learner"
---

# See your lab runs in Krönika

Each run of a learn lab in the demo stack is saved in Krönika, the web UI
of Tumult. This page follows one run from the lesson page to Krönika, and
signs in as `learner`, a user who sees the runs of the labs only.

```mermaid
flowchart LR
  accTitle: Where a lab run lands
  accDescr: The lab runs tumult run. Tumult sends the journal to tumultd with the token of lab-runner, in the environment lab. The lesson page asks Krönika for the run and links to it. In Krönika the run counts for the legal entity Tumult Learning Lab, and the user learner sees the environment lab only.
  lesson["Lesson page<br/>localhost:8088"] -->|tumult run| daemon["tumultd<br/>environment lab"]
  daemon --> run["The run in Krönika<br/>localhost:14318"]
  lesson -->|Saved in Krönika| run
  run --> entity["Tumult Learning Lab<br/>in Scores, DORA"]
  learner["User learner"] -->|sees lab only| run
```

You need the demo stack of [Your first hour with Tumult](first-hour.md#1-start-the-stack).

## 1. Run a lesson

Open the chaos lab at <http://localhost:8088/chaos/> and run **Slow
responses**, as in [Slow responses](chaos-lesson-slow.md#the-steps).

## 2. Read what the lesson page says

When the run ends, the lesson page asks Krönika for it. Under the journal
checks it says **Saved in Krönika**, with the link **Open the run in
Krönika**.

![The lesson page with Saved in Krönika and its link](../images/3.0/screenshots/labs-chaos-saved.png)

When it says **Not saved in Krönika**, the line below says why:

| The page says | What to do |
|---|---|
| Krönika did not answer at http://tumultd:4318 | Run `make demo`: it starts what is not running |
| The run was not sent to Krönika: there is no token file | Run `make demo`: the service `lab-setup` writes the token |
| Krönika refused the token of the labs | Run `make demo` again: `lab-setup` makes a new token |
| Krönika did not store the run: ... | The rest of the line is what `tumult run` said |

The run itself, its checks and its downloads, stays in the lab either way.

## 3. Sign in as learner

Select **Open the run in Krönika**. If Krönika shows you signed in as
`admin`, select **Log out** first. Sign in as `learner` with the password
`admin`.

![The sign-in page of Krönika](../images/3.0/screenshots/kronika-learner-login.png)

## 4. Read the run

The page of the run shows its steps and its journal. Its name starts with
`lab `, such as `lab chaos latency on the teaching API`, and its
environment is `lab`.

![The run of the lesson in Krönika, environment lab](../images/3.0/screenshots/kronika-lab-run.png)

As `learner` you see the environment `lab` only: **Experiments** lists the
runs of the labs, and no run of the demo.

## 5. Find the lab in the DORA view

Open **Scores**, then **DORA**, and pick **Tumult Learning Lab** in the
list **Legal entity**. The labs have this firm of their own, under the full
framework, with three functions:

| Function | Tier | What it is in the labs |
|---|---|---|
| Checkout | critical | The shop of the performance lab |
| Lab orders | critical | The orders app and the database pair of the DR lab |
| Teaching API | important | The small API of the chaos lab |

![The DORA view of Tumult Learning Lab](../images/3.0/screenshots/kronika-lab-dora.png)

A lab run counts for Tumult Learning Lab only. The DORA view of Demo Firm,
the firm of the demo, stays as it is.

## The people of the demo and their password

Every person of the demo signs in with the password `admin`. Nobody has to
change it.

| User | Password | Role | Sees |
|---|---|---|---|
| `admin` | `admin` | admin | Every run, of the demo and of the labs |
| `second-admin` | `admin` | admin | Every run too. The other person of the example for production: approves a run in `prod` that `admin` asked for |
| `bob` | `admin` | approver | Every run too. Activates an SLO that `admin` saved, and verifies a record that `admin` submits |
| `learner` | `admin` | operator | The environment `lab` only. Starts a run in Krönika only once an admin [allowed the test](../guides/execution-bindings.md) in `lab` |
| `reviewer` | `admin` | approver | The environment `lab` only; verifies a record that `learner` submits |

Everyone knows this password. So the demo is on your machine only, and it
is no place for real data: see
[the sign-in of the demo](../security-assessment.md#the-sign-in-of-the-demo).

Do you want another password? Set `DEMO_PASSWORD` in `.env`, before the
first `make demo` or together with `make demo-reset`:

```bash
echo "DEMO_PASSWORD=my-own-password" >> .env
make demo-reset     # deletes all the data of the demo
```

It counts for a new demo. A demo that is there keeps its people and their
passwords, also when another clone of Tumult started it. `make demo` says
who does not sign in with `DEMO_PASSWORD`.

The labs send their runs with the token of the user `lab-runner`,
which nobody signs in as. The DR lab holds a token of `learner` too: it
enters the record of [a drill by hand](dr-lesson-manual-drill.md) as
`learner`, and `reviewer` verifies it in Krönika. It enters the plan of
the fix in [Read it like an auditor](dr-lesson-auditor.md) as `learner`
too. The labs hold no token of `reviewer` or `second-admin`. The tour calls tumult-mcp as
`demo-tour`, which nobody signs in as either. The service `lab-setup` makes
these users each time the stack starts, and keeps a user that is there with
its password. `make demo-reset` deletes them with all the data.

## Next

- Run the other lessons of the chaos lab, and open each run in Krönika.
- Sign in as `admin` to see the runs of the labs next to those of the demo.

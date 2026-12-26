---
title: 2. Set an SLO and its budget
parent: From SLI to DORA
nav_order: 2
summary: "Pick a target and a window, read the error budget it gives, save the SLO and have an approver activate it"
---

# 2. Set an SLO and its budget

## What you get

An active SLO with an error budget. In the example: **Jobs are accepted**,
99.5 % of the jobs over 28 days. Only an active SLO counts for DORA.

```mermaid
flowchart LR
  accTitle: Step 2 of 6: set an SLO and its budget
  accDescr: Step 2 takes the SLI of step 1, the proposal of /jobs. You set a target and a window, save a draft, and a second person activates it. It gives an active SLO with an error budget. Step 3 tests it.
  prev["Step 1: pick an SLI"] --> input["The proposal of /jobs"]
  input --> step["Step 2: set an SLO and its budget<br/>target, window, save as draft,<br/>a second person activates"]
  step --> out["An active SLO<br/>with an error budget"]
  out --> next["Step 3: test it"]
  classDef here stroke-width:3px,font-weight:bold
  class step here
```

## Before you start

- You picked an SLI, as in [1. Pick an SLI](1-pick-an-sli.md).
- You are on the page **New SLO**, with the proposal of `/jobs` in use.
- To save, you need the operator role. To activate, a second person with
  the approver role.

## Pick a target and a window

- Use a rolling window of 28 days. Four whole weeks hold each weekday four
  times.
- Set a target you meet today. Raise it later.
- Each extra nine costs a lot. The budget below is the time of full outage
  that 28 days allow, when traffic is even.

| Target | Error budget in 28 days | One outage of 2 h uses |
|---|---|---|
| 99 % | 6 h 43 min | 30 % of the budget |
| 99.5 % | 3 h 22 min | 60 % |
| 99.7 % | 2 h 1 min | 99 % |
| 99.9 % | 40 min | 3 budgets |

The budget is there to be used: for releases, maintenance and tests. Agree
in advance what the team does when it runs low. For example: stop risky
releases and fix reliability first.

## The steps

1. Under **2 · SLI**, check the service, the kind and the operation that
   the proposal filled.
2. Under **3 · Target and window**, set **Target, in %** and **Window, in
   days**. The line **Error budget** below shows the budget as a time.

   ![The panel Target and window with the error budget as a time](../images/3.1.2/screenshots/slos-new-target.png)

3. Under **4 · Alerts and DORA**, pick the criticality. Name the function
   the service supports, such as `cif-0001`, Order processing of Demo
   Firm. Tick the two alerts **Page** and **Ticket**: a proposal has none.
4. Under **5 · Name and review**, give an **Id** and a **Name**. Select
   **Check the SLO**. The page shows the file, or the rule the SLO breaks.
5. Select **Save as draft**. In the demo, use a new id, such as
   `my-jobs-availability`: the demo has **Jobs are accepted** already.

   ![The new SLO page for `/jobs` of api-worker, with both alerts ticked and the file checked](../images/3.0/screenshots/slos-new.png)

6. Ask a second person to activate it. The person who saved a draft may
   not activate it. In the demo, sign in as `bob`, with the password that
   `make demo` printed. Open your draft and select **Activate**. The demo
   also has a draft of its own to try, **The status of a job answers**.

   ![An approver on the page of a draft SLO, with the button Activate](../images/3.1.2/screenshots/slo-activate.png)

## What you see

Open **SLOs** and select **Jobs are accepted**. Its page shows:

- the status, **active**, and the target;
- the attainment over the window, the error budget left and the burn rate;
- the good and valid events of each day of the window;
- its alerts, and what each says now;
- the file, and every version with who saved it and when.

![The page of Jobs are accepted: its numbers, its test advice, its tests, its days, its alerts and its versions](../images/3.0/screenshots/slo-detail.png)

The daemon counts the events of the SLO one UTC day at a time, once an
hour. Come back each day to follow it. The budget goes down on a bad day,
and comes back as old days leave the window.

## In the lab

The lesson [Set an SLO and spend its budget](../get-started/perf-lesson-slo.md)
shows the SLO file of the shop of the performance lab: 99.5 % of the
checkouts over 30 days.

![The SLO file of the shop as the lesson shows it](../images/3.0/screenshots/perf-slo-file.png)

## On your system

- Save an SLO from a file with `POST /api/slos`. The keys of the file are
  in [The SLO file](../guides/slo-define.md#the-slo-file).
- Who may save, activate and retire, and what each status counts for:
  [Activate an SLO](../guides/slo-define.md#activate-an-slo).
- Add burn rate alerts: [Alert on the burn rate](../guides/slis-and-slos.md#alert-on-the-burn-rate).

## What next

[3. Test it](3-test-it.md).

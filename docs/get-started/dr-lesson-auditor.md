---
title: Read it like an auditor
parent: The DR lab
grand_parent: Learn labs
nav_order: 7
summary: "Plan the fix of a missed target in Krönika, then read the evidence of the DR lab as an auditor does"
---

# Read it like an auditor

The seventh and last lesson of [the DR lab](dr-lab.md). An auditor does
not run your tests. An auditor reads the evidence: what was tested, when,
against which targets, for which function, who checked the work done by
hand, and what is still open. In this lesson you read the evidence of the
lessons before in Krönika, as an auditor does.

A missed target is evidence too. The run of
[A missed target](dr-lesson-missed-target.md) lost more orders than its
RPO target allows. An auditor reads that miss, and asks for its fix with
an owner and a due date, then for a test that proves the fix. So before
you read, you plan the fix in Krönika.

You need the lesson [A drill by hand](dr-lesson-manual-drill.md) done,
and the demo stack of `make demo`, since the plan goes to Krönika.

```mermaid
flowchart LR
  accTitle: Read it like an auditor in the DR lab
  accDescr: The lab shows the run that missed its target. You plan its fix, and the lab enters the plan in Krönika as the user learner, with a due date. You sign in to Krönika as learner and read the DR page, the DORA view and your record and plan. Then you answer the questions.
  missed["The run that<br/>missed its target"] --> plan["Plan the fix<br/>as learner"]
  plan --> read["Read Krönika<br/>as learner"]
  read --> answer["Answer"]
```

Nothing runs in this lesson. The lab makes one call for you: it enters
the plan in Krönika as the user `learner`.

## 1. Open the lesson

After the drill by hand, select **Next lesson: Read it like an auditor**,
or select the card **Read it like an auditor** on
<http://localhost:8088/dr/>. The card says **Read in Krönika and plan a
fix. Nothing runs.** The panel has two steps: plan the fix of the missed
target, then read the evidence and answer.

![The lesson Read it like an auditor open with its two steps, plan the fix and read the evidence](../images/3.0/screenshots/dr-auditor.png)

## 2. Read the target that was missed

Under **Plan the fix of the missed target**, the lab names the run of A
missed target, its day and what it missed: the RPO. It gives the seconds
of orders the run lost, about 16, and the target of 10 s. Select **Open the run in
Krönika** to read the run there: its steps, its RTO and its RPO.

![The run of A missed target, the seconds of orders it lost against a target of 10 s, and its link to Krönika](../images/3.0/screenshots/dr-auditor-missed.png)

## 3. Plan the fix

Pick the days to the due date under **Due in how many days**: 30 by
default, from 1 to 90. Select **Plan the fix**. The lab enters a plan in
Krönika as the user `learner`:

| Field of the plan | What the lab puts |
|---|---|
| Name | `lab dr fix: restore the orders database within its RPO` |
| Exercise type | `restore`, a new restore test |
| Target | `dr-orders` in the environment `lab`, for the function `lab-0002`, Lab orders |
| What it tests | Back up more often, then restore within the RPO, with what the run missed |
| Owner | `learner` |
| Due date | Today and the days you picked |
| Targets | The RTO of 20 s and the RPO of 10 s that the run was held to |

The panel says **Planned in Krönika**, with the owner and the due date,
and that the DR page shows it as the plan that covers the orders app.
**What an auditor reads** opens too. Select **Open the plans in Krönika**
to see the plan on the page **Manual evidence**.

If the due date passes and no verified record of a new test fulfils the
plan, Krönika marks it overdue, and the panel says so.

![The panel says the fix is planned in Krönika with owner learner and its due date](../images/3.0/screenshots/dr-auditor-planned.png)

## 4. Sign in to Krönika as learner

Under **Read the evidence and answer**, the pages to read open with the
questions. Open the first page. If Krönika shows you signed in as another
user, such as `reviewer` from the drill, select **Log out** first.

Sign in with the user `learner`. Its password is in `.env`, as
`LAB_LEARNER_PASSWORD`:

```bash
grep LAB_LEARNER_PASSWORD .env
```

The first sign-in asks for a new password of 12 characters or more. Then
sign in again with the new one.

![The sign-in page of Krönika with the user learner filled in](../images/3.0/screenshots/dr-auditor-sign-in.png)

## 5. Read the DR page

Select **Open the DR page of the orders app in Krönika**. The page lists
every DR test of the orders app, newest first:

- Each run of a lesson, with the verdict **met**, and the run of A missed
  target with the verdict **breached**.
- Your drill by hand, with the origin **manual** and `reviewer` as its
  reviewer.
- The due register of the orders app, with your plan as the plan that
  covers it, and its due date.

![The DR page of the orders app with the breached run, the manual drill and the plan in the due register](../images/3.0/screenshots/dr-auditor-dr-page.png)

## 6. Read the DORA view

Select **Open the DORA view of Tumult Learning Lab in Krönika**. In the
table **Expected and actual evidence status**:

1. Find **Art. 12(2)**, backup and restoration tested, and select its
   record under **Evidence**. Under `lab-0002`, Lab orders, the drawer
   lists the runs of the lessons and your drill. Each run that passed
   counts for 100 %. The run of A missed target is **failed**, and counts
   for 50 %.
2. Do the same for **Art. 11(6)(a)**, continuity and recovery plans
   tested. Lab orders holds the tests of these lessons, and no other
   function does.
3. Find **Art. 24(5)**, issues revealed by tests remediated and
   re-tested. Under its gap it shows `lab-0002` short. The page does not
   say why: the questions ask you to work it out.

![The evidence of Art. 12(2) for Lab orders with the failed run of A missed target counted at 50 %](../images/3.0/screenshots/dr-auditor-dora.png)

## 7. Read your record and your plan

Select **Open your record of the drill in Krönika**: the record of lesson
6, entered by `learner` and verified by `reviewer`, with its sign-off.
Select **Verify audit trail** to check that nobody changed it. Then
select **Open the plans of the orders app in Krönika**: your plan, its
owner and its due date.

![The tab Plans in Krönika with the plan of the fix, owner learner and its due date](../images/3.0/screenshots/dr-auditor-plans.png)

## 8. Answer the questions

Back in the lab, answer the six questions: which function holds the
tests, which test missed a target, what sets the drill apart, how Art.
12(2) counts the miss, why Art. 24(5) shows Lab orders short, and what
closes that finding. Select **Check my answers**. When each answer is
right, the lesson is done.

![The six questions answered right and the lesson done](../images/3.0/screenshots/dr-auditor-done.png)

## When something goes wrong

| The page says | What to do |
|---|---|
| The plan goes to Krönika | Start the demo stack with `make demo`: the lab alone has no Krönika |
| Run the lesson "A missed target" again | Run [A missed target](dr-lesson-missed-target.md): the plan fixes what its run missed |
| Krönika has your plan of the fix already | Open the plans in Krönika: the lesson keeps one plan at a time |
| Someone cancelled the plan in Krönika | Select **Plan the fix** again |
| Krönika no longer has the plan | Krönika lost its data, such as after `make demo-reset`: select **Plan the fix** again |
| The lab has no token of learner | Run `make demo` again: the service `lab-setup` writes it |

## Next

This is the last lesson of the DR lab. Select **Back to all labs**.

- Test your own restore or failover: [Your own server](your-own-server.md),
  then [Write a DR test](../guides/dr-write-a-test.md).
- Start the DR lab again from nothing: [Reset a lab](reset-a-lab.md).

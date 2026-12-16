---
title: A drill by hand
parent: The DR lab
grand_parent: Learn labs
nav_order: 6
summary: "Restore the last backup by hand, record the drill in Krönika, and let the reviewer verify it"
---

# A drill by hand

The sixth lesson of [the DR lab](dr-lab.md). Many DR tests in real firms
are done by people, not by a tool: a person restores, a person checks,
and another person signs the record off. In this lesson you restore the
last backup by hand, record what you did and the times, and the user
`reviewer` verifies your record in Krönika. A verified record counts as
evidence, as a run does.

You need the lesson [A failover after a crash](dr-lesson-failover.md)
done, and the demo stack of `make demo`, since the record goes to Krönika.

```mermaid
flowchart LR
  accTitle: A drill by hand in the DR lab
  accDescr: You restore the last backup into a check database with one button of the lab. You record the drill, and the lab enters the record in Krönika as the user learner and submits it. The user reviewer approves the record in Krönika. The verified record counts for DORA Art. 12(2), and the DR page of the orders app lists it.
  restore["Restore the backup<br/>into orders_check"] --> record["Record the drill<br/>as learner"]
  record --> review["reviewer approves<br/>in Krönika"]
  review --> counted["Counted for<br/>DORA Art. 12(2)"]
```

In a firm, another person verifies your record. In the lab you play that
person too, as a second user. Krönika refuses a sign-off by the user who
entered the record, so the record always has two users on it.

## 1. Open the lesson

After the failover, select **Next lesson: A drill by hand**, or select
the card **A drill by hand** on <http://localhost:8088/dr/>. The card says
**By hand. No experiment runs.**: Tumult runs nothing in this lesson,
you do the drill. The panel lists four steps: restore, record, let the
reviewer verify, and answer.

<!-- Screenshot to come: docs/images/3.0/screenshots/dr-drill.png, the
lesson with its four steps. -->

## 2. Restore the last backup

Select **Restore the last backup**. The lab restores the backup that the
lesson Back up and restore made into the check database `orders_check`,
then counts the orders it holds. That is the one step the lab does for
you, and the orders database stays as it is. It takes a few seconds.

The lab clock shows three numbers:

| Number | About |
|---|---|
| Restore | How long the restore took, and when it started |
| Count | How long the count took, and how many orders the backup holds |
| RTO | From the start of the restore to the end of the count, against the planned 30 s |

Below them the page names the newest order of the backup. A real restore
of this backup loses the orders written after it. This restore went into
a check database, so it lost nothing, and the record holds no RPO.

![The three numbers of the lab clock, restore, count and RTO, after the restore](../images/3.0/screenshots/dr-drill-restored.png)

## 3. Record the drill

Under **Record the drill**, check the form:

| Field | What to put |
|---|---|
| Planned RTO, in seconds | 30, the RTO target of Lab orders |
| The orders you counted | **Are complete** when the count looks right |
| What you found | Leave it empty, and the lab writes the times and the count |
| An action to take | Something to improve, such as backing up every hour |

Select **Record and submit**. The lab enters the record in Krönika as the
user `learner`, in the environment `lab`, and submits it for a sign-off.
The record is a restore of `dr-orders`, with the steps and their times,
the people, the action, the requirement it cites (`dora.art12.2`) and the
plan scenario `backup_restore`. The panel says **Submitted by learner. It
waits for the reviewer**.

![The form of the drill filled in and the record submitted by learner](../images/3.0/screenshots/dr-drill-record.png)

## 4. Sign in to Krönika as reviewer

Select **Open the record to verify**. Krönika opens the record in its
page **Manual evidence**. If Krönika shows you signed in as another user,
select **Log out** first.

Sign in with the user `reviewer`. Its password is in `.env`, as
`LAB_REVIEWER_PASSWORD`:

```bash
grep LAB_REVIEWER_PASSWORD .env
```

The first sign-in asks for a new password of 12 characters or more, as
it does for `admin`. Then sign in again with the new one.

![The sign-in page of Krönika with the user reviewer filled in](../images/3.0/screenshots/dr-drill-sign-in.png)

## 5. Approve the record

The record opens with its detail: the planned and the actual RTO, the
data checked, the steps with their times, the people and the action.
Under **Sign-off**, select **Approve**. Krönika says **Verified with 1 of
1 approvals**. Select **Verify audit trail** too: it checks the seal of
the record and every row of its audit trail.

Signed in as `learner`, you see no **Approve**: `learner` is no approver,
and Krönika refuses a sign-off by the user who entered the record.

![The record of the drill verified by reviewer, with its sign-off and audit trail ok](../images/3.0/screenshots/dr-drill-approve.png)

## 6. See the record verified in the lab

Go back to the lab. Within a few seconds the panel says **Verified by
reviewer**, that the seal and the audit trail check out, and that the DR
page of the orders app lists it. **What an auditor reads** says what the
record shows as evidence.

![The lab panel says the record is verified by reviewer and its seal and audit trail check out](../images/3.0/screenshots/dr-drill-verified.png)

## 7. See the record counted in Krönika

In Krönika, select **Log out** and sign in as `learner` again. Then:

1. Open **Scores**, then **DORA**, and pick **Tumult Learning Lab** in the
   list **Legal entity**.
2. In the table **Expected and actual evidence status**, find **Art.
   12(2)**, backup and restoration tested, and select its record under
   **Evidence**.
3. Under `lab-0002`, Lab orders, the list of records holds your record:
   its source is `manual · dr · restore`.

The DORA view reads verified records only. A submitted record waits for
its sign-off and counts for nothing there yet. Open **Disaster recovery**
in Krönika too: the orders app lists the record as a manual DR test next
to the runs of the lessons before it, with `reviewer` as its reviewer.

![The evidence of Art. 12(2) for Lab orders with the record of the drill as manual, dr, restore](../images/3.0/screenshots/dr-drill-dora.png)

## 8. Answer the questions

Back in the lab, the questions open under **Read and answer**. Who may
verify your record, and when does it count? Choose your answers and
select **Check my answers**. When each answer is right, the lesson is
done.

![The two questions answered right and the lesson done](../images/3.0/screenshots/dr-drill-done.png)

## When something goes wrong

| The page says | What to do |
|---|---|
| There is no backup | Run the lesson [Back up and restore](dr-lesson-backup-restore.md) again: it makes the backup |
| The primary takes no writes | Select **Reset the lab**, then restore again |
| The record goes to Krönika | Start the demo stack with `make demo`: the lab alone has no Krönika |
| The lab has no token of learner | Run `make demo` again: the service `lab-setup` writes it |
| Rejected by reviewer | Read the note, then select **Restore again for a new drill** |

## Next

Select **Next lesson: Read it like an auditor**, or read
[Read it like an auditor](dr-lesson-auditor.md).

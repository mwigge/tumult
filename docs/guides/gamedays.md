---
title: GameDays
parent: Run experiments
grand_parent: Guides
nav_order: 6.5
summary: "Plan a GameDay, run it, and read its score, medal and team points"
---

# GameDays

A GameDay is a planned session where teams break things on purpose, see
how their systems and people cope, and score it. In Tumult a GameDay is a
list of experiments that run in order as one campaign. Each campaign gets
a score, a medal, and points for the teams that play.

## Plan the day

1. Open **GameDays** in Krönika.
2. Fill in **Plan a GameDay**, step by step: the day and its goal, the
   experiments to play in order, the targets, what there is to win, and
   the frame of the day (when, where, the medal to aim for, the teams, the
   roles and the agenda).
3. Press **Register the GameDay**.

The **Run sheet for the day** below the form says what to do before, on
and after the day. You can also write the GameDay as a file: see
[`tumult gameday`](cli-reference.md#tumult-gameday).

![Plan a GameDay filled in: the day and its goal, three experiments in order, the targets, the medals and the frame of the day](../images/3.0/screenshots/gameday-plan.png)

## Hold the day

The page of a GameDay with a plan opens on **The day**: when it starts,
where, the medal to aim for, the teams, the roles and the agenda in clock
time.

Run the campaign in one of two ways:

- In Krönika: type the **Environment** on the page of the GameDay. Select
  **Look at the steps**: it says what each step waits for, and an admin
  [allows](execution-bindings.md) the rest with one button. A step that nobody
  allowed waits for an admin. On a test server an allowed step starts at
  once, when its fault ends by itself or the step undoes it. Then press **Run GameDay**.
- From a terminal: `tumult gameday run <file>`. Set `TUMULT_DAEMON_URL`,
  and an operator token in `TUMULT_DAEMON_TOKEN`, and the GameDay lands in
  Krönika as a campaign, with its score.

![The day of a GameDay: when, where, the medal to aim for, the teams, the roles and the agenda in clock time](../images/3.0/screenshots/gameday-day.png)

## Read the score

When a campaign ends, the **Scoreboard** shows its score, its medal, the
change since the campaign before, the achievements and the history of
every campaign.

```mermaid
flowchart LR
  accTitle: How the score of a GameDay campaign is made
  accDescr: Each step gives a verdict and a recovery time. Four parts come from the steps, weighed 30, 25, 25 and 20 percent. A part that was not measured gives its weight to the others. The sum is multiplied by the share of the plan that ran. The result gives the medal.
  steps["Each step<br/>verdict and recovery"] --> parts["Four parts<br/>pass rate 30%<br/>recovery in time 25%<br/>held under load 25%<br/>compliance covered 20%"]
  parts --> sum["Weighted sum<br/>a part not measured gives<br/>its weight to the others"]
  sum --> share["Times the share<br/>of the plan that ran"]
  share --> medal{"Medal"}
  medal -->|"0.90 or more"| gold["Gold"]
  medal -->|"0.75 or more"| silver["Silver"]
  medal -->|"0.50 or more"| bronze["Bronze"]
```

- **The bar is 0.90.** Gold means over the bar.
- **A campaign that stops** scores only the share of its plan that ran.
  Two of three steps at a full score give 0.67, bronze. The scoreboard
  says where it stopped, such as `stopped after 2 of 3 steps`.
- **A shared load runs only from the CLI.** When a GameDay declares a
  shared load, a campaign of Krönika does not run it: its load part is not
  measured, and the other parts share its weight. `tumult gameday run`
  runs the load and scores it. A GameDay with no load gets the full load
  part.
- **Achievements** such as **Clean sweep**, **Comeback** and **Personal
  best** mark what a campaign did well.

![The scoreboard of a GameDay: the latest score 0.92 and gold, the steps and their teams, the achievements and the campaign history with a campaign of the CLI that stopped](../images/3.0/screenshots/gameday-scoreboard.png)

## The team leaderboard

The GameDays list shows the latest and the best score of each GameDay, and
a **Team leaderboard**. Each step of a finished campaign scores for the
team that owns its experiment in the org file:

| A step | Points |
|---|---|
| Comes to a verdict | 1 |
| Passes | 2 more |
| Recovers in time | 1 more |

In a campaign that stopped, the pass points are times the share of the
plan that ran, rounded down. The **Source** column says where each
GameDay ran: `CLI` or `daemon`.

![The GameDays list with the latest and best score of each GameDay, one stopped after 2 of 3 steps, and the team leaderboard](../images/3.0/screenshots/gamedays-board.png)

## Next

- [GameDays in Krönika](../reference/kronika-runs.md#gamedays): every
  field of the pages and the API they call.
- [`tumult gameday`](cli-reference.md#tumult-gameday): the file, the
  command and how the CLI scores.

---
title: Run experiments
parent: Guides
nav_order: 1
has_children: true
summary: "Write experiments, add load, and run them on a timer or behind a policy"
---

# Run experiments

Write an experiment, say what it must meet, put load on the system while it
runs, and run it on a timer or behind a policy.

```mermaid
flowchart LR
    accTitle: From a file to repeated runs
    accDescr: Write the experiment file, add objectives and load, then run it on a schedule or let autopilot run it.
    write[Write the file] --> measure[Add objectives and load]
    measure --> repeat[Run it on a schedule, or by autopilot]
```

| Page | What it covers |
|---|---|
| [Experiment format](experiment-format.md) | How to write an experiment file: its parts, their fields, and what a run makes of it |
| [Add an outside check](add-an-outside-check.md) | In the demo: make a test see what your users see, and not only `/health` |
| [Variables and secrets](variables-and-secrets.md) | Run one experiment file in many places, with no secret in it |
| [Objectives](objectives.md) | Say which numbers a run must meet |
| [SLIs and SLOs](slis-and-slos.md) | Find the numbers users feel, set targets for them, and read an outage against DORA |
| [Load testing](load-testing-guide.md) | Ramp, spike and soak tests with k6 and oha |
| [Experiment scheduling](scheduling.md) | Run experiments on a timer |
| [Autopilot](autopilot.md) | Automatic fault injection behind a policy |
| [GameDays](gamedays.md) | Plan a GameDay, run it, and read its score, medal and team points |
| [Disaster recovery](disaster-recovery.md) | Test that a system comes back in time and keeps its data |

---
title: Krönika pages
parent: Reference
nav_order: 2
has_children: true
summary: "Every page of the web UI: the question it answers, who may open it, and where its data comes from"
---

# Krönika pages

Krönika is the web app inside `tumultd`. This reference lists every page of
it: the question the page answers, who may open it, what is on it and where
each part gets its data. For a guided tour, read the
[platform walkthrough](../guides/platform-walkthrough.md).

A page keeps no data of its own. It reads the lake through the JSON API,
with the role and the environment scopes of the user who signed in. Every
page also calls `GET /api/me`, and `POST /api/auth/logout` when you sign
out. Every route of the API, with its role and its body, is in the
[HTTP API](http-api.md) reference.

![How a page of Krönika gets its data: the page, the API client, the auth check, the handler and the lake](../images/3.0/diagrams/model-kronika-pages.svg)

## Every page of the app

**Role to read it** is the lowest role that can read every part of the
page. The [check of this reference](#how-this-reference-is-checked) takes
it from the route table of the daemon. A role in brackets acts on the page:
it saves, starts or decides. While the daemon has no user yet, every caller
acts as an admin.

| Route | What it answers | Role to read it | Page |
|---|---|---|---|
| `/` | How did the runs of the last day or weeks go? | Viewer | [Overview](kronika-evidence.md#overview) |
| `/resilience` | What are the top risks, and how resilient is each target? | Viewer (Operator accepts a risk) | [Resilience](kronika-evidence.md#resilience) |
| `/performance` | Did a new version of a target get slower? | Viewer (Operator stores a verdict) | [Performance](kronika-evidence.md#performance) |
| `/scores` | What is the compliance score of the company, a unit and a member? | Viewer | [Scores](kronika-evidence.md#scores) |
| `/scores?view=dora` | What evidence do we hold for each DORA requirement? | Viewer | [DORA](kronika-evidence.md#dora) |
| `/starmap` | What is there, how does it link, and what evidence does each part hold? | Viewer | [Star Map](kronika-evidence.md#star-map) |
| `/topology` | An old link: it opens the Star Map | Anyone | [Topology](kronika-evidence.md#topology) |
| `/dr` | Which target needs its next DR test, and did the last one meet its RTO and RPO? | Viewer | [Disaster recovery](kronika-recovery.md#disaster-recovery) |
| `/incidents` | Which incidents did your tools and a legal entity have, and which test is missing? | Viewer | [Incidents](kronika-recovery.md#incidents) |
| `/incidents/{lei}/{ref}` | What happened in one incident, and is its loop closed? | Viewer (Operator links it) | [Incident](kronika-recovery.md#incident) |
| `/alerts` | Which alerts did my monitoring send, which came during a test, which test do they lead to, and what is expected in the next 7 days? | Viewer (Operator reads the labels and makes a test) | [Alerts](kronika-recovery.md#alerts) |
| `/slos` | Which SLO is met, and how much error budget is left? | Viewer | [SLOs](kronika-recovery.md#slos) |
| `/slos/{id}` | How does one SLO stand, and which runs tested it? | Viewer (Operator edits, Approver decides) | [SLO detail](kronika-recovery.md#slo-detail) |
| `/slos/new` | How do I write a new SLO? | Viewer (Operator saves) | [New SLO](kronika-recovery.md#new-slo) |
| `/experiments` | Which runs are in the lake? | Viewer | [Experiments](kronika-runs.md#experiments) |
| `/experiments/{id}` | What happened in one run? | Viewer | [Experiment detail](kronika-runs.md#experiment-detail) |
| `/runs` | Which runs did the daemon queue, and what state are they in? | Viewer (Operator halts) | [Runs](kronika-runs.md#runs) |
| `/runs/new` | How do I start a run of a registered experiment? | Viewer (Operator starts) | [New run](kronika-runs.md#new-run) |
| `/drafts/{id}` | Who drafted this experiment, why, and what comes next? | Viewer (Operator sees the dry run) | [Draft](kronika-runs.md#draft) |
| `/runs/{id}` | How is one daemon run going, and who approved it? | Viewer (Operator stops, Approver decides) | [Run detail](kronika-runs.md#run-detail) |
| `/author` | Which faults can I use? | Viewer | [Author](kronika-runs.md#author) |
| `/author/new` | How do I write an experiment from a fault? | Viewer (Operator checks it) | [Author](kronika-runs.md#author) |
| `/gamedays` | Which GameDays are there, and which team leads? | Viewer (Operator plans one) | [GameDays](kronika-runs.md#gamedays) |
| `/gamedays/{id}` | How did one GameDay score, and when is its next day? | Viewer (Operator starts a campaign) | [GameDay](kronika-runs.md#gameday) |
| `/approvals` | Which runs wait for an approval? | Viewer (Approver decides) | [Approvals](kronika-runs.md#approvals) |
| `/schedules` | Which runs start on their own, and how often? | Viewer (Operator changes them) | [Schedules](kronika-runs.md#schedules) |
| `/manual` | Which tests run by hand are planned, waiting for sign-off or done? | Viewer (Operator records, Approver signs off) | [Manual](kronika-manual.md#manual) |
| `/logs` | What did the services log? | Viewer | [Logs](kronika-telemetry.md#logs) |
| `/traces` | Which requests were slow? | Viewer | [Traces](kronika-telemetry.md#traces) |
| `/traces/{id}` | Where did one request spend its time? | Viewer | [Trace](kronika-telemetry.md#trace) |
| `/metrics` | How fast does my service answer, where is that heading, and did a test hurt it? | Viewer | [Metrics](kronika-telemetry.md#metrics) |
| `/ask` | What does the lake say to my question? | Viewer | [Ask](kronika-telemetry.md#ask) |
| `/reports` | Which reports can I give an auditor or the board? | Viewer (Operator makes one) | [Reports](kronika-reports.md#reports) |
| `/events` | What happened to the runs, and who did it? | Viewer | [Events](kronika-admin.md#events) |
| `/users` | Who may sign in, with which role and scopes? | Admin | [Users](kronika-admin.md#users) |
| `/webhooks` | Where do run events go? | Admin | [Webhooks](kronika-admin.md#webhooks) |
| `/login` | Who are you? | Anyone | [Login](kronika-admin.md#login) |

The sidebar shows **Users** and **Webhooks** to an admin, and **Schedules**
to an operator and up. It hides no other page.

## The pages of this reference

| Page | What it holds |
|---|---|
| <a id="colours-of-a-run"></a><a id="the-scores"></a><a id="time-ranges"></a><a id="errors-of-the-api"></a><a id="not-on-a-page-yet"></a><a id="theme-and-small-screens"></a>[What every page shares](kronika-shared.md) | The colours of a run, the scores, the time ranges, the errors of the API, the theme |
| <a id="evidence-and-intelligence"></a><a id="overview"></a><a id="resilience"></a><a id="findings-about-recovery"></a><a id="performance"></a><a id="scores"></a><a id="dora"></a><a id="star-map"></a>[Evidence pages](kronika-evidence.md) | Overview, Resilience, Performance, Scores, DORA, Star Map |
| <a id="disaster-recovery"></a><a id="incidents"></a><a id="alerts"></a><a id="slos"></a><a id="slo-detail"></a><a id="new-slo"></a>[Recovery, incidents and SLOs](kronika-recovery.md) | Disaster recovery, Incidents, Alerts, SLOs |
| <a id="experiments-and-runs"></a><a id="experiments"></a><a id="experiment-detail"></a><a id="runs"></a><a id="new-run"></a><a id="run-detail"></a><a id="author"></a><a id="gamedays"></a><a id="approvals"></a><a id="schedules"></a>[Experiments and runs](kronika-runs.md) | Experiments, Runs, Author, GameDays, Approvals, Schedules |
| <a id="manual"></a><a id="record-a-dr-exercise"></a><a id="cite-a-requirement"></a><a id="record-a-tlpt"></a><a id="plan-an-exercise"></a><a id="when-a-plan-is-overdue"></a><a id="when-a-dr-test-is-overdue"></a><a id="sign-off-a-record"></a><a id="attach-a-file"></a><a id="verify-the-audit-trail"></a><a id="from-the-command-line"></a>[Manual evidence](kronika-manual.md) | Record, plan, sign off and verify tests run by hand |
| <a id="telemetry-explorers"></a><a id="logs"></a><a id="traces"></a><a id="metrics"></a><a id="ask"></a>[Telemetry explorers](kronika-telemetry.md) | Logs, Traces, Metrics, Ask |
| <a id="reports-and-administration"></a><a id="reports"></a><a id="quick-digests"></a><a id="executive-digest-r1"></a><a id="game-day-report-r3"></a><a id="dr-test-report-r4"></a><a id="dr-exercise-report-r5"></a><a id="testing-year-report-r6"></a><a id="evidence-pack-r2"></a>[Reports](kronika-reports.md) | The six reports and the quick digests |
| <a id="events"></a><a id="users"></a><a id="webhooks"></a><a id="login"></a>[Administration](kronika-admin.md) | Events, Users, Webhooks, Login |

## How this reference is checked

`scripts/check-kronika-pages.py` runs in CI. It reads this page and every
page of the table above, and fails when:

| It finds | Example |
|---|---|
| A page of the app with no row here | A new route folder with a `+page.svelte` |
| A row whose page has no block for its route | The row of `/ask` links a page with no `Route /ask` |
| A role here that is not the role of the route table | **Viewer** for `/users`, which reads `GET /api/users` (Admin) |
| A call of a page that its block does not list, or a listed call it does not make | The Overview calls `GET /api/overview` |
| An endpoint in the table of a block that its **API** line does not list | A table names `GET /api/risks` that the page does not call |
| A run ending in the wrong colour row | `halted` in the grey row |

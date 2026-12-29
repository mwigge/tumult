---
title: "Tutorial: from an alert to a passed test"
parent: Send telemetry
grand_parent: Guides
nav_order: 6.5
summary: "Six steps with a picture each, in the demo: an incident comes in, Tumult suggests a test, you start it, approve it and see it pass"
---

# From an alert to a passed test

Last night the database was down. Would your system cope next time? In six
steps you find out, in the demo, on your own machine. It takes about ten
minutes, most of it the first start.

![From an alert to a passed test: an alert or an incident goes through a fixed table to a suggested test. You read it, start it and approve it. The run passes. When the alert fires again, the test returns](../images/3.0/diagrams/flow-alert-to-test.svg)

## Start the demo

You need [what the install needs](../get-started/index.md). In the `tumult`
folder:

```bash
COMPOSE_PROFILES=incident-stand-ins make demo
```

Open <http://localhost:14318/> and sign in as `admin` with the password `admin`.

The demo starts a small server of ours in the place of PagerDuty and
incident.io. Its incidents are made up, and every page says so.

## 1. Something went wrong

Open **Incidents**. PagerDuty says that `demo-postgres` is down. The incident is
open, and its last column has a test.

<!-- Screenshot to come: docs/images/3.1.4/screenshots/incidents-tools.png, the incidents of two tools: one is open and leads to a test, and two are over. -->

An alert works the same way. Do you want to send one too? See
[Send an alert to the demo](#send-an-alert-to-the-demo).

## 2. Tumult suggests a test

Open **Resilience**. The suggestion is at the top: what the test does, and when it
passes. It repeats what went wrong. It does not say what the cause was.

<!-- Screenshot to come: docs/images/3.1.4/screenshots/suggested-tests.png, the suggested test at the top of Resilience: stop demo-postgres without warning, and start it again after 2 seconds. -->

## 3. Read what it does

Press **See the test**. You read each step, why Tumult suggests it, and what may
feel it. Nothing is kept and nothing starts.

<!-- Screenshot to come: docs/images/3.1.4/screenshots/suggested-test.png, the page of a suggested test: when it passes, the button Start this test, why, and what it does step by step. -->

## 4. Start it

Press **Start this test**. The run now waits. Nothing happens to the database
before a person approves it.

<!-- Screenshot to come: docs/images/3.1.4/screenshots/test-asked.png, the page of the run that waits: it says who may approve it and what the run plans to touch. -->

## 5. Approve it

Go down to **Approval chain**, write a short note and press **Approve**. The demo
is not production, so you may approve your own run. In
[production](../architecture/runs-and-approvals.md#who-may-approve-a-run)
another person does.

<!-- Screenshot to come: docs/images/3.1.4/screenshots/test-approve.png, the approval chain of the run with a note and the buttons Approve, Reject and Break glass. -->

## 6. It passed

The run stops the database, starts it again and looks at it all the time. After
about 20 seconds the page says **passed**.

<!-- Screenshot to come: docs/images/3.1.4/screenshots/story-passed.png, the page of the finished run: passed, with its times and what it touched. -->

The panel **Impact** says how long the database was away, of how long it had.

<!-- Screenshot to come: docs/images/3.1.4/screenshots/story-impact.png, the panel Impact: the database was back in time, and what each check read before the fault, at its highest and at the end. -->

The suggestion is gone from **Resilience**. When the database goes down again, it
comes back.

| It says | It means | What to do |
|---|---|---|
| passed | The service was back in time | Nothing. [Run it on a timer](scheduling.md) if you like |
| halted | It was not back in time, and Tumult undid the fault | Mend the service, then run the test again |
| failed | A step did not work, so the test shows nothing | Read the first step on the page |

## Send an alert to the demo

The demo takes alerts as your own Tumult does. In the `tumult` folder:

```bash
URL=http://localhost:14318
ADMIN=$(sed -n 's/^KRONIKA_BOOTSTRAP_TOKEN=//p' .env)
TOKEN=$(curl -s -X POST "$URL/api/tokens" \
  -H "Authorization: Bearer $ADMIN" -H "Content-Type: application/json" \
  -d '{"name": "try-alerts", "kind": "alerts", "environment": "demo"}' |
  sed 's/.*"token":"\([^"]*\)".*/\1/')

curl -X POST "$URL/api/alerts/alertmanager" \
  -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" \
  -d '{"version": "4", "status": "firing", "alerts": [{
        "status": "firing",
        "labels": {"alertname": "PostgresqlDown", "service": "demo-postgres"},
        "annotations": {"summary": "demo-postgres does not answer"},
        "startsAt": "'"$(date -u +%Y-%m-%dT%H:%M:%SZ)"'",
        "fingerprint": "0123456789abcdef"}]}'
```

Open **Alerts**. The alert is there with **See the test**. It tells of the same
trouble as the incident, so there is still one suggestion, and it counts both.

<!-- Screenshot to come: docs/images/3.1.4/screenshots/alerts.png, the page Alerts: a line for the receiver and for each connector, then the alerts with the run they came during and the test they lead to. -->

## Now with your own tools

| You have | Do this |
|---|---|
| SigNoz, Grafana, Dynatrace, PagerDuty or incident.io | [Connect Tumult to your tools](../operate/connect-your-tools.md) |
| Alertmanager, or a Grafana that can send a webhook | [Receive alerts](receive-alerts.md) |
| Questions on which alert leads to which test | [From an alert to a test](alert-to-test.md) |

To take the stand-ins away again: `COMPOSE_PROFILES= make demo`.

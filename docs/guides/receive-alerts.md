---
title: Receive alerts
parent: Send telemetry
grand_parent: Guides
nav_order: 7
summary: "Take the alerts of Alertmanager or Grafana, and see how fast your monitoring saw a test"
---

# Receive alerts

Send the alerts of Alertmanager or Grafana to Tumult too. It suggests a test for
them, and says how many seconds after a fault your monitoring saw it.

```mermaid
flowchart TD
    accTitle: What Tumult does with an alert
    accDescr: Alertmanager or Grafana sends an alert with a token for alerts. Tumult keeps one row for it. When it is on the service of a run and after its fault, it counts as noticed in that run, and the run shows the time to detect. Otherwise it is an alert of its own, and can lead to a suggested test.
    A[Alertmanager or Grafana] -->|token for alerts| R[tumultd]
    R --> T[(alert_events)]
    T --> Q{On the service of a run,<br/>after its fault?}
    Q -->|yes| D[Time to detect,<br/>on the page of the run]
    Q -->|no| P[An alert of its own:<br/>a suggested test]
```

Tumult only listens. It never calls your Alertmanager or Grafana, never opens
a link in an alert, never writes a silence and never starts a test. What it does is
[suggest a test](alert-to-test.md) that repeats the alert.

> Do you have SigNoz or Grafana? Tumult can read its alerts with a key, with no
> webhook: see [Connect Tumult to your tools](../operate/connect-your-tools.md).
> An alert that comes both ways is one alert.

![The page Alerts: a line for the receiver and for each connector, then the alerts with the run they came during and the test they lead to](../images/3.1.4/screenshots/alerts.png)

## What is only expected

Above the list, the panel **Expected in the next 7 days** names each service
that is expected to pass the limit of its SLO, and the test to run before that.

| | An alert in the list | A row in the panel |
|---|---|---|
| What it is | Your tool sent it, or Tumult read it there | A [forecast](odd-behaviour.md#the-next-seven-days) by Tumult, marked **Expected** |
| When it ends | When the tool says so | When the numbers no longer say it |
| Filters that count | All | Service and environment |
| How sure | It happened | Not measured on real numbers yet. [How sure a warning is](odd-behaviour.md#how-sure-a-warning-is) |

With nothing expected there is one line in its place. It says how many
services Tumult looked at, or what is missing. No warning does not mean that all
is well.

## 1. Make a token for alerts

Sign in to Krönika as an admin, open **Users**, and make a token. Choose
**alerts** under **For**, and name the one environment its alerts are of, such
as `staging`. Or use the API:

```bash
curl -X POST "$TUMULT_DAEMON_URL/api/tokens" \
  -H "Authorization: Bearer $TUMULT_DAEMON_TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"name": "alertmanager", "kind": "alerts", "environment": "staging"}'
```

![The tokens on the page Users: one of them is for alerts, of one environment](../images/3.1.4/screenshots/users-alert-token.png)

The answer shows the token once. It opens the route for alerts and nothing
else, and it does not expire unless you ask for it.

Two environments need two tokens. A token stops when it is revoked, and also
when its owner is disabled, gets a new password, or may no longer act in that
environment. A user made for this alone keeps it apart from your own password.

## 2. Connect the sender

### Alertmanager

Save the token in a file that only Alertmanager reads, then add these lines to
`alertmanager.yml` and reload it. The page **Alerts** shows the same lines with
your own address.

```yaml
route:
  routes:
    - receiver: tumult
      continue: true          # the routes after this one still get the alert

receivers:
  - name: tumult
    webhook_configs:
      - url: https://tumult.example.com/api/alerts/alertmanager
        send_resolved: true   # so that an alert also ends in Tumult
        max_alerts: 1000
        http_config:
          authorization:
            type: Bearer
            credentials_file: /etc/alertmanager/tumult-token
```

Put the route first. When one Alertmanager serves more environments, add a
matcher to the route, such as `matchers: ['environment="staging"']`, and one
receiver for each environment.

![The page Alerts before the first alert: the lines to copy into alertmanager.yml, with the address of this Tumult](../images/3.1.4/screenshots/alerts-connect.png)

Mimir sends the same message.

### Grafana

Under **Alerting**, **Contact points**, add a contact point:

| Field | Value |
|---|---|
| Integration | Webhook |
| URL | `https://tumult.example.com/api/alerts/alertmanager` |
| HTTP method | POST |
| Authorization header, scheme | `Bearer` |
| Authorization header, credentials | The token |
| Max alerts | `1000` |
| Disable resolved message | Off |
| Custom payload | Empty |

Then name the contact point in your notification policy. The test button of
Grafana sends an alert that never ends, so it stays open on the page.

No rule yet? Copy one from [Warn before a limit is reached](warn-before-a-limit.md).

## 3. See that it works

Open **Alerts** in Krönika. The line **Receiver** says how it is:

| State | Meaning | What to do |
|---|---|---|
| `off` | There is no token for alerts | Make one, see above |
| `unknown` | There is a token, and no alert came yet | Send a test alert |
| `up` | Alerts come in. The line says when the last one came | Nothing |
| `degraded` | The last message could not be stored | Read the log of `tumultd`. The sender tries again |

When nothing arrives, look at the log of the sender for the answer of Tumult:

| Answer | Why | What to do |
|---|---|---|
| 400 | The message has another form, such as a custom payload, or no alert in it can be read | Remove the custom payload |
| 401 | The token is wrong, revoked, or of another kind | Make a token for alerts |
| 403 | The alerts name another environment than the token | Send them with the token of their environment |
| 413 | The message is over 4 MiB | Set `max_alerts`, or make smaller groups |
| 503 | Tumult is busy, or could not store the alerts | Nothing: the sender tries again |

Alertmanager tries again after a 5xx only. After any other error it drops the
message, so mend a 4xx soon.

## What Tumult keeps

One alert is one row of
[`alert_events`](../reference/lake/telemetry.md#alert_events), from its start
to its end.

| Field | Where it comes from |
|---|---|
| Source | `alertmanager` for version 4 of the message, `grafana` for version 1, and `grafana`, `signoz` or `dynatrace` when a connector finds the alert there |
| Environment | The token, never the alert |
| Service | The first of these labels that is there: `service_name`, `service`, `deployment`, `container`, `job` |
| Name, severity | The labels `alertname` and `severity` |
| Summary | The annotation `summary` |
| Start | `startsAt`, by the clock of the sender |
| End | `endsAt` of the message that says `resolved` |
| First and last notice, and how many | When the messages reached Tumult |
| What the source sent | At most 40 labels, the annotations `description` and `runbook_url`, and the link to the rule |

| What happens | In Tumult |
|---|---|
| The alert repeats | One more notice of the same row |
| It fires again | A new start, so a new row |
| Alertmanager lost it and found it again | It has the start it had, and its row is open again |
| `max_alerts` cut the group | Tumult counts the alerts that are missing, and cannot name them |
| Its time cannot be right: before the year 2000, or more than 5 minutes ahead of the clock of Tumult | It is left out |

### Set the labels

| Setting of `tumultd` | Default |
|---|---|
| `KRONIKA_ALERT_SERVICE_LABELS` | `service_name,service,deployment,container,job` |
| `KRONIKA_ALERT_ENVIRONMENT_LABELS` | `environment,env,deployment_environment,deployment_environment_name` |

A dot in the name of a label reads as `_`, so `service.name` is `service_name`.
When a label of the second list names another environment than the token, the
alert is left out. Do your labels say `production` where Tumult says `prod`?
Set the second one to an empty value, and the token alone decides.

### Text from outside

The text of an alert is data of another tool. Tumult cuts it to a length, takes
out hidden characters, and shows it as text.

| Who | Reads |
|---|---|
| Viewer | The name, the service, the summary and the times |
| Operator and up | The labels and the description too |
| An agent over MCP | Only the names of the alerts that led to a suggested test, in a field for text from outside |
| The page **Ask** | None |
| Nobody | The value of a label whose name holds `password`, `secret`, `token` or `apikey`: it is not kept |

## Alerts during a test

An alert counts as noticed in a run when all of these hold:

| Rule | Why |
|---|---|
| Its service is the target system of the run, by the same name | Tumult does not guess |
| Its environment is the environment of the run | |
| It started after the fault of the run | An alert from before has another cause |
| It started no later than 5 minutes after the run ended | A rule waits for its `for:` before it fires |

The fault is the first action of the method. When two runs fit, the one whose
fault came last counts. The run must be in the lake, so an alert shows its run
once the run has ended.

The page of the run then has the panel **Detection** with the time to detect: from
the fault to the start of the first alert.

![The panel Detection of a run: the time to detect, and the alert that came](../images/3.1.4/screenshots/run-detection.png)

It is not a finding, and it changes no score. When no alert came, the panel says
that too, so you can check the rule.

The service and the time are all that link an alert to a run. An alert with
another cause can fire in the same minutes. Check that the alert is about the
fault before you call it detected.

Example: a run stops the database of `checkout` at 11:06:00. The rule of
`CheckoutSlow` has `for: 30s`, and the alert starts at 11:06:42. The page says
**Time to detect: 42.0s**.

## Watch the receiver

| Metric on `/metrics` | Labels |
|---|---|
| `tumultd_alert_messages_total` | `result`: `stored`, `refused` (a fault of the sender), `busy`, `failed` |
| `tumultd_alerts_not_kept_total` | none: alerts left out by Tumult, or cut out by the sender |

The SLI of the receiver is the share of messages that were stored, without the
refused ones. A good start is 99.9 % over 28 days:

```text
sum(rate(tumultd_alert_messages_total{result="stored"}[1h]))
/ sum(rate(tumultd_alert_messages_total{result!="refused"}[1h]))
```

Tumult takes 8 messages at once and 10 000 alerts a minute. Over that it answers
503, and the sender tries again.

## Read them with the API

```bash
curl -H "Authorization: Bearer $TUMULT_DAEMON_TOKEN" \
  "$TUMULT_DAEMON_URL/api/alerts?state=open&environment=staging"
```

Every field and filter is in the
[HTTP API](../reference/http-api.md#star-map-scores-and-risks). Alerts are kept
as long as the other telemetry, and travel with the
[portable archive](data-portability.md#portable-archive).

## What was tested

The tests post messages in the form of Alertmanager 0.35 and of Grafana, written
after their source and documentation, to a real daemon with a real lake.

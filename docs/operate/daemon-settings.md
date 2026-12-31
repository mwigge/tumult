---
title: Daemon settings and health
parent: Operate
nav_order: 2
summary: "Every setting of tumultd, its health endpoints, metrics and alerts"
---

# Daemon settings and health

The settings `tumultd` reads at start, and how to check that it is healthy:
its probes, its metrics and the alerts worth setting.

```mermaid
flowchart TD
  accTitle: How tumultd is watched
  accDescr: Kubernetes probes call healthz and readyz on tumultd. Prometheus scrapes its metrics endpoint and raises alerts when a daemon task dies, webhook events are lost, runs fail or schedules stall.
  k8s["Kubernetes probes"] -->|"GET /healthz, GET /readyz"| daemon["tumultd :4318"]
  prom["Prometheus"] -->|"GET /metrics"| daemon
  prom --> alerts["Alerts: daemon task died,<br/>webhook loss, run failures, schedule stall"]
```

## Settings

Each setting is an environment variable. A tick, count or budget that is not
a whole number above 0 falls back to its default.

| Setting | Default | What it does |
|---|---|---|
| `TUMULTD_RUN_CONCURRENCY` | `2` | Runs that execute at the same time. Each run injects real faults. |
| `TUMULTD_RUN_QUEUE_DEPTH` | `32` | Runs that may wait for a worker. One more is refused with HTTP 429. |
| `TUMULTD_APPROVAL_SWEEP_S` | `60` | Seconds between sweeps that end lapsed `pending_approval` runs. |
| `TUMULTD_SCHEDULE_TICK_S` | `30` | Seconds between scheduler ticks. A schedule interval must be 60 seconds or more. |
| `TUMULTD_WEBHOOK_TICK_S` | `15` | Seconds between webhook dispatcher ticks. |
| `TUMULTD_WEBHOOK_MAX_ATTEMPTS` | `5` | Failing ticks of one endpoint before its pending events go to `webhook_dead_letters`. |
| `TUMULTD_WEBHOOK_ENDPOINT_BUDGET_S` | `120` | Time one endpoint may take per tick. A hung receiver is retried later; the others go on. |
| `TUMULTD_GAMEDAY_TICK_S` | `15` | Seconds between GameDay supervisor ticks. |
| `TUMULTD_RUN_RETENTION_DAYS` | `0` | Must stay `0`: automatic deletion is off. Any other value stops the start. |
| `TUMULTD_RUN_RETENTION_TICK_S` | `3600` | Seconds between retention sweeps. |
| `TUMULT_ENVIRONMENT` | unset | Where this daemon runs, such as `demo`, `dev` or `production`. In production another person than the one who asked approves a run; so it is when this is unset, unless a line in the bindings file names the environment of the plan. A production name also stops the [install of packages](../security/install-programs.md) by a run. It goes on each [log line](../guides/logging.md) of the daemon. It does not say where a run belongs: a run is filed under the environment of its plan, else under the one it was asked for in. The daemon logs the name at the start, in `daemon.starting`, and warns with `environment.not_clear` when it does not say whether it is production. See [who may approve a run](../architecture/runs-and-approvals.md#who-may-approve-a-run). |
| `TUMULT_PRODUCTION_ENVIRONMENTS` | unset | Names of environments that count as production although nothing in them says so, with commas between them: `customer-a,customer-b`. In any case, and exact otherwise. It counts for the risk tier, for who may approve and for package installs. A list that cannot be read stops the start. |
| `TUMULTD_EXECUTION_BINDINGS` | next to the database | The bindings file. When it is set, the daemon never writes the file, and nobody can allow a test in Krönika; see [Execution bindings](../guides/execution-bindings.md). |
| `TUMULT_TOOL_POLICY` | unset | The tool policy file of the operator: what a run may start besides the tools Tumult provides. The flag `--tool-policy <FILE>` of `tumultd serve` names it too, and wins. It is read when `/etc/tumult/tools.toon` is not there. With both there, or with a named file that is missing, the daemon does not start. See [The tool policy file](../security/tool-policy-file.md). |
| `TUMULT_CONNECTORS_FILE` | unset | The file that names the tools Tumult connects to, such as SigNoz and Grafana. `tumult connector` reads it too. A file that cannot be taken gives no connector, and the daemon still starts. See [Connect Tumult to your tools](connect-your-tools.md). |
| `TUMULTD_FORECAST_URL` | unset | The forecast service, an `http` or `https` URL; another value stops the start before the daemon binds an address. Unset uses the built-in model. See [Turn on Timestral](../guides/turn-on-timestral.md). |
| `TUMULTD_FORECAST_COOLDOWN_S` | `30` | Seconds the daemon skips a forecast service that failed. `0` asks it each time. An invalid value keeps the default. |

For labs and tests only, never in production:

| Setting | Default | What it does |
|---|---|---|
| `TUMULTD_WEBHOOK_ALLOW_INSECURE` | off | `1` or `true` allows `http://` webhook URLs. |
| `KRONIKA_DEMO_SIGN_IN` | off | `1` gives the sign-in of the demo: a password may be short, and nobody has to change it. It works with `TUMULT_ENVIRONMENT=demo` only; with another name, or none, the daemon does not start. The daemon warns with `auth.demo_sign_in` at the start. See [the sign-in of the demo](../security-assessment.md#the-sign-in-of-the-demo). |
| `TUMULTD_WEBHOOK_ALLOW_LOCAL` | off | `1` or `true` turns off the [webhook address rule](#webhook-addresses): loopback, private and link-local addresses are allowed, cloud metadata too. |

The first start of an empty database can take `KRONIKA_BOOTSTRAP_ADMIN_PASSWORD`
(12 characters or more) and `KRONIKA_BOOTSTRAP_TOKEN` (`kro_` and 20
characters or more). Both are ignored once a user exists. The `admin` user
it makes must change the password at the first sign in; the bootstrap token
keeps working through that first change. This works in production, as
`tumultd create-admin` does. Remove both settings once you have your own
users.

### Listeners and the lake

| Setting | Default | What it does |
|---|---|---|
| `KRONIKA_OTLP_HTTP_ADDR` | `127.0.0.1:4318`, or `0.0.0.0:4318` with `KRONIKA_INGEST_TOKEN` | The HTTP listener: the API, the web UI, the health endpoints and OTLP/HTTP. A value that is not `host:port` stops the start. For port 0, here or for gRPC, the system picks a free port, and the log line `daemon.listening` names it. |
| `KRONIKA_OTLP_GRPC_ADDR` | `127.0.0.1:4317`, or `0.0.0.0:4317` with `KRONIKA_INGEST_TOKEN` | The OTLP/gRPC and OTel-Arrow listener. |
| `KRONIKA_INGEST_TOKEN` | unset | The bearer token that OTLP senders must send. Without it, a listener on an address that is not loopback stops the start. |
| `KRONIKA_TLS_CERT`, `KRONIKA_TLS_KEY` | unset | PEM files. Set both, and both listeners serve TLS. |
| `TUMULT_LAKE_PATH` | `~/.tumult/lake.duckdb` | The lake. `KRONIKA_DB` is its old name: it is read only when `TUMULT_LAKE_PATH` is unset, and it logs a warning. |
| `KRONIKA_RETENTION_DAYS` | `0` | Must stay `0`, as `TUMULTD_RUN_RETENTION_DAYS` must. |
| `KRONIKA_LAKE_INTERVAL`, `KRONIKA_LAKE_DIR` | `24h`, and a `lake` folder next to the lake | The [portable archive](../guides/data-portability.md#portable-archive). |

The listeners, TLS and the ingest token are on
[Production deployment](../guides/production-deployment.md). The limits of
the gRPC and OTel-Arrow ingest (`KRONIKA_GRPC_*` and `KRONIKA_OTAP_*`) are
on the [telemetry reference](../guides/telemetry-reference.md#ingest-limits).
The `KRONIKA_ENTITY_*` settings are on
[Entity events](../guides/entity-events.md).

### Org file, scores and approvals

| Setting | Default | What it does |
|---|---|---|
| `KRONIKA_ORG_FILE` | `org.yaml` next to the lake | The org tree, the function register and the score parameters. See [DORA score](../guides/dora-score.md). |
| `KRONIKA_REGISTER_RELOAD_INTERVAL` | `60s` | How often the daemon reads the org file again. |
| `KRONIKA_SCORE_SNAPSHOT_INTERVAL` | `24h` | How often the daemon stores the DORA status of the day. |
| `KRONIKA_SCORE_CACHE_TTL` | `5` | Seconds a score answer is kept. `0` turns the cache off. A value that is not a whole number keeps the default and logs a warning. |
| `KRONIKA_SCORE_PROOF_DAYS` | off | `1` or `true` counts the past days that the proof tool of the DORA score stored. For proofs only, never in production: every score answer then says that proof days are in use. |
| `KRONIKA_MANIFESTS_DIR` | unset | A folder of Kubernetes manifests for the [Star Map](../guides/star-map-files.md#workloads) and the score. |
| `KRONIKA_AUTOPILOT_POLICY` | unset | The [autopilot](../guides/autopilot.md) policy file. Its limits also hold the approval of a tier T3 run. When it is unset, one admin approves a T3 run. When the file does not load, no approval can release a T3 run. See [Runs and approvals](../architecture/runs-and-approvals.md#what-can-still-hold-a-t3-approval). |

### Alerts of other tools

| Setting | Default | What it does |
|---|---|---|
| `KRONIKA_ALERT_SERVICE_LABELS` | `service_name,service,deployment,container,job` | The labels that name the service of an alert, the first one that is there counts. See [Receive alerts](../guides/receive-alerts.md#set-the-labels). |
| `KRONIKA_ALERT_ENVIRONMENT_LABELS` | `environment,env,deployment_environment,deployment_environment_name` | The labels that name its environment. An alert of another environment than its token is left out. Empty turns this check off. |

### Reports and questions

| Setting | Default | What it does |
|---|---|---|
| `KRONIKA_METRICS_DIR` | `metrics`, in the folder tumultd starts in | The metric definitions of the quick digests, of `GET /report?metric=` and of `tumultd report --metric`. |
| `KRONIKA_REPORT_INTERVAL` | off | Writes a digest of the metrics on this interval, such as `30m`, `1h` or `1d`, into the `reports` folder next to the lake. `0` or `off` turns it off. A value it cannot read turns it off too, and logs `report.interval.invalid`. |
| `KRONIKA_LLM_BASE_URL` | `http://localhost:11434/v1` | A model API in the OpenAI form, such as Ollama. The Ask page sends it each question that is not one of its own, and a scheduled digest asks it for a summary. |
| `KRONIKA_LLM_MODEL` | `qwen2.5:7b` | The model to ask. |
| `KRONIKA_LLM_API_KEY` | unset | The key, sent as a bearer token. Empty means no key. |

With no model that answers within 30 seconds, the Ask page answers only its
own questions, and a digest has no summary. Nothing else needs the model.

## Webhooks

A webhook sends the events of runs from the daemon to a URL. An admin
makes one on the Webhooks page, or with `POST /api/webhooks`
`{"name", "url", "events"}`. The answer holds the secret of the webhook
once: keep it to check the signatures. The URL must be `https://`.

### What a webhook sends

Every 15 seconds (`TUMULTD_WEBHOOK_TICK_S`), the daemon sends each new
event to each webhook that is on: one `POST` per event, with a JSON body.
A new webhook gets only the events that come after it is made.

```json
{
  "event": "passed",
  "run_id": "<run id>",
  "at_ns": 1796401282290912820,
  "actor": "alice",
  "detail": null
}
```

- `event` names a step of the audit trail of a run, the same as on the
  Events page. A step that sets the state of a run has the name of the
  state it ended in, such as `passed`, `deviated`, `failed`, `aborted`,
  `rejected` or `expired`.
- These are all the event names: `enqueued`, `requested`,
  `requested_context`, `request_changed`, `approved`, `approval_voided`,
  `gate_veto`, `agent_refused`, `overridden`, `dispatch_queued`, `dispatch_refused`,
  `validating`, `consumed`,
  `started`, `campaign_started`, `stop_requested`, `stopping`,
  `execution_failed`, `orphan_detected`, `rollback_started`,
  `rollback_tools_changed`, `files_bound_again`, `packages_installed`,
  `under_operator_entries`, `method_started`, `through_agent`, `allowed_test`,
  `rollback_retry_requested`, `rollback_closed`,
  `rollback_completed`, `rollback_failed`, `rollback_pending`, `passed`,
  `deviated`, `failed`, `aborted`, `rejected` and `expired`.
- `events` of the webhook keeps only the names it lists. An empty list
  sends every event. A name not in the list above is refused with a 422
  that lists the known names; `GET /api/webhooks` gives them as
  `known_events`, and the Webhooks page shows them under the form.
- `actor` is who made the step, or `null`. `detail` is text or `null`;
  for some events, such as `requested_context`, the text is JSON.

### Check the signature

Each request has three headers:

| Header | Value |
|---|---|
| `X-Tumult-Signature` | `sha256=` and the HMAC-SHA256 of the body, in hex, with the secret as the key |
| `X-Tumult-Timestamp` | The time it was sent, in unix seconds |
| `X-Tumult-Signature-V2` | `sha256=` and the HMAC-SHA256 of the timestamp, a `.` and the body |

Check the V2 signature on the raw body, and refuse a timestamp more than 5
minutes from your clock, so that nobody can send a copy again later.
Compare in constant time:

```python
import hashlib, hmac, time

def from_tumult(secret: str, body: bytes, timestamp: str, signature_v2: str) -> bool:
    if abs(time.time() - int(timestamp)) > 300:
        return False
    signed = timestamp.encode() + b"." + body
    expected = "sha256=" + hmac.new(secret.encode(), signed, hashlib.sha256).hexdigest()
    return hmac.compare_digest(expected, signature_v2)
```

### Retries and dead letters

Answer with a `2xx` status. Any other answer, a redirect too, is a failed
delivery, and so is no answer. The daemon keeps the event and tries again
on a later tick, waiting longer each time. After
`TUMULTD_WEBHOOK_MAX_ATTEMPTS` failing ticks (5 by default), the events it
could not deliver go to the table `webhook_dead_letters`, with the reason
in `error`, and `tumultd_webhook_dead_letters_total` counts them. The
audit trail of each run still holds every event, so you can send them
again from `run_audit`.

### Webhook addresses

So that a webhook cannot reach the daemon's own machine or network, it may
not reach these addresses:

| Kind | IPv4 | IPv6 |
|---|---|---|
| Loopback | `127.0.0.0/8` | `::1` |
| Unspecified | `0.0.0.0` | `::` |
| Private | `10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16` | `fc00::/7` |
| Link-local, cloud metadata too | `169.254.0.0/16` | `fe80::/10` |

An IPv4 address written as IPv6, such as `::ffff:10.0.0.4`, counts as the
IPv4 address.

When the rule is checked:

- **Create, and turn on.** `POST /api/webhooks` and
  `POST /api/webhooks/{id}/enable` with `"enabled": true` check the URL as
  written. An address in the URL must be allowed. The name `localhost`, and
  a name that ends in `.localhost`, are refused. Other names are not looked
  up here. A refused URL gets HTTP 400 with the reason. Turning a webhook off
  is always allowed.
- **Each delivery.** The daemon checks the URL again. Then it looks up the
  name and checks every address it gets. One refused address stops the
  delivery. The connection goes only to an address that was checked: there
  is no second lookup.
- **No proxy.** Deliveries go straight to the receiver. They do not use
  `HTTPS_PROXY`, `HTTP_PROXY` or `ALL_PROXY`, because a proxy would look up
  the name itself.
- **No redirects.** A webhook does not follow a redirect. A `3xx` answer is
  a failed delivery.

A refused delivery is retried like any other failed delivery. After
`TUMULTD_WEBHOOK_MAX_ATTEMPTS` failing ticks, its events go to
`webhook_dead_letters`, with the reason in the `error` column. The webhook
itself stays: turn it off or delete it.

With `TUMULTD_WEBHOOK_ALLOW_LOCAL` set, no address is checked and a proxy
from the environment is used, as before. Redirects are still not followed.

## Clients of a TLS daemon

With `KRONIKA_TLS_CERT` and `KRONIKA_TLS_KEY` set, clients use `https://`
and trust the system store. For a certificate from a private CA, the
clients read these settings, not the daemon:

| Setting | Default | What it does |
|---|---|---|
| `TUMULT_DAEMON_CA_FILE` | unset | A PEM file of CA certificates that the CLI trusts for `TUMULT_DAEMON_URL`, as well as the system store. A file it cannot read, or one with no certificate, fails the request and says why. |
| `OTEL_EXPORTER_OTLP_CERTIFICATE` | unset | A PEM file of CA certificates that the exporters trust for an `https` `OTEL_EXPORTER_OTLP_ENDPOINT`, in place of the system store. A file it cannot use stops the export with a warning that says why. |

The steps are in [Clients of a TLS daemon](../guides/production-deployment.md#clients-of-a-tls-daemon).

## Health endpoints

Three endpoints on the HTTP listener. They need a Viewer token once the
store has users; with no users yet they answer anyone.

| Endpoint | Answers 200 when |
|---|---|
| `GET /healthz` | Liveness: the writer answers and the store answers a query. |
| `GET /readyz` | Readiness: liveness, the schema is current, and the supervisor has ticked. |
| `GET /metrics` | Always: the counters below in Prometheus text. |

`/readyz` answers with JSON. `schema` is the schema version of the lake
(see [the lake and its upgrades](lake.md)),
`engine` the DuckDB version that has it open, and `storage` the storage format
of the lake file. `v2.0.0+` is a file that needs DuckDB 2.0.0 or later. A lake
created by an older engine keeps its older format.

```json
{"status": "ready", "schema": 38, "engine": "v2.0.0", "storage": "v2.0.0+"}
```

A failing check answers 503 with the reason. Kubernetes HTTP probes count 401
as a failure, so use an exec probe that sends the token, as
`deploy/k8s/tumultd.yaml` does. A browser that asks for `text/html` on
`/metrics` gets the web UI's Metrics page instead.

## Metrics

| Metric | Type | Meaning |
|---|---|---|
| `tumultd_runs_started_total` | counter | Runs that began to execute. |
| `tumultd_runs_completed_total` | counter | Runs that ended with their journal stored, whatever their outcome. |
| `tumultd_runs_failed_total` | counter | Runs the daemon could not carry out: a refused dispatch, a plan that did not validate, a runner error. |
| `tumultd_webhook_deliveries_succeeded_total` | counter | Webhook events delivered. |
| `tumultd_webhook_deliveries_failed_total` | counter | Deliveries that failed and will be retried. |
| `tumultd_webhook_dead_letters_total` | counter | Events given up on: lost for the receiver. |
| `tumultd_schedule_fires_total` | counter | Schedule fires. |
| `tumultd_malformed_entity_ids_total` | counter | Resources that came in with a malformed `ict.entity.id`. |
| `tumultd_score_snapshots_skipped_total` | counter | Daily score snapshots not stored because the org file was refused. |
| `tumultd_alert_messages_total` | counter | Messages of [alerts](../guides/receive-alerts.md#watch-the-receiver) from other tools, by `result`: `stored`, `refused`, `busy` or `failed`. |
| `tumultd_alerts_not_kept_total` | counter | Alerts left out of a message by Tumult or by the sender. |
| `tumultd_connector_tries_total` | counter | Tries of a [connector](what-connectors-read.md#watch-a-connector) to do one thing, by `connector`, `feed` and `result`: `good` or `failed`. Only there with a connector. |
| `tumultd_connector_last_good_ns` | gauge | The last good try since the start, by `connector` and `feed`, in epoch nanoseconds. |
| `tumultd_active_campaigns` | gauge | GameDay campaigns in progress. |
| `tumultd_supervisor_last_tick_ns` | gauge | The last supervisor heartbeat, in epoch nanoseconds. |

The six `tumultd_entity_*` metrics are on
[Entity events](../guides/entity-events.md#metrics).

```yaml
scrape_configs:
  - job_name: tumultd
    metrics_path: /metrics
    scheme: https                  # or http behind your TLS proxy
    bearer_token: <viewer-token>
    static_configs:
      - targets: ["tumultd.internal:4318"]
```

## Alerts

Chaos runs fail on purpose, so alert on rates, not on one failure.

| Alert | Rule | Level |
|---|---|---|
| Daemon task died | `time() - tumultd_supervisor_last_tick_ns / 1e9 > 120`, or `/readyz` failing for 2 minutes | page |
| Webhook events lost | `increase(tumultd_webhook_dead_letters_total[15m]) > 0` | page |
| Webhook failures | failed over all deliveries above 0.1 for 30 minutes | warn |
| Run failures | `rate(tumultd_runs_failed_total[1h]) / rate(tumultd_runs_started_total[1h]) > 0.25` for an hour | warn |
| A connector is behind | `time() - tumultd_connector_last_good_ns{feed!="metrics"} / 1e9 > 3600` | warn |
| Schedules stalled | `rate(tumultd_schedule_fires_total[1h]) == 0` while schedules are enabled | warn |

After webhook loss, replay the events from `run_audit` once the receiver is
back. After run failures, check whether the daemon failed (approval, start)
or the experiments simply found faults.

# Tumult SigNoz dashboards

Predefined SigNoz dashboards for the Tumult resilience intelligence platform,
plus the import tooling. The stack itself runs via
`docker/docker-compose.observability.yml` (SigNoz standalone on :3301) —
or point Tumult at any existing SigNoz.

## What Tumult emits

Every experiment and every experiment operation is tracked:

- **Traces** (OTLP gRPC): `resilience.experiment` root span per run, with
  `resilience.hypothesis.before/after`, `resilience.action` /
  `resilience.probe` per operation (including during/post-phase probe
  samples), `resilience.rollback`, `resilience.load`, plus plugin-crate
  spans (`k8s.*`, `ssh.*`, `net.*`, `script.execute`, `mcp.tool.call`, …).
- **Metrics**: `tumult.experiments.total`, `tumult.experiment.duration`,
  `tumult.actions.total` / `tumult.probes.total`,
  `tumult.action.duration` / `tumult.probe.duration`,
  `tumult.rollbacks.total`, `tumult.hypothesis.deviations.total`,
  `tumult.plugin.errors.total`, `tumult.plugin.script.executions.total`,
  `resilience.store.*`.
- **Logs**: the full `tracing` stream over OTLP, stamped with the active
  trace/span ids, so any log line jumps to its experiment trace.

Configuration is env-driven (see `tumult-otel/src/config.rs`):

```sh
export OTEL_EXPORTER_OTLP_ENDPOINT=http://localhost:4317   # gRPC endpoint
export OTEL_SERVICE_NAME=tumult                            # default
# TUMULT_OTEL_ENABLED=false      # opt out entirely
# TUMULT_OTEL_CONSOLE=true       # also dump spans to stdout
# TUMULT_LOG_FORMAT=json|text    # logs always go to stderr (JSON, text on a terminal)
```

Note: Tumult exports over **gRPC** — the endpoint is the bare
`host:4317` address, no `/v1/...` path suffix.

## Dashboards

| File | Contents |
|---|---|
| `tumult-experiments-overview` | Experiment counts, success rate, deviations, plugin errors |
| `tumult-experiment-phases` | Hypothesis/method/rollback phase breakdown |
| `tumult-experiment-dataflow` | Store ingestion flow |
| `tumult-actions-probes` | Action/probe rates and durations by operation |
| `tumult-logs-traces` | Outcomes, per-operation p95, log stream, recent experiments/operations |
| `tumult-loadtest` | k6 load test throughput/latency |
| `tumult-mcp` | MCP tool calls |
| `tumult-plugins-baseline` | Script plugin runs and their durations |
| `tumult-infra-ops` / `tumult-infra-targets` | k8s/ssh/net operation spans |
| `tumult-store-health` / `tumult-duckdb-analytics` / `tumult-clickhouse` | Store gauges and analytics |
| `tumult-resilience-*` / `tumult-compliance-*` / `tumult-postmortem` | Scoring, compliance, MTTR |
| `tumult-postgres` / `tumult-redis` / `tumult-kafka` / `tumult-containers-*` | Target-specific views |

## Import

After starting the stack and creating your SigNoz account, run from the
root of the repository:

```sh
SIGNOZ_EMAIL=you@example.com SIGNOZ_PASSWORD=yourpassword make dashboards
# or the script itself, with the same two variables:
# docker/signoz/dashboards/import-dashboards.sh http://localhost:3301
```

The SigNoz of the lab (0.87) takes no import without a sign-in: it answers
401. So set `SIGNOZ_EMAIL` and `SIGNOZ_PASSWORD` to your SigNoz account.
The script signs in with `POST /api/v1/login`, and with the sessions
endpoint of newer SigNoz builds when that one is not there. Set
`SIGNOZ_ORG_ID` too if SigNoz asks for it at sign-in. `make up` and `make demo` run the same
script and say so when the import fails.

A new SigNoz has no account, so it refuses each dashboard. The script then
stops at the first one and says in one line what to do. `make demo` reads
`SIGNOZ_EMAIL` and `SIGNOZ_PASSWORD` from `.env` too, so once they are
there each start imports the dashboards. The script never prints the
password.

Dashboards are plain SigNoz dashboard JSON — no credentials or instance
ids — and can also be imported via the UI (Dashboards → New Dashboard →
Import JSON).

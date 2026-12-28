# Tumult SigNoz dashboards

Predefined SigNoz dashboards for the Tumult resilience intelligence platform,
plus the import tooling. The stack itself runs via
`make demo` or `docker/docker-compose.observability.yml`, with SigNoz on
port 3301. You can also point Tumult at a SigNoz of your own.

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

## What runs

The demo (`docker/docker-compose.demo.yml`) and the observe bundle
(`docker/docker-compose.observability.yml`) run the same three services, from
the official images, each at one version and pinned by digest:

| Service | Image | What it is for | Memory limit |
|---|---|---|---|
| `signoz` | `signoz/signoz-community` 0.157.2 | The UI and its API. It keeps the account, the dashboards and the alert rules in a small file | 512 MB |
| `signoz-clickhouse` | `clickhouse/clickhouse-server` 26.8, with one program added (`Dockerfile`) | The database with the traces, metrics and logs | 2.5 GB |
| `signoz-ingester` | `signoz/signoz-otel-collector` 0.166.1 | Makes the tables of the database, then takes OTLP and writes to it | 512 MB |

The install that SigNoz ships has more containers: a Keeper beside the
database, a PostgreSQL for the account, and two jobs that stop when they are
done. Here the Keeper runs inside ClickHouse, the account is in a file, the
collector makes the tables itself, and the build adds the program.

- Only the UI has a host port in the demo, on 127.0.0.1.
- No service has a capability, and each has a read-only root.
- SigNoz sends no report of its use to its makers from here.
- The first start takes a few minutes: SigNoz makes hundreds of changes to its
  tables, one after the other. A later start takes seconds.

SigNoz itself tests with ClickHouse 25.12, which gets no security fixes any
more. We run 26.8, which gets them until August 2027.

## The account

SigNoz makes its first account at the start, so nobody signs up in the
browser. The demo and the observe bundle have the same one, for this machine
only:

| Email | Password |
|---|---|
| `admin@tumult.local` | `Tumult-local-1` |

Set `SIGNOZ_EMAIL` and `SIGNOZ_PASSWORD` to choose your own: in `.env` for the
demo, in your shell for the observe bundle. A password has 12 characters or
more, with an upper case letter, a lower case letter, a digit and a sign such
as a dash. SigNoz does not start with another one. It takes a new
`SIGNOZ_PASSWORD` at its next start. `make demo` shows the password of the
table anywhere, and one of your own on a terminal only.

## Upgrade from Tumult 3.1.3

Until 3.1.3 one image of a third party held SigNoz 0.87. The new version can
not read its data, so **SigNoz starts new**: the old traces, metrics,
dashboards and account do not show. Krönika keeps all its data.

The old data stays in its volumes, and nothing reads it. `make demo` names
them. To delete them:

```sh
docker volume rm tumult-demo_signoz-clickhouse-data tumult-demo_signoz-data
```

`make demo-reset` deletes them too, and `make demo-down` does not. The volumes
of the observe bundle have the same names after the name of its project:
`tumult-targets_` with `make up`, `docker_` with `./start.sh observe`.

## Krönika reads this SigNoz

In the demo Krönika is connected to this SigNoz, both ways:

| File | What it does |
|---|---|
| `with-connectors.sh` | Writes the connectors file when `tumultd` starts, with the ports of `.env`. With `SIGNOZ=0` it names no tool |
| `read-key.sh` | Makes a service account `tumult-reader` with the role `signoz-viewer`, and a key. `make demo` runs it and puts the key into the volume of Krönika, for its user only |
| `signoz-api.sh` | What `read-key.sh` and the import of the dashboards share |

- The Star Map shows the services and the calls that SigNoz saw, with
  `signoz-demo` as their source.
- Each finished run of the environment `demo` is a span `tumult.run` of the
  service `tumult` in SigNoz, with the address of the run in Krönika.
- The page Alerts of Krönika says how the connector is.

A key that SigNoz takes is kept at the next `make demo`. How it works, and how
to connect a SigNoz of your own:
[Connect Tumult to your tools](https://tumult.rs/operate/connect-your-tools.html).

## Import

`make up` and `make demo` import the dashboards. To do it by hand, run this
from the root of the repository:

```sh
make dashboards
# or the script itself, for a SigNoz somewhere else:
SIGNOZ_EMAIL=you@example.com SIGNOZ_PASSWORD=yourpassword \
  docker/signoz/dashboards/import-dashboards.sh http://localhost:3301
```

`make dashboards` signs in with the account of your shell, then the one of
`.env`, then the one of the observe bundle. Set `SIGNOZ_ORG_ID` too when your
SigNoz has more than one organisation. The script never prints the password.

A second import adds no copy. A dashboard that is there stays as it is, with
your changes. Delete it in SigNoz to import it again.

The files have the form of SigNoz from version 0.157 on (`schemaVersion` v6),
and hold no credentials. An older SigNoz does not take them.

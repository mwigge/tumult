# Tumult demo interface contract

This file is the shared contract for the one-command demo. All demo components
build to these names/ports so they compose without collision. Do not change a
value here without updating every component that references it.

## One command
- `make demo` — bring the whole stack up on a single docker network, import
  dashboards, print URLs, run a per-domain fault-injection sweep once so the
  dashboards populate immediately.
- `make demo-down` — tear down, remove volumes.
- `make demo-check` — headless smoke test: bring up, wait for health, run the
  sweep, assert spans reached the collector, check the Star Map of a Krönika
  demo, exit non-zero on any failure. The DR examples report to the daemon
  of that Krönika demo, and the check asks it for the DR view, the DR page,
  the DR reports and the plan scenario of the restore. While that daemon is
  up, the collector also sends it the traces of the demo
  (`docker/docker-compose.demo-check.yml`), and its Star Map must show the
  database of the app as an external peer. Used as a functional smoke test
  in development.

## Docker
- Compose file: `docker/docker-compose.demo.yml`
- Network name: `tumult-demo` (external: false, single network for all services).
  `make demo-check` connects the daemon of its Krönika demo,
  `tumult-demo-check-kronika-tumultd`, to it while the check runs
- Project name: `tumult-demo` (COMPOSE_PROJECT_NAME)

## Services (name → purpose → host port)
- `demo-postgres`: Postgres 16 the app depends on → 5433:5432. `examples/postgres-restore-rpo.toon` drops its `orders` database and restores it from a backup
- `demo-postgres-standby`: a streaming standby of demo-postgres, the target of `examples/postgres-failover.toon`, with no host port
- `demo-app` — purpose-built axum order service, OTel-instrumented → 8080:8080
- `demo-sshd` — sshd container as the ssh fault target (reuse docker/Dockerfile.sshd) → 2222:22
- `signoz` — observability UI (traces+metrics+dashboards) → 3301:8080
- `tumult-collector` — OTel collector (reuse docker/tumult-collector/config.yaml) → OTLP grpc 4317 (host 14317), http 4318 (host 14318)
- `tumult-mcp` — Tumult MCP server, HTTP transport → 3100:3100
- `demo-control-panel` — web control panel (MCP client) → 8088:8088
- `demo-traffic` — lightweight traffic generator hitting demo-app (so there is baseline load to disrupt) — no host port

## Auth / env
- `TUMULT_MCP_TOKEN=tumult-demo` (dev-only token, same everywhere)
- App → collector OTLP: `OTEL_EXPORTER_OTLP_ENDPOINT=http://tumult-collector:4318`
- App environment: `OTEL_RESOURCE_ATTRIBUTES=deployment.environment.name=demo`
- App service name: `demo-app`; control panel service name: `demo-control-panel`
- Postgres: db `orders`, user `demo`, password `demo` (dev-only)
- App → Postgres: `DATABASE_URL` names both servers of the pair with `target_session_attrs=read-write`, so the app follows the standby after a failover

## demo-app HTTP surface (axum)
- `GET /health` → 200 `{status:"ok"}` when DB reachable, 503 otherwise
- `GET /orders` → list orders (DB read; emits a span)
- `POST /orders` → create order (DB write; emits a span)
- `GET /orders/:id` → one order (DB read; emits a span), 404 when there is none
- `GET /checkout/:id` → simulated multi-step op (DB + internal work; the richest trace)
- Every handler emits OTel spans to the collector; service name `demo-app`.
- Each request is a server span named by its method and route, such as
  `GET /orders/{id}`, with `http.request.method`, `http.route` and
  `http.response.status_code`. A 5xx answer is an error status.
- Each query is a client span with `db.system.name=postgresql` and
  `db.namespace=orders`. It names `server.address` only when `DATABASE_URL`
  names one server; the demo names two.

## Fault domains (docker-viable — NO k8s in demo)
`demo/experiments/` holds 13 experiments targeting the demo stack.
`expectations.json` in that directory says what the journal of each must hold.
`make demo-check` runs all 13, runs the first once more in the same stack, and
compares each journal with it. It then runs `examples/postgres-failover.toon`
and `examples/postgres-restore-rpo.toon` (their entries in
`examples/expectations.json` name the proof `demo-check`), each on a fresh
Postgres pair, and the demo GameDay
`demo/kronika/gamedays/platform-resilience.gameday.toon` with the CLI, and
compares their journals with their expectations. `tumult-mcp` mounts
`examples/` at `/demo/examples` and `demo/kronika/` at `/demo/kronika` for
them. `make demo`
warms the dashboards with one per domain, named `demo-<domain>.toon`:
- `demo-net.toon` — tumult-net userspace proxy: latency in front of demo-app
- `demo-postgres.toon` — `pg_terminate_backend` through `docker exec`: kill connections
- `demo-container.toon` — container pause (`docker pause`): pause demo-postgres briefly
- `demo-stress.toon` — Pumba stress: CPU pressure on demo-app container
- `demo-process.toon` — process fault against demo-app
- `demo-ssh.toon` — tumult-ssh native execute against demo-sshd
- `demo-agentic.toon` — an agentic scenario smoke (no external API — bundled fake adapter)
- `demo-agentic-trajectory.toon` — multi-turn agent-graph trajectory poisoning (bundled fake adapters)
- `demo-timewarp-clock.toon` — tumult-timewarp clock skew past a short-TTL token's expiry
- `demo-timewarp-entropy.toon` — tumult-timewarp sustained RNG/crypto pressure

Three experiments run in `make demo-check` only, not in the warm-up:
- `demo-guard-halt.toon` — auto-halt guardrail; expected outcome is `Halted`, not `Completed` (control panel's Safety guardrail card)
- `demo-topo-blind.toon` — recovery validation with a blind guard, wired as the autopilot playbook in `demo/topology/autopilot-blind.toml`
- `demo-topo-recommended.toon` — the recommender loop's closing run (`scripts/demo-topology.sh`)

Each experiment must `validate` clean and run against the live demo stack.

## Control panel (demo-control-panel)
- Small web app; serves a single dashboard page at `http://localhost:8088`.
- It is an MCP client of `tumult-mcp` (http://tumult-mcp:3100, bearer TUMULT_MCP_TOKEN).
- Per-domain cards: name, description, a Run button (calls MCP tumult_run_experiment
  with the domain's experiment), live status (running/passed/deviated/failed +
  duration), and an "Open traces" link to the SigNoz traces explorer that names
  the service to filter on (demo-app).
- Uses the MCP tool annotations to badge destructive actions (a confirm step).
- No build-time secrets; token from env.

## SigNoz
- Reuse `docker/signoz/dashboards/*.json` + `import-dashboards.sh` (import against
  http://localhost:3301). The demo-app dashboard focus: the experiment-phases,
  experiments-overview, postgres, and resilience-score dashboards are the headline ones.

## Ports summary (host)
5433 postgres · 8080 app · 2222 sshd · 3301 signoz · 14317/14318 collector ·
3100 mcp · 8088 control-panel

# Tumult demo interface contract

This file is the shared contract for the one-command demo. All demo components
build to these names/ports so they compose without collision. Do not change a
value here without updating every component that references it.

## One command
- `make demo` runs `scripts/demo-up.sh`, which `install.sh` runs too: write
  the secrets to `.env` when they are missing, check that each host port of
  the stack is free (or held by the stack itself) and stop with one message
  when one is not, before anything is deleted or built, stop an old `tumult-kronika`
  project from before 3.1.0 (its data stays), warn when Docker has less memory than
  the limits, bring the whole stack up on a single docker network, the demo
  system, SigNoz and Krönika, make the operator token `tumult-mcp` sends its journals with, run a
  per-domain fault-injection sweep once so the dashboards and Krönika have
  data, import the SigNoz dashboards, and print the addresses and the
  password of `admin`. `SIGNOZ=0 make demo` leaves SigNoz out, for a small
  machine; `.env` keeps that choice.
- `make demo-stop`: stop every service and keep the data.
- `make demo-reset`: delete all the data, then start again as `make demo`.
- `make demo-down`: tear down, remove volumes, the data of Krönika too.
- `make ui`, `make ui-down` and `make ui-reset` are the same as `make demo`,
  `make demo-stop` and `make demo-reset`.
- `make demo-check`: the headless smoke test, used in development. It
  deletes all the data of the stack first and says so in its first line:
  `scripts/demo-up.sh --check` takes down every service of every profile
  with its volumes, then starts the stack as `make demo` does, without the
  warm-up. The check then waits for health, judges the journals the
  Krönika seed left in its container, runs the sweep, the DR examples and
  the demo GameDay, and asserts spans reached the collector. Every run goes
  to tumultd of the stack, and the check asks it, on the port of `.env`
  with the token of `admin` of `.env`, for the DR view, the DR page, the DR
  reports, the plan scenario of the restore, the DORA exports, the demo
  incident and the Star Map. The map must show the database of the app as
  an external peer and the host of the demo, live. It exits non-zero on any
  failure and leaves the stack up. `SIGNOZ=0` works as for `make demo`.

## Docker
- Compose files: `docker/docker-compose.demo.yml`,
  `docker/docker-compose.kronika.yml` and `docker/docker-compose.labs.yml`,
  one project, started from the repository root with the values of `.env`:
  `docker compose --env-file .env -p tumult-demo -f docker/docker-compose.demo.yml -f docker/docker-compose.kronika.yml -f docker/docker-compose.labs.yml`
- Project name: `tumult-demo`, in the three files and in `-p`
- Network name: `tumult-demo`, the default network of the project (external:
  false, single network for all services). No service names a network, so
  the services of Krönika and of the labs join it unchanged.
- Every host port binds `127.0.0.1`. Each is a setting of `.env`, such as
  `DEMO_POSTGRES_PORT`, and the port below is its default; the ports table
  of `demo/README.md` names each setting
- SigNoz is in the default set. `SIGNOZ=0` leaves it out: `up --scale
  signoz=0`, and the collector reads `signoz-0.yaml`
- Profile: `forecast` (forecastd of Krönika)
- The examples proof starts `demo-postgres` and `demo-app` from
  `docker/docker-compose.demo.yml` alone, so that file needs no value of
  `.env` and names no service of Krönika

## Services (name → purpose → host port)
- `demo-postgres`: Postgres 16 the app depends on → 5433:5432. `examples/postgres-restore-rpo.toon` drops its `orders` database and restores it from a backup
- `demo-postgres-standby`: a streaming standby of demo-postgres, the target of `examples/postgres-failover.toon`, with no host port
- `demo-app` — purpose-built axum order service, OTel-instrumented → 8080:8080
- `demo-sshd` — sshd container as the ssh fault target (reuse docker/Dockerfile.sshd) → 2222:22
- `signoz`: observability UI (traces+metrics+dashboards), on by default, not with `SIGNOZ=0` → 3301:8080
- `tumult-collector`: OTel collector, `docker/tumult-collector/config.yaml`, then `tumultd.yaml` (traces and the host entity to tumultd), then `signoz-1.yaml` (SigNoz kept in the pipelines, the default) or `signoz-0.yaml` (`SIGNOZ=0`). By default the traces go to both SigNoz and tumultd → no OTLP host port; 18888:8888, its self-telemetry
- `tumult-mcp`: Tumult MCP server, HTTP transport → 3100:3100. It starts no step and has no Docker socket: it asks tumultd for a run. Its workspace is `/demo`: the MCP tools read and write files there only, and `/demo/journals` is the volume of `/journals`. The CLI in it sends each journal to tumultd
- `labs`: the labs shell, one app for every learn lab: the Tour at `/tour/`, an MCP client of `tumult-mcp`, the chaos lab at `/chaos/`, the performance lab at `/perf/`, the DR lab at `/dr/` and the resilience lab at `/resilience/`, which owns no target and uses the shop, the DR pair and `chaos-target`; one run at a time across the labs → 8088:8000
- `chaos-target`: the teaching API the chaos lab breaks, the one of the standalone chaos lab, with no host port; in the resilience lab it is the payment provider of the shop
- `shop`: the shop the performance lab loads with oha (`perf-lab/targets/shop`), with no host port; the lessons switch its build and set its faults through its control API; it starts alone, and the resilience lab turns on its calls to `dr-orders`, or to `chaos-target` as its payment provider, for its runs
- `lab-pg-primary`, `lab-pg-standby`: the Postgres 16 pair of the DR lab (`dr-lab/targets/postgres`), apart from the demo pair, with no host port; its control program on port 8008 stops, crashes, starts and copies a server with the control token, never through the Docker socket
- `dr-orders`: the orders app of the DR lab (`dr-lab/targets/orders`), an order every 200 ms to the server of the pair that takes writes, with no host port
- `chaos-setup`: one-shot, writes the control token that `labs` and every lab target share, no network
- `dr-setup`: one-shot, writes the passwords of the DR pair to the volume `dr-secrets`, which the pair, `dr-orders` and `labs` read, no network
- `lab-setup`: one-shot once tumultd is healthy, makes the lab users of Krönika, `second-admin` and `demo-tour`, and writes the tokens of `lab-runner`, `learner` and `demo-tour` to the volume `lab-daemon`, which only `labs` reads, no host port
- `demo-traffic` — lightweight traffic generator hitting demo-app (so there is baseline load to disrupt) — no host port
- `tumultd`: the daemon and web UI of Krönika → 14317:4317 (OTLP gRPC), 14318:4318 (OTLP HTTP, web UI and API). It runs the demo experiments. `docker/docker-compose.labs.yml` gives it the SSH key, the k6 scripts, the policy `docker/policies/demo.toon` and `docker-proxy`
- `docker-proxy`: the one service with the Docker socket (`docker/docker-proxy/proxy.py`). It passes the Docker calls of the demo steps from tumultd and refuses every other call, on the network `docker-calls` of the two alone, with no host port
- `seed`, `report`: one-shot services of Krönika: the demo suite and the reports, no host port
- `forecastd`: the forecast sidecar of Krönika, profile `forecast` only, no host port

## Limits (memory, CPU) of each service
| Service | Memory | CPUs |
|---|---|---|
| demo-postgres, demo-postgres-standby | 384M each | 1 each |
| demo-app | 256M | 4 |
| demo-sshd | 128M | 1 |
| tumult-collector | 1G | 2 |
| tumult-mcp | 1G | 4 |
| demo-traffic | 128M | 0.5 |
| tumultd | 1536M | 4 (2 when Krönika runs alone) |
| seed | 512M | 1 |
| report | 64M | 0.25 |
| signoz | 4G | 4 |
| forecastd (profile) | 2G | 4 |
| labs | 768M | 2 |
| chaos-target | 128M | 1 |
| shop | 128M | 1 |
| lab-pg-primary, lab-pg-standby | 384M each | 1 each |
| dr-orders | 128M | 0.5 |
| docker-proxy | 64M | 0.5 |
| chaos-setup, lab-setup, dr-setup | 64M each | 0.25 each |

By default the limits add up to about 12 GB of memory (11.5 GiB), SigNoz 4
of them; `SIGNOZ=0` leaves about 7.5 GB. They are limits, not what the stack
uses; round 3.1.1 measures that.

## Auth / env
- labs → tumult-mcp: `LAB_MCP_URL=http://tumult-mcp:3100`, with the token
  for MCP of the user `demo-tour` (operator, no scope) from
  `/lab-daemon/demo-tour.token` (`LAB_MCP_TOKEN_FILE`), for the Tour.
  `lab-setup` makes it for 89 days. Each start keeps it while it has more
  than 30 days left; else it revokes it and makes a new one. `make
  demo-check` and `make demo-proof` read it from `labs`
- A user's own agent → tumult-mcp: the token that `make mcp-token` prints,
  of the user `demo-agent` (operator, no scope)
- `tumult-mcp` has no shared token. It asks tumultd who each token names
- `.env` (mode 0600) holds `KRONIKA_BOOTSTRAP_ADMIN_PASSWORD`,
  `KRONIKA_BOOTSTRAP_TOKEN`, `KRONIKA_INGEST_TOKEN`,
  `TUMULT_MCP_DAEMON_TOKEN`, `LAB_LEARNER_PASSWORD`,
  `LAB_REVIEWER_PASSWORD` and `DEMO_SECOND_ADMIN_PASSWORD`, with `SIGNOZ` and `COMPOSE_PROFILES`;
  `scripts/demo-up.sh` writes the ones that are missing, and keeps a
  `SIGNOZ` or `COMPOSE_PROFILES` of the command line
- labs → tumultd: `LAB_DAEMON_URL=http://tumultd:4318`, with the token of
  the user `lab-runner` (operator, no scope) from
  `/lab-daemon/lab-runner.token`. `tumult run` of a lab gets them as
  `TUMULT_DAEMON_URL` and `TUMULT_DAEMON_TOKEN`. `lab-setup` makes the token
  with `KRONIKA_BOOTSTRAP_TOKEN`, which `labs` never gets. It also makes
  `learner` (operator) and `reviewer` (approver), both scoped to the
  environment `lab`, with the passwords of `.env`. Each lab run names the
  environment `lab`; its traces go to `LAB_OTLP_ENDPOINT=http://tumult-collector:4317`
- Collector → tumultd: `TUMULTD_OTLP_ENDPOINT=http://tumultd:4318`, with
  `KRONIKA_INGEST_TOKEN` as its bearer token
- tumult-mcp → tumultd: `TUMULT_DAEMON_URL=http://tumultd:4318`, with
  `TUMULT_MCP_DAEMON_TOKEN` of `.env` (an operator token, no scope). When
  it is empty, tumultd rejects the journals of the CLI there. `scripts/demo-up.sh` asks tumultd
  for the token of the user `demo-mcp` once tumultd is up, and again when
  tumultd no longer knows it. The CLI in the container sends its journals
  with it; the server over HTTP never uses it
- tumult-mcp → tumultd for a run: the token of the caller. The daemon judges
  the run, a person approves it, and the daemon runs it. `tumultd` has
  `TUMULT_ENVIRONMENT=demo`, so that may be the one who asked
- `SIGNOZ=0`: no SigNoz container (`--scale signoz=0`) and `signoz-0.yaml`
  of the collector; the default, `SIGNOZ=1`, keeps both
- App → collector OTLP: `OTEL_EXPORTER_OTLP_ENDPOINT=http://tumult-collector:4318`
- App environment: `OTEL_RESOURCE_ATTRIBUTES=deployment.environment.name=demo`
- App service name: `demo-app`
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
`make demo-check` asks for all 13 as `demo-tour`, approves each as `admin`,
runs the first once more in the same stack, and compares the evidence of
each in Krönika with it. It then runs `examples/postgres-failover.toon`
and `examples/postgres-restore-rpo.toon` (their entries in
`examples/expectations.json` name the proof `demo-check`), each on a fresh
Postgres pair, and the demo GameDay
`demo/kronika/gamedays/platform-resilience.gameday.toon` with the CLI, and
compares their journals with their expectations. `tumult-mcp` mounts
`examples/` at `/demo/examples` and `demo/kronika/` at `/demo/kronika` for
them. `make demo` warms the dashboards with one per domain, named
`demo-<domain>.toon`, with the CLI in the container of `tumultd`:
- `demo-net.toon` — tumult-net userspace proxy: latency in front of demo-app
- `demo-postgres.toon` — `pg_terminate_backend` through `docker exec`: kill connections
- `demo-container.toon` — container pause (`docker pause`): pause demo-postgres briefly
- `demo-stress.toon`: `tumult-stress`, CPU load next to demo-app, from the container of tumultd
- `demo-process.toon` — process fault against demo-app
- `demo-ssh.toon` — tumult-ssh native execute against demo-sshd
- `demo-agentic.toon` — an agentic scenario smoke (no external API — bundled fake adapter)
- `demo-agentic-trajectory.toon` — multi-turn agent-graph trajectory poisoning (bundled fake adapters)
- `demo-timewarp-clock.toon` — tumult-timewarp clock skew past a short-TTL token's expiry
- `demo-timewarp-entropy.toon` — tumult-timewarp sustained RNG/crypto pressure

Four experiments run in `make demo-check` only, not in the warm-up:
- `demo-guard-halt.toon`: auto-halt guardrail; expected outcome is `Halted`, not `Completed` (the guardrail lesson of the Tour)
- `demo-topo-blind.toon` — recovery validation with a blind guard, wired as the autopilot playbook in `demo/topology/autopilot-blind.toml`
- `demo-topo-lock.toon`: a lock on the table orders breaks a control of demo-postgres on the map; expected outcome is `Halted` (`scripts/demo-topology.sh`)
- `demo-topo-recommended.toon` — the recommender loop's closing run (`scripts/demo-topology.sh`)

Each experiment must `validate` clean and run against the live demo stack.

## Tour (labs, at /tour/)
- A lab of the labs shell at `http://localhost:8088/tour/`. It is an MCP
  client of `tumult-mcp` (`LAB_MCP_URL`, bearer token of
  `LAB_MCP_TOKEN_FILE`).
- Its lessons run the experiments of `demo/experiments` only, named by
  their domain; the browser never sends a path. A lesson is armed before
  it asks for its run, and holds the one run of the labs shell only while it
  asks. A person approves the run in Krönika; the Tour never does.
- After a run it asks tumultd for the run (`LAB_DAEMON_URL`, the token of
  `lab-runner`) and links to it in Krönika. The analytics, compliance and
  ChaosGraph views are the Experiments, DORA and Star Map pages of Krönika.
- No build-time secrets; tokens from env and the volume `lab-daemon`.

## SigNoz
- On by default; `SIGNOZ=0` leaves it out.
- Reuse `docker/signoz/dashboards/*.json` + `import-dashboards.sh` (import against
  http://localhost:3301). The demo-app dashboard focus: the experiment-phases,
  experiments-overview, postgres, and resilience-score dashboards are the headline ones.

## Ports summary (host, all on 127.0.0.1)
5433 postgres · 8080 app · 2222 sshd · 3301 signoz · 3100 mcp ·
8088 labs shell · 14317/14318 Krönika (tumultd) ·
18888 collector self-telemetry

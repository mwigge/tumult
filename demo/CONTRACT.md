# Tumult demo interface contract

This file is the shared contract for the one-command demo. All demo components
build to these names/ports so they compose without collision. Do not change a
value here without updating every component that references it.

```mermaid
flowchart LR
  accTitle: Who calls whom in the demo stack, and with which token
  accDescr: The labs call tumult-mcp with the token of demo-tour, and tumultd with the token of lab-runner. An agent of the user calls tumult-mcp with the token of demo-agent. tumult-mcp asks tumultd for a run with the token of its caller. A person approves the run in tumultd. tumultd reaches Docker through docker-proxy only. The demo app and the labs send traces to the collector, which sends them to tumultd with the ingest token, and to SigNoz.
  labs["labs"] -->|"demo-tour, MCP"| mcp["tumult-mcp"]
  agent["Your agent"] -->|"demo-agent, MCP"| mcp
  mcp -->|"the token of the caller"| daemon["tumultd"]
  labs -->|"lab-runner"| daemon
  person["A person"] -->|approves| daemon
  daemon -->|"Docker calls of the steps"| proxy["docker-proxy"]
  app["demo-app"] -->|OTLP| col["tumult-collector"]
  labs -->|OTLP| col
  col -->|"ingest token"| daemon
  col --> signoz["SigNoz"]
```

## One command

`make demo` runs `scripts/demo-up.sh`, which `install.sh` runs too. Its
steps, in order:

| Step | What `scripts/demo-up.sh` does |
|---|---|
| 1 | Writes the tokens to `.env` when they are missing. Stops when `DEMO_PASSWORD` has a sign that compose or JSON reads in another way, or `TUMULT_ENVIRONMENT` is not `demo` |
| 2 | Checks that each host port of the stack is free, or held by the stack itself. When one is not, it stops with one message, before anything is deleted or built |
| 3 | Stops an old `tumult-kronika` project from before 3.1.0. Its data stays |
| 4 | Warns when Docker has less memory than the limits |
| 5 | Brings the whole stack up on a single docker network: the demo system, SigNoz and Krönika |
| 6 | Makes the operator token `tumult-mcp` sends its journals with |
| 7 | Runs a per-domain fault-injection sweep once, so the dashboards and Krönika have data |
| 8 | Imports the SigNoz dashboards |
| 9 | Tries the sign-in of each person, then prints the addresses and how to sign in. It prints no password that Krönika refuses |

The other commands:

| Command | What it does |
|---|---|
| `SIGNOZ=0 make demo` | Leaves SigNoz out, for a small machine. `.env` keeps that choice |
| `make demo-stop` | Stops every service and keeps the data |
| `make demo-reset` | Deletes all the data, then starts again as `make demo` |
| `make demo-down` | Tears down and removes the volumes, the data of Krönika too |
| `make ui`, `make ui-down`, `make ui-reset` | The same as `make demo`, `make demo-stop` and `make demo-reset` |
| `make demo-check` | The headless smoke test, used in development. See below |

`make demo-check` deletes all the data of the stack first and says so in its
first line. `SIGNOZ=0` works as for `make demo`. It exits non-zero on any
failure and leaves the stack up.

| Part of the check | What happens |
|---|---|
| Start | `scripts/demo-up.sh --check` takes down every service of every profile with its volumes, then starts the stack as `make demo` does, without the warm-up |
| Runs | It waits for health, judges the journals the Krönika seed left in its container, runs the sweep, the DR examples and the demo GameDay, and asserts spans reached the collector. Every run goes to tumultd of the stack |
| Questions to tumultd | On the port of `.env`, with the token of `admin` of `.env`: the DR view, the DR page, the DR reports, the plan scenario of the restore, the DORA exports, the demo incident and the Star Map |
| Star Map | It must show the database of the app as an external peer and the host of the demo, live |

## Docker

| What | Value |
|---|---|
| Compose files | `docker/docker-compose.demo.yml`, `docker/docker-compose.kronika.yml` and `docker/docker-compose.labs.yml`: one project, started from the repository root with the values of `.env` |
| Command | `docker compose --env-file .env -p tumult-demo -f docker/docker-compose.demo.yml -f docker/docker-compose.kronika.yml -f docker/docker-compose.labs.yml` |
| Project name | `tumult-demo`, in the three files and in `-p` |
| Network name | `tumult-demo`, the default network of the project (external: false, single network for all services). No service names a network, so the services of Krönika and of the labs join it unchanged |
| Host ports | Every one binds `127.0.0.1`. Each is a setting of `.env`, such as `DEMO_POSTGRES_PORT`, and the port below is its default. The ports table of `demo/README.md` names each setting |
| SigNoz | In the default set (`SIGNOZ=1`). `SIGNOZ=0` leaves its three services out: `up --scale signoz=0 --scale signoz-clickhouse=0 --scale signoz-ingester=0`, and the collector reads `signoz-0.yaml` |
| Profile | `forecast` (forecastd of Krönika) |
| Examples proof | It starts `demo-postgres` and `demo-app` from `docker/docker-compose.demo.yml` alone, so that file needs no value of `.env` and names no service of Krönika |

## Services (name → purpose → host port)

| Service | Purpose | Host port |
|---|---|---|
| `demo-postgres` | Postgres 16 the app depends on. `examples/postgres-restore-rpo.toon` drops its `orders` database and restores it from a backup | 5433:5432 |
| `demo-postgres-standby` | A streaming standby of demo-postgres, the target of `examples/postgres-failover.toon` | none |
| `demo-app` | Purpose-built axum order service, OTel-instrumented | 8080:8080 |
| `demo-sshd` | sshd container as the ssh fault target (reuse `docker/Dockerfile.sshd`) | 2222:22 |
| `signoz` | Observability UI (traces, metrics, dashboards), on by default, not with `SIGNOZ=0`. The official community image, with its first account from `SIGNOZ_EMAIL` and `SIGNOZ_PASSWORD` of `.env` | 3301:8080 |
| `signoz-clickhouse` | The ClickHouse of SigNoz, with the Keeper inside (`docker/signoz/Dockerfile`) | none |
| `signoz-ingester` | The collector of SigNoz. It makes the tables at the first start, which takes a few minutes | none |
| `tumult-collector` | OTel collector. It reads `docker/tumult-collector/config.yaml`, then `tumultd.yaml` (traces and the host entity to tumultd), then `signoz-1.yaml` (SigNoz kept in the pipelines, the default) or `signoz-0.yaml` (`SIGNOZ=0`). By default the traces go to both SigNoz and tumultd | No OTLP host port; 18888:8888, its self-telemetry |
| `tumult-mcp` | Tumult MCP server, HTTP transport. It starts no step and has no Docker socket: it asks tumultd for a run. Its workspace is `/demo`: the MCP tools read and write files there only, and `/demo/journals` is the volume of `/journals`. The CLI in it sends each journal to tumultd | 3100:3100 |
| `tumult-mcp-volumes` | One-shot at each start, gives the volumes of `tumult-mcp` to its user | No network |
| `labs` | The labs shell, one app for every learn lab: the Tour at `/tour/`, an MCP client of `tumult-mcp`, the chaos lab at `/chaos/`, the performance lab at `/perf/`, the DR lab at `/dr/` and the resilience lab at `/resilience/`, which owns no target and uses the shop, the DR pair and `chaos-target`. One run at a time across the labs | 8088:8000 |
| `chaos-target` | The teaching API the chaos lab breaks, the one of the standalone chaos lab. In the resilience lab it is the payment provider of the shop | none |
| `shop` | The shop the performance lab loads with oha (`perf-lab/targets/shop`). The lessons switch its build and set its faults through its control API. It starts alone, and the resilience lab turns on its calls to `dr-orders`, or to `chaos-target` as its payment provider, for its runs | none |
| `lab-pg-primary`, `lab-pg-standby` | The Postgres 16 pair of the DR lab (`dr-lab/targets/postgres`), apart from the demo pair. Its control program on port 8008 stops, crashes, starts and copies a server with the control token, never through the Docker socket | none |
| `dr-orders` | The orders app of the DR lab (`dr-lab/targets/orders`): an order every 200 ms to the server of the pair that takes writes | none |
| `chaos-setup` | One-shot, writes the control token that `labs` and every lab target share | No network |
| `dr-setup` | One-shot, writes the passwords of the DR pair to the volume `dr-secrets`, which the pair, `dr-orders` and `labs` read | No network |
| `lab-setup` | One-shot once tumultd is healthy. It makes the lab users of Krönika, `second-admin` and `demo-tour`, and writes the tokens of `lab-runner`, `learner` and `demo-tour` to the volume `lab-daemon`, which only `labs` reads | none |
| `demo-traffic` | Lightweight traffic generator hitting demo-app, so there is baseline load to disrupt | none |
| `tumultd` | The daemon and web UI of Krönika. It runs the demo experiments. `docker/docker-compose.labs.yml` gives it the SSH key, the k6 scripts, the policy `docker/policies/demo.toon` and `docker-proxy` | 14317:4317 (OTLP gRPC), 14318:4318 (OTLP HTTP, web UI and API) |
| `docker-proxy` | The one service with the Docker socket (`docker/docker-proxy/proxy.py`). It passes the Docker calls of the demo steps from tumultd and refuses every other call, on the network `docker-calls` of the two alone | none |
| `seed`, `report` | One-shot services of Krönika: the demo suite and the reports | none |
| `report-folder` | One-shot at each start, opens the folder `demo-out` for the user of `report` | No network |
| `forecastd` | The forecast sidecar of Krönika, profile `forecast` only | none |
| `dynatrace-stand-in` | Our own small server in the place of Dynatrace (`docker/dynatrace-stand-in/server.py`), profile `dynatrace-stand-in` only. It answers `tumultd` with made-up values, and its page shows the events it got | 3302:8080 |
| `incident-stand-ins` | Our own small server in the place of PagerDuty and incident.io (`docker/incident-stand-ins/server.py`), profile `incident-stand-ins` only. It answers `tumultd` with made-up incidents, and its page lists them | 3303:8080 |

## Limits (memory, CPU) of each service
| Service | Memory | CPUs |
|---|---|---|
| demo-postgres, demo-postgres-standby | 384M each | 1 each |
| demo-app | 256M | 4 |
| demo-sshd | 128M | 1 |
| tumult-collector | 1G | 2 |
| tumult-mcp | 1G | 4 |
| tumult-mcp-volumes | 64M | 0.25 |
| demo-traffic | 128M | 0.5 |
| tumultd | 1536M | 4 (2 when Krönika runs alone) |
| seed | 512M | 1 |
| report | 48M | 0.25 |
| report-folder | 16M | 0.25 |
| signoz | 512M | 2 |
| signoz-clickhouse | 2560M | 4 |
| signoz-ingester | 512M | 2 |
| forecastd (profile) | 2G | 4 |
| dynatrace-stand-in (profile) | 64M | 0.25 |
| incident-stand-ins (profile) | 64M | 0.25 |
| labs | 768M | 2 |
| chaos-target | 128M | 1 |
| shop | 128M | 1 |
| lab-pg-primary, lab-pg-standby | 384M each | 1 each |
| dr-orders | 128M | 0.5 |
| docker-proxy | 64M | 0.5 |
| chaos-setup, lab-setup, dr-setup | 64M each | 0.25 each |

By default the limits add up to about 12 GB of memory (11 GiB), SigNoz 3.5
of them; `SIGNOZ=0` leaves about 7.5 GB. They are limits, not what the stack
uses; round 3.1.1 measures that.

## Auth / env

Who calls whom, and with which token:

| From → to | Setting | Token |
|---|---|---|
| labs → tumult-mcp | `LAB_MCP_URL=http://tumult-mcp:3100` | The token for MCP of the user `demo-tour` (operator, no scope) from `/lab-daemon/demo-tour.token` (`LAB_MCP_TOKEN_FILE`), for the Tour. `make demo-check` and `make demo-proof` read it from `labs` |
| A user's own agent → tumult-mcp | The settings that `make mcp-token` prints | The token that `make mcp-token` prints, of the user `demo-agent` (operator, no scope) |
| labs → tumultd | `LAB_DAEMON_URL=http://tumultd:4318` | The token of the user `lab-runner` (operator, no scope) from `/lab-daemon/lab-runner.token`. `tumult run` of a lab gets them as `TUMULT_DAEMON_URL` and `TUMULT_DAEMON_TOKEN` |
| Collector → tumultd | `TUMULTD_OTLP_ENDPOINT=http://tumultd:4318` | `KRONIKA_INGEST_TOKEN` as its bearer token |
| tumult-mcp → tumultd, the journals of the CLI | `TUMULT_DAEMON_URL=http://tumultd:4318` | `TUMULT_MCP_DAEMON_TOKEN` of `.env` (an operator token, no scope). The server over HTTP never uses it |
| tumult-mcp → tumultd, for a run | The same | The token of the caller |
| App → collector | `OTEL_EXPORTER_OTLP_ENDPOINT=http://tumult-collector:4318` | none |
| labs → collector, the traces of a lab run | `LAB_OTLP_ENDPOINT=http://tumult-collector:4317` | none |

The rules of the tokens:

| Token or user | Rule |
|---|---|
| Token of `demo-tour` | `lab-setup` makes it for 89 days. Each start keeps it while it has more than 30 days left; else it revokes it and makes a new one |
| Token of `lab-runner` | `lab-setup` makes it with `KRONIKA_BOOTSTRAP_TOKEN`, which `labs` never gets |
| `learner` (operator), `reviewer` (approver) | `lab-setup` makes them, both scoped to the environment `lab`, with the password of the demo. Each lab run names the environment `lab` |
| `admin`, `learner`, `reviewer`, `second-admin`, `bob` | The people. Each signs in with `DEMO_PASSWORD`, which is `admin`, and is not asked to change it. `demo-mcp`, `demo-tour` and `lab-runner` are services: each has a token, and a random password that nobody needs |
| `KRONIKA_BOOTSTRAP_TOKEN` | The token of `admin` for the health check, the seed and `lab-setup`. Krönika takes the one of `.env` at each start, also on the data of another clone |
| `TUMULT_MCP_DAEMON_TOKEN` | `scripts/demo-up.sh` asks tumultd for the token of the user `demo-mcp` once tumultd is up, and again when tumultd no longer knows it. When it is empty, tumultd rejects the journals of the CLI in `tumult-mcp` |
| Shared token of `tumult-mcp` | There is none. It asks tumultd who each token names |
| A run over MCP | The daemon judges the run, a person approves it, and the daemon runs it. `tumultd` has `TUMULT_ENVIRONMENT=demo`, so that person may be the one who asked |

Other settings:

| Setting | Value |
|---|---|
| `.env` (mode 0600) | Holds `DEMO_PASSWORD`, `KRONIKA_BOOTSTRAP_TOKEN`, `KRONIKA_INGEST_TOKEN` and `TUMULT_MCP_DAEMON_TOKEN`, with `SIGNOZ` and `COMPOSE_PROFILES`. `scripts/demo-up.sh` writes the ones that are missing, and keeps a `SIGNOZ` or `COMPOSE_PROFILES` of the command line |
| App environment | `OTEL_RESOURCE_ATTRIBUTES=deployment.environment.name=demo` |
| App service name | `demo-app` |
| Postgres | db `orders`, user `demo`, password `demo` (dev-only) |
| App → Postgres | `DATABASE_URL` names both servers of the pair with `target_session_attrs=read-write`, so the app follows the standby after a failover |

## demo-app HTTP surface (axum)

| Route | What it does |
|---|---|
| `GET /health` | 200 `{status:"ok"}` when DB reachable, 503 otherwise |
| `GET /orders` | List orders (DB read; emits a span) |
| `POST /orders` | Create order (DB write; emits a span) |
| `GET /orders/:id` | One order (DB read; emits a span), 404 when there is none |
| `GET /checkout/:id` | Simulated multi-step op (DB + internal work; the richest trace) |

| Span | What it holds |
|---|---|
| Every handler | Emits OTel spans to the collector; service name `demo-app` |
| Each request | A server span named by its method and route, such as `GET /orders/{id}`, with `http.request.method`, `http.route` and `http.response.status_code`. A 5xx answer is an error status |
| Each query | A client span with `db.system.name=postgresql` and `db.namespace=orders`. It names `server.address` only when `DATABASE_URL` names one server; the demo names two |

## Fault domains (docker-viable — NO k8s in demo)

`demo/experiments/` holds 14 experiments targeting the demo stack.
`expectations.json` in that directory says what the journal of each must hold.
Each experiment must `validate` clean and run against the live demo stack.

`make demo` warms the dashboards with one per domain, named
`demo-<domain>.toon`, with the CLI in the container of `tumultd`:

| Experiment | What it does |
|---|---|
| `demo-net.toon` | tumult-net userspace proxy: latency in front of demo-app |
| `demo-postgres.toon` | `pg_terminate_backend` through `docker exec`: kill connections. A probe logs in over the network with the secret `DEMO_POSTGRES_PASSWORD`. `lab-setup` registers the file at each start, so an alert on the database leads to a suggested test |
| `demo-container.toon` | Container pause (`docker pause`): pause demo-postgres briefly |
| `demo-stress.toon` | `tumult-stress`, CPU load next to demo-app, from the container of tumultd |
| `demo-process.toon` | Process fault against demo-app |
| `demo-ssh.toon` | tumult-ssh native execute against demo-sshd |
| `demo-agentic.toon` | An agentic scenario smoke (no external API, bundled fake adapter) |
| `demo-agentic-trajectory.toon` | Multi-turn agent-graph trajectory poisoning (bundled fake adapters) |
| `demo-timewarp-clock.toon` | tumult-timewarp clock skew past a short-TTL token's expiry |
| `demo-timewarp-entropy.toon` | tumult-timewarp sustained RNG/crypto pressure |

Four experiments run in `make demo-check` only, not in the warm-up:

| Experiment | What it does |
|---|---|
| `demo-guard-halt.toon` | Auto-halt guardrail; expected outcome is `Halted`, not `Completed` (the guardrail lesson of the Tour) |
| `demo-topo-blind.toon` | Recovery validation with a blind guard, wired as the autopilot playbook in `demo/topology/autopilot-blind.toml` |
| `demo-topo-lock.toon` | A lock on the table orders breaks a control of demo-postgres on the map; expected outcome is `Halted` (`scripts/demo-topology.sh`) |
| `demo-topo-recommended.toon` | The recommender loop's closing run (`scripts/demo-topology.sh`) |

What `make demo-check` runs:

| Runs | How |
|---|---|
| All 14 of `demo/experiments/` | It asks for each as `demo-tour`, approves each as `admin`, runs the first once more in the same stack, and compares the evidence of each in Krönika with `expectations.json` |
| `examples/postgres-failover.toon`, `examples/postgres-restore-rpo.toon` | Each on a fresh Postgres pair. Their entries in `examples/expectations.json` name the proof `demo-check` |
| `demo/kronika/gamedays/platform-resilience.gameday.toon`, the demo GameDay | With the CLI. The journals of the examples and of the GameDay are compared with their expectations |

`tumult-mcp` mounts `examples/` at `/demo/examples` and `demo/kronika/` at
`/demo/kronika` for them.

## Tour (labs, at /tour/)

| Subject | Rule |
|---|---|
| Where | A lab of the labs shell at `http://localhost:8088/tour/`. It is an MCP client of `tumult-mcp` (`LAB_MCP_URL`, bearer token of `LAB_MCP_TOKEN_FILE`) |
| What it runs | The experiments of `demo/experiments`, named by their domain. The lesson From SLO to DORA runs the SLO example of `demo/kronika/experiments`. The browser never sends a path |
| The run slot | A lesson is armed before it asks for its run, and holds the one run of the labs shell only while it asks |
| Approval | A person approves the run in Krönika; the Tour never does |
| After a run | It asks tumultd for the run (`LAB_DAEMON_URL`, the token of `lab-runner`) and links to it in Krönika. The analytics, compliance and ChaosGraph views are the Experiments, DORA and Star Map pages of Krönika |
| Secrets | No build-time secrets; tokens from env and the volume `lab-daemon` |

## SigNoz

On by default; `SIGNOZ=0` leaves it out. Reuse
`docker/signoz/dashboards/*.json` + `import-dashboards.sh` (import against
http://localhost:3301). Its account is `admin@tumult.local` with the password
`Tumult-local-1`, unless `SIGNOZ_EMAIL` and `SIGNOZ_PASSWORD` of `.env` name
another. SigNoz makes it at its start, the import signs in with it, and the
hints of `make demo` show it. Made-up spans (`tumult.synthetic=true`), such as
the request history of `demo/kronika/slos/seed-slos.sh`, never reach SigNoz.
The headline dashboards are experiment-phases, experiments-overview, postgres
and resilience-score.

## Ports summary (host, all on 127.0.0.1)

| Port | Service |
|---|---|
| 5433 | postgres |
| 8080 | app |
| 2222 | sshd |
| 3301 | signoz |
| 3100 | mcp |
| 8088 | labs shell |
| 14317, 14318 | Krönika (tumultd) |
| 18888 | collector self-telemetry |

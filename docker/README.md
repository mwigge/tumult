# Tumult Docker lab

Compose files for a Tumult lab: test targets to break, SigNoz to watch,
and the Tumult MCP server. For the shortest way in, see
[Get started](../docs/get-started/index.md). For guided lessons in a
browser, see the [Chaos Lab](../chaos-lab/README.md).

## Images

Each release publishes these to the GitHub Container Registry:

```bash
docker pull ghcr.io/mwigge/tumult:latest       # tumult CLI
docker pull ghcr.io/mwigge/tumult-mcp:latest   # MCP server over HTTP
docker pull ghcr.io/mwigge/tumultd:latest      # daemon with the Krönika web UI
```

`tumult` and `tumult-mcp` hold the binaries `tumult`, `tumult-mcp` and
`tumult-net-proxyd`, the script plugins, the example experiments and the
GameDay files. `tumult discover` in them lists every plugin. Which faults
can run depends on the tools, the rights and the system of the host.

## Bundles

`./start.sh` in the repository root starts the bundles you name:

```mermaid
flowchart TD
    accTitle: The bundles of the Docker lab
    accDescr: The infra bundle holds the targets, the observe bundle holds the OTel Collector and SigNoz, and the tumult bundle holds the MCP server. Runs of the CLI break the targets and send their spans to the collector, which forwards them to SigNoz. The MCP server breaks nothing: it asks a daemon for a run. All bundles share the tumult-e2e network.
    subgraph infra[infra: test targets]
        targets[PostgreSQL, Redis, MySQL, Kafka, SSH server]
    end
    subgraph observe[observe]
        col[OTel Collector :14317] --> signoz[SigNoz :3301]
    end
    subgraph tumult[tumult]
        mcp[tumult-mcp :3100]
    end
    run[tumult run] -->|faults| targets
    run -->|spans| col
    mcp -->|asks for a run| daemon[your tumultd]
```

| Bundle | Compose file | Command | What starts |
|---|---|---|---|
| **infra** | `docker-compose.yml` | `./start.sh infra` | PostgreSQL 16, Redis 7, MySQL 8, Kafka 3.8, an SSH server |
| **observe** | `docker-compose.observability.yml` | `./start.sh observe` | SigNoz and the OTel Collector |
| **tumult** | `docker-compose.tumult.yml` | `./start.sh tumult` | The MCP server (Streamable HTTP) |
| **aqe** | `docker-compose.aqe.yml` | `./start.sh aqe` | Agentic QE Fleet; needs a clone in `../agentic-qe` |

`./start.sh` alone starts infra and observe. `./start.sh all` starts all
four; with no clone in `../agentic-qe` it skips aqe and says so.
`./start.sh status` lists the containers, and `./start.sh down` stops
infra, observe and tumult and keeps their data. Start infra first: the
other bundles use its `tumult-e2e` network.

The Krönika demo is not a bundle: it is one compose project, `tumult-demo`,
with the one-command demo. `make demo` starts all of it, and writes the
`KRONIKA_*` values to `.env` when they are missing. The
[other ways to run](../docs/get-started/other-ways-to-run.md#the-whole-platform-in-the-web-ui)
page gives the rules for the values.

## Run an experiment against the lab

```bash
./start.sh
export OTEL_EXPORTER_OTLP_ENDPOINT=http://localhost:14317
tumult run examples/redis-chaos.toon
open http://localhost:3301                     # the traces in SigNoz
```

The PostgreSQL failover and restore examples need the demo stack, not the
lab: see [the demo](../demo/README.md#the-dr-examples-and-the-demo-gameday).

Settings for the plugins and the lab targets:

```bash
export TUMULT_PG_HOST=localhost TUMULT_PG_PORT=15432
export TUMULT_PG_USER=tumult TUMULT_PG_PASSWORD=tumult_test TUMULT_PG_DATABASE=tumult_test
export TUMULT_REDIS_HOST=localhost TUMULT_REDIS_PORT=16379
export TUMULT_KAFKA_BOOTSTRAP=localhost:19092
```

`make ssh-key` copies the test key of the SSH server (user `tumult`, key
login only) to `/tmp/tumult-test-key`.

### The MCP server

```bash
./start.sh tumult                              # then http://localhost:3100/mcp
```

This bundle starts no daemon, so its server only reads. It takes the shared
token `TUMULT_MCP_TOKEN`, `tumult-dev` when you set none. An agent asks for a
run through it when you name a `tumultd` it reaches. That daemon runs it, on
its own host, so this container has no Docker socket. Turn the shared token off:

```bash
export TUMULT_MCP_DAEMON_URL=https://tumultd.example.org:4318
TUMULT_MCP_TOKEN= ./start.sh tumult
```

Each user then gives their agent a
[token for MCP](../docs/guides/mcp-guide.md#tokens-for-agents) of that
daemon. Agentic QE takes it from `AQE_MCP_TOKEN`. A daemon with no TLS on a
network you trust needs `TUMULT_MCP_DAEMON_INSECURE=1`. The demo stack has a
daemon: use [`make mcp-token`](../demo/README.md#your-own-ai-agent) there.

To call it from another machine, first
[open its port](#who-can-reach-the-ports). Then name the host or the address
in the URL in `TUMULT_MCP_ALLOWED_HOSTS`, as the
[MCP guide](../docs/guides/mcp-guide.md#host-names) says.

The tools read and write files in `/workspace`: the examples, the GameDays
and the journals of the runs. A relative path starts there, such as
`examples/postgres-failover.toon`.

The MCP server and Agentic QE send their spans to `tumult-collector`, the
collector of the observe bundle. `OTEL_EXPORTER_OTLP_ENDPOINT` changes it
for the MCP server. The compose file reads it from your shell, so unset a
`localhost` value first: inside the container, `localhost` is the
container. To pull the image instead of building it:
`docker compose -f docker/docker-compose.tumult.yml pull`.

## Ports

Targets and the collector use ports from 10000 up. Two clashes:

- The observe bundle and the Krönika demo both publish `14317` and
  `14318`, and the observe bundle and the demo both publish SigNoz on
  `3301`, so do not run both with the default ports.
- The observe bundle publishes SigNoz on `4317` and `4318`. A `tumultd`
  started on the host with its defaults listens on the same ports. Stop
  one, or start `tumultd` with `KRONIKA_OTLP_GRPC_ADDR` and
  `KRONIKA_OTLP_HTTP_ADDR` set to other ports.

| Bundle | Service | Port |
|---|---|---|
| infra | PostgreSQL, Redis, MySQL | 15432, 16379, 13306 |
| infra | Kafka (KRaft), SSH server | 19092, 12222 |
| observe | SigNoz UI | 3301 |
| observe | SigNoz OTLP gRPC and HTTP | 4317, 4318 |
| observe | Collector OTLP gRPC, HTTP, Arrow | 14317, 14318, 14319 |
| observe | Collector Prometheus, self-telemetry, health | 18889, 18888, 13133 |
| tumult | MCP server | 3100 |
| Krönika demo (project `tumult-demo`) | tumultd: OTLP, web UI and API | 14317, 14318 |

### Who can reach the ports

The ports of every stack here are on 127.0.0.1, so only this machine reaches
them. For the bundles, the Grafana stack and the optional collector, one
variable gives another address:

```bash
export TUMULT_BIND_ADDRESS=192.0.2.7           # an address of this machine
./start.sh observe
```

It holds for every port of the stacks you start from that shell. The Krönika
demo and the learn labs do not read it.

Before you set it:

| Stack | What to do first |
|---|---|
| The MCP server | Set a strong `TUMULT_MCP_TOKEN`, such as the output of `openssl rand -hex 32`. Or name a daemon and turn the shared token off |
| The test targets | They have fixed passwords. Open them only on a network you trust |
| SigNoz, the collectors, Grafana | Set `SIGNOZ_PASSWORD` before the first start: without it SigNoz has a password that everyone can read here. The collectors take data from anyone who reaches them. Open them only on a network you trust |

Containers of the lab reach each other by name, on the `tumult-e2e` network.
A container outside it can not reach a port on 127.0.0.1 through the address
of the host: let it join `tumult-e2e`. Kafka gives its clients the address
`localhost:19092`, so from another machine it does not work.

## Files

| File | What it is |
|---|---|
| `docker-compose.yml` | The test targets |
| `docker-compose.observability.yml` | SigNoz and the OTel Collector |
| `docker-compose.tumult.yml` | The MCP server |
| `docker-compose.aqe.yml` | Agentic QE Fleet |
| `docker-compose.kronika.yml` | The Krönika demo: tumultd with entity events on, seed, report and forecast; one project with `docker-compose.demo.yml` and `docker-compose.labs.yml` |
| `docker-compose.labs.yml` | The learn labs of `make demo`: the labs shell on 127.0.0.1:8088 (image `labs/engine/Dockerfile`) and the target of the chaos lab |
| `docker-compose.kronika-collector.yml` | An optional collector that forwards to a tumultd on the host |
| `docker-compose.grafana-full.yml` | Tempo, Mimir, Loki and Grafana; see the [Grafana guide](../docs/guides/grafana-stack.md) |
| `docker-compose.demo.yml` | The one-command demo of `make demo`, with `docker-compose.kronika.yml` and `docker-compose.labs.yml`; see the [demo README](../demo/README.md) |
| `Dockerfile.tumult`, `Dockerfile.tumult-mcp`, `Dockerfile.tumultd` | The three published images |
| `Dockerfile.sshd` | The SSH test target `tumult-sshd:lab`, also the stress-ng of the Pumba stress steps |
| `Dockerfile.demo-*` | The images of the demo stack |
| `tumult-collector/config.yaml` | The collector pipeline |
| `tumult-collector/tumultd.yaml` | The traces and host entity pipelines to tumultd that the demo collector adds |
| `tumult-collector/signoz-1.yaml`, `signoz-0.yaml` | The demo collector with SigNoz (the default) and without it (`SIGNOZ=0`) |
| `signoz/` | The image and the settings of the ClickHouse of SigNoz, the settings of its collector, and the dashboards |

## When something goes wrong

| Problem | Fix |
|---|---|
| A port is taken | Change the port in the compose file |
| Another machine can not reach a port | See [who can reach the ports](#who-can-reach-the-ports) |
| The build is slow | Pull the published images: `docker compose pull` |
| Kafka is slow to start | KRaft needs about 30 seconds: `docker compose logs kafka` |
| SigNoz takes minutes at its first start | It makes its tables. The next start takes seconds |
| SigNoz asks for a sign-in | See [its account](signoz/README.md#the-account) |
| SigNoz shows nothing | Wait 30 seconds for the first data |
| ClickHouse runs out of memory | Give Docker 4 GB or more |

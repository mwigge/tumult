# Tumult one-command demo

One command starts a small real system and Tumult next to it: an order
service on Postgres under steady load, the Tumult MCP server, an OTel
Collector, SigNoz, Krönika (the web UI of Tumult) and the learn labs, with
the tour that drives Tumult through the MCP server. It then runs one fault
per domain, so the dashboards and Krönika have data when you open them.

Other ways to try Tumult, such as the Krönika web UI or the Chaos Lab, are
on [Get started](../docs/get-started/other-ways-to-run.md).

## Start it

```bash
make demo          # build, start, run the fault sweep once, print the addresses
SIGNOZ=0 make demo # the same without SigNoz, on a small machine
# explore, then:
make demo-stop     # stop it and keep its data
make lab-reset LAB=chaos   # start one learn lab again from new; Krönika keeps its runs
make demo-reset    # delete all its data and start again
make demo-down     # stop and remove the volumes, the data of Krönika too
make lab-check     # delete all its data, start it again and check every learn lab
```

`make demo` runs [`scripts/demo-up.sh`](../scripts/demo-up.sh), the same
start as `install.sh`. It ends with the addresses: Krönika at
<http://localhost:14318/>, the learn labs at **http://localhost:8088**, with
the tour at <http://localhost:8088/tour/>, and SigNoz at
<http://localhost:3301/>. Sign in to Krönika as `admin` with the password
`admin`, and to SigNoz as `admin@tumult.local` with the password
`Tumult-local-1`. The first start takes a few minutes longer: SigNoz makes its
tables. It writes its tokens to `.env` when they are missing, the token
tumult-mcp sends its journals with too, and keeps `SIGNOZ` and
`COMPOSE_PROFILES` there. `make ui`,
`make ui-down` and `make ui-reset` are other names of `make demo`,
`make demo-stop` and `make demo-reset`.

The limits of memory of the stack add up to 11 GB, 3.5 GB of them for
SigNoz. `SIGNOZ=0` leaves SigNoz out, and with it 3.5 GB. `make demo`
warns when Docker has less memory than the limits.
Two more small servers, our own, start only when you ask for them:
`COMPOSE_PROFILES=dynatrace-stand-in` stands in for Dynatrace (see
[Try it with no account](../docs/operate/connect-dynatrace.md#try-it-with-no-account)),
and `COMPOSE_PROFILES=incident-stand-ins` for PagerDuty and incident.io (see
[Try them with no account](../docs/operate/incidents-of-your-tools.md#see-it-in-the-demo)).
The
[README](../README.md#what-the-install-starts) lists every service with its
limit.

## What runs

The demo, SigNoz, Krönika and the learn labs are one compose project,
`tumult-demo`, of `docker/docker-compose.demo.yml`,
`docker/docker-compose.kronika.yml` and `docker/docker-compose.labs.yml`,
on one Docker network, `tumult-demo`. Every host port is on 127.0.0.1, and
every service has a limit of memory and CPU. Names, ports, limits and
environment are fixed in [`CONTRACT.md`](./CONTRACT.md).

```mermaid
flowchart TD
    accTitle: The demo stack
    accDescr: demo-traffic sends load to demo-app, which uses demo-postgres. demo-postgres streams to its standby, demo-postgres-standby. The tour of the labs shell asks tumult-mcp for a run over MCP, and tumult-mcp asks tumultd of Krönika. A person approves the run. tumultd runs it, and reaches the targets through the Docker socket, the tumult-net proxy and SSH to demo-sshd. demo-app sends telemetry to the collector, which forwards everything to SigNoz, and the traces and the host to tumultd. SIGNOZ=0 leaves SigNoz out. The labs shell runs the chaos lab against chaos-target and the performance lab against shop, with no Docker socket, and sends the journal of each lab run to tumultd and its traces to the collector.
    traffic[demo-traffic] -->|HTTP| app[demo-app :8080]
    app -->|SQL| pg[(demo-postgres :5433)]
    pg -->|streams to| standby[(demo-postgres-standby)]
    labs[labs shell :8088] -->|tour, MCP over HTTP| mcp[tumult-mcp :3100]
    labs -->|chaos lab, HTTP| target[chaos-target]
    labs -->|performance lab, oha| shop[shop]
    mcp -->|asks for a run| kronika[tumultd of Krönika :14318]
    person[A person, as admin] -->|approves| kronika
    kronika -->|net proxy| app
    kronika -->|the calls of the steps| proxy[docker-proxy]
    proxy -->|Docker socket| app
    kronika -->|SSH| sshd[demo-sshd :2222]
    labs -->|journals, env lab| kronika
    app -->|OTLP| col[tumult-collector]
    labs -->|OTLP| col
    col -->|traces, host| kronika
    col --> signoz[SigNoz :3301]
```

| Part | What it does |
|---|---|
| **demo-app** | Sends a span per request |
| **demo-traffic** | Keeps a steady load on demo-app, so there is always live signal to disrupt |
| **tumult-mcp** | The MCP server. The tour of the labs shell is its MCP client. It starts no step, so it has no Docker socket: it asks tumultd for a run, as the user of the token |
| **tumultd** | Judges each run, waits for a person to approve it, and runs it. Its tool policy, `docker/policies/demo.toon`, names the demo targets only, so a step on another container of your machine is refused |
| **docker-proxy** | The one container with the Docker socket. It passes the Docker calls of the demo steps, and refuses every other one. See [The Docker proxy](../docs/guides/production-deployment.md#the-docker-proxy-of-the-demo) |
| **tumult-collector** | Takes spans from the app and from the labs and sends them to **SigNoz**, and the traces and the host the demo runs on to **tumultd** as well. It publishes no OTLP port: tumultd has 14317 and 14318 |
| **Krönika** | That `tumultd` with its seed and report. `make demo-stop` stops the whole stack and keeps its data |
| **labs** | The labs shell. Each lab run goes to Krönika in the environment `lab`, under its own legal entity, Tumult Learning Lab, so the DORA view of Demo Firm stays as it is. The tour runs the experiments of this folder, in the environment `demo` |
| **lab-setup** | Makes the user `lab-runner` whose token the labs send runs with, and the users `learner` and `reviewer`, who see the environment `lab` only. See [See your lab runs in Krönika](../docs/get-started/see-lab-runs-in-kronika.md) |

## The tour

The tour of the labs shell, at <http://localhost:8088/tour/>, drives Tumult
through tumult-mcp, as an AI agent does. Each step of a lesson is one MCP
tool call:

1. **Run your first experiment**: discover, validate, dry-run and ask for
   `demo-postgres.toon` (`tumult_discover`, `tumult_validate`,
   `tumult_dry_run`, `tumult_submit_run`). You approve the run in Krönika as
   `admin`. The page then says **Saved in Krönika** and links to the run.
2. **Read your run in Krönika**: the **Experiments** page lists the runs,
   and the **DORA** view shows what they prove.
3. **Find what to test next**: the **Star Map** shows what was tested and
   the risks it found.
4. **Break one part of the demo**: one experiment of nine of the domains
   below. The tour leaves out agentic-trajectory.
5. **Watch a guardrail halt a run**: `demo-guard-halt.toon`. Its guard
   halts the run when demo-app turns unhealthy, so **halted** is the
   expected result.
6. **From SLO to DORA**: read the test advice of two SLOs of api-worker,
   then ask for `kronika/experiments/api-worker-jobs-slo.toon`, approve it,
   and follow the run to the page of the SLO and to
   the DORA evidence. See
   [From SLO to DORA in the tour](../docs/get-started/tour-slo-to-dora.md).

The tour asks for the files of this folder, and for the SLO example of the
Krönika demo. It calls tumult-mcp as the user `demo-tour`, an operator, who
can ask for a run and never approve one. While a request waits for you, the
other labs can run. `lab-setup` makes the token of that user at
the first start, keeps it at the next ones, and makes a new one before it
ends. See [Take the tour](../docs/get-started/take-the-tour.md).

## Your own AI agent

With the stack up, one command gives your agent a token:

```bash
make mcp-token
```

It prints the settings of an MCP client, with the address and the token.
The agent acts as the user `demo-agent`, an operator, and its runs land in
Krönika. The token is shown once and ends after 30 days. To end it sooner,
sign in as `admin` and revoke it on the **Users** page. The
[MCP guide](../docs/guides/mcp-guide.md#tokens-for-agents) says what such a
token can do.

## Fault domains

One experiment per domain in [`experiments/`](./experiments/). Each checks
the steady state, injects a real fault and checks recovery.

| Domain | Experiment | How |
|---|---|---|
| net | `demo-net.toon` | `tumult-net` proxy in front of demo-app adds 300 ms |
| postgres | `demo-postgres.toon` | `kill-connections` of `tumult-db-postgres`, inside the demo-postgres container. One check logs in from outside, with the password from the variable `DEMO_POSTGRES_PASSWORD` of tumultd |
| container | `demo-container.toon` | `docker pause` and `unpause` of demo-postgres |
| stress | `demo-stress.toon` | `cpu-stress` of `tumult-stress`: load on the CPU next to demo-app, from the container of tumultd |
| process | `demo-process.toon` | `SIGSTOP` and `SIGCONT` to the main process of demo-app |
| ssh | `demo-ssh.toon` | `tumult-ssh` runs commands, also a stress-ng burst, on demo-sshd |
| agentic | `demo-agentic.toon` | `smoke` of `tumult-agentic`: bad model output, with a fake adapter |
| agentic-trajectory | `demo-agentic-trajectory.toon` | `trajectory` of `tumult-agentic`: a poisoned retrieval and a reflection loop |
| timewarp-clock | `demo-timewarp-clock.toon` | A skewed clock refuses a short-lived token |
| timewarp-entropy | `demo-timewarp-entropy.toon` | Load on the random number generator; crypto still completes |

Outside the sweep: `demo-guard-halt.toon` (the guardrail lesson of the tour), and
`demo-topo-lock.toon`, `demo-topo-blind.toon` and `demo-topo-recommended.toon`, which belong to
[`scripts/demo-topology.sh`](../scripts/demo-topology.sh).
`make demo-check` runs all of them.

## The DR examples and the demo GameDay

`make demo-check` also runs two disaster recovery examples and a GameDay.
Each one says what it proves:

| Run | What it proves |
|---|---|
| [`examples/postgres-failover.toon`](../examples/postgres-failover.toon) | The primary stops, the standby is promoted and takes writes, and the app follows it. The RTO runs from the first read that saw the outage to the read where the app was back, within 30 s. |
| [`examples/postgres-restore-rpo.toon`](../examples/postgres-restore-rpo.toon) | The orders database is lost and restored from a backup taken before the last 4 seconds of writes, so those writes are lost. The RPO is the seconds lost, 4 to 7 in the demo, within 10 s. The RTO runs until the app reads its orders again, within 30 s. |
| [`kronika/gamedays/platform-resilience.gameday.toon`](./kronika/gamedays/platform-resilience.gameday.toon) | Four steps, each with a fault its steady-state probe sees. Three recover. The queue loss step fails by design, and the GameDay requires a recovery of each step, so its score is 0.86 with a recovery of 0.75. That is below 0.90, so `tumult gameday run` exits 1. |

The steady-state probes of these runs only read. A probe that wrote, such
as one that made the directory it checks, would heal the fault it is
there to see: the runner reads it again while the fault is on. A control
or a step of the method sets the stage instead.

The failover leaves a promoted standby and a stopped primary, and the
restore leaves a database without the orders placed after its backup. The
check makes the pair again before and after each example. To do it by
hand:

```bash
docker compose --env-file .env -f docker/docker-compose.demo.yml rm -sfv demo-postgres-standby
docker compose --env-file .env -f docker/docker-compose.demo.yml up -d --wait demo-postgres demo-postgres-standby
```

The new standby copies the primary when it starts.

## make demo-check

The smoke test of the demo. **It deletes all the data of the demo stack**,
the runs in Krönika and the traces in SigNoz with it, and starts the stack
again from nothing. Its first line says so. It then waits for health, runs
the sweep, the DR examples and the demo GameDay, and checks five things.
It exits with a code other than 0 on any failure, and leaves the stack up.

```bash
make demo-check            # deletes the data of the stack, starts it, checks it
SIGNOZ=0 make demo-check   # the same without SigNoz
```

The start is `scripts/demo-up.sh --check`. It takes the stack down with its
volumes, every profile with it, and starts it as `make demo` does, without
the warm-up. `SIGNOZ` of the command line or of `.env` counts, as for
`make demo`. The check asks for each run through tumult-mcp as `demo-tour`,
approves it as `admin` through the API, and prints both names
(`scripts/stack_run.py`). A run that is refused or left waiting is a
failure with its reason. The check then asks the Krönika of the stack, on
port 14318 with the token of `admin` in `.env`.

| Check | How |
|---|---|
| **Each journal is as expected** | `scripts/check-proof-journals.py` compares each journal with `demo/experiments/expectations.json` (status, steady state before and after, rollbacks, objective verdicts). It compares the journals the Krönika seed left in its container with `demo/kronika/experiments/expectations.json`, the DR examples with `examples/expectations.json`, which also names the RPO the restore must measure, and the GameDay with `demo/kronika/gamedays/expectations.json`, which also names its score. The check prints the RTO and the RPO each DR example measured |
| **The DR examples are DR evidence** | `scripts/dr-check.py` asks Krönika. See the table below |
| **Telemetry arrived** | The collector counts accepted spans on `:18888` |
| **The demo incident is read back** | The seed of the Krönika demo imports `kronika/incidents/demo-incident.json`, a made-up incident of the demo entity, through `POST /api/incidents/import`. Its days count back from the day of the seed. `scripts/incident-check.py` then asks Krönika. See the table below |
| **The Star Map holds** | Krönika has entity events on, and the collector sends it the traces of the demo and the host the demo runs on. So the map must show the database of the demo app as an external peer, and that host as `live`, with `demo-app` on it. The collector and the spans get the same `host.id` from a fixed demo machine id (`docker/tumult-collector/demo-machine-id`), so the check runs the same on any Docker host. The check suppresses one risk to show a suppressed one: it may write, as it deleted the data first |

What the two scripts ask Krönika:

| Script | Question | What must hold |
|---|---|---|
| `scripts/dr-check.py` | `GET /api/dr` | Each DR example is a DR test that is met and recovered, and the restore has its RPO in the range of `examples/expectations.json` |
| | `GET /dr` | It serves the DR page. It is the app shell, built in the browser, so the check also reads the route module of the page. This proves the page is in the build, not what it shows |
| | The DR test report of `demo-postgres`, the DORA evidence pack | The report names the restore with its RPO and its verdict, and the pack holds the row of RTS 2024/1774 Art. 26 |
| | `GET /api/dora` | The plan scenario `backup_restore` is passed by the restore, for `cif-0001`, the function `demo/kronika/org.yaml` binds `demo-postgres` to |
| | Each DORA export | It answers with its file: the catalogue, the OSCAL catalog, the OSCAL results of Demo Firm and the register of information (B_06.01) |
| `scripts/incident-check.py` | `GET /api/incidents` | It lists `DEMO-INC-1` with its three reports and its links to `cif-0001`, `api-worker` and the api-worker freeze test, and the incident feed is connected. The incident is closed, as the linked test passed after it, and its intermediate report reads as late |
| | `GET /api/dora` | It lists the incident feed as connected |

After a check, Krönika holds more than after `make demo`: the seed, the
sweep, the two DR examples and the four runs of the GameDay, all in the
environment `demo`. No check reads a count as an exact number: each finds
its runs by their id or asks for at least a number. So the counts of runs,
tested systems, definitions and failed runs on the Star Map, and of
observations in the OSCAL results, are higher, and the number of gap nodes
is lower. The SLOs, the incident and the register of information stay as
the seed made them.

`make demo` uses the same script to warm the dashboards and fill Krönika
with runs, without failing. That warm-up runs the CLI in the container of
`tumultd`, as you would, and approves nothing.

## Ports

Every port is on 127.0.0.1 only. A setting in `.env` moves each one; the
table gives the port without it. The addresses that `make demo` prints
follow these settings.

| Port | Service | Setting in `.env` |
|---|---|---|
| 8080 | demo-app | `DEMO_APP_PORT` |
| 8088 | labs, the labs shell: the tour at `/tour/`, the chaos lab at `/chaos/`, the performance lab at `/perf/`, the DR lab at `/dr/`, the resilience lab at `/resilience/` | `LABS_PORT` |
| 5433 | demo-postgres | `DEMO_POSTGRES_PORT` |
| 2222 | demo-sshd | `DEMO_SSH_PORT` |
| 3100 | tumult-mcp (HTTP) | `TUMULT_MCP_PORT` |
| 3301 | SigNoz UI, not with `SIGNOZ=0` | `SIGNOZ_PORT` |
| 3302 | dynatrace-stand-in, only with its profile. It is not Dynatrace | `DYNATRACE_STAND_IN_PORT` |
| 3303 | incident-stand-ins, only with its profile. It is not PagerDuty and not incident.io | `INCIDENT_STAND_INS_PORT` |
| 14317 | Krönika (tumultd): OTLP gRPC | `KRONIKA_HOST_GRPC_PORT` |
| 14318 | Krönika (tumultd): OTLP HTTP, the web UI and the API | `KRONIKA_HOST_HTTP_PORT` |
| 18888 | Collector self-telemetry | `COLLECTOR_METRICS_PORT` |

A Krönika that Tumult 3.0.10 or earlier started runs as the
compose project `tumult-kronika`, and holds 14317, 14318 and the same
container names. `make demo` stops it first. Its data stays in its own
volume, and `make demo` prints the `docker volume rm` line that deletes it.

### A port is already allocated

`make demo`, `make demo-reset`, `make demo-check` and `install.sh` check
every port of the table first. When another container or program holds
one, they stop before they delete or build anything. The message names
each taken port, what it is for, what holds it, and two fixes:

1. Free the port: `docker stop <name>` for a container, or stop the
   program that `lsof -nP -iTCP:<port> -sTCP:LISTEN` names.
2. Or move the port: set its setting to a free port in `.env`, such as
   `DEMO_POSTGRES_PORT=5434`.

Then run the command again. The start never moves a port by itself, as
the address would change. The one exception is Krönika: when another
container holds 14318, it takes 24317 and 24318 and keeps them in `.env`.
A port you move changes its address: the lesson pages and the docs give
the default ports.

## Limits

The demo runs in plain Docker Compose; the only extra right is the Docker
socket, which `docker-proxy` alone has. Each service has a limit of memory and CPU; the table is in
[`CONTRACT.md`](./CONTRACT.md).

| Limit | Why |
|---|---|
| **No Kubernetes** | The `tumult-kubernetes` plugin is in the image and works against a real cluster |
| **net** | The proxy sits in front of demo-app, not between demo-app and Postgres, because the database URL of the app is fixed at start |
| **postgres** | `demo-postgres.toon` runs the `psql` of the Postgres container. Same SQL as `tumult-db-postgres`. The DR examples run the actions of `tumult-db-postgres` with the `psql`, `pg_dump` and `pg_restore` of the runner image, of PostgreSQL 16 as the server |
| **stress** | `tumult-stress` loads its own machine, as a noisy neighbour of demo-app. Pumba loads one container, but it makes containers of its own, and `docker-proxy` refuses that. So the daemon refuses a Pumba fault at the dry run |
| **ssh** | The host key of demo-sshd changes with each build, so the step uses `host_key_policy: accept-any` |
| **agentic** | The fake adapters need no external API |

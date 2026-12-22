# Tumult

[![CI](https://github.com/mwigge/tumult/actions/workflows/ci.yml/badge.svg)](https://github.com/mwigge/tumult/actions/workflows/ci.yml)
[![Coverage](https://github.com/mwigge/tumult/actions/workflows/coverage.yml/badge.svg)](https://github.com/mwigge/tumult/actions/workflows/coverage.yml)
![Version](https://img.shields.io/badge/version-3.1.1-brightgreen)
![Rust](https://img.shields.io/badge/rust-1.92.0%2B-orange)
![License](https://img.shields.io/badge/license-Apache--2.0-blue)

Tumult is a resilience intelligence platform, written in Rust. You test your
systems. Tumult keeps the evidence and tells you what it means.

![The Star Map in Krönika, the web UI of Tumult](docs/images/3.0/screenshots/starmap.png)

## Install

```bash
curl -sSL https://raw.githubusercontent.com/mwigge/tumult/main/install.sh | sh
```

It builds the `tumult` CLI, starts test targets and the demo stack in
Docker and runs a check. Its last lines give the addresses and the password
of the web UI. It needs Git, Make, Docker with Compose v2 and the Buildx
plugin (Docker Desktop has both), and Rust 1.92.0 or newer.

## What the install starts

`install.sh` and `make demo` start one Docker stack, the compose project
`tumult-demo`: a small system to test, the web UI Krönika, SigNoz and the
learn labs. Each address is on 127.0.0.1 only, so other machines cannot
reach it.

```mermaid
flowchart LR
  accTitle: The demo stack of make demo
  accDescr: make demo starts one compose project. The demo app and tumult-mcp send traces to the collector, which sends them to SigNoz and to Krönika. tumult-mcp sends the journal of each run to Krönika, and the labs shell sends its lab runs there too.
  app["Demo app"] --> collector["Collector"]
  mcp["tumult-mcp"] --> collector
  collector --> signoz["SigNoz"]
  collector --> kronika["Krönika"]
  mcp -->|"journals"| kronika
  labs["Labs shell"] -->|"lab runs"| kronika
```

| Service | What it is for | Address | Memory limit | Measured use |
|---|---|---|---|---|
| `tumultd` | Krönika: the web UI, the API and the store of Tumult | `127.0.0.1:14318` web UI and API, `127.0.0.1:14317` OTLP | 1.5 GB | 45 MB |
| `seed` | Fills Krönika with demo runs, a GameDay and SLOs, then stops | none | 512 MB | stops when done |
| `report` | Saves the reports of Krönika in `demo-out/`, then stops | none | 64 MB | stops when done |
| `forecastd` | Forecasts for Krönika, only with `COMPOSE_PROFILES=forecast` | none | 2 GB | not started |
| `signoz` | SigNoz: traces, metrics and dashboards | `127.0.0.1:3301` | 4 GB | 1.9 GB |
| `tumult-collector` | Sends the traces to SigNoz and to Krönika | `127.0.0.1:18888` its own metrics | 1 GB | 100 MB |
| `tumult-mcp` | The MCP server of Tumult, which runs the demo experiments of the tour | `127.0.0.1:3100` | 1 GB | 20 MB |
| `tumult-mcp-volumes` | Gives the volumes of `tumult-mcp` to its user, then stops | none | 64 MB | stops when done |
| `demo-app` | An order service to test | `127.0.0.1:8080` | 256 MB | 6 MB |
| `demo-traffic` | Steady load on the order service | none | 128 MB | 2 MB |
| `demo-postgres` | The database of the order service | `127.0.0.1:5433` | 384 MB | 17 MB |
| `demo-postgres-standby` | A standby of that database, for failover tests | none | 384 MB | 6 MB |
| `demo-sshd` | An SSH server to test | `127.0.0.1:2222` | 128 MB | 3 MB |
| `labs` | The learn labs: the labs shell, with the tour at `/tour/`, the chaos lab at `/chaos/`, the performance lab at `/perf/`, the DR lab at `/dr/` and the resilience lab at `/resilience/`. Each run is saved in Krönika | `127.0.0.1:8088` | 768 MB | 11 MB |
| `chaos-target` | The small API the chaos lab breaks. In the resilience lab it is the payment provider of the shop | none | 128 MB | 5 MB |
| `shop` | The small shop the performance lab puts under load. In a run of the resilience lab it also calls `dr-orders`, or `chaos-target` as its payment provider, for each checkout | none | 128 MB | 5 MB |
| `lab-pg-primary` | The Postgres primary the DR lab backs up, breaks and restores | none | 384 MB | 14 MB |
| `lab-pg-standby` | A standby of that primary, for the failover lessons of the DR lab | none | 384 MB | 9 MB |
| `dr-orders` | An orders app that writes to the DR pair, so the DR lab can measure what a loss costs | none | 128 MB | 16 MB |
| `chaos-setup` | Makes the key the labs and their targets share, then stops | none | 64 MB | stops when done |
| `dr-setup` | Makes the passwords of the DR pair, then stops | none | 64 MB | stops when done |
| `lab-setup` | Makes the lab users of Krönika (`learner`, `reviewer`), the token the labs save their runs with and a token of `learner` for the drill by hand and the plan of a fix of the DR lab, then stops | none | 64 MB | stops when done |

The memory limits add up to 11.4 GB, 4 GB of it for SigNoz. With `SIGNOZ=0`
they add up to 7.4 GB. These are limits, not what the stack uses. `make
demo` warns when Docker has less memory than the limits. **Measured use**
is the most each service used after a settled `make demo`, with SigNoz:
`scripts/proof/memory/measure.sh` reads it from `docker stats` for each
release.

Measured use in all: 2.1 GB.

Each address above has the port the stack takes by default. A setting in
`.env` moves each port, and `make demo` checks them all before it deletes
or builds anything: see
[A port is already allocated](demo/README.md#a-port-is-already-allocated).

The install also starts the test targets of `docker/docker-compose.yml`
(`make up-targets`), for `tumult run examples/...`. They have no memory
limit, and their ports are open on every address of the machine.

| Service | What it is for | Port | Memory limit |
|---|---|---|---|
| `postgres` | PostgreSQL 16, a target to test | `15432` | none |
| `redis` | Redis 7, a target to test | `16379` | none |
| `mysql` | MySQL 8, a target to test | `13306` | none |
| `kafka` | Kafka 3.8, a target to test | `19092` | none |
| `sshd` | An SSH server, a target to test | `12222` | none |

Leave parts out:

- `SIGNOZ=0 make demo`, or `SIGNOZ=0` in `.env`: no SigNoz, and 4 GB less.
  `SIGNOZ=1 make demo` brings it back.
- `TUMULT_SKIP_DEMO=1`: the install starts no container: no demo stack
  and no targets, and it needs no Docker
  (`curl ... | TUMULT_SKIP_DEMO=1 sh`). `TUMULT_SKIP_UI=1` works too.

Stop and reset:

```bash
make demo-stop    # stop the stack, keep its data
make lab-reset LAB=chaos   # start one learn lab again from new; Krönika keeps its runs
make demo-reset   # delete all its data and start again, also when the admin password is lost
make demo-down    # stop the stack and delete all its data
make down         # stop the test targets, keep their data
```

Each lab page has a **Reset the lab** button that sets its target back
without a restart. See [Reset a lab](docs/get-started/reset-a-lab.md).
`make lab-check` is the check of the learn labs: it starts the stack from
nothing, runs the lessons of each lab (the tour, the chaos, performance, DR
and resilience labs), resets each lab and checks that the lab runs stay apart
from Demo Firm. Last, it walks the first-time journey in a browser; set
`LAB_BROWSER_PYTHON` to a Python with Playwright for that part.

`make demo` prints the password of `admin`. It is in `.env` too, as
`KRONIKA_BOOTSTRAP_ADMIN_PASSWORD`. The user `learner` sees the runs of
the learn labs only; its password is `LAB_LEARNER_PASSWORD` in `.env`. See
[See your lab runs in Krönika](docs/get-started/see-lab-runs-in-kronika.md).
The user `reviewer` verifies the record of the drill by hand in the DR
lab; its password is `LAB_REVIEWER_PASSWORD` in `.env`. See
[A drill by hand](docs/get-started/dr-lesson-manual-drill.md). At the
start of the stack, `reviewer` also activates the SLOs of the labs, so the
last lesson of the resilience lab can follow a test from its SLO to the
DORA view. Before that, the stack sends 14 days of made-up traffic for each
lab SLO, with one bad day, so the SLO of the shop reads care. See
[From budget to evidence](docs/get-started/resilience-lesson-budget-to-evidence.md).

### Pulled or built

`make demo` and the install pull the images of `tumult`, `tumultd` and
`tumult-mcp` when the clone is a release: `HEAD` is the tag of the version
in `Cargo.toml` (`v3.1.1` for 3.1.1), and no file is changed. Then only the
small images are built: the demo app, its traffic, the SSH target, the
labs and their targets. Any other clone builds every image from source,
and so does `TUMULT_BUILD=1 make demo`. `make demo` says which way it goes,
and why.

From 3.1.1 on, each release has these images for `linux/amd64` and
`linux/arm64`, so a Mac with Apple silicon pulls images of its own kind. A
release before 3.1.1 has `linux/amd64` only. There, `make demo` builds from
source.

To run a release, check out its tag:

```bash
git fetch --tags
git checkout v3.1.1
make demo
```

### A slow or blocked network

- The builds fetch Debian packages over HTTPS, not plain HTTP on port 80.
  A download that stalls for 30 seconds is tried again, up to 5 times.
- A build that stops still keeps the steps it finished. Run `make demo`
  again: it starts at the step that failed.
- Run a release, as above. It pulls the three big images and builds only
  the small ones.
- Behind a proxy, set it in Docker Desktop: Settings > Resources > Proxies.
  Docker pulls the images through it.

## Try it

**New here?** Follow [Your first hour with Tumult](docs/get-started/first-hour.md):
one path from `make demo` to your first chaos lesson and its evidence in
Krönika, one step at a time.

**Run one experiment**, from the `tumult` folder:

```bash
tumult run examples/redis-chaos.toon
```

**See the whole platform** with demo data. The install started it: open
<http://localhost:14318/> and sign in as `admin` with the printed
password. The first sign-in asks for a new password. To start it again
later:

```bash
make demo   # prints the addresses, the password of admin and what to try
```

**Take the tour** at <http://localhost:8088/tour/>, in the same stack: run
your first experiment through the MCP server, step by step, and open it in
Krönika. See [Take the tour](docs/get-started/take-the-tour.md). Its last
lesson follows one test from the error budget of an SLO to the DORA
evidence: [From SLO to DORA](docs/get-started/tour-slo-to-dora.md).

**Learn chaos testing in your browser** at <http://localhost:8089>, or at
<http://localhost:8088/chaos/> in the same stack: predict what a fault
does, run it, and see whether Tumult measured what you predicted. Each
lesson card shows your progress. On its own, the lab needs Docker with the
Compose and buildx plugins:

```bash
cd chaos-lab && docker compose up -d --build --wait
```

## How it works

![The evidence loop: plan, run, observe, store, score, find risks, pick the next test](docs/images/3.0/diagrams/flow-evidence-loop.svg)

The daemon `tumultd` keeps [chaos, load, performance and disaster recovery
(DR) tests](https://tumult.rs/concepts/kinds-of-testing.html), drills by hand
and telemetry in one DuckDB [lake](https://tumult.rs/operate/lake.html). The
web UI Krönika, a CI gate and PDF reports show what it means.

| ![The DR page](docs/images/3.0/screenshots/dr.png) | ![A DR run](docs/images/3.0/screenshots/run-dr.png) |
|---|---|
| **[DR page](https://tumult.rs/guides/disaster-recovery.html).** What is due. | **A DR run.** Time down (RTO) and data lost (RPO). |
| ![The Resilience page](docs/images/3.0/screenshots/posture.png) | ![The DORA view](docs/images/3.0/screenshots/scores-dora.png) |
| **Resilience.** Ranked risks and test gaps. | **DORA.** Coverage per article, Art. 8 too. |
| ![The Performance page](docs/images/3.0/screenshots/performance.png) | ![A run report](docs/images/3.0/screenshots/report-html.png) |
| **Performance.** Did the new version get slower? | **Run report.** One HTML page per run. |
| ![The DORA history](docs/images/3.0/screenshots/dora-history.png) | ![Pass rate per target](docs/images/3.0/screenshots/pass-rate.png) |
| **DORA history** per quarter. | **Pass rate.** An aborted run proves nothing. |

[More pictures](https://tumult.rs/guides/platform-walkthrough.html).

## Learn labs

Learn resilience testing in your browser, with the real Tumult engine, on
small systems made to be broken. One command starts every lab, in the
demo stack:

```bash
make demo   # then open http://localhost:8088/ and take the tour first
```

![The home page of the labs shell: the tour first, a card for each lab, and Krönika](docs/images/3.0/screenshots/labs-home.png)

| Lab | What it teaches | Address | `make lab-reset` | Its targets |
|---|---|---|---|---|
| Tour | Your first experiment through the MCP server, your run in Krönika, a guardrail that halts a run, and one test from the error budget of an SLO to the DORA evidence | `127.0.0.1:8088/tour/` | `LAB=tour` | `demo-postgres`, `demo-postgres-standby`, `demo-app`, `demo-sshd`, `demo-traffic` |
| Chaos lab | Predict what one fault of a small API does, run it, and see if you were right: slow responses, HTTP failures, a lost cache and a slow database | `127.0.0.1:8088/chaos/`, alone on `127.0.0.1:8089` | `LAB=chaos` | `chaos-setup`, `chaos-target` |
| Performance lab | Put a small shop under load: a baseline, the slow tail, a leak, the capacity, a fault under load, a regression between builds, an SLO, and the DORA evidence of Art. 9 | `127.0.0.1:8088/perf/` | `LAB=perf` | `shop` |
| DR lab | Back up, lose and restore a Postgres pair: the RTO and the RPO, a missed target, a switchover, a failover, a drill by hand, and the evidence as an auditor reads it | `127.0.0.1:8088/dr/` | `LAB=dr` | `dr-setup`, `lab-pg-primary`, `lab-pg-standby`, `dr-orders` |
| Resilience lab | Faults under load: a failover on payday, a slow third party, a timeout and a fallback, a GameDay, the evidence, and the test the error budget allows | `127.0.0.1:8088/resilience/` | `LAB=resilience` | The targets of the Performance lab, the DR lab and the Chaos lab |

Each lab runs in the `labs` service of the stack, with the memory limit of
[What the install starts](#what-the-install-starts). Each run lands in
Krönika as evidence:

```mermaid
flowchart LR
  accTitle: Where a lab run goes
  accDescr: You open the labs shell on port 8088. The tour runs its experiments through tumult-mcp, and its runs count for Demo Firm in the environment demo. The chaos, performance, DR and resilience labs run tumult run with the token of lab-runner, and their runs count for Tumult Learning Lab in the environment lab. The user learner sees the lab runs only. The chaos lab alone, on port 8089, saves no run.
  you["You, in a browser"] --> shell["Labs shell<br/>127.0.0.1:8088"]
  shell --> tour["Tour"]
  shell --> labs["Chaos, performance,<br/>DR and resilience labs"]
  tour -->|"tumult_run_experiment"| mcp["tumult-mcp"]
  mcp -->|"journal"| demo["Krönika: Demo Firm<br/>environment demo"]
  labs -->|"tumult run,<br/>token of lab-runner"| lab["Krönika: Tumult Learning Lab<br/>environment lab"]
  learner["User learner"] -.->|"sees only"| lab
  alone["Chaos lab alone<br/>127.0.0.1:8089"] -.->|"--no-ingest"| none["No run saved"]
```

![A lab run in Krönika, in the environment lab](docs/images/3.0/screenshots/kronika-lab-run.png)

Read [Learn labs](https://tumult.rs/get-started/learn-labs.html): a page
for each lab, reset and troubleshooting. And the
[3.1.1 notes](https://tumult.rs/releases/3.1.1.html).

## From SLO to DORA evidence

| ![The page of an SLO in Krönika: its test advice care, and the tests of this SLO with the band at their start and the budget each burned](docs/images/3.0/screenshots/kronika-budget-slo.png) | ![The evidence of Art. 25(1) on the DORA view: each run with the SLO it named, the band at its start and the budget it burned](docs/images/3.0/screenshots/kronika-budget-art25.png) |
|---|---|
| **Test advice.** How hard you may test now, from the error budget. | **DORA evidence.** Each run with its SLO and what it cost. |

- **Test advice.** Each SLO gets a band, room, care, protect or freeze,
  from its budget left and the burn rate of the last day.
- **A run keeps it.** A run that names an SLO keeps the band at its start
  and the budget it burned.
- **DORA cites it.** Art. 24 and 25, the OSCAL results and the testing
  year report say why a test ran then and what it cost.
- **Freeze can hold a run.** A scheduled run waits when its SLO is in
  freeze and sets `freeze_holds: true`.

Read [From SLO to DORA evidence](https://tumult.rs/concepts/slo-to-dora-evidence.html)
and the [3.1.1 notes](https://tumult.rs/releases/3.1.1.html).

## GameDays with a score

| ![The scoreboard of a GameDay: the latest score 0.92 and gold, the achievements and the campaign history](docs/images/3.0/screenshots/gameday-scoreboard.png) | ![The GameDays list with each score, one stopped after 2 of 3 steps, and the team leaderboard](docs/images/3.0/screenshots/gamedays-board.png) |
|---|---|
| **Scoreboard.** Score, medal, achievements and every campaign. | **Team leaderboard.** Each GameDay and each team. |

- **Plan the day** in Krönika in five steps: the goal, the experiments,
  the targets, the medals and the frame of the day.
- **Win a medal.** Each campaign scores against 0.90: gold, silver or
  bronze. A campaign that stops scores the share it ran.
- **Play as teams.** Each step scores for the team that owns its
  experiment.
- **From the CLI too.** `tumult gameday run` lands on the same board when
  `TUMULT_DAEMON_URL` and an operator token in `TUMULT_DAEMON_TOKEN` are
  set.

```mermaid
flowchart LR
  accTitle: How the score of a GameDay campaign is made
  accDescr: Four parts come from the steps of a campaign, weighed 30, 25, 25 and 20 percent. The sum is multiplied by the share of the plan that ran, and the result gives the medal.
  parts["Pass rate 30%<br/>recovery in time 25%<br/>held under load 25%<br/>compliance covered 20%"] --> share["Times the share<br/>of the plan that ran"]
  share --> medal["Gold from 0.90<br/>silver from 0.75<br/>bronze from 0.50"]
```

Read the [GameDays guide](https://tumult.rs/guides/gamedays.html).

## The Star Map says what each thing is

| ![A host selected on the Star Map, with its addresses and operating system in the drawer](docs/images/3.0/screenshots/starmap-host.png) | ![A stateful set, its pod, the container of the pod and the node the pod runs on](docs/images/3.0/screenshots/starmap-entities.png) |
|---|---|
| **A host.** Its addresses, operating system and cloud. | **Every entity.** Nodes, workloads, pods and containers. |

- **Hosts, services and databases** show what telemetry said: addresses,
  ports, versions, the database and its instance. Nothing checks them.
- **Every entity** of entity events is on the map, with its liveness.
- **A topology file** loads while the daemon runs: `POST /api/topology`.

Read [Star Map data](https://tumult.rs/guides/star-map-data.html) and the
[3.1.0 notes](https://tumult.rs/releases/3.1.0.html).

## DORA data exchange

| ![Reporting readiness on the DORA view: the RoI code of each function, Download B_06.01 and the files for auditors](docs/images/3.0/screenshots/dora-exports.png) | ![The Incidents page: one row per incident, with its stage, dates, loop, late reports and links](docs/images/3.0/screenshots/incidents.png) |
|---|---|
| **Register of information.** B_06.01 out, your EBA package in. | **Incidents.** The reports you sent, and the tests that close them. |

- **Register of information.** Export template B_06.01, import the package
  you file, and check it against what the Star Map sees.
- **Incidents.** Import the reports you sent to Finansinspektionen or the
  CSSF. They score the incident rows of DORA.
- **OSCAL.** The DORA catalogue and your DORA view as OSCAL 1.2.1 files for
  an auditor.
- **Re-test after a change.** A new version of a critical service asks for
  a test. `tumult gate --retest fail` holds the release until one passes.

```mermaid
flowchart LR
  accTitle: DORA data exchange in 3.0.10
  accDescr: Three kinds of file come in, the register of information, incident reports and recorded changes, and go into the lake. The DORA score reads them. Four kinds of file go out, the B_06.01 table, the catalogue as JSON, the OSCAL catalog and profiles, and the DORA view as OSCAL results.
  roi["Register of information<br/>EBA package"] --> lake
  inc["Incident reports<br/>FI, CSSF or Tumult JSON"] --> lake
  chg["Recorded changes<br/>from CI or a person"] --> lake
  lake[("Lake")] --> score["DORA score"]
  score --> b0601["B_06.01 CSV"]
  score --> results["OSCAL results"]
  registry["Requirement registry"] --> catalog["Catalogue JSON,<br/>OSCAL catalog and profiles"]
```

## SLOs

| ![The SLOs page: each SLO with its attainment, error budget left and burn rate](docs/images/3.0/screenshots/slos.png) | ![The New SLO page, with a proposed SLI picked and the file checked](docs/images/3.0/screenshots/slos-new.png) |
|---|---|
| **SLOs.** Attainment, error budget left and burn rate. | **New SLO.** Five steps, from an SLI Tumult proposes. |

- **Follow** each SLO day by day. An approver activates it.
- **Run against it.** A run says what it cost the SLO, and reads an outage
  against RTS 2024/1772.
- **Share it** as OpenSLO v1. Active SLOs feed the DORA rows of Art. 10(2)
  and 17(3)(a).

Read the [3.0.10 notes](https://tumult.rs/releases/3.0.10.html) and the
[SLO guide](https://tumult.rs/guides/slis-and-slos.html).

## DORA evidence, type by type and year by year

| ![The twelve Art. 25(1) test types on the DORA view](docs/images/3.0/screenshots/scores-dora-test-types.png) | ![A testing year report (R6)](docs/images/3.0/screenshots/report-testing-year.png) |
|---|---|
| **Art. 25(1) test types.** The twelve types of test, and the runs and records behind each. | **The testing year (R6).** One function, one year, for the management body. |

- **One catalogue.** One id per DORA row. Old ids still work.
- **Numbers, not verdicts.** `tumult compliance` and GameDays show the
  evidence numbers. A GameDay shows its score against 0.90.
- **Know your faults.** `tumult discover` lists actions and probes apart,
  with new [plugin pages](https://tumult.rs/plugins/) for tumult-net,
  tumult-cloud and tumult-timewarp.

Every way to run makes one check before the first step:

```mermaid
flowchart LR
  accTitle: One check before every run
  accDescr: tumult run, a GameDay, the MCP tools, autopilot and the run queue of the daemon all make the check of tumult validate before the first step. A file that fails the check runs nothing.
  cli["tumult run"] --> check
  gameday["tumult gameday run"] --> check
  mcp["MCP tools and autopilot"] --> check
  queue["Daemon queue and schedules"] --> check
  check{"One check: file, DORA ids, placeholders, plugins, scripts"}
  check -->|passes| step["First step"]
  check -->|fails| stop["Nothing runs, one clear error"]
```

Read the [3.0.9 notes](https://tumult.rs/releases/3.0.9.html).

## The Star Map finds what you did not declare

| ![An external peer and its drawer](docs/images/3.0/screenshots/starmap-ext-peer.png) | ![Possibly the same, in a drawer](docs/images/3.0/screenshots/starmap-possibly-same.png) |
|---|---|
| **External peers.** Databases and APIs your services call, and the critical functions that reach them. | **Possibly the same.** Two names, maybe one thing. A person decides. |

```mermaid
flowchart LR
  accTitle: What the Star Map finds, and what a person decides
  accDescr: Spans give external peers and the details of each service and database. org.yaml gives every function. Entity events give hosts, workloads, pods and containers. A topology file gives the declared services. A suggested topology goes to a person, who may import it.
  spans["Spans"] --> peers["External peers, a risk until tested"] --> map["Star Map"]
  spans --> details["Addresses, ports, versions, database names"] --> map
  org["org.yaml, reloads with no restart"] --> fns["Every function, also a silent one"] --> map
  events["Entity events"] --> deps["Hosts, workloads, pods, containers: live, expired, gone"] --> map
  topo["Topology file, loads while the daemon runs"] --> declared["Declared services and what they depend on"] --> map
  spans --> suggest["tumult topology suggest"] --> person{"A person reviews"}
  person -->|"tumult topology import"| map
```

A suggestion is never evidence. No model runs inside: read
[ideas from auto-ontology](https://tumult.rs/concepts/auto-ontology.html).

## Safe by design

- Every run gets a risk tier, T0 to T3. A risky run starts when one other
  person approves it. For the riskiest tier that person is an admin.
- Two clicks stop all runs and roll them back.
- An audit trail shows any change.
- Roles: `viewer`, `operator`, `approver`, `admin`.

Chaos actions break things on purpose: try each one and its rollback in a
test environment first. Journals keep command output, so keep secrets out of
arguments. Reports are not legal or audit statements.

## AI agents

Tumult exposes 44 tools over MCP, on stdio or HTTP, for the revisions
2025-11-25 and 2026-07-28 of the standard. Read-only tools need the
`viewer` role, the others `operator`.

```bash
tumult mcp serve                                                   # stdio
tumult mcp serve --transport http --port 3100 --token "$MCP_TOKEN"
```

<details>
<summary>All 44 tools</summary>

| Area | Tools |
|---|---|
| Experiments | `tumult_run_experiment`, `tumult_validate`, `tumult_discover`, `tumult_create_experiment`, `tumult_list_experiments` |
| Journals and analytics | `tumult_read_journal`, `tumult_list_journals`, `tumult_analyze`, `tumult_analyze_store`, `tumult_store_stats`, `tumult_query_traces`, `tumult_report`, `tumult_compliance`, `tumult_trend` |
| GameDays | `tumult_gameday_run`, `tumult_gameday_analyze`, `tumult_gameday_create`, `tumult_gameday_list` |
| Intelligence | `tumult_recommend`, `tumult_coverage`, `tumult_agents`, `tumult_fault_catalog`, `tumult_scaffold_experiment` |
| Agentic testing | `tumult_agentic_list_scenarios`, `tumult_agentic_smoke`, `tumult_agentic_run_experiment` |
| ChaosGraph | `tumult_chaosgraph_query`, `tumult_chaosgraph_neighbors`, `tumult_chaosgraph_coverage_gaps`, `tumult_chaosgraph_cypher` |
| Topology | `tumult_topology_import`, `tumult_topology_map`, `tumult_compliance_lineage`, `tumult_recommend_injection` |
| Autopilot | `tumult_autopilot_run`, `tumult_autopilot_status`, `tumult_autopilot_respond`, `tumult_autopilot_export`, `tumult_autopilot_notify` |
| Manual registry | `tumult_manual_list`, `tumult_manual_get`, `tumult_manual_create_draft`, `tumult_manual_plans_list` |
| Access | `tumult_whoami` |

Thirty-four tools return structured content. Four tools can break things:
`tumult_run_experiment`, `tumult_gameday_run`, `tumult_autopilot_run` (with
`execute=true`) and `tumult_autopilot_respond` (with `approve=true`).

</details>

More in the [MCP guide](https://tumult.rs/guides/mcp-guide.html).

## Upgrading

Read the [3.1.1 notes](https://tumult.rs/releases/3.1.1.html) first.
3.1.2 moves the lake from v34 to v35. Back up the lake, replace the
binaries and restart: the first open copies the lake to
`lake.duckdb.v34-to-v35.bak`, then upgrades it. A 3.1.1 build refuses a
v35 lake. `make demo` needs the Docker Buildx plugin and adds a random
`TUMULT_MCP_TOKEN` to `.env`. Give Docker 11.4 GB of memory, or 7.4 GB
with `SIGNOZ=0`.

From 3.0.10 or earlier, read the
[3.1.0 notes](https://tumult.rs/releases/3.1.0.html) too: `make demo`
stops a Krönika of 3.0.10 or earlier and keeps its data. From 3.0.9 or
earlier, read the [3.0.10 notes](https://tumult.rs/releases/3.0.10.html)
as well: 3.0.10 moves the lake from v28 to v33, after a copy. Read
[the lake and its upgrades](https://tumult.rs/operate/lake.html).

## Security

Each pull request is scanned for secrets, code flaws, flawed dependencies
and unsafe workflows. Each image is scanned before a release tags it, and
the release ships SBOMs. Read [SECURITY.md](SECURITY.md) to report a flaw,
and the [security assessment](docs/security-assessment.md) for what was
checked and what was not. Its [Pentest](docs/security-assessment.md#pentest)
section says what an AI pentester found in Krönika, and what we did.

An experiment runs only the tools Tumult provides. Anything else, and on a
daemon each host, target and value of the host a run may reach, is listed
by an admin in one [tool policy file](docs/security/tool-policy-file.md).
A daemon starts a function that drops data or loads its host only when
its operator lists it.
Read [what an experiment may run](docs/security/what-an-experiment-may-run.md),
and [set up a daemon after the upgrade](docs/security/daemon-after-the-upgrade.md).

## Documentation

| I want to | Go to |
|---|---|
| Start | [Get started](https://tumult.rs/get-started/) |
| Learn the ideas | [Concepts](https://tumult.rs/concepts/): [kinds of testing](https://tumult.rs/concepts/kinds-of-testing.html), [regulations](https://tumult.rs/concepts/regulations.html) |
| Find a guide | [Guides](https://tumult.rs/guides/) |
| Look up a command | [CLI reference](https://tumult.rs/guides/cli-reference.html) |
| Run it for real | [Operate](https://tumult.rs/operate/) |
| See what changed | [Release notes](https://tumult.rs/releases/) |
| Report a security issue | [SECURITY.md](SECURITY.md) |
| Send a change | [CONTRIBUTING.md](CONTRIBUTING.md) |

## License

Apache-2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE).

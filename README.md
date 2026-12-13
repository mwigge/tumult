# Tumult

[![CI](https://github.com/mwigge/tumult/actions/workflows/ci.yml/badge.svg)](https://github.com/mwigge/tumult/actions/workflows/ci.yml)
[![Coverage](https://github.com/mwigge/tumult/actions/workflows/coverage.yml/badge.svg)](https://github.com/mwigge/tumult/actions/workflows/coverage.yml)
![Version](https://img.shields.io/badge/version-3.1.0-brightgreen)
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
of the web UI. It needs Git, Make, Docker and Rust 1.92.0 or newer.

## What the install starts

`install.sh` and `make demo` start one Docker stack, the compose project
`tumult-demo`: a small system to test, the web UI Krönika, SigNoz and the
learn labs. Each address is on 127.0.0.1 only, so other machines cannot
reach it.

| Service | What it is for | Address | Memory limit | Measured use |
|---|---|---|---|---|
| `tumultd` | Krönika: the web UI, the API and the store of Tumult | `127.0.0.1:14318` web UI and API, `127.0.0.1:14317` OTLP | 1.5 GB | measured at release |
| `seed` | Fills Krönika with demo runs, a GameDay and SLOs, then stops | none | 512 MB | measured at release |
| `report` | Saves the reports of Krönika in `demo-out/`, then stops | none | 64 MB | measured at release |
| `forecastd` | Forecasts for Krönika, only with `COMPOSE_PROFILES=forecast` | none | 2 GB | measured at release |
| `signoz` | SigNoz: traces, metrics and dashboards | `127.0.0.1:3301` | 4 GB | measured at release |
| `tumult-collector` | Sends the traces to SigNoz and to Krönika | `127.0.0.1:18888` its own metrics | 1 GB | measured at release |
| `tumult-mcp` | The MCP server of Tumult, which runs the demo experiments of the tour | `127.0.0.1:3100` | 1 GB | measured at release |
| `demo-app` | An order service to test | `127.0.0.1:8080` | 256 MB | measured at release |
| `demo-traffic` | Steady load on the order service | none | 128 MB | measured at release |
| `demo-postgres` | The database of the order service | `127.0.0.1:5433` | 384 MB | measured at release |
| `demo-postgres-standby` | A standby of that database, for failover tests | none | 384 MB | measured at release |
| `demo-sshd` | An SSH server to test | `127.0.0.1:2222` | 128 MB | measured at release |
| `labs` | The learn labs: the labs shell, with the tour at `/tour/` and the chaos lab at `/chaos/`. Each run is saved in Krönika | `127.0.0.1:8088` | 768 MB | measured at release |
| `chaos-target` | The small API the chaos lab breaks | none | 128 MB | measured at release |
| `chaos-setup` | Makes the key the chaos lab and its API share, then stops | none | 64 MB | measured at release |
| `lab-setup` | Makes the lab users of Krönika (`learner`, `reviewer`) and the token the labs save their runs with, then stops | none | 64 MB | measured at release |

The memory limits add up to 10.3 GB, 4 GB of it for SigNoz. With `SIGNOZ=0`
they add up to 6.3 GB. These are limits, not what the stack uses. `make
demo` warns when Docker has less memory than the limits. **Measured use**
is the most each service used after a settled `make demo`, with SigNoz:
`scripts/proof/memory/measure.sh` reads it from `docker stats` for each
release.

Measured use in all: measured at release.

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
- `TUMULT_SKIP_DEMO=1`: the install starts no demo stack
  (`curl ... | TUMULT_SKIP_DEMO=1 sh`). `TUMULT_SKIP_UI=1`, the name of
  3.1.0, works too.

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
nothing, runs the lessons of each lab, resets each lab and checks that the
lab runs stay apart from Demo Firm.

`make demo` prints the password of `admin`. It is in `.env` too, as
`KRONIKA_BOOTSTRAP_ADMIN_PASSWORD`. The user `learner` sees the runs of
the learn labs only; its password is `LAB_LEARNER_PASSWORD` in `.env`. See
[See your lab runs in Krönika](docs/get-started/see-lab-runs-in-kronika.md).

## Try it

**Run one experiment**, from the `tumult` folder:

```bash
tumult run examples/redis-chaos.toon
```

**See the whole platform** with demo data at <http://localhost:14318/>:

```bash
make demo   # prints the addresses, the password of admin and what to try
```

**Take the tour** at <http://localhost:8088/tour/>, in the same stack: run
your first experiment through the MCP server, step by step, and open it in
Krönika. See [Take the tour](docs/get-started/take-the-tour.md).

**Learn chaos testing in your browser** at <http://localhost:8089>:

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

| ![A host selected on the Star Map, with its addresses and operating system in the drawer](docs/images/3.0/screenshots/starmap-host.png) | ![A stateful set, its pod, the container of the pod and the node the pod runs on](docs/images/3.0/screenshots/starmap-entities.png) |
|---|---|
| **Real things.** A host, a service and a database say what they are: addresses, ports, versions and identifiers. | **Every entity.** Hosts, nodes, workloads, pods and containers from entity events, each with its liveness. |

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
The details are what telemetry said, and nothing checks them. Read
[Star Map data](https://tumult.rs/guides/star-map-data.html) and the
[3.1.0 notes](https://tumult.rs/releases/3.1.0.html).

## Safe by design

- Every run gets a risk tier, T0 to T3. Risky runs wait for a second
  person.
- Two clicks stop all runs and roll them back.
- An audit trail shows any change.
- Roles: `viewer`, `operator`, `approver`, `admin`.

Chaos actions break things on purpose: try each one and its rollback in a
test environment first. Journals keep command output, so keep secrets out of
arguments. Reports are not legal or audit statements.

## AI agents

Tumult exposes 44 tools over MCP, on stdio or HTTP. Read-only tools need the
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

Read the [3.0.10 notes](https://tumult.rs/releases/3.0.10.html) first.
3.0.10 moves the lake from v28 to v33. Back up the lake, replace the
binaries and restart: the first open copies the lake to
`lake.duckdb.v28-to-v33.bak`, then upgrades it. A 3.0.9 build refuses a
v33 lake. An open re-test after a change makes `tumult gate` warn, and a
GameDay or an MCP run beside `tumultd` needs `TUMULT_DAEMON_URL`. Read
[the lake and its upgrades](https://tumult.rs/operate/lake.html).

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

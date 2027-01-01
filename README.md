# Tumult

[![CI](https://github.com/mwigge/tumult/actions/workflows/ci.yml/badge.svg)](https://github.com/mwigge/tumult/actions/workflows/ci.yml)
[![Coverage](https://github.com/mwigge/tumult/actions/workflows/coverage.yml/badge.svg)](https://github.com/mwigge/tumult/actions/workflows/coverage.yml)
![Version](https://img.shields.io/badge/version-3.1.4-brightgreen)
![Rust](https://img.shields.io/badge/rust-1.92.0%2B-orange)
![License](https://img.shields.io/badge/license-Apache--2.0-blue)

Tumult breaks your systems on purpose, in a safe way, and keeps what
happened as evidence. You learn what fails before your users do, and you can
show an auditor that you tested. It is written in Rust and runs on your own
machine.

![The Star Map in Krönika, the web UI of Tumult: what you run and what was tested](docs/images/3.0/screenshots/starmap.png)

| You want to | Tumult gives you | Read |
|---|---|---|
| Test what went wrong last night | A test for each alert and incident of the tools you have | [From an alert to a tested fix](#from-an-alert-to-a-tested-fix) |
| Learn to test for failure | A tour and four labs in your browser, on small systems made to be broken | [Learn labs](#learn-labs) |
| Show evidence for DORA, the EU law on digital resilience in finance | One path from a number your users feel to the file your supervisor reads | [From SLI to DORA](#from-sli-to-dora) |
| Break things without fear | Only listed tools run, one person approves, and every run can be stopped | [How Tumult stays safe](#how-tumult-stays-safe) |

## Install

```bash
curl -sSL https://raw.githubusercontent.com/mwigge/tumult/main/install.sh | sh
```

It builds the `tumult` CLI, starts the demo in Docker and prints the
addresses and the password. It needs Git, Make, Docker with Compose v2 and the Buildx
plugin (Docker Desktop has both), and Rust 1.92.0 or newer.

Tumult is for Linux. On Windows, run it in WSL 2:
[Tumult on Windows with WSL](docs/get-started/tumult-on-windows-with-wsl.md).
3.1.3 is the last release for macOS. On a Mac, stay on 3.1.3, use the
[container images](docs/get-started/other-ways-to-run.md#the-cli-in-a-container)
or use a Linux machine.

Then follow [Your first hour with Tumult](docs/get-started/first-hour.md).
To run one experiment, from the `tumult` folder:

```bash
tumult run examples/redis-chaos.toon
```

## How it works

![The evidence loop: plan, run, observe, store, score, find risks, pick the next test](docs/images/3.0/diagrams/flow-evidence-loop.svg)

You write an experiment, and Tumult runs it. It keeps the result and the telemetry
in one DuckDB file, the lake. The web UI Krönika shows what to test next: see
[every page](https://tumult.rs/guides/platform-walkthrough.html).

## New in 3.2.0

| <!-- Screenshot to come: docs/images/3.2.0/screenshots/alerts-expected.png, the panel Expected in the next 7 days on the page Alerts: which service is expected to reach its limit, and when. This one is made up for the demo, so it offers no test. --> | ![The page Metrics: a test pushed the shop out of the band that the forecast expected](docs/images/3.2.0/screenshots/metrics-left-the-band.png) |
|---|---|
| **A warning seven days ahead.** Alerts says which service is expected to reach its limit, and when. For your own services it can name the test to run first. It is a forecast, and [it misses some](https://tumult.rs/guides/odd-behaviour.html#how-sure-a-warning-is). | **Forecasts on Metrics.** See [where a service is heading](https://tumult.rs/guides/see-where-a-service-is-heading.html), and when a test pushed it off its way. So far we measured [how good they are](https://tumult.rs/guides/forecast-quality.html) on one small shop only. |
| <!-- Screenshot to come: docs/images/3.2.0/screenshots/resilience-by-layer.png, the table By layer on Resilience: a row for each service with Outside, Told and Inside, and below it what to do about each gap. --> | <!-- Screenshot to come: docs/images/3.2.0/screenshots/suggested-test-secret.png, the page of a suggested test for a database with a password: the button Start this test, and which variable it reads. --> |
| **Where a test looked from.** A good `/health` page does not say that your users get what they ask for. Tumult shows [which services nobody tested as a user](https://tumult.rs/concepts/where-the-test-looked-from.html). | **A test for a database with a password.** An alert on it now [leads to a test too](https://tumult.rs/concepts/suggested-experiments.html#a-database-with-a-password). Tumult keeps the name of the secret, never its value. |

## From an alert to a tested fix

Something went wrong. Tumult suggests a test that repeats it. You start it,
approve it, and see if you cope next time.

![From an alert to a passed test: an alert or an incident leads to a suggested test, you read it, start it and approve it, and the run passes](docs/images/3.0/diagrams/flow-alert-to-test.svg)

| ![The page Alerts: a line for each connected tool, and the alerts with the test each one leads to](docs/images/3.1.4/screenshots/alerts.png) | ![The page of a suggested test: the button Start this test, why, and what it does step by step](docs/images/3.1.4/screenshots/suggested-test.png) |
|---|---|
| **Something went wrong.** The alerts and incidents of the tools you have. | **Read it, then start it.** Nothing happens before a person approves. |

Try it in the demo, with made-up incidents, and follow
[six steps with a picture each](https://tumult.rs/guides/alert-to-passed-test.html):

```bash
COMPOSE_PROFILES=incident-stand-ins make demo
```

| Connect | It brings | Tested with |
|---|---|---|
| [SigNoz](https://tumult.rs/operate/connect-signoz.html) | Alerts, services, calls, metrics | A real SigNoz |
| [Grafana](https://tumult.rs/operate/connect-grafana.html) | Alerts. With a Tempo the rest too | A real Grafana, not Grafana Cloud |
| [Dynatrace](https://tumult.rs/operate/connect-dynatrace.html) | Problems, services, calls, metrics | Our own stand-in only |
| [PagerDuty](https://tumult.rs/operate/connect-pagerduty.html), [incident.io](https://tumult.rs/operate/connect-incident-io.html) | Incidents and post-mortems | Our own stand-ins only |

A connector reads with a key that can change nothing. Alertmanager and Grafana
can also [send their alerts](https://tumult.rs/guides/receive-alerts.html).

## Learn labs

Predict what a fault does, run it, and see if you were right.

```bash
make demo   # then open http://localhost:8088/ and take the tour first
```

| ![The home page of the labs: the tour first, then a card for each lab](docs/images/3.0/screenshots/labs-home.png) | ![A lesson of the chaos lab: the hypothesis, two predictions and the run button](docs/images/3.0/screenshots/labs-chaos-predict.png) |
|---|---|
| **Start with the tour.** Then pick a lab. | **Predict, then run.** Tumult judges your prediction. |

| Lab | What it teaches | Address | `make lab-reset` | Its targets |
|---|---|---|---|---|
| Tour | Your first run, a guardrail that halts a run, and one test followed to DORA | `127.0.0.1:8088/tour/` | `LAB=tour` | `demo-postgres`, `demo-postgres-standby`, `demo-app`, `demo-sshd`, `demo-traffic` |
| Chaos lab | One fault at a time: slow, failing, a lost cache, a slow database | `127.0.0.1:8088/chaos/`, alone on `127.0.0.1:8089` | `LAB=chaos` | `chaos-setup`, `chaos-target` |
| Performance lab | Load on a small shop: the slow tail, the capacity, a slower build | `127.0.0.1:8088/perf/` | `LAB=perf` | `shop` |
| DR lab | Lose a database and restore it. How long was it down, and what was lost? | `127.0.0.1:8088/dr/` | `LAB=dr` | `dr-setup`, `lab-pg-primary`, `lab-pg-standby`, `dr-orders` |
| Resilience lab | Faults under load, a slow third party, a GameDay | `127.0.0.1:8088/resilience/` | `LAB=resilience` | The targets of the Performance lab, the DR lab and the Chaos lab |

![How the labs fit the platform: a lesson runs the real engine, and its run goes to Krönika, the SLO page and the DORA view](docs/images/3.0/diagrams/flow-labs-platform.svg)

Go deeper: [What the labs bring](https://tumult.rs/get-started/learn-labs.html).

## From SLI to DORA

An **SLI** is a number your users feel, such as the share of orders that work.
An **SLO** is the target for it. What the target lets you lose is the **error
budget**. **DORA** asks financial firms in the EU to test their systems and to
show it.

![From SLI to DORA in six steps](docs/images/3.0/diagrams/flow-sli-to-dora.svg)

| ![An SLO in Krönika: its test advice, and each test with the budget it burned](docs/images/3.0/screenshots/kronika-budget-slo.png) | ![The evidence of DORA Art. 25(1): each run with its SLO and what it cost](docs/images/3.0/screenshots/kronika-budget-art25.png) |
|---|---|
| **How hard may I test now?** The budget gives the advice: room, care, protect or freeze. | **Why did we test then?** The evidence names the SLO and what the test cost. |
| ![The SLOs page: the budget left, the burn rate and the test advice of each SLO](docs/images/3.0/screenshots/slos.png) | ![Reporting readiness on the DORA view, with the files to download](docs/images/3.0/screenshots/dora-exports.png) |
| **Every SLO on one page.** Budget left, burn rate and advice. | **Files for the reader.** The register table and files for an auditor. |

The evidence shows what you tested. It does not say that you comply.

Go deeper: [From SLI to DORA, one step a page](https://tumult.rs/sli-to-dora/).

## How Tumult stays safe

This is the way of a run you start in Krönika, or that your agent asks for over
HTTP:

![What stands between a request and a fault: a risk tier, an approval, a check of the plan, the run, its rollbacks and the audit log](docs/images/3.0/diagrams/flow-safe-run.svg)

- **Only listed tools run.** An experiment runs the tools Tumult provides. An
  admin lists anything else in one file. No switch turns this off.
- **One person approves.** Each run gets a risk tier, T0 to T3. All but T0,
  which only measures, wait until a person approves them. In production that is
  another person than the one who asked. For T3 it is an admin.
- **An agent acts as you.** Over HTTP it uses a token you made for it, with
  your role and no more. Each call is in the audit log under your name.
- **A service reaches only what you list.** On the daemon and the MCP server
  you list each host, container and cloud function.
- **Stop, and undo.** A stop runs the rollbacks. **Halt all** stops every
  active run.
- **Checked before each release.** Code, dependencies, secrets, workflows and
  images are scanned. The [security assessment](docs/security-assessment.md)
  says what was found and what was not checked.

A step no one listed starts nothing:

```console
$ tumult validate check-shop.toon
error: Tumult starts nothing, because 1 step may not run:
  step 'shop-health' starts a program of its own. Tumult runs only the tools it provides and the programs an admin allowed. ...
```

Approvals hold for runs of the daemon. A run with the CLI, or with the MCP server
over stdio, starts on your own machine and asks no one. Try each fault and its
rollback in a test environment first.
Reports are not legal or audit statements.

Go deeper: [Security](https://tumult.rs/security/). To report a flaw, read
[SECURITY.md](SECURITY.md).

## More in the box

| ![The due list of the DR page, with the RTO and RPO of each target](docs/images/3.0/screenshots/dr.png) | ![The scoreboard of a GameDay: the score 0.92, gold, and the achievements](docs/images/3.0/screenshots/gameday-scoreboard.png) |
|---|---|
| **[Disaster recovery](https://tumult.rs/guides/disaster-recovery.html).** Time down and data lost, measured. | **[GameDays](https://tumult.rs/guides/gamedays.html).** A day of tests, with a score and teams. |
| ![A database your services call, found on the Star Map](docs/images/3.0/screenshots/starmap-ext-peer.png) | ![Two versions compared, with a verdict](docs/images/3.0/screenshots/performance-verdicts.png) |
| **[Star Map](https://tumult.rs/guides/star-map.html).** What you run, and what no one tested. | **[Performance](https://tumult.rs/guides/performance-regression.html).** Did the new version get slower? |

## AI agents

Tumult exposes 56 tools over MCP, on stdio or HTTP, for the revisions
2025-11-25 and 2026-07-28 of the standard. Read-only tools need the
`viewer` role, `tumult_autopilot_respond` needs `approver`,
`tumult_topology_import` needs `admin`, the others `operator`.

```bash
tumult mcp serve                               # stdio: the agent is you
TUMULT_DAEMON_URL="$DAEMON" tumult mcp serve --transport http --port 3100
```

Over HTTP each user makes a [token for MCP](docs/guides/mcp-guide.md#tokens-for-agents)
in the daemon.

Ask "what broke, and what should we test next?" The agent answers from your lake,
with links. Seven [prompts](docs/guides/mcp-guide.md#prompts) start the common
jobs. None of them starts or approves a run.

<details>
<summary>All 56 tools</summary>

| Area | Tools |
|---|---|
| Facts | `tumult_risks`, `tumult_due`, `tumult_run_findings`, `tumult_compare_runs`, `tumult_evidence` |
| Draft | `tumult_suggest_experiments`, `tumult_draft_experiment`, `tumult_draft_text`, `tumult_backlog` |
| Ask for a run | `tumult_dry_run`, `tumult_submit_run`, `tumult_run_status` |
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

Forty-six tools return structured content. Over HTTP an agent starts nothing
itself: `tumult_submit_run` asks the daemon. A person approves every run but
T0, which only measures. Over stdio
four tools run faults on your machine: `tumult_run_experiment`,
`tumult_gameday_run`, `tumult_autopilot_run` (with `execute=true`) and
`tumult_autopilot_respond` (with `approve=true`).

</details>

Go deeper: [MCP guide](https://tumult.rs/guides/mcp-guide.html).

## Upgrading

From 3.1.3, read
[Upgrade from 3.1.3 to 3.1.4](docs/security/upgrade-to-3-1-4.md): one row for
each change that asks something of you. 3.1.4 moves the lake from v37 to v43.
Back up the lake first: a 3.1.3 build refuses a v43 lake.

From an older version, read the
[release notes](https://tumult.rs/releases/) of each version on the way, and
[the lake and its upgrades](https://tumult.rs/operate/lake.html). The first
open of an older lake copies it, then upgrades it.

## What the install starts

`install.sh` and `make demo` start one Docker stack, the compose project
`tumult-demo`: a small system to test, the web UI Krönika, SigNoz for traces,
and the learn labs. Each address is on 127.0.0.1 only, so other machines
cannot reach it.

| Open | What it is |
|---|---|
| <http://localhost:14318/> | Krönika. Sign in as `admin` with the password `admin` |
| <http://localhost:8088/> | The learn labs |
| <http://localhost:3301/> | SigNoz, with the dashboards of Tumult. Sign in as `admin@tumult.local` with the password `Tumult-local-1` |

The other people of the demo have the same password. `DEMO_PASSWORD` in
`.env` sets another one for a new demo: see
[the people of the demo](docs/get-started/see-lab-runs-in-kronika.md#the-people-of-the-demo-and-their-password).
`SIGNOZ_PASSWORD` in `.env` sets another one for SigNoz.

The memory limits add up to 11 GB, 3.5 GB of it for SigNoz. With `SIGNOZ=0`
they add up to 7.5 GB. These are limits, not what the stack uses. `make
demo` warns when Docker has less memory than the limits. **Measured use**
is the most each service used after a settled `make demo`, with SigNoz:
`scripts/proof/memory/measure.sh` reads it from `docker stats` for each
release.

Measured use in all: 2.5 GB.

<details>
<summary>Every service of the stack, its address and its memory</summary>

| Service | What it is for | Address | Memory limit | Measured use |
|---|---|---|---|---|
| `tumultd` | Krönika: the web UI, the API and the store of Tumult. It runs the demo experiments once you approve them | `127.0.0.1:14318` web UI and API, `127.0.0.1:14317` OTLP | 1.5 GB | 316 MB |
| `docker-proxy` | The one service with the Docker socket. It passes the Docker calls of the demo steps and refuses every other call | none | 64 MB | 19 MB |
| `seed` | Fills Krönika with demo runs, a GameDay and SLOs, then stops | none | 512 MB | stops when done |
| `report` | Saves the reports of Krönika in `demo-out/`, then stops | none | 48 MB | stops when done |
| `report-folder` | Opens `demo-out/` for `report`, then stops | none | 16 MB | stops when done |
| `forecastd` | Forecasts for Krönika, only with `COMPOSE_PROFILES=forecast` | none | 2 GB | not started |
| `signoz` | SigNoz: the page with the traces, metrics and dashboards | `127.0.0.1:3301` | 512 MB | 55 MB |
| `signoz-clickhouse` | The database of SigNoz | none | 2.5 GB | 1.6 GB |
| `signoz-ingester` | The collector of SigNoz: makes the tables, then writes what it gets to the database | none | 512 MB | 108 MB |
| `dynatrace-stand-in` | A small server of our own in the place of Dynatrace, with made-up values, only with `COMPOSE_PROFILES=dynatrace-stand-in` | `127.0.0.1:3302` | 64 MB | not started |
| `incident-stand-ins` | A small server of our own in the place of PagerDuty and incident.io, with made-up incidents, only with `COMPOSE_PROFILES=incident-stand-ins` | `127.0.0.1:3303` | 64 MB | not started |
| `tumult-collector` | Sends the traces to SigNoz and to Krönika | `127.0.0.1:18888` its own metrics | 1 GB | 78 MB |
| `tumult-mcp` | The MCP server of Tumult. The tour and your agent ask it for a run, and it asks `tumultd` | `127.0.0.1:3100` | 1 GB | 12 MB |
| `tumult-mcp-volumes` | Gives the volumes of `tumult-mcp` to its user, then stops | none | 64 MB | stops when done |
| `demo-app` | An order service to test | `127.0.0.1:8080` | 256 MB | 6 MB |
| `demo-traffic` | Steady load on the order service | none | 128 MB | 1 MB |
| `demo-postgres` | The database of the order service | `127.0.0.1:5433` | 384 MB | 33 MB |
| `demo-postgres-standby` | A standby of that database, for failover tests | none | 384 MB | 22 MB |
| `demo-sshd` | An SSH server to test | `127.0.0.1:2222` | 128 MB | 4 MB |
| `labs` | The learn labs: the labs shell, with the tour at `/tour/`, the chaos lab at `/chaos/`, the performance lab at `/perf/`, the DR lab at `/dr/` and the resilience lab at `/resilience/`. Each run is saved in Krönika | `127.0.0.1:8088` | 768 MB | 62 MB |
| `chaos-target` | The small API the chaos lab breaks. In the resilience lab it is the payment provider of the shop | none | 128 MB | 18 MB |
| `shop` | The small shop the performance lab puts under load. In a run of the resilience lab it also calls `dr-orders`, or `chaos-target` as its payment provider, for each checkout | none | 128 MB | 22 MB |
| `lab-pg-primary` | The Postgres primary the DR lab backs up, breaks and restores | none | 384 MB | 45 MB |
| `lab-pg-standby` | A standby of that primary, for the failover lessons of the DR lab | none | 384 MB | 36 MB |
| `dr-orders` | An orders app that writes to the DR pair, so the DR lab can measure what a loss costs | none | 128 MB | 31 MB |
| `chaos-setup` | Makes the key the labs and their targets share, then stops | none | 64 MB | stops when done |
| `dr-setup` | Makes the passwords of the DR pair, then stops | none | 64 MB | stops when done |
| `lab-setup` | Makes the lab users of Krönika (`learner`, `reviewer`), a second admin (`second-admin`), the token the labs save their runs with and a token of `learner` for the drill by hand and the plan of a fix of the DR lab, and the token the tour calls `tumult-mcp` with, then stops | none | 64 MB | stops when done |

</details>

The install also starts test targets for `tumult run examples/...`
(`make up-targets`). They have no memory limit, and their ports are open on
127.0.0.1 only. `TUMULT_BIND_ADDRESS`
[changes the address](docker/README.md#who-can-reach-the-ports).

<details>
<summary>The test targets</summary>

| Service | What it is for | Port | Memory limit |
|---|---|---|---|
| `postgres` | PostgreSQL 16, a target to test | `127.0.0.1:15432` | none |
| `redis` | Redis 7, a target to test | `127.0.0.1:16379` | none |
| `mysql` | MySQL 8, a target to test | `127.0.0.1:13306` | none |
| `kafka` | Kafka 3.8, a target to test | `127.0.0.1:19092` | none |
| `sshd` | An SSH server, a target to test | `127.0.0.1:12222` | none |

</details>

Leave parts out:

- `SIGNOZ=0 make demo`, or `SIGNOZ=0` in `.env`: no SigNoz, and 3.5 GB less.
- `TUMULT_SKIP_DEMO=1`: the install starts no container: no demo stack
  and no targets, and it needs no Docker
  (`curl ... | TUMULT_SKIP_DEMO=1 sh`).

Stop and reset:

```bash
make demo-stop    # stop the stack, keep its data
make lab-reset LAB=chaos   # start one learn lab again from new; Krönika keeps its runs
make demo-reset   # delete all its data and start again, also when the admin password is lost
make demo-down    # stop the stack and delete all its data
make down         # stop the test targets, keep their data
```

A setting in `.env` moves each port: see
[A port is already allocated](demo/README.md#a-port-is-already-allocated).

### Pulled or built

A clone of a release pulls the big images and builds the small ones. Any other
clone builds every image from source, and so does `TUMULT_BUILD=1 make demo`.
From 3.1.1 on, each release has images for `linux/amd64` and `linux/arm64`,
so a Mac with Apple silicon pulls images of its own kind. To run a release,
check out its tag:

```bash
git fetch --tags
git checkout v3.1.4
make demo
```

### A slow or blocked network

- The builds fetch Debian packages over HTTPS. A download that stalls for 30
  seconds is tried again, up to 5 times.
- A build that stops keeps the steps it finished. Run `make demo` again.
- Behind a proxy, set it in Docker Desktop: Settings > Resources > Proxies.

## Documentation

| I want to | Go to |
|---|---|
| Start | [Get started](https://tumult.rs/get-started/) |
| Run the web UI on my own machine, without Docker | [Your own server](https://tumult.rs/get-started/your-own-server.html) |
| Learn the ideas | [Concepts](https://tumult.rs/concepts/): [kinds of testing](https://tumult.rs/concepts/kinds-of-testing.html), [where a test looks from](https://tumult.rs/concepts/where-the-test-looked-from.html), [regulations](https://tumult.rs/concepts/regulations.html) |
| Find a guide | [Guides](https://tumult.rs/guides/) |
| Look up a command | [CLI reference](https://tumult.rs/guides/cli-reference.html) |
| Run it for real | [Operate](https://tumult.rs/operate/) |
| See what changed | [Release notes](https://tumult.rs/releases/) |
| Report a security issue | [SECURITY.md](SECURITY.md) |
| Send a change | [CONTRIBUTING.md](CONTRIBUTING.md) |

## License

Apache-2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE).

---
title: Security assessment
# Linked from SECURITY.md and the agentic guides; not in the sidebar.
nav_exclude: true
summary: "What the source of Tumult does for security, what was scanned for 3.1.1, what CI checks on every change, and what was not checked"
---

# Security assessment

This page says what the source of Tumult does for security, what was
scanned, what CI checks on every change, and what was not checked. It was
checked on 2026-12-15 against the source of Tumult 3.1.1: 35 Rust crates,
the web UI, the Python of the labs and the services, the images, the
compose files, the deploy files and the workflows. Every release gets this
pass again. For what 3.1.2 changes for you, see
[Upgrade from 3.1.1 to 3.1.2](security/upgrade-to-3-1-2.md). To report a flaw, see [SECURITY.md](https://github.com/mwigge/tumult/blob/main/SECURITY.md).

## Who can reach what

```mermaid
flowchart TD
    accTitle: Who can reach what
    accDescr: A user at a shell runs the CLI. Beyond loopback, the MCP server needs a token and the daemon needs a login or a token. A learner on the host opens the labs shell, which listens on loopback only and has no login; the labs call the MCP server and the daemon with tokens of their own. All of them run steps from experiment files, plugin scripts and policies, which are trusted input. Every step runs with the rights of the Tumult process and reaches the targets.
    shell[A user at a shell] --> cli[tumult CLI]
    client[MCP client] -->|a token beyond loopback| mcp[tumult-mcp]
    browser[Browser or API client] -->|a login or a token beyond loopback| daemon[tumultd and the web UI]
    learner[A learner at a browser on the host] -->|loopback only, no login| labs[Labs shell and the Tour]
    labs -->|the token for MCP of demo-tour| mcp
    labs -->|the token of lab-runner| daemon
    cli --> steps[Steps run with the rights of the process]
    mcp --> steps
    daemon --> steps
    files[Experiment files, plugin scripts, policies] -->|trusted input| steps
    steps --> targets[Hosts, containers, clusters and clouds]
```

Tumult trusts the files it runs. An experiment, a plugin script or an
autopilot policy can do anything the user that runs Tumult can do. Keep
them in a reviewed repository.

## How this pass was made

The tools ran on a developer machine, with the versions it had. No tool was
installed for the pass. A scanner the machine did not have now runs in CI
(see [Checks on every change](#checks-on-every-change)).

| Tool | What it read |
|---|---|
| `cargo deny check` and `cargo audit` | `Cargo.lock`, the locks of `demo/app` and `demo/traffic`, and the lock of the fuzz target. Both read the RustSec database of that day |
| `npm audit --audit-level=moderate` | `web/` and `chaos-lab/` |
| `bandit -ll` | Every Python package: the lab kit, the labs shell, the chaos, DR, performance and resilience labs, the shop of the performance lab, the stand-in of `scripts/proof/shop-downstream`, forecastd, `scripts/` and the OTel example app |
| `pip-audit` | Every requirements file of the labs and the services. It reads each file as it is pinned and installs nothing |
| A search of the history | Every line that the 3,076 commits added, for the shapes of private keys and of cloud, API and Krönika tokens |
| A review by hand | The code that the 3.1.1 round added with a token in it (see [Review of the 3.1.1 changes](#review-of-the-311-changes)) |
| An AI pentester | The running Krönika (see [Pentest](#pentest)) |

## What the scans found

| Tool | Scope | Found | Fixed | Accepted, and why |
|---|---|---|---|---|
| cargo deny 0.20.2 | `Cargo.lock` | No advisory outside `deny.toml` | | The 11 advisories of `deny.toml`, each with its reason there |
| cargo deny 0.20.2 | The locks of `demo/app` and `demo/traffic` | 7 and 6 advisories: rustls (4), rustls-webpki, webpki-roots or webpki-root-certs, and ctutils in the demo app | All: the locks moved to the fixed versions | |
| cargo audit 0.22.2 | `Cargo.lock` | 10 advisories: quick-xml (2), quinn-proto (7), quinn-udp (1). Notices: 9 crates no longer maintained, event-listener and lru unsound, serde yanked | quinn-proto 0.11.19, quinn-udp 0.5.16 and event-listener 5.4.2. The quinn crates were in the lock only: no feature of the workspace builds them | quick-xml and the 9 notices: in `deny.toml`. lru 0.12.5: ratatui 0.29 keeps its layout cache in it and calls neither `iter_mut` nor `pop`, and no release of that chain moves on. serde 1.0.229: yanked with no advisory; Dependabot moves it |
| cargo audit 0.22.2 | `tumult-core/fuzz/Cargo.lock` | 6 advisories: h2, quick-xml (2), serde_json (3) | | The fuzz target is in no release, and no CI job builds it |
| npm audit | `web/`, `chaos-lab/` | 1 low: minimatch 11.0.8 (GHSA-3924-r96c-gp9w). On the day of the tag, 1 critical: vite 8.3.4 (GHSA-p4f5-76q4-ffq7), a flaw of the Vite development server | vite 8.4.4 | minimatch: below the moderate floor of CI. ESLint uses it when the code is checked; it is not in the built UI. Dependabot npm proposes the fix |
| pip-audit 2.10.1 | 6 requirements files | flask (1), filelock (30), black (1), setuptools (3) | flask 3.1.3 in the OTel example, and filelock 4.3.0 in the lock of forecastd | black: the flaw is in the GitHub Action of black, which no workflow uses. setuptools: it builds Timestral in the forecastd image only. Its flaws are in PackageIndex downloads, sdist builds and wheel installs on Windows, which that build does not use |
| bandit 1.9.4 | The lab packages and forecastd | Nothing of medium or high severity | | |
| bandit 1.9.4 | `scripts/`, the OTel example app | 22 of medium severity: `urlopen` (13), a fixed `/tmp` name (4), a bind to every address (3), a name that looks like Django (1), an SQL string (1) | | `urlopen`: scripts that a developer or CI runs, on URLs they give. `/tmp`: two names in a demo recording script, two strings a test compares. Binds: two strings a test compares, and the example app, which binds every address inside its container. Django: a variable named `extra`. SQL: a trace id the script made with `secrets.token_hex` |
| A search of the history | 3,076 commits | 6 private keys and 3 Krönika tokens, in 9 files | | All made for tests: TLS keys of test servers, SSH keys of the SSH server a test starts, and tokens of a stand-in daemon. `.gitleaks.toml` lets them through, for those two rules only |

On 2026-12-17, after the release, gitleaks 8.30.1 read the whole history.
It found 4 matches of its generic rule: the made-up admin password and
token of one test of `tumultd/src/admin.rs`, in two commits of November
2026. The test checks that the log never shows them. `.gitleaks.toml` now
lets them through, for that rule, those commits and that file only, and
the scan finds nothing. `docker/docker-compose.kronika.yml` held fixed demo
tokens for one day in July 2026. That file now needs every token set in
`.env`. The weekly secret scan reads the whole history.

## Pentest

On 2026-12-16 the AI pentester [Shannon](https://github.com/KeygraphHQ/shannon)
3.7.0 attacked Krönika of the demo stack, built from the 3.1.1 branch. It
read the source, signed in as the admin, and tried injection, cross-site
scripting, authentication, authorization and server-side request forgery
through the API and the web UI. It ran on a stack of its own, with no
other user.

Shannon reported 18 findings it could exploit. We ran each again as a test
against the real router of Krönika and rated it by who the attacker must
be. An Admin is trusted with every account. An Operator is a member of the
team: records belong to the team, Tumult notes who did each act, and the
one who entered, edited or added to a record may not sign it off.

| Finding | Shannon | Ours | What we did |
|---|---|---|---|
| XSS-01: a `javascript:` link in an attachment runs script when clicked | High | High | Fixed in 3.1.1: Krönika takes only http and https links, and the web UI shows any other link as text |
| AUTH-03: a flood of 4096 user names clears the login throttle | Medium | Low | Planned for 3.2.1 |
| MISC-01: no throttle on a change of password | Medium | Low | Planned for 3.2.1 |
| AUTH-01: a token an Admin makes for a user lives on after that user first changes the one-time password | High | Low | By design, so the demo and lab tokens live on. The API reference said otherwise and is fixed |
| AUTHZ-01, 02 and 06: an Operator adds to, edits or submits a record another entered | High, High, Medium | Low | By design. Planned for 3.2.1: an edit keeps the old values |
| AUTHZ-03: an Operator removes a register import another made | High | Low | By design. Planned for 3.2.1: the lake records the removal |
| AUTHZ-04: an Admin makes a token for another user | High | Info | By design. Planned for 3.2.1: the log names the Admin |
| AUTHZ-08: an Operator removes a schedule another made | Medium | Low | By design. Planned for 3.2.1: the log names who did it |
| AUTH-02, AUTH-04, AUTH-05, AUTHZ-07, AUTHZ-10, MISC-02 | Low to Medium | Info | By design and in the docs: tokens skip the first change of password, need no expiry, a user may hold many sessions, every Operator may stop a run, a token follows the scopes of its user, and the Ask page shows its SQL |
| AUTHZ-05 and AUTHZ-09: a scoped user reads DORA exports and the impact of any run | Medium | None | Did not hold: those exports hold no lake data, and a run outside the scope answers 404 |

Shannon found nothing in injection or server-side request forgery. Not
attacked: the MCP server, the labs shell and the chaos lab.

## Review of the 3.1.1 changes

The 3.1.1 round added calls to the daemon with a bearer token, tokens that
the lab setup makes, and new routes. Each check below was made by reading
the code.

| Check | Where | Result |
|---|---|---|
| A run sends the token of `TUMULT_DAEMON_TOKEN` only to the daemon of `TUMULT_DAEMON_URL`, which the user sets | `tumult-cli/src/commands/slo/at_start.rs`, `tumult-mcp/src/tools/run_advice.rs` | Pass |
| The CLI trusts the system store and the web roots, plus the CA file of `TUMULT_DAEMON_CA_FILE`. No certificate check is turned off | `tumult-cli/src/commands/daemon_client.rs` | Pass |
| Over MCP the request trusts the system store only. A daemon with a private CA is refused, and the run goes on without advice | `tumult-mcp/src/tools/run_advice.rs` | Pass. A gap, not a flaw: it fails closed |
| Each request times out after 10 seconds, and a run is never held for it | Both files | Pass |
| No token reaches a log or an error. A reason names the daemon through `sanitize_url`, drops the URL of a reqwest error and holds no answer body | Both files | Pass |
| A redirect to another host or port loses the token: reqwest drops the `Authorization` header | reqwest 0.12 | Pass |
| The SLO id in the path can not reach another route. The CLI encodes it. Over MCP the run first checks each named SLO against SLO files, whose ids hold only lower-case letters, digits and hyphens | `tumult-mcp/src/tools/experiment.rs` | Pass |
| Lab setup sends the admin token only to `KRONIKA_URL`: no proxy, no redirect, and the header is never passed on | `labs/engine/lab_setup.py` | Pass |
| The token of reviewer lives 300 seconds. Setup activates the drafts with it and revokes it in a `finally` block. It is never written or printed | `labs/engine/lab_setup.py` | Pass |
| An error of setup prints the status and the `error` field of the answer only, never a token | `labs/engine/lab_setup.py` | Pass |
| A token file is written with mode 0600 under a new name, then renamed into place. Its folder is 0750 | `labs/engine/lab_setup.py` | Pass |
| The ingest token goes only to `/v1/traces` of the daemon. With no token, setup sends nothing | `labs/engine/lab_setup.py` | Pass |
| `GET /api/slos/{id}/runs` needs the viewer role. Every value of its SQL is bound. The runs are those of the environments of the caller, and an SLO outside them is a 404, as one that does not exist | `tumult-api/src/handlers/slo_runs.rs` | Pass |
| The `slo=` filter of the run list is bound, its length is capped, and the environment scope of the list applies | `tumult-api/src/handlers/experiments.rs` | Pass |
| The SLOs of the evidence of a run are read only after the run passed the scope check | `tumult-api/src/handlers/evidence.rs` | Pass |
| The DORA evidence cites the cost of a run only for an active SLO that the entity holds and the caller may see, on a run of that entity | `tumult-compliance/src/dora/loader.rs` | Pass. It reads every row of `run_slo_impacts` and filters them in memory: no leak, but the cost grows with the lake |
| The advice route of the Tour takes a lesson from a fixed list (404 otherwise), asks only for the SLOs of that lesson, and sends the token of lab-runner to the daemon of the stack only | `labs/engine/tour/app.py`, `labs/engine/tour/advice.py` | Pass. The labs shell has no login; it listens on 127.0.0.1 only |

## Checks on every change

| Check | Where | What it reads | It fails on |
|---|---|---|---|
| Cargo Deny | `.github/workflows/ci.yml` | Advisories, licenses, bans and sources of `Cargo.lock`; advisories of the two demo locks | An advisory that `deny.toml` does not list |
| npm audit | `.github/workflows/ci.yml`, `.github/workflows/labs.yml`, `.github/workflows/site-preview.yml` | The packages of the web UI, of the lab pages (`chaos-lab/`), of the diagram tools (`scripts/diagrams/`) and of the MCP conformance suite (`scripts/mcp-conformance/`) | Moderate severity or more |
| Secret scan | `.github/workflows/security.yml` | gitleaks over the new commits of a pull request or a push; the whole history each week | A finding that `.gitleaks.toml` does not let through |
| Code scan | `.github/workflows/security.yml` | CodeQL over the Rust, the JavaScript and TypeScript, and the Python | A new alert of high severity in a pull request |
| Python dependencies | `.github/workflows/security.yml` | pip-audit over every requirements file | An advisory that the job does not ignore with a reason |
| Workflow scan | `.github/workflows/security.yml` | zizmor over the workflows and the Dependabot settings | A finding that `.github/zizmor.yml` does not accept |
| Lab Python | `.github/workflows/labs.yml` | bandit over each lab package | Medium severity or more |
| Images | `.github/workflows/release.yml` | trivy over each image before its tag, for each platform | A known flaw of high or critical severity that has a fix |
| Published images | `.github/workflows/security.yml` | trivy over the newest images, each week and on demand | The same |

CodeQL and not Semgrep: one tool follows data through the calls of all
three languages, its queries are versioned with the pinned action, and its
alerts stay in the Security tab of the repository.

- Every workflow gives its jobs read access only. A job that writes says
  so itself, and only the code scan may write its alerts.
- Each action is pinned to a commit, with its tag in a comment. Each tool
  that a workflow downloads is checked against its SHA-256.
  `scripts/test-distribution.py` holds both rules.
- No checkout keeps its credential, except in the job that pushes the
  recorded journals.
- A release restores no cache: what another run wrote to a cache can not
  reach a release binary or image.
- A release ships a CycloneDX SBOM of the source and of each image and
  platform. `SHA256SUMS.txt` holds their checksums too.
- Dependabot proposes updates of Cargo and the actions each month, and of
  npm, pip and the base images each week. It waits seven days after a
  release first.

## What the code does

| Area | What the code does | Where |
|---|---|---|
| Listeners | The MCP server refuses to serve HTTP beyond loopback without a token or an auth file. `tumultd` refuses to serve its API beyond loopback while it has no user. On loopback with no auth, every caller has full access | `tumult-mcp/src/server.rs`, `tumultd/src/admin.rs` |
| TLS | `tumultd` serves TLS when `KRONIKA_TLS_CERT` and `KRONIKA_TLS_KEY` are set. The MCP server has no TLS: put a TLS proxy in front of it | `tumult-ingest/src/config.rs` |
| Logins | Passwords are hashed with argon2id, and tokens are stored as their SHA-256. After 5 failed logins, one more try is allowed every 10 seconds, per address and user name | `tumult-auth/src/lib.rs`, `tumult-api/src/auth/rate_limit.rs` |
| MCP over HTTP | A request to a host name the server does not know is refused, and so is one from a web page of an origin that is not allowed. Where tokens are set, each request needs one. Then the MCP SDK reads it | `tumult-mcp/src/server/http.rs`, `tumult-mcp/src/server/hosts.rs` |
| MCP roles | The role comes from the token of the request itself, and nothing of it stays on a session. A read-only tool needs the viewer role. Every other tool, and any unknown tool name, needs the operator role, and the import of a topology the admin role. A viewer reads only the lake of the server | `tumult-mcp/src/handler/dispatch.rs` |
| MCP arguments | A tool refuses an argument it does not know | `tumult-mcp/src/handler/dispatch.rs` |
| MCP runs | Over HTTP no tool runs a step in the server. A run goes to `tumultd` with the token of the caller, for the exact plan, environment and target the caller saw. A person approves it, in production one who did not ask, unless it is tier T0, which starts at once: a plan where nothing can act (no action, no control and no load) and that an admin bound to that environment and target. No token for MCP approves, rejects or stops a run, or breaks the glass | `tumult-mcp/src/handler/caller.rs`, `tumult-mcp/src/handler/dispatch/requests.rs`, `tumult-api/src/auth/middleware.rs` |
| Who approves | In production, and wherever the operator did not say that it is something else, another person than the one who asked approves a run. Elsewhere the one who asked may approve it, and the records say so. The daemon decides it, and the writer of the lake checks it once more. A name that says neither is told at the start of the daemon and on the page Approvals. What is given up: outside production one person with the role can ask for a fault and start it, and a name Tumult does not know, such as `customer-a`, counts as not production until the operator lists it | `tumult-ingest/src/own_run.rs`, `tumult-lake/src/approvals.rs`, `tumult-core/src/environment.rs` |
| Agents and approvals | No token for MCP approves. A client that says it is an agent, as tumult-mcp does for its clients, decides on no run with any token, and the trail of the run keeps `agent_refused`. This stops clients that say what they are. A user who gives an agent a full token for the API gives it their rights: outside production it can then ask for a run and approve it | `tumult-api/src/auth/middleware.rs`, `tumult-api/src/approvals.rs` |
| MCP paths | A path that a client sends, and each file that a GameDay file or an autopilot policy names, must stay inside the workspace of the server. No tool replaces a file that is not a journal, or a file of the lake | `tumult-mcp/src/tools/validation.rs` |
| Agent CLIs | An agent CLI that the MCP server starts gets a short list of environment variables, an empty folder and at most 10 minutes. It runs as the user of the server | `tumult-agent-cli/src/runner.rs` |
| Script plugins | The script must sit inside its plugin folder. Arguments reach it as `TUMULT_*` environment variables, never on a command line. A null byte or a bad name is refused. A timeout kills the whole process group. The script inherits the environment of Tumult | `tumult-plugin/src/executor.rs` |
| Process steps | The program runs without a shell. Each output stream is capped at 8 MiB | `tumult-exec/src/process.rs` |
| Secrets | Secrets are read from environment variables or files when the run starts | `tumult-core/src/engine/config.rs` |
| SSH | Host keys are checked against `known_hosts` by default | `tumult-ssh/src/config.rs` |
| Web UI | Cookies are marked secure when `tumultd` listens beyond loopback. Each page has a `Content-Security-Policy` with no inline script but its own, and no other site can frame it | `tumultd/src/serve/mod.rs` |

## Unsafe code

Outside tests there are 7 `unsafe` blocks. Each one is a Unix call to wait
for a process or to signal a process group, and each has a safety comment.

| File | Blocks | What for |
|---|---|---|
| `tumult-core/src/runner/oha.rs` | 4 | `waitid` on the oha process (3), `kill` of its process group (1) |
| `tumult-agent-cli/src/runner.rs` | 1 | `kill` of the process group of an agent CLI |
| `tumult-exec/src/process.rs` | 1 | `kill` of the process group of a process step |
| `tumult-plugin/src/executor.rs` | 1 | `kill` of the process group of a script |

Counted with `git grep -nw unsafe -- '*.rs'`, with comments, the `tests/`
folders and the `#[cfg(test)]` modules left out. No crate forbids unsafe
code, and no lint asks for the safety comment.

## Dependencies and releases

- `deny.toml` ignores 10 advisories, each with its reason. Eight say a crate
  is no longer maintained. Two, RUSTSEC-2026-0194 and RUSTSEC-2026-0195,
  are flaws in quick-xml. It comes in through typst, which renders only the
  bundled report templates, so no outside XML reaches it.
- The example gate `deploy/ci/github-gate.yml` pins its actions by tag.
- A release has a `SHA256SUMS.txt` for its files and its SBOMs. There is
  no signature.
- The fuzz target in `tumult-core/fuzz/` exists, but no CI job runs it.

## Images and compose files

| Pin | Images |
|---|---|
| By digest | `python:3.13-slim` of the labs and their targets, `alpine:3.25.0` of the SSH test server, the Python base of forecastd |
| To a version | `rust:1.92.0-bookworm`, the OpenTelemetry Collector, Jaeger, Grafana, Tempo, Mimir, Loki, Prometheus, Kafka, curl |
| A tag that moves | `debian:bookworm-slim`, `node:22-bookworm-slim`, `postgres:16-alpine`, `redis:7-alpine`, `mysql:8.0`, `python:3.13-slim` of the OTel example |
| `latest` | SigNoz in `docker/docker-compose.demo.yml` and `docker/docker-compose.observability.yml`, the Collector in `docker/docker-compose.kronika-collector.yml`, `ghcr.io/mwigge/tumult-mcp` in `docker/docker-compose.tumult.yml`, `ghcr.io/mwigge/tumult` in `deploy/ci/` |

### Who the images run as

An empty cell means this pass has no note on it.

| Image or service | User | Root file system | More |
|---|---|---|---|
| `tumult` | Not root | | Carries the Docker CLI |
| `tumult-mcp` | Not root | Read-only in the compose files | Carries the Docker CLI. Writes only its volumes and `/tmp` ([the images](guides/production-deployment.md#the-images)) |
| `tumultd` | Not root | Read-only in the compose files | Writes only its volumes and `/tmp` |
| forecastd, the Chaos Lab, the demo app, the demo traffic | Not root | | |
| The SSH test server, the OTel example app | Root | | |
| Every service of the learn labs (`docker/docker-compose.labs.yml`) | 10001. The three setup jobs run as root, to write the folders of the tokens | Read-only | Every capability dropped, no new privileges. The labs shell listens on 127.0.0.1 only |
| The pods of `deploy/k8s/` | Not root | Read-only | Every capability dropped |
| The units of `deploy/systemd/` | `DynamicUser` | `ProtectSystem=strict` | `NoNewPrivileges` |

### What the compose files open

| Compose file | Port 3100 of MCP | Docker socket | Tokens and passwords |
|---|---|---|---|
| `docker/docker-compose.demo.yml` | On 127.0.0.1 only | None. In the demo stack `tumultd` alone has it, writable, from `docker/docker-compose.labs.yml`. Its tool policy names three demo containers, and a person approves each run | No shared token: MCP asks tumultd which user each token names. Fixed passwords such as `demo` |
| `docker/docker-compose.tumult.yml` | On 127.0.0.1, unless `TUMULT_BIND_ADDRESS` names another address | None | No daemon beside it. Without `TUMULT_MCP_TOKEN` it uses the fixed shared token `tumult-dev`, which only reads: the experiments, the journals and the lake of the server |
| `docker/docker-compose.kronika.yml` | | None | Needs its passwords and tokens set. Its ports are on 127.0.0.1 only |

- Before you set `TUMULT_BIND_ADDRESS`, set a strong `TUMULT_MCP_TOKEN`, or
  name a daemon and turn the shared token off. See
  [who can reach the ports](https://github.com/mwigge/tumult/blob/main/docker/README.md#who-can-reach-the-ports).
- The test targets, SigNoz and the Grafana stack follow the same variable and
  are on 127.0.0.1 without it.
- The demo and test compose files use fixed passwords: `demo`, `tumult` and
  `tumult_test`.

The demo has tokens of users for MCP:

| Token of | Who has it | Detail |
|---|---|---|
| `demo-tour`, an operator | The tour and `make demo-check` | The token of the tour lives 89 days at most, on a volume that only the labs read. It opens no other route of the API than the few MCP needs |
| `demo-agent` | You, from `make mcp-token` | Made when you ask for it |

Whoever holds one can start the runs the tool policy of the demo allows.

## The agentic proxy

`tumult agentic proxy` listens on `127.0.0.1:8080` by default and forwards
to the one `--upstream` it is given.

| Part of a request | What the proxy does | Where |
|---|---|---|
| `authorization` and `x-api-key` | Passes them on, so it sees the API key of the agent | `tumult-agentic/src/proxy/forward.rs` |
| `proxy-authorization`, the hop-by-hop headers, `accept-encoding` | Drops them | `tumult-agentic/src/proxy/forward.rs` |
| `traceparent` | Sends its own | `tumult-agentic/src/proxy/forward.rs` |
| The prompt and the answer | Keeps neither: by default the journal holds metadata only | `tumult-agentic/src/model.rs` |

## Agents and prompt injection

With an `agent`, `tumult_recommend` puts signals from the journals into the
prompt of an agent, and the agent answers with experiments
(`tumult-intelligence/src/agent.rs`).

| What | Checked? |
|---|---|
| The text from the journals | Cleaned of control characters and cut to length, before it goes into the prompt |
| The form of each experiment that comes back | Yes |
| The same experiment on the autopilot path | Also by the safety gate |
| The intent of an experiment | No |

So:

- Read an experiment from an agent before it runs.
- Have the MCP client ask a person before `tumult_submit_run`,
  `tumult_run_experiment`,
  `tumult_gameday_run`, `tumult_autopilot_run` with `execute` and
  `tumult_autopilot_respond` with `approve`.
- On the server, these tools need the operator role, and an approval runs
  the safety gate again on the current state.

## Not assessed

| Not assessed | Detail |
|---|---|
| Attacks on other parts | The pentest did not attack the MCP server, the labs shell or the chaos lab, nor a deployment other than the demo stack |
| The code of the dependencies | The 927 packages in `Cargo.lock`, unsafe code included, beyond what `cargo deny` and `cargo audit` report |
| The images, by hand | The machine of this pass has no trivy. The release scans each image from 3.1.1 on, and the Security workflow scans the published ones each week |
| The images of the labs, by any tool | `labs`, `shop`, `chaos-target`, `dr-orders` and `lab-pg`. Each install builds them from the Dockerfiles below, and no release publishes them. The Labs workflow has no pinned trivy to scan them with |
| CodeQL and zizmor, by hand | Their results come from CI |
| PyTorch in forecastd | Its CPU build is not on PyPI, so pip-audit can not look it up |
| SQL | Not every statement was read to check that it binds its values |
| The web UI code | Such as cross-site scripting, beyond CodeQL and the headers above |
| Plugins and stores | The cloud, Kubernetes and Windows plugins, ClickHouse, and the scripts in `plugins/`, beyond CodeQL |
| `unwrap` calls and integer casts | Those in production code were not counted |

The Dockerfiles of the labs are in `labs/engine/`, `perf-lab/targets/shop/`,
`chaos-lab/targets/api/`, `dr-lab/targets/orders/` and
`dr-lab/targets/postgres/`.

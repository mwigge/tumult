---
title: Security assessment
# Linked from SECURITY.md and the agentic guides; not in the sidebar.
nav_exclude: true
summary: "What the source of Tumult does for security, what was scanned for 3.2.0, what CI checks on every change, and what was not checked"
---

# Security assessment

This page says what the source of Tumult does for security, what was
scanned, what CI checks on every change, and what was not checked. It was
checked on 2027-01-02 against the source of Tumult 3.2.0: the Rust crates,
the web UI, the Python of the labs and the services, the images, the
compose files, the deploy files and the workflows. Every release gets this
pass again. 3.1.4 went out with its scans but without a written pass, so this
one reviews what was new there too. For what 3.2.0 changes for you, see
[Upgrade from 3.1.4 to 3.2.0](security/upgrade-to-3-2-0.md). To report a flaw, see [SECURITY.md](https://github.com/mwigge/tumult/blob/main/SECURITY.md).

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

## The sign-in of the demo

The demo of `make demo` has a known password. Each person of it, `admin`
too, signs in with `admin`, and nobody has to change it. This is on purpose:
a demo is for a first look, and a random password in a file stood in the way.

What keeps it safe:

| Rule | Where it is kept |
|---|---|
| Every port of the stack is on 127.0.0.1, so no other machine reaches it | The compose files; a test checks each port |
| Only a demo can have it: `KRONIKA_DEMO_SIGN_IN=1` and `TUMULT_ENVIRONMENT=demo` together. With another environment, or none, the daemon does not start | `tumultd/src/sign_in.rs` |
| The daemon warns at each start, and the sign-in page says that it is a demo | `tumultd/src/sign_in.rs`, `web/src/routes/login/+page.svelte` |
| Tokens stay random | `scripts/demo-up.sh` |

A daemon in this form also takes the token of its settings when its lake has
users already, so a second clone of Tumult works on the data of the first.

What stays open: every user and every program of your machine can sign in to
the demo as `admin`. A run of the demo reaches the containers of the demo
only. Keep no real data in it, and put no proxy or tunnel in front of it.
`DEMO_PASSWORD` in `.env` sets
[another password](get-started/see-lab-runs-in-kronika.md#the-people-of-the-demo-and-their-password).

Every other server asks for 12 characters or more, and for a new password at
the first sign-in: `tumultd create-admin`, the Kubernetes and systemd files,
and [your own server](get-started/your-own-server.md).

## How this pass was made

The tools ran on a developer machine and in CI, on the code of the release.
Two reviews by hand read what was new, each without knowing what the other
found.

| Tool | What it read |
|---|---|
| `cargo deny check` and `cargo audit` | `Cargo.lock`, the locks of `demo/app` and `demo/traffic`, and the lock of the fuzz target |
| `npm audit` | The web UI, the lab pages, the diagram tools and the MCP conformance suite |
| `pip-audit` | Every requirements file of the labs and the services |
| `gitleaks` | The whole history |
| `bandit -ll` | The Python of the labs, the services, the Docker proxy and `scripts/` |
| `trivy` | The locks, the Dockerfiles and the Kubernetes files; then each image of the release |
| CodeQL and zizmor, in CI | The Rust, JavaScript, TypeScript and Python; the workflows |
| A review by hand | What is new in 3.1.4 and 3.2.0 (see [Review of the 3.1.4 and 3.2.0 changes](#review-of-the-314-and-320-changes)) |

## What the scans found

| Tool | Scope | Found | Fixed | Accepted, and why |
|---|---|---|---|---|
| cargo deny 0.20.2 | `Cargo.lock`, 889 packages | Nothing outside `deny.toml` | | The 10 advisories of `deny.toml`, each with its reason there |
| cargo audit 0.22.2 | `Cargo.lock` | 2 flaws in quick-xml, and 9 crates that are no longer maintained | 2 flaws in the SSH library, with russh 0.67 | quick-xml reads only templates that come with Tumult. The 9 notices: in `deny.toml` |
| cargo audit 0.22.2 | `demo/app`, `demo/traffic` | No flaw | | |
| cargo audit 0.22.2 | `tumult-core/fuzz/Cargo.lock` | No flaw, and 2 crates that are no longer maintained | | The fuzz target is in no release |
| npm audit | Four locks | Nothing | | |
| pip-audit 2.10.1 | 6 requirements files | Nothing | | |
| gitleaks 8.30.1 | 4985 commits, the whole history | No secret | | `.gitleaks.toml` lets one row of a test through, for that rule, commit and file only |
| bandit 1.9.4 | The labs, forecastd, the Docker proxy | Nothing of medium or high severity in 16,385 lines | | |
| bandit 1.9.4 | `scripts/`, `demo/`, `examples/` | 38 of medium severity | | Scripts that a developer or CI runs, on URLs they give; names that a test compares; the example, which binds inside its container |
| trivy 0.76.2 | The images `tumult`, `tumultd` and `tumult-mcp` | Nothing that Debian has a fix for | | Flaws in packages of Debian 13 with no fix yet, as in 3.1.4: 5 critical and 38 high in `tumult` and `tumult-mcp`, 1 critical and 29 high in `tumultd`. CI scans the published images each week |
| CodeQL | The whole source | No open alert | | Alerts that were read and closed have a reason each: values in tests, and code that is right as it is |
| zizmor 1.33.1 | The workflows | Nothing | | One finding is let through on its line in `examples-proof.yml`, with its reason. `.github/zizmor.yml` turns one rule off |
| `scripts/check-distributions.py` | The base of 37 images | Each is on the newest one | | |

## Pentest

The pentest was made once, for 3.1.1. It was not repeated since.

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
| AUTH-03: a flood of 4096 user names clears the login throttle | Medium | Low | Planned for a later release |
| MISC-01: no throttle on a change of password | Medium | Low | Planned for a later release |
| AUTH-01: a token an Admin makes for a user lives on after that user first changes the one-time password | High | Low | By design, so the demo and lab tokens live on. The API reference said otherwise and is fixed |
| AUTHZ-01, 02 and 06: an Operator adds to, edits or submits a record another entered | High, High, Medium | Low | By design. Planned for a later release: an edit keeps the old values |
| AUTHZ-03: an Operator removes a register import another made | High | Low | By design. Planned for a later release: the lake records the removal |
| AUTHZ-04: an Admin makes a token for another user | High | Info | By design. Planned for a later release: the log names the Admin |
| AUTHZ-08: an Operator removes a schedule another made | Medium | Low | By design. Planned for a later release: the log names who did it |
| AUTH-02, AUTH-04, AUTH-05, AUTHZ-07, AUTHZ-10, MISC-02 | Low to Medium | Info | By design and in the docs: tokens skip the first change of password, need no expiry, a user may hold many sessions, every Operator may stop a run, a token follows the scopes of its user, and the Ask page shows its SQL |
| AUTHZ-05 and AUTHZ-09: a scoped user reads DORA exports and the impact of any run | Medium | None | Did not hold: those exports hold no lake data, and a run outside the scope answers 404 |

Shannon found nothing in injection or server-side request forgery. Not
attacked: the MCP server, the labs shell and the chaos lab.

## Review of the 3.1.4 and 3.2.0 changes

Made by reading the code. Most rows have a test that proves them too.

| Check | Where | Result |
|---|---|---|
| A run with odd times cannot stop the daemon | `tumult-lake/src/outside.rs` | Found in this pass and fixed: a run that ended before it started stopped the daemon when somebody opened **Metrics**. No release had this code |
| A suggested test holds the name of a secret and never its value. The secret goes only to the server of the step it came from | `tumult-intelligence/src/generator/` | Pass |
| A user of some environments sees no service, number or run of another: forecasts, layers, looks and expected limits | `tumult-api/src/forecast/`, `tumult-api/src/handlers/` | Pass |
| The address of the forecast service comes from the operator only. Its answer is at most 8 MiB, and no redirect is followed | `tumult-api/src/forecast/client.rs` | Pass |
| A token for alerts opens one route, for one environment, and stops with its user | `tumult-api/src/auth/tokens.rs` | Pass |
| An alert or an incident starts nothing, and its text is shown as text | `tumult-api/src/handlers/alerts/`, `tumult-api/src/handlers/incidents/` | Pass. Who holds a token for alerts can send many, and Tumult keeps them all. Planned for the next release: a limit for each token |
| A secret in an alert is hidden | `tumult-api/src/handlers/alerts/message.rs` | In part: by the name of its label. The texts are not searched. Put no secret in an alert |
| A connector reaches only the host in its file, and no redirect is followed. Its key is in no answer, error or log line | `tumult-connect/src/client.rs`, `tumult-connect/src/key.rs` | Pass |
| The text of an incident is for an Operator and up | `tumult-api/src/handlers/incidents/` | Pass. A text that became private in the tool can stay [when the list is long](operate/incidents-of-your-tools.md) |
| An allowed test starts alone only outside production, and its plan and tools are checked again first | `tumult-ingest/src/execution_policy.rs` | Pass |
| A schedule judges its plan and its owner again each time | `tumult-ingest/src/schedules.rs` | Pass. No test holds the check of the owner yet |
| The MCP server does not start over HTTP with a shared token | `tumult-mcp/src/server.rs` | Pass |

## Review of the 3.1.2 changes

Each check was made by reading the code, and by a test where the table says
so.

| Check | Where | Result |
|---|---|---|
| A user makes a token for MCP only for themselves. An admin with no environments set makes any token. A token for MCP lives 90 days at most | `tumult-api/src/auth/tokens.rs` | Pass |
| A token for MCP opens a short list of routes. None of them approves, rejects or stops a run, or breaks the glass | `tumult-api/src/auth/middleware.rs`, `tumult-api/src/mcp_reads.rs` | Pass |
| The MCP server asks the daemon about the token on each request, so a revoked token stops at once. The token goes to the daemon only: no proxy, no redirect | `tumult-mcp/src/server/identity.rs` | Pass |
| A caller cannot use up the memory of the MCP server with sessions | `tumult-mcp/src/server/sessions.rs` | Found in this pass and fixed: one user holds at most 64 sessions, and the server 1024. One more is refused with what to do |
| An approval binds the plan, its values, the environment, the target and the digest of each tool. They are read again before the run starts | `tumult-ingest/src/runs/binding.rs` | Pass |
| Who may approve a run in production, and outside it | `tumult-api/src/release.rs` | Pass. In production another person approves. Outside it the one who asked may approve, so there one admin can start a T3 run alone. The records say so. An environment name that Tumult does not know counts as not production, and the daemon warns of it |
| A tool policy is read only when no other user may write the file or a folder on its way | `tumult-core/src/tool_policy/file.rs` | Found in this pass and fixed: a link that takes the place of the file while it is read is not followed |
| A run works on a private copy of its plugins. The copy is checked before each step | `tumult-exec/src/copies.rs` | Pass. A process of the same user can still change it between the check and the start |
| Tumult installs only packages from its own table, with the package manager of the system, and only where the operator allows it | `tumult-plugin/src/packages/` | Pass |
| An HTTP step connects only to an address that was judged. A step that holds a secret stays on its host | `tumult-http/src/request.rs` | Found in this pass and fixed: on a redirect to another host, port or scheme, `Authorization` and `Cookie` headers typed into the file stay behind too |
| The Docker proxy passes a few calls on three containers of the demo, and writes each one anew | `docker/docker-proxy/proxy.py` | Pass. It can still run `psql` in the two demo databases |
| A draft can be seen only by those who may see its environment, and runs only there | `tumult-api/src/drafts.rs` | Pass |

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
| Distributions | `.github/workflows/release.yml`, `.github/workflows/security.yml` | `scripts/check-distributions.py` reads the base of each image, before a release builds, which it stops, and each week, as a warning | A Debian, Alpine, Fedora or Rocky Linux that is not the newest stable one, an Arch Linux of more than 30 days ago, a pinned image whose tag has newer patches, or a version that gets no security fixes |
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
- A release restores no cache: what another run wrote to a cache cannot
  reach a release binary or image.
- A release ships a CycloneDX SBOM of the source and of each image and
  platform. `SHA256SUMS.txt` holds their checksums too.
- Dependabot proposes updates in bundles, once a quarter. It waits seven days
  after a release first. A fix for a known vulnerability is not held for the
  bundle, and each release checks its base images again.
  [SECURITY.md](https://github.com/mwigge/tumult/blob/main/SECURITY.md#dependency-management)
  says how fast such a fix comes.

## What the code does

| Area | What the code does | Where |
|---|---|---|
| Listeners | The MCP server serves HTTP beyond loopback only with a `tumultd` that checks each token (`TUMULT_DAEMON_URL`). `tumultd` refuses to serve its API beyond loopback while it has no user. On loopback with no auth, every caller has full access | `tumult-mcp/src/server.rs`, `tumultd/src/admin.rs` |
| TLS | `tumultd` serves TLS when `KRONIKA_TLS_CERT` and `KRONIKA_TLS_KEY` are set. The MCP server has no TLS: put a TLS proxy in front of it | `tumult-ingest/src/config.rs` |
| Logins | Passwords are hashed with argon2id, and tokens are stored as their SHA-256. After 5 failed logins, one more try is allowed every 10 seconds, per address and user name | `tumult-auth/src/lib.rs`, `tumult-api/src/auth/rate_limit.rs` |
| MCP over HTTP | A request to a host name the server does not know is refused, and so is one from a web page of an origin that is not allowed. Where tokens are set, each request needs one. Then the MCP SDK reads it | `tumult-mcp/src/server/http.rs`, `tumult-mcp/src/server/hosts.rs` |
| MCP roles | The role comes from the token of the request itself, and nothing of it stays on a session. A read-only tool needs the viewer role. Every other tool, and any unknown tool name, needs the operator role. `tumult_autopilot_respond` needs the approver role, and the import of a topology the admin role. A viewer reads only the lake of the server | `tumult-mcp/src/handler/dispatch.rs`, `tumult-mcp/src/handler/caller.rs` |
| MCP arguments | A tool refuses an argument it does not know | `tumult-mcp/src/handler/dispatch.rs` |
| MCP runs | Over HTTP no tool runs a step in the server. A run goes to `tumultd` with the token of the caller, for the exact plan, environment and target the caller saw. A person approves it in Krönika, in production another person than the one who asked, unless it is tier T0, which starts at once: a plan where nothing can act (no action, no control and no load) and that an admin bound to that environment and target. No token for MCP approves, rejects or stops a run, or breaks the glass | `tumult-mcp/src/handler/caller.rs`, `tumult-mcp/src/handler/dispatch/requests.rs`, `tumult-api/src/auth/middleware.rs` |
| MCP paths | A path that a client sends, and each file that a GameDay file or an autopilot policy names, must stay inside the workspace of the server. No tool replaces a file that is not a journal, or a file of the lake | `tumult-mcp/src/tools/validation.rs` |
| Agent CLIs | An agent CLI that the MCP server starts gets a short list of environment variables, an empty folder and at most 10 minutes. It runs as the user of the server | `tumult-agent-cli/src/runner.rs` |
| Script plugins | The script must sit inside its plugin folder. Arguments reach it as `TUMULT_*` environment variables, never on a command line. A null byte or a bad name is refused. A timeout kills the whole process group. The script gets a small environment: a fixed `PATH`, folders of the run, and what the operator lists | `tumult-plugin/src/executor.rs` |
| Process steps | The program runs without a shell. Each output stream is capped at 8 MiB | `tumult-exec/src/process.rs` |
| Secrets | Secrets are read from environment variables or files when the run starts | `tumult-core/src/engine/config.rs` |
| SSH | Host keys are checked against `known_hosts` by default | `tumult-ssh/src/config.rs` |
| Web UI | Cookies are marked secure when `tumultd` listens beyond loopback. Each page has a `Content-Security-Policy` with no inline script but its own, and no other site can frame it | `tumultd/src/serve/mod.rs`, `tumultd/src/serve/browser_policy.rs` |

## Unsafe code

Outside tests there are 37 `unsafe` blocks in 18 files. Each
one is a call to the C library or to the kernel: to wait for a process or
signal it, to ask who the user is, to look at a file system, or to open a
file.

| Crate | Blocks | What for |
|---|---|---|
| `tumult-exec` | 11 | Find and end what a run left behind |
| `tumult-plugin` | 10 | End a script, install packages, check who owns a file |
| `tumult-core` | 10 | Wait for oha, claim a load, read the tool policy |
| `tumult-agent-cli` | 4 | Wait for an agent CLI and end it |
| `tumult-cli`, `tumult-spawn` | 1 each | Ask who the user is |

Counted without comments, the `tests/` folders, the `#[cfg(test)]` modules
and `tumult-test-utils`. No crate forbids unsafe code.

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
| By digest | `python:3.13-slim` of the labs and their targets, `alpine:3.25.1` of the SSH test server, `postgres:16-alpine` of the DR lab, `python:3.12-slim-trixie` of forecastd, the OpenTelemetry Collector, SigNoz and its ClickHouse, Jaeger, Grafana, Tempo, Mimir, Loki |
| To a version | `rust:1.92.0-trixie`, Kafka, curl |
| A tag that moves | `debian:trixie-slim`, `node:22-trixie-slim`, `postgres:16-alpine`, `redis:7-alpine`, `mysql:8.4`, `python:3.13-slim` of the OTel example |
| `latest` | `ghcr.io/mwigge/tumult-mcp` in `docker/docker-compose.tumult.yml`, `ghcr.io/mwigge/tumult` in `deploy/ci/` |

### Who the images run as

An empty cell means this pass has no note on it.

| Image or service | User | Root file system | More |
|---|---|---|---|
| `tumult` | Not root | | Carries the Docker CLI |
| `tumult-mcp` | Not root | Read-only in the compose files | Carries the Docker CLI. Writes only its volumes and `/tmp` ([the images](guides/production-deployment.md#the-images)) |
| `tumultd` | Not root | Read-only in the compose files | Writes only its volumes and `/tmp` |
| forecastd, the Chaos Lab, the demo app, the demo traffic | Not root | | |
| The SSH test server, the OTel example app | Root | | |
| SigNoz: its database and its collector | Not root | Read-only | Every capability dropped, no new privileges |
| SigNoz: its UI | Root, as the image has it | Read-only | Every capability dropped, no new privileges. It writes its volume and `/tmp` |
| Every service of the learn labs (`docker/docker-compose.labs.yml`) | 10001. The three setup jobs run as root, to write the folders of the tokens | Read-only | Every capability dropped, no new privileges. The labs shell listens on 127.0.0.1 only |
| The pods of `deploy/k8s/` | Not root | Read-only | Every capability dropped |
| The units of `deploy/systemd/` | `DynamicUser` | `ProtectSystem=strict` | `NoNewPrivileges` |

### What the compose files open

| Compose file | Port 3100 of MCP | Docker socket | Tokens and passwords |
|---|---|---|---|
| `docker/docker-compose.demo.yml` | On 127.0.0.1 only | None. In the demo stack only the Docker proxy of `docker/docker-compose.labs.yml` has it. `tumultd` asks the proxy, on a network of the two alone | No shared token: MCP asks tumultd which user each token names. Fixed passwords such as `demo` |
| `docker/docker-compose.tumult.yml` | On 127.0.0.1, unless `TUMULT_BIND_ADDRESS` names another address | None | No shared token and no daemon beside it: it starts only with a `tumultd` that you name, which says who each token names |
| `docker/docker-compose.kronika.yml` | | None | Needs its tokens set. Its people have a [known password](#the-sign-in-of-the-demo). Its ports are on 127.0.0.1 only |

- Before you set `TUMULT_BIND_ADDRESS`, see
  [who can reach the ports](https://github.com/mwigge/tumult/blob/main/docker/README.md#who-can-reach-the-ports).
- The test targets, SigNoz and the Grafana stack follow the same variable and
  are on 127.0.0.1 without it.
- The demo and test compose files use fixed passwords: `admin`, `demo`,
  `tumult` and `tumult_test`.
- SigNoz has a known password too, in the demo and in the observe bundle:
  `Tumult-local-1` of `admin@tumult.local`, unless `SIGNOZ_PASSWORD` names
  another. In the demo its port is on 127.0.0.1 only. In the observe bundle,
  set your own password before you open the port with `TUMULT_BIND_ADDRESS`.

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
- On the server, these tools need the operator role, and
  `tumult_autopilot_respond` the approver role. An approval runs the safety
  gate again on the current state.

## Not assessed

| Not assessed | Detail |
|---|---|
| Attacks on other parts | The pentest did not attack the MCP server, the labs shell or the chaos lab, nor a deployment other than the demo stack |
| The code of the dependencies | The 889 packages in `Cargo.lock`, unsafe code included, beyond what `cargo deny` and `cargo audit` report |
| The images of the labs, by any tool | `labs`, `shop`, `chaos-target`, `dr-orders` and `lab-pg`. Each install builds them from the Dockerfiles below, and no release publishes them. The Labs workflow has no pinned trivy to scan them with |
| CodeQL and zizmor, by hand | Their results come from CI |
| PyTorch in forecastd | Its CPU build is not on PyPI, so pip-audit cannot look it up |
| SQL | Not every statement was read to check that it binds its values |
| The web UI code | Such as cross-site scripting, beyond CodeQL and the headers above |
| Plugins and stores | The cloud, Kubernetes and Windows plugins, ClickHouse, and the scripts in `plugins/`, beyond CodeQL |
| `unwrap` calls and integer casts | Those in production code were not counted |

The Dockerfiles of the labs are in `labs/engine/`, `perf-lab/targets/shop/`,
`chaos-lab/targets/api/`, `dr-lab/targets/orders/` and
`dr-lab/targets/postgres/`.

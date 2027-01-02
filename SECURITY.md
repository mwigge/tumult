# Security Policy

## Supported Versions

Only the latest 3.2.x release gets security fixes.

| Version      | Supported          |
|--------------|--------------------|
| latest 3.2.x | :white_check_mark: |
| older 3.2.x  | :x:                |
| < 3.2        | :x:                |

## What a version number means

| Number | Example | What it brings |
|---|---|---|
| First | 4.0.0 | A big change that may need work from you |
| Middle | 3.2.0 | New features |
| Last | 3.1.5 | Fixes only, for bugs or security. Safe to take at once |

A release that closes a serious flaw says **Security release** in its title.
Its notes begin with what was at risk and who should update. This rule holds
from 3.2.0 on, and for a fix to 3.1.4. Until 3.1.4 the last number could bring
features too.

## How we check

Every release gets a security pass, and CI checks every change. The
[security assessment](docs/security-assessment.md) says what was found and
what was not checked. Its [Pentest](docs/security-assessment.md#pentest)
section lists what an AI pentester found in the running Krönika, and what
we did about each.

- Dependencies: `cargo deny` for Rust, `npm audit` for the web UI, the
  lab pages and the diagram tools, and `pip-audit` for the Python of the
  labs and services, on every pull request.
- Code: CodeQL over the Rust, TypeScript and Python, and bandit over the
  lab packages.
- Secrets: gitleaks over every new commit, and over the whole history each
  week.
- Workflows: zizmor, with each action pinned to a commit and read access
  by default.
- Images: trivy scans each image before a release tags it, and the release
  ships an SBOM of the source and of each image.

## What an experiment may run

- An experiment runs only the tools Tumult provides. A `process` step, an
  SSH command, a plugin of your own or an image of your own runs only under
  an entry of the admin in one
  [tool policy file](docs/security/tool-policy-file.md). No switch turns
  this off. See [What an experiment may run](docs/security/what-an-experiment-may-run.md).
- On the daemon and the MCP server, a step reaches only the hosts, targets,
  namespaces and cloud functions the operator lists, and a run reads only
  the variables and secret files the operator lists. See
  [Server values](docs/security/server-values.md).
- On the daemon and the MCP server, a bundled function that drops data on
  purpose or acts on the host of the service, such as a database drop or a
  disk fill, runs only when the operator lists it under
  [`service_functions`](docs/security/tool-policy-file.md#service_functions).
- When a run ends, Tumult ends the processes its bundled scripts started
  to outlive a step, on Linux.
- Tumult checks the whole plan before the first step, rollbacks too, and
  each step again when it starts. A plugin runs from a private copy of the
  files that were checked.
- After the upgrade to 3.1.2, a daemon lists what its runs need:
  [Set up a daemon after the upgrade](docs/security/daemon-after-the-upgrade.md).
  Every other change is in
  [Upgrade from 3.1.1 to 3.1.2](docs/security/upgrade-to-3-1-2.md).

## Reporting a Vulnerability

If you discover a security vulnerability in Tumult, please report it responsibly.

**Do not open a public GitHub issue for security vulnerabilities.**

Please use [GitHub's private vulnerability reporting](https://github.com/mwigge/tumult/security/advisories/new) to report security issues.

### What to include

- Description of the vulnerability
- Steps to reproduce
- Affected component (crate name, plugin, Docker config)
- Potential impact assessment
- Suggested fix (if any)

### Response timeline

- **Acknowledgement:** within 48 hours
- **Initial assessment:** within 7 days
- **Fix or mitigation:** depends on severity (critical: 72 hours, high: 14 days, medium: 30 days)

## Security Practices

- Production code uses `unsafe` only for a few process and signal calls, and
  each one documents the invariant it needs.
- **`cargo deny check advisories`** runs in CI (see below).
- **Clippy pedantic** enforced with `-D warnings`
- Production fallible paths return typed errors; panics are reserved for
  invariant violations and tests.
- **Null-byte validation** on all script plugin arguments
- **No hardcoded credentials** — secrets resolved from environment at runtime
- Full security assessment: [docs/security-assessment.md](docs/security-assessment.md)

## Dependency Management

Ordinary updates come in one bundle a quarter. A security fix does not wait for
it. It gets a pull request of its own, with nothing else in it.

| A flaw in a package we use | We aim to merge the fix | It reaches you |
|---|---|---|
| Critical or high, and Tumult uses the part with the flaw | The same day | In a release of its own, with a new last number |
| Critical or high, but Tumult does not use that part | Within a week | With the next release |
| Medium or low | Within two weeks | With the next release |

The days count from the day a fix exists. For a flaw that you report to us, see
the [response timeline](#response-timeline).


Tumult tracks the [RustSec Advisory Database](https://rustsec.org/) via
`cargo deny check advisories`, which runs in CI. Exceptions to specific
advisories live in `deny.toml`, each with a written justification (typically:
the vulnerable crate is reachable only through a transitive dependency, no
upstream fix has been released, and the vulnerable code path is never
exercised with untrusted input). Unmaintained-crate warnings are reviewed and
documented in the security assessment.

## Deployment Security

- **TLS.** The Krönika daemon (`tumultd`) can serve TLS directly when
  `KRONIKA_TLS_CERT` / `KRONIKA_TLS_KEY` are set;
  otherwise deploy it — and the MCP server — behind a TLS-terminating reverse
  proxy (nginx/Caddy/Ingress). Never expose the plain-HTTP listeners to an
  untrusted network.
- **Non-loopback listeners require auth tokens.** Both the MCP server and
  `tumultd` fail closed: they refuse to bind a non-loopback address without
  configured authentication. Issue a distinct token per principal and rotate
  on a schedule.
- See [docs/guides/production-deployment.md](docs/guides/production-deployment.md)
  for the full hardening checklist.

---
title: Other ways to run
parent: Get started
nav_order: 1
---

# Other ways to run

[Get started](index.md) runs Tumult from a terminal. These are the other
ways in. Each but [your own server](#your-own-server-without-docker) needs
Docker. Run the commands from the root of a clone of the
repository.

```mermaid
flowchart TD
    accTitle: Pick a way to run Tumult
    accDescr: To learn in a browser, use Chaos Lab. To see the web UI with data, start the whole platform. To see an app under faults with traces, use the one-command demo. To start only some parts, use the Docker bundles.
    q{What do you want?}
    q -->|learn, in a browser| lab[Chaos Lab]
    q -->|the web UI, with data| platform[The whole platform]
    q -->|an app under faults, with traces| demo[The one-command demo]
    q -->|only some parts| bundles[Docker bundles]
```

## Chaos Lab in your browser

Four guided lessons with the real engine, and an optional AI tutor. Open
<http://localhost:8089>. More in the
[Chaos Lab README](https://github.com/mwigge/tumult/blob/main/chaos-lab/README.md).
Every lab and what it teaches: [Learn labs](learn-labs.md).
It needs Docker with the Compose and buildx plugins:

```bash
cd chaos-lab && docker compose up -d --build --wait
```

`make demo` also serves the chaos lab, in the labs shell at
<http://localhost:8088/chaos/>. See [The chaos lab](chaos-lab.md).

## The whole platform in the web UI

The daemon, the web UI and a demo suite, so every page has data. The web
UI is one compose project with [the one-command demo](#the-one-command-demo),
and `make demo` starts all of it.

```bash
make demo        # make demo-stop stops it and keeps its data
```

It writes the secrets to `.env` when they are missing, starts the stack and
prints the addresses, the web UI at <http://localhost:14318/>, and what to
try first. On a terminal it shows the password of `admin` too; in a log it
names the line of `.env`. `make ui` is another name for it.

At the first sign-in the UI asks `admin` for a new password of 12 characters
or more. Lost it? `make demo-reset` deletes the demo data and starts again
with the password in `.env`. In a real install, another admin sets a
one-time password on the **Users** page.

`404 page not found` at <http://localhost:14318/>? That is the collector of
`make up`, which holds the same port. `make demo` then takes port 24318 and
prints that address.

Or start only the web UI by hand: set the three `KRONIKA_*` values in
`.env`; the file says how. Then sign in as `admin` with the password in
`KRONIKA_BOOTSTRAP_ADMIN_PASSWORD`.

```bash
cp .env.example .env
docker compose --env-file .env -p tumult-demo -f docker/docker-compose.demo.yml \
  -f docker/docker-compose.kronika.yml -f docker/docker-compose.labs.yml build tumultd
docker compose --env-file .env -p tumult-demo -f docker/docker-compose.demo.yml \
  -f docker/docker-compose.kronika.yml -f docker/docker-compose.labs.yml up -d tumultd seed report
```

The daemon does not start when a value breaks a rule:

| Value | Rule |
|---|---|
| `KRONIKA_BOOTSTRAP_ADMIN_PASSWORD` | At least 12 characters |
| `KRONIKA_BOOTSTRAP_TOKEN` | `kro_` and then at least 20 characters |
| `KRONIKA_INGEST_TOKEN` | Not empty |

The generators in `.env.example` make values that keep the rules.

![The Overview page on the demo data](../images/3.0/screenshots/overview.png)

The [platform walkthrough](../guides/platform-walkthrough.md) is a tour of
every page.

## The one-command demo

An order service under load, SigNoz at <http://localhost:3301>, the web UI
at <http://localhost:14318/> and the learn labs at <http://localhost:8088>,
which start with the tour: see [Take the tour](take-the-tour.md). One fault
per domain has already run when it opens. Its memory limits add up to
11.5 GB; `SIGNOZ=0 make demo` leaves SigNoz out and needs 4 GB less. More in the
[demo README](https://github.com/mwigge/tumult/blob/main/demo/README.md).

```bash
make demo        # make demo-down stops it and deletes its data, the web UI data too
```

The [README](https://github.com/mwigge/tumult#what-the-install-starts) lists
each service of the stack, its address and its memory limit.

## Docker bundles

Start only the parts you need: test targets, SigNoz with a collector, the
MCP server. More in the
[Docker README](https://github.com/mwigge/tumult/blob/main/docker/README.md).

```bash
./start.sh infra observe   # targets, then SigNoz at http://localhost:3301
OTEL_EXPORTER_OTLP_ENDPOINT=http://localhost:14317 tumult run examples/redis-chaos.toon
```

## Your own server, without Docker

`tumultd` is one program with the web UI in it. [Your own server](your-own-server.md)
goes from the program to a first approved run.

## The CLI in a container

No Rust needed for a first look:

```bash
docker run --rm ghcr.io/mwigge/tumult discover
```

To run experiments from a container, it needs access to the targets; see
[production deployment](../guides/production-deployment.md).

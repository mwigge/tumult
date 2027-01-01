---
title: Get started
nav_order: 1
has_children: true
# The page links its child pages, so no list of them at the end.
has_toc: false
---

# Get started

Install Tumult, start some test targets and run your first experiment. It
takes about 10 minutes.

```mermaid
flowchart TD
    accTitle: The Get started path
    accDescr: Install Tumult, start the test targets, run an experiment, look at the results, then open the web UI to see scores and risks.
    install[1. Install] --> targets[2. Start targets]
    targets --> run[3. Run an experiment]
    run --> look[4. Look at the results]
    look -.-> ui[5. Open the web UI]
```

To learn in a browser first, or to see the whole platform with demo data,
see [other ways to run](other-ways-to-run.md).

The addresses on these pages use the default ports of the stack. A setting
in `.env`, such as `LABS_PORT`, moves a port: `.env.example` lists them
all, and `make demo` prints the addresses it uses.

## 1. Install

You need Linux. On Windows, run it in WSL 2: see
[Tumult on Windows with WSL](tumult-on-windows-with-wsl.md). 3.1.3 is the last
release for macOS: see [On macOS](#on-macos).

You also need Git, Make, Docker with Compose v2 and the Buildx plugin (Docker
Desktop has both), and [Rust](https://rustup.rs/) 1.92.0 or newer. Check
them with `docker compose version` and `docker buildx version`.

```bash
curl -sSL https://raw.githubusercontent.com/mwigge/tumult/main/install.sh | sh
cd tumult
```

The script clones the repository into `tumult`, or updates the clone of an
earlier run, builds the CLI, starts the
test targets of step 2, runs a short check and starts the web UI of step 5.
It copies `tumult` to a
folder that is on your `PATH` and that you may write: `/usr/local/bin`, or
else `~/.local/bin`, `~/.cargo/bin` or `~/bin`. So
`tumult` works when the script ends. If no such folder is on your `PATH`, it
copies to `~/.local/bin` and its last lines give the `export PATH` line to
run. To choose the folder, set `TUMULT_INSTALL_DIR` to a full path.

`zsh: command not found: tumult`? Run `export PATH="$HOME/.local/bin:$PATH"`,
or run the script again and read its last lines.

Or build it yourself:

```bash
git clone https://github.com/mwigge/tumult.git && cd tumult
cargo build --release --locked -p tumult-cli -p tumult-net
export PATH="$PWD/target/release:$PATH"
```

No Rust? Each [release](https://github.com/mwigge/tumult/releases) has
`tumult` ready to run. Take the archive whose name ends like this:

| Your machine | Archive |
|---|---|
| Linux on Intel or AMD | `x86_64-unknown-linux-musl` |
| Linux on ARM | `aarch64-unknown-linux-musl` |

The `musl` archives start on every Linux, old or new. The
`x86_64-unknown-linux-gnu` archive needs glibc 2.39 or newer: it starts on
Arch Linux, Debian 13, Fedora and Rocky Linux 10, and not on Alpine, Debian
12, Ubuntu 22.04 or Rocky Linux 9. From 3.2.0 on, each release starts its
programs and runs a first experiment on the newest Arch, Debian, Fedora, Rocky
and Alpine before it goes out.

Put `tumult` and `tumult-net-proxyd` from the archive on your `PATH`, and
clone the repository for the examples.

### On macOS

3.1.3 is the last release for macOS. Choose one:

- Stay on [3.1.3](https://github.com/mwigge/tumult/releases/tag/v3.1.3). It
  gets no fixes.
- Use the container images. Docker runs them on a Mac:
  `docker run --rm ghcr.io/mwigge/tumult discover`.
- Use a Linux machine, such as a virtual one.

## 2. Start targets

From the root of the repository:

```bash
make up-targets
```

| Service | Port | Login |
|---|---|---|
| PostgreSQL 16 | localhost:15432 | tumult / tumult_test |
| Redis 7 | localhost:16379 | none |
| Kafka 3.8 | localhost:19092 | none |
| MySQL 8 | localhost:13306 | root / tumult_test |
| SSH server | localhost:12222 | key from `make ssh-key` |

## 3. Run an experiment

```bash
tumult run examples/redis-chaos.toon
```

```
Running experiment: Redis freeze — a paused store gives no answer, then comes back with its data
Status: Completed
Duration: 3262ms
Method steps: 5 executed
Hypothesis: met before, met after
Journal written to: journal.toon
Journal SHA-256: 5f0c…e91a
Ingested into persistent analytics store
```

It pauses Redis, shows that Redis gives no answer, and reads its key back
afterwards. The journal is the record of the run; `sha256sum journal.toon`
gives the same hash. Now try more:

| Experiment | Command |
|---|---|
| Kill PostgreSQL connections | `tumult run gamedays/pg-connection-kill.toon --journal-path postgres.journal.toon` |
| Add 200 ms network delay | `tumult run examples/pumba-latency.toon --journal-path pumba.journal.toon` |
| Delay the loopback interface of a Linux host | `sudo "$(command -v tumult)" run examples/network-latency.toon --journal-path network.journal.toon` |

`examples/ssh-remote.toon` runs commands on another host. You
[allow each command first](../plugins/tumult-ssh.md#allow-a-command-first).

A PostgreSQL failover to a standby and a restore that measures its RPO
need the demo stack: `make demo-check` runs
`examples/postgres-failover.toon` and `examples/postgres-restore-rpo.toon`
there. It deletes the data of the demo stack first. See
[the demo](https://github.com/mwigge/tumult/blob/main/demo/README.md#the-dr-examples-and-the-demo-gameday).

## 4. Look at the results

Every run goes into a local database, the lake.

```bash
tumult analyze --query "SELECT title, status, duration_ms FROM experiments ORDER BY started_at_ns DESC"
tumult report --format html journal.toon      # an HTML report
tumult compliance --framework dora .          # an evidence summary
tumult discover                               # what can I break?
```

![The HTML report of one run](../images/3.0/screenshots/report-html.png)

## 5. Open the web UI

The web UI turns the evidence into scores, risks and verdicts. It runs in
the demo stack, with demo data, next to a small system to test and SigNoz.
The install script starts the stack as its last step, unless you set
`TUMULT_SKIP_DEMO=1`. To start it again, or later:

```bash
make demo
```

Open the web UI at <http://localhost:14318/> and sign in:

| User | Password |
|---|---|
| `admin` | `admin` |

`make demo` prints the addresses and what to try first: start a run from
**Runs > New run**, approve it on its page, launch the GameDay again. One
approval starts a run, and in the demo you may give it yourself. The
[README](https://github.com/mwigge/tumult#what-the-install-starts) lists
every service of the stack and its memory.

`make demo-stop` stops the stack and keeps its data. Do you want another
password, or does the sign-in say that it is not right? See
[the people of the demo and their password](see-lab-runs-in-kronika.md#the-people-of-the-demo-and-their-password).

Do you want the web UI without the demo and without Docker? See
[Your own server](your-own-server.md). More in
[the whole platform](other-ways-to-run.md#the-whole-platform-in-the-web-ui).

![The Star Map on the demo data](../images/3.0/screenshots/starmap.png)

The [platform walkthrough](../guides/platform-walkthrough.md) shows each
page.

## Stop

`make down` stops the targets and keeps their data. `make wipe` stops them
and deletes the data too, the SigNoz account and dashboards included.

## Next

- [Your first hour with Tumult](first-hour.md): one path from `make demo`
  to your first chaos lesson and its run in Krönika.
- [Tumult on Windows with WSL](tumult-on-windows-with-wsl.md): the steps, and
  what works there.
- [Other ways to run](other-ways-to-run.md): Chaos Lab, the demo, Docker.
- [Take the tour](take-the-tour.md): your first experiment through the MCP
  server, step by step, saved in Krönika.
- [Your own server](your-own-server.md): the web UI without Docker, with
  your own tests and no demo data.
- [See your lab runs in Krönika](see-lab-runs-in-kronika.md): where a lab
  run lands, and who sees it.
- [Reset a lab](reset-a-lab.md): set a learn lab back to its start.
- [Your first experiment](first-experiment.md): test your own service.
- [Learn labs](learn-labs.md): every lab, what it teaches, and where its
  runs go.
- [Platform walkthrough](../guides/platform-walkthrough.md): every page of
  the web UI.
- [How a run works](../guides/execution-flow.md) and the
  [experiment format](../guides/experiment-format.md).
- [MCP guide](../guides/mcp-guide.md): give an AI agent the same tools.

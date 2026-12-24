---
title: tumult-pumba
parent: Plugins
nav_order: 12
---

# tumult-pumba

Break the network of one container, or kill, pause or load it, with
[Pumba](https://github.com/alexei-led/pumba). Pumba reaches the container
through the Docker socket, so this works on Linux, macOS and Docker
Desktop without root on the host.

```mermaid
flowchart LR
    accTitle: How tumult-pumba reaches a container
    accDescr: The script starts Pumba, as a local binary or as a short-lived container. Pumba talks to the Docker socket and changes the target container for a set time, then removes the fault.
    tumult[tumult] --> pumba[Pumba: a binary on the PATH, or a short-lived container]
    pumba -->|Docker socket| target[Target container]
```

You need Docker with access to `/var/run/docker.sock` and a running target
container. Without a `pumba` binary on the `PATH`, the script runs the
Pumba image `ghcr.io/alexei-led/pumba:1.6.0`, pinned by digest.

That container needs the socket as a file. Where the steps reach Docker
another way, such as `DOCKER_HOST=tcp://...` or a Docker context with such an
address (`DOCKER_CONTEXT`, `DOCKER_CONFIG`), a plan with a fault of this
plugin is refused before it starts, and the refusal names the step. So no
fault of it runs in the demo stack, where `tumultd` reaches Docker through
[a proxy](../guides/production-deployment.md#the-docker-proxy-of-the-demo).
Use [tumult-containers](tumult-containers.md) there, or start the run with
the CLI on your machine. A `pumba` program on the `PATH` needs no socket.

## Functions

Every function takes `container` (a name or an ID, required). A fault also
takes a pattern, such as `re2:^web`. A name holds letters, digits and
`_ . -`, and does not start with `-`. A pattern holds letters, digits and
`_ . ^ $ * + ? ( ) | { } , : [ ] -`, and no space, quote or backslash.

| Function | What it does | More arguments |
|---|---|---|
| `netem-delay` | Adds latency to traffic out of the container | `delay_ms` (100), `jitter_ms` (10), `correlation` (20), `duration` in seconds (30), `interface` (`eth0`), `target_ip` |
| `netem-loss` | Drops outgoing packets | `loss_pct` (10), `correlation` (25), `duration` (`30s`), `interface`, `target_ip` |
| `netem-duplicate` | Duplicates outgoing packets | `duplicate_pct` (5), `correlation` (0), `duration` (`30s`), `interface` |
| `netem-corrupt` | Corrupts outgoing packets | `corruption_pct` (5), `duration` (`30s`), `interface` |
| `netem-rate` | Limits outgoing bandwidth | `rate` (`100kbit`), `duration` (`30s`), `interface` |
| `iptables-loss` | Drops incoming packets | `loss_pct` (10), `duration` (`30s`) |
| `kill-container` | Sends a signal to the container | `signal` (`SIGKILL`), `interval` (such as `10s`, to repeat), `random` (`false`) |
| `pause-container` | Freezes the container for a while | `duration` (`10s`) |
| `stop-container` | Stops the container | `duration` (`30s`), `restart` (`false`) |
| `stress-container` | Loads CPU, memory or disk inside the container with stress-ng | `stress_type`: `cpu`, `memory`, `io` or `all` (`cpu`); `cpu_workers`, `mem_workers`, `io_workers` (1 each); `duration` (`30s`) |
| `container-running` | Probe: `true` or `false` | |
| `container-latency` | Probe: the mean ping time in milliseconds from inside the container | `ping_host` (`8.8.8.8`), `ping_count` (3) |
| `container-packet-stats` | Probe: JSON with packets, errors and drops in and out | `interface` (`eth0`) |

Mind the unit of `duration`: `netem-delay` takes a number of seconds
(`30`), the others take a time with its unit (`30s`, `5m`).

The netem, iptables, pause and stress faults end after `duration`, so a
fault ends even when the run is stopped. `kill-container`, and
`stop-container` without `restart: true`, leave the container down.

## Images

The operator can name another Pumba image in `TUMULT_PUMBA_IMAGE`, and
another stress-ng image for `stress-container` in `TUMULT_STRESS_IMAGE`. An
experiment [cannot](index.md#what-only-the-operator-names). The default
stress-ng is `ghcr.io/alexei-led/stress-ng:0.20.01`, pinned by digest. It
picks its code by CPU model and can stop with `SIGILL` on a VM without
AVX-512. A stress-ng built on Alpine does not.

On such a machine, use another image. `make up-targets` builds
`tumult-sshd:lab`, which holds an Alpine stress-ng. List it under
[`images`](../security/tool-policy-file.md#images) of the tool policy, then
name it:

```bash
export TUMULT_STRESS_IMAGE=tumult-sshd:lab
tumult run examples/api-saturation.toon
```

The first step on a machine downloads the Pumba image and its helper image,
and later steps ask the registry again. Give a step a `timeout_s` well above
its duration: the examples use 120 seconds.

Pumba pulls the default image. It does not pull an image of the operator
that is on the machine already.

## Example

`examples/pumba-latency.toon` adds latency to a Redis container and checks
that it recovers. From the repository root:

```bash
docker compose -p docker -f docker/docker-compose.yml up -d redis
tumult run examples/pumba-latency.toon
```

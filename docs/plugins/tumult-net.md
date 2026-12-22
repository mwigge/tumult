---
title: tumult-net
parent: Plugins
nav_order: 14
---

# tumult-net

Add network faults to one TCP connection without root. This native plugin
starts a small TCP proxy. You point the client at the proxy instead of the
service, and the proxy adds latency, limits bandwidth, splits, corrupts or
cuts the traffic on its way. It needs no `tc`, no `iptables` and no Docker
socket: only the right to open a TCP port.

```mermaid
flowchart LR
    accTitle: A client talks to its service through the tumult-net proxy
    accDescr: The client connects to the listen address of the proxy. The proxy forwards each connection to the upstream service and adds the faults on the way. stop_proxy ends the proxy.
    client[Client under test] -->|connects to listen| proxy[tumult-net proxy]
    proxy -->|forwards with faults| upstream[Upstream service]
```

## Faults

Each fault action starts a proxy in the background on `listen` and
forwards to `upstream`. One `listen` address holds one proxy: a second start
on it fails and changes nothing. To mix faults, use `start_proxy`.

A proxy belongs to the run that started it:

| When | What happens to the proxy |
|---|---|
| `stop_proxy` of the same run | It ends. The step fails when it does not end |
| The run ends, or is recovered after a crash | It ends with the run, also without `stop_proxy` |
| `stop_proxy` of another run | It stays. The step succeeds and says that the proxy is of another run |

So no proxy lasts from one run to the next: start it in each run that needs it.

| Action | What it does | Arguments |
|---|---|---|
| `inject_latency` | Adds a one-way delay to each write, plus jitter from `seed` | `delay_ms` (0), `jitter_ms` (0), `seed` (0) |
| `throttle_bandwidth` | Limits the traffic to a rate in bytes per second | `rate_bps` (0, no limit) |
| `fragment_stream` | Splits each write into pieces of a fixed size | `slice_bytes` (0, no split) |
| `corrupt_bytes` | Changes each byte with a chance from 0.0 to 1.0 | `probability` (0.0), `seed` (0) |
| `terminate_connections` | Closes a connection in the middle, with a chance on each write | `probability` (0.0), `seed` (0) |
| `start_proxy` | All of the above in one proxy | `delay_ms`, `jitter_ms`, `rate_bps`, `slice_bytes`, `corrupt_prob`, `terminate_prob`, `seed` (all 0) |
| `stop_proxy` | Rollback: stops the proxy of this run on `listen`, and waits for its end. Safe to run when no proxy runs. | `listen` |

Every action needs `listen` and `upstream` as `host:port` (only `listen`
for `stop_proxy`). They must not be the same address. A value of 0 turns
a fault off. A chance outside 0.0 to 1.0 fails the step. The same `seed`
gives the same jitter, the same changed bytes and the same closed
connections in each run.

## Probes

| Probe | Result | Arguments |
|---|---|---|
| `reachable` | `true` when a TCP connection opens within 5 seconds, else `false`. A refused port, a timeout or a name that does not resolve is `false`, not an error. | `host`, `port` (both required) |
| `measured_latency` | The time of the TCP handshake in milliseconds. The step fails when no connection opens within 5 seconds. | `host`, `port` (both required) |
| `answers` | `true` when the port answers a greeting within `wait_s`, else `false`. A paused container keeps its port open and answers nothing: `reachable` says `true` there, `answers` says `false`. | `host`, `port`, `greeting` (all required), `wait_s` (2, at most 60) |

A step picks a `greeting` by its name and never gives the bytes to send.
`redis-ping` is the one there is: it sends a Redis `PING`.

The proxy adds its delay to the data, not to the handshake. So
`measured_latency` to the proxy does not show `delay_ms`.

## Example

```toon
title: Orders stay fast enough with a slow database link

steady_state_hypothesis:
  title: The database answers
  probes[1]:
    - name: database-reachable
      activity_type: probe
      provider:
        type: native
        plugin: tumult-net
        function: reachable
        arguments:
          host: db.example.com
          port: 5432
      tolerance:
        type: exact
        value: true

method[1]:
  - name: slow-the-database-link
    activity_type: action
    provider:
      type: native
      plugin: tumult-net
      function: inject_latency
      arguments:
        listen: 127.0.0.1:15432
        upstream: db.example.com:5432
        delay_ms: 200
        jitter_ms: 25
        seed: 42
    pause_after_s: 3.0

rollbacks[1]:
  - name: stop-the-proxy
    activity_type: action
    provider:
      type: native
      plugin: tumult-net
      function: stop_proxy
      arguments:
        listen: 127.0.0.1:15432
```

The client under test must connect to `127.0.0.1:15432` for the fault to
reach it. For faults on the whole host, such as packet loss or a
partition, use [tumult-network](tumult-network.md).

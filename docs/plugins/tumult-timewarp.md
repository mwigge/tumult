---
title: tumult-timewarp
parent: Plugins
nav_order: 16
---

# tumult-timewarp

Faults of time and randomness: a skewed clock, a certificate or a token
that expires, and load on the random number generator. This script plugin
never changes the system clock. Containers share the clock of the host,
so a change there would hit every container at once. Instead it shifts
the clock of one process, or gives a verifier a future time.

```mermaid
flowchart TD
    accTitle: How tumult-timewarp fakes time
    accDescr: skew-clock wraps one process in libfaketime, so only that process sees a shifted clock. The certificate and token actions check a credential at a future time, as a drifted clock would. No system clock changes.
    goal[Make a service see the wrong time] --> one[skew-clock: one process sees a shifted clock]
    goal --> feed[Certificate and token actions: check at a future time]
    one --> safe[No system clock changes]
    feed --> safe
```

## Faults

| Action | What it does | Arguments |
|---|---|---|
| `skew-clock` | Runs a command under `faketime`, so it sees a shifted clock. Needs libfaketime on the runner, or in `target`. | `skew_seconds` (3600, may be negative), `target` (none: the runner) |
| `advance-clock-past-cert-expiry` | Makes a certificate, checks it with `openssl verify -attime` now (it must pass) and at now plus the skew (it must fail) | `cert_ttl_seconds` (5), `skew_seconds` (8640000, 100 days) |
| `token-ttl` | Makes an HMAC token with a short life, checks it now (accepted) and at now plus the skew (refused) | `token_ttl_seconds` (2), `skew_seconds` (3600), `token_secret` (`tumult-timewarp-demo`) |
| `entropy-drain` | Starts workers in the background that read `/dev/random` | `drain_workers` (4), `drain_duration` in seconds (60) |
| `rng-pressure` | Starts workers in the background that make random bytes in a loop | `rng_workers` (4), `rng_duration` in seconds (60) |
| `stop-entropy-drain` | Rollback: stops the workers of `entropy-drain` and `rng-pressure`. Safe to run twice. | none |
| `restore-clock` | Rollback: removes the certificate and token files. Safe to run twice. | none |

The certificate, token and worker actions keep their files in the folder
of the run, and the rollbacks of the same run find them there. The certificate and token actions
fail when the skew is too small to expire them. The certificate lives at
least one day, so its skew must be longer than a day. On Linux 5.6 and
later, a read of `/dev/random` never blocks, so `entropy-drain` adds load
but does not empty the pool. The workers of `entropy-drain` and
`rng-pressure` end after their duration, at `stop-entropy-drain`, or when
the run ends, whichever comes first.

## Probes

| Probe | Result | Arguments |
|---|---|---|
| `entropy-available` | The entropy of the kernel in bits, from `/proc/sys/kernel/random/entropy_avail` | `target` (none: the runner) |
| `crypto-throughput` | Milliseconds to make a fixed amount of random bytes. It rises under `rng-pressure`. | `crypto_bytes` (33554432, 32 MiB) |
| `clock-offset` | Seconds that the clock of `target` is ahead of the runner. 0 when `target` is not set. | `target` |
| `token-result` | The line `token-ttl` wrote in the folder of this run, such as `REJECTED_UNDER_SKEW ...`. It fails when `token-ttl` did not run. | none |

`target` names a container. The step then runs in it with `docker exec`.

`skew-clock` and `clock-offset` run `date -u +%s`. No one can name
another command.

## Example

```toon
title: Crypto work stays fast under RNG load

steady_state_hypothesis:
  title: Random bytes come fast
  probes[1]:
    - name: crypto-time
      activity_type: probe
      provider:
        type: script
        plugin: tumult-timewarp
        function: crypto-throughput
      tolerance:
        type: range
        from: 0.0
        to: 5000.0

method[1]:
  - name: load-the-rng
    activity_type: action
    provider:
      type: script
      plugin: tumult-timewarp
      function: rng-pressure
      arguments:
        rng_workers: 4
        rng_duration: 60
      timeout_s: 30.0
    pause_after_s: 10.0

rollbacks[1]:
  - name: stop-the-workers
    activity_type: action
    provider:
      type: script
      plugin: tumult-timewarp
      function: stop-entropy-drain
      timeout_s: 10.0
```

`demo/experiments/demo-timewarp-clock.toon` and
`demo/experiments/demo-timewarp-entropy.toon` are full experiments with
this plugin.

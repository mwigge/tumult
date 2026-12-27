---
title: Load testing
parent: Run experiments
grand_parent: Guides
nav_order: 4
summary: "Ramp, spike and soak tests with k6 and oha"
---

# Load testing

A fault that does no harm at idle can break a service under traffic. Add a
`load` section to an experiment, and Tumult runs k6 or oha while the fault is
on and keeps the numbers with the run.

![A soak run: latency and throughput for each window, during the fault](../images/3.0/screenshots/experiment-evidence.png)

## Add load to an experiment

```toon
load:
  tool: oha
  script: http://127.0.0.1:8080/checkout/1
  vus: 20
  duration_s: 120
  thresholds:
    error_rate: 0.02
```

| Field | Meaning |
|---|---|
| `tool` | `k6` or `oha` |
| `script` | The k6 script, or the URL that oha calls. See [where a k6 script may be](#where-a-k6-script-may-be) |
| `vus` | Virtual users (default 10) |
| `duration_s` | Seconds of load (default 30). A `profile` needs it |
| `max_rps` | The most requests a second of all users together, 1 to 10000. Left out, the users send as many as they can. k6 gets it as `--rps`, oha as `-q` |
| `thresholds` | Bounds for oha: `latency_p50_ms`, `latency_p95_ms`, `latency_p99_ms`, `error_rate` (upper) and `throughput_rps` (lower). k6 uses the thresholds of its script and ignores these, with a warning |
| `profile` | The shape of the traffic, see below |

The same from the command line, which replaces the `load` of the file:

```bash
tumult run experiment.toon --load oha --load-script http://127.0.0.1:8080/health --load-vus 20 --load-duration 60s
tumult run experiment.toon --load none   # run without the load of the file
```

## Where a k6 script may be

The `script` of the load section and the `k6_script` of a
[tumult-loadtest](../plugins/tumult-loadtest.md) step follow one rule:

| Where the run starts | The k6 script is |
|---|---|
| `tumult run` | A file inside the working folder of the run, or the folder for files (`~/.tumult/files`, or `TUMULT_FILES_DIR`) |
| The daemon or the MCP server | A bundled script, or a file in a folder that the admin lists with `tumult tools allow-load-folder <folder>` |

The script is a regular file. Tumult follows every link, and a `..` may
not lead out of the folder. Any other script is refused before k6 starts.

A k6 script is code. It can import or open any file that k6 can read. List
a folder only when you trust every script in it. On the daemon and the MCP
server two more rules keep a caller from adding a script:

| Rule | What you do |
|---|---|
| No tool of the server writes a file in a listed folder, also through a link | Nothing: the tool is refused |
| The script and each folder from it up to the listed folder are read-only to the user of the service | Make them read-only (`chmod a-w <folder> <folder>/*.js`), give them another owner than that user, or mount the folder read-only, as the compose files do |
| A service that runs as root may write any file | Mount the folder read-only: a mode bit or an owner is not enough |

Check that the folder holds only your own scripts before you list it or
make it read-only. A tool may have written a file there before the folder
was listed, and read-only it would pass. `allow-load-folder` shows what
the folder holds and asks you to check it.

```bash
tumult tools allow-load-folder /srv/tumult/load --policy /etc/tumult/tools.toon
chmod a-w /srv/tumult/load /srv/tumult/load/*.js
```

Tumult refuses to list these folders:

| Refused | Folders |
|---|---|
| The root and the system | `/`, `/etc`, `/usr`, `/bin`, `/sbin`, `/lib*`, `/var`, `/boot`, `/root`, and `/home` itself. On macOS also `/Users`, `/private`, `/System` and `/Library` |
| The kernel and devices | `/proc`, `/sys`, `/dev`, or a pseudo file system |

## When the load runs

```mermaid
flowchart TD
    accTitle: When the load runs
    accDescr: The load starts after the first hypothesis check, runs through the method and the recovery check, and stops before the second hypothesis check and the rollbacks.
    before[Hypothesis, before] --> start[Load starts]
    start --> method[Method: the fault, under load]
    method --> recovery[Recovery check, still under load]
    recovery --> stop[Load stops]
    stop --> after[Hypothesis, after, then rollbacks]
```

Make the method as long as `duration_s`. When the method ends first, the run
does not wait: k6 gets 10 seconds to end, and oha stops after the window it
is in. The windows that never ran make the run `deviated`. When the daemon
crashes during a run, its next start ends the load.

## Traffic profiles

| `type` | Fields | Shape |
|---|---|---|
| `ramp` | `start_vus`, `ramp_up_s` | From `start_vus` up to `vus` in `ramp_up_s`, then `vus` |
| `spike` | `peak_vus`, `after_s`, `hold_s`, `sample_interval_s` (optional) | `vus`, then `peak_vus` for `hold_s` after `after_s`, then `vus` again. With `sample_interval_s`, a window every `sample_interval_s` |
| `soak` | `sample_interval_s` | `vus` for the whole (long) run, with a sample every `sample_interval_s` |

![A ramp profile of checkout-ramp-k6.toon: virtual users rise from 5 to 50 over the first 60 seconds, then hold at 50 until 180 seconds](../images/3.0/charts/load-ramp.png)

![A spike profile of checkout-spike-oha.toon: virtual users stay at 10, jump to 200 at 20 seconds for 10 seconds, then fall back to 10 until 60 seconds](../images/3.0/charts/load-spike.png)

![A soak profile of checkout-soak-oha.toon: virtual users stay at 20 for two hours, and oha takes a sample every 30 seconds](../images/3.0/charts/load-soak.png)

`tumult validate` refuses a ramp longer than the run, a spike that does not
fit or does not rise above `vus`, and a sample interval under 1 second or
longer than the run. The three examples are in the `examples/` folder.

## k6 or oha

| | k6 | oha |
|---|---|---|
| Input | A script | One URL |
| Samples | One summary at the end | One per window (a soak, or a spike with `sample_interval_s`: one per interval) |
| Thresholds | In the script | The `thresholds` of the load section |
| Binary | `TUMULT_K6_BINARY`, default `k6` | `TUMULT_OHA_BINARY`, default `oha` (1.x) |

oha runs one process per window and waits for the requests still in flight,
so a slow answer is measured, not dropped. A request gives up after the length
of its window (at most 30 seconds); `TUMULT_OHA_REQUEST_TIMEOUT_S` sets
another limit. The error rate counts transport errors and answers outside
2xx and 3xx. oha follows no redirect, so the load stays on the host you
named.

Tumult looks for k6 and oha in the system folders only, or in the folders of
`step_path` in the tool policy, never on your own `PATH`. For an oha that
Cargo installed:

```bash
export TUMULT_OHA_BINARY="$HOME/.cargo/bin/oha"
```

## A k6 script with an extension

k6 can fetch another k6 binary when a script imports an extension, such as
`k6/x/sql`. Tumult turns that off: a script never brings a program of its
own. Build a k6 with the extension and name it in `TUMULT_K6_BINARY`.

`examples/k6/pg-load.js` needs the SQL extension. `examples/pg-load-chaos.toon`
and the PostgreSQL GameDay use that script. With Go 1.26 or newer:

```bash
sh examples/k6/build-k6.sh "$HOME/k6-sql"
export TUMULT_K6_BINARY="$HOME/k6-sql"
tumult run examples/pg-load-chaos.toon
```

## What the load does to the run

| The load | The run |
|---|---|
| Did not start, for example because the binary is missing | `failed` before the method, with no journal |
| Left no result, or sent no request | `failed` |
| Missed a threshold, or did not run its whole plan | `deviated` |
| Met its thresholds | Keeps its status |

A window in which nothing answered is recorded, but is no deviation by
itself. Declare `thresholds.error_rate` (oha) or a k6 threshold when it should
be. A guard halt or Ctrl-C stops the load before the rollbacks; the result is
marked `execution.aborted: true` and never meets its thresholds.

## Judge a soak or a spike

Three [objectives](objectives.md) read the windows of an oha load. k6 keeps
no windows, so with k6 their verdict is `inconclusive`.

| Metric | Load | What it is |
|---|---|---|
| `load.p95_drift_pct` | `soak` | How much the p95 grew, in percent. The median p95 of the last quarter of the windows against that of the first quarter |
| `load.error_rate_drift` | `soak` | How much the error rate rose. The median of the last quarter less that of the first quarter: `0.02` is 2 points |
| `load.spike_recovery_s` | `spike` with `sample_interval_s` | Seconds from the end of the spike to the first window whose p95 is back in the band. The band is up to 1.2 times the median p95 of the windows before the spike |

![A soak that drifts: the p95 of twelve soak windows grows from about 100 ms to about 155 ms. The median of the first quarter, windows 1 to 3, is 100 ms. The median of the last quarter, windows 10 to 12, is 150 ms. The drift is 50 percent](../images/3.0/charts/load-soak-drift.png)

For a soak:

```toon
nfr[1]:
  - id: p95-drift
    kind: latency
    metric: load.p95_drift_pct
    operator: lte
    threshold: 20
```

For a spike with `sample_interval_s`:

```toon
nfr[1]:
  - id: back-after-spike
    kind: recovery
    metric: load.spike_recovery_s
    operator: lte
    threshold: 10
```

| What the load kept | The verdict |
|---|---|
| Fewer than four windows for a drift, one in each quarter | `inconclusive`: `too few load windows to judge` |
| No window before the spike, or none after it | The same. A window that started during the spike is neither |
| No window after the spike back in the band | `breached`, with `recovered: false`. Its `observed` is the time from the end of the spike to the end of the load. The true time is longer |
| A window in which nothing was answered | Not kept, so a drift does not see it |

`tumult validate` refuses a drift on a load that is not a soak, and the
recovery on a load that is not a spike with `sample_interval_s`.

## Where the numbers go

| Where | What it holds |
|---|---|
| The journal | `load_result`, with planned and completed windows |
| `probe_samples` in the lake, phase `during` | Each oha window: `load.throughput_rps`, `load.latency_p50_ms`, `load.latency_p95_ms`, `load.latency_p99_ms`, `load.error_rate` and `load.window_s` |
| [Objectives](objectives.md) | A verdict on the `load.*` metrics |
| The [performance verdict](performance-regression.md) | The p95 of each window, build against build |
| The [DORA score](dora-rows.md#what-counts-as-a-capacity-test) | Art. 9 of RTS 2024/1774: a load that ran its whole plan, with an objective on latency, throughput or capacity judged |
| Your collector | The metrics of k6 itself, when `OTEL_EXPORTER_OTLP_ENDPOINT` is set |

### Metrics of k6 in your collector

k6 sends its metrics over OTLP gRPC, with its output `opentelemetry`, to the
collector Tumult sends its own to.

| Point | Detail |
|---|---|
| Address | The host and port of the URL, with no TLS for `http` |
| Token | k6 gets no header, so a collector that wants a token does not take its metrics |
| Nobody answers | k6 tries for 3 seconds at its end, then goes on. The test keeps its result |
| Version | k6 1.4.0 or newer. An older k6 refuses to start while the variable is set |

To start k6 as a step of the method instead, see the
[tumult-loadtest](../plugins/tumult-loadtest.md) plugin.

---
title: tumult-loadtest
parent: Plugins
nav_order: 11
---

# tumult-loadtest

Start and stop a k6 load test from steps of the method. You rarely need
this plugin: the `load:` section of an experiment, or `tumult run --load`,
starts k6 or oha before the method, stops it after the recovery samples
and records the result in the journal. See the
[load testing guide](../guides/load-testing-guide.md).

Use the plugin when the load must start or stop at one exact step.

```mermaid
flowchart LR
    accTitle: Load steps around a fault
    accDescr: The k6-start action starts k6 in the background. The fault runs while k6 sends traffic. The k6-stop action ends k6, and the k6-metrics probe reads its numbers.
    start[k6-start] --> fault[Your fault] --> stop[k6-stop] --> metrics[k6-metrics]
```

## Functions

| Function | Kind | What it does | Arguments |
|---|---|---|---|
| `k6-start` | action | Starts k6 in the background, in a session that ends with the run | `k6_script` (required), `k6_vus` (10), `k6_duration` (`30s`), `k6_out` (`json=` a file in the run folder), `otel_endpoint` |
| `k6-stop` | action | Stops the k6 that `k6-start` of the same run started | none |
| `k6-metrics` | probe | JSON with `avg`, `min`, `max` and `count` of each k6 metric | `k6_results` (the file `k6-start` wrote) |

With `otel_endpoint` set, k6 also sends its metrics over OTLP gRPC, so they
sit next to the traces of the run. Give the gRPC port of the collector, such
as `http://collector:4317`. k6 gets the host and the port, with no TLS for
`http`; a path is not used. The endpoint follows the host rules of an
HTTP step: on the daemon and MCP its host is in `http_hosts` (`tumult tools
allow-host`), and on the CLI it is no metadata or link-local address.
Install k6 first:
[k6 installation](https://grafana.com/docs/k6/latest/set-up/install-k6/).
The plugin runs the `k6` on the path of the steps: the `step_path` of the
tool policy, or else the system path. For a
[script with an extension](../guides/load-testing-guide.md#a-k6-script-with-an-extension),
install a k6 built with it there.

The files that you name stay in the
[folder for files](index.md#files-of-a-step). `k6_out` takes one of these:

| Output | What it may name |
|---|---|
| `json=` or `csv=` and a file name | A file in the folder for files |
| `influxdb` | Nothing: k6 sends to `http://localhost:8086` |
| `influxdb=` and an address | An `http` or `https` address |
| `cloud`, `json`, `opentelemetry`, `experimental-opentelemetry`, `experimental-prometheus-rw` | Nothing: the name alone |

An `influxdb` address follows the host rules of an HTTP step, as
`otel_endpoint` does. The operator can name any other output in
`TUMULT_K6_OUT`. `k6-start` keeps its PID file in the folder of the run, and
`k6-stop` of the same run reads it there.

The `k6-start` step watches k6 for 2 seconds and then ends, so the next step
runs under the load. A k6 that ends with an error in that time, such as for
an error in the script, fails the step with its last 10 lines. They name
files without their folders. After that time, check the numbers with
`k6-metrics`. What k6 prints goes to `k6.log` in the folder of the run, its
first 1 MiB. The folder goes with the run.

`k6-start` starts a small wrapper that leads a session of its own, and k6
runs in that session. The wrapper claims the session in the folder of the
run, with the time it started. When the run ends, Tumult ends every process
of the session, also when the wrapper was killed alone, and also for a
script from a load folder. `k6-stop` signals only that session. After a
crash of the daemon, its next start ends the session.

## Example

```toon
method[3]:
  - name: start-traffic
    activity_type: action
    provider:
      type: script
      plugin: tumult-loadtest
      function: k6-start
      arguments:
        k6_script: load/payment-api.js
        k6_vus: 50
        k6_duration: 5m
  - name: kill-db-connections
    activity_type: action
    provider:
      type: script
      plugin: tumult-db-postgres
      function: kill-connections
      arguments:
        pg_database: myapp
    pause_before_s: 30.0
  - name: stop-traffic
    activity_type: action
    provider:
      type: script
      plugin: tumult-loadtest
      function: k6-stop
```

`k6_script` follows the rule of the load section:
[where a k6 script may be](../guides/load-testing-guide.md#where-a-k6-script-may-be).
The two bundled scripts in `plugins/tumult-loadtest/examples/` are allowed
everywhere. A step names one from the folder of the plugin, such as
`k6_script: examples/http-api.js`. Copy one to start your own.

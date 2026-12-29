---
title: The forecast sidecar
parent: Read the evidence
grand_parent: Guides
nav_order: 4.1
summary: "Run a larger forecast model beside the daemon: start it, size it, and what happens when it is away"
---

# The forecast sidecar

The sidecar `tumult-forecastd` runs Mistral's Timestral model. It is optional: with
none, the daemon forecasts with its [built-in model](forecasting.md).

![How a forecast is made, with or without the sidecar](../images/3.0/diagrams/flow-forecast.svg)

## Start it

Point the daemon at it:

```sh
TUMULTD_FORECAST_URL=http://forecastd:8700 \
  docker compose -f docker/docker-compose.kronika.yml --profile forecast up
```

### In the demo

Write `TUMULTD_FORECAST_URL=http://forecastd:8700` into `.env` and
run `COMPOSE_PROFILES=forecast make demo`. `.env` keeps the profile too, so a
plain `make demo` starts the sidecar again. To switch it off, take the address
out of `.env` and run `COMPOSE_PROFILES= make demo`. The container goes, and the
weights stay in their volume.

### On Kubernetes

Apply `deploy/k8s/tumult-forecastd.yaml` and set
`TUMULTD_FORECAST_URL=http://tumult-forecastd:8700` on `tumultd`.

## When it does not answer

When the sidecar is unset, down or busy, the daemon answers with the
built-in Holt-Winters model and says why in
`provenance.fallback_reason` (`unreachable`, `timeout`, `bad_response`,
`rejected`, `busy` or `circuit_open`). After a failure the daemon skips
the sidecar for `TUMULTD_FORECAST_COOLDOWN_S` seconds (default `30`).

Start with the built-in model. Try the sidecar when your series have
patterns Holt-Winters cannot follow, and compare both on your own data:
the `provenance` of each answer makes that easy.

Install, weights, offline hosts and logs are in the
[sidecar README](https://github.com/mwigge/tumult/blob/main/forecastd/README.md).

## Size the sidecar

Measured with `Timestral-5M` on a CPU with four threads
(`FORECASTD_THREADS`), one forecast inside the sidecar:

| Context steps | Horizon | Median time |
|---|---|---|
| 512 | 24 | 25 ms |
| 4,096 | 96 | 105 ms |
| 32,768 | 24 | 508 ms |

The model loads in about two seconds and holds about 300 MB, so a 1 GB
memory limit is enough. At start the sidecar copies the weights to its
temporary directory to check them. Size the `emptyDir` of the Kubernetes
manifest to the model: 512Mi for `5M` and `28M`, 1Gi for `123M`, 2Gi for
`209M`. Only the 5M model was measured.

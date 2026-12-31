---
title: The forecast service, all settings
parent: Read the evidence
grand_parent: Guides
nav_order: 4.3
summary: "The parts of the forecast service, what goes over the network, every setting, the licence of the model, and a host without internet"
---

# The forecast service, all settings

The forecast service runs the model Timestral in a container of its own. The
program is called `tumult-forecastd`. It is optional: without it, Tumult uses its
[built-in model](forecasting.md#the-two-models). To start it, follow
[Turn on Timestral](turn-on-timestral.md). This page is for looking things up.

## The parts

```mermaid
flowchart LR
    accTitle: The parts of the forecast service, and what goes between them
    accDescr: Your browser talks to tumultd. tumultd keeps the readings in the lake and has the built-in model. It sends numbers alone to the forecast service on port 8700 and gets numbers back. The forecast service holds the model in memory. It loads the model at its start, from Hugging Face or from a folder of yours, and checks its fingerprint.
    browser[Your browser] --> daemon
    subgraph tumult[tumultd]
        daemon[API and web UI] --- lake[(The lake)]
        daemon --- built[Built-in model]
    end
    daemon -->|numbers| service[Forecast service<br/>port 8700]
    service -->|numbers, and the<br/>name of the model| daemon
    files[Hugging Face,<br/>or your folder] -->|two files, at the start| service
```

## What goes over the network

`tumultd` sends numbers and nothing else. No name of a service, a route, an
environment or a test goes out, and no time of day.

```json
{
  "context": [117.2, 109.8, null, 121.4],
  "horizon": 90,
  "quantile_levels": [0.1, 0.5, 0.9]
}
```

| Field | What it is |
|---|---|
| `context` | The readings, oldest first. `null` where there is none |
| `horizon` | How many steps ahead |
| `quantile_levels` | The lower edge, the expected value and the upper edge |
| `past_covariates`, `known_covariates` | Only for the band of a test. Rows of zeros, which say "no fault here" |

The answer holds the forecast, and the name, the revision and the fingerprint
of the model. `tumultd` follows no redirect and uses no proxy for this call.

## The licence of the model

The code of Timestral has the licence Apache-2.0. The model itself, that is
its two files, has another one: the **Modified MIT License** of Mistral AI. Read
[the text at the source](https://huggingface.co/mistralai/Timestral-5M/blob/main/LICENSE)
before you use it. In short, as read on 2026-12-31:

| It says | So |
|---|---|
| You may use, change and share the model | Fine for most users |
| You have no rights under it when the worldwide revenue of your company, or of your employer, was more than 20 million US dollars in the month before | Ask Mistral AI for a licence, or stay with the built-in model |
| Copies must carry the notice of the licence | Keep the file `LICENSE` with the model when you pass it on |

All four sizes have this licence. Tumult ships no copy of the model: the
service downloads it, or you bring it. This table is no legal advice.

## Settings of tumultd

| Setting | Default | What it does |
|---|---|---|
| `TUMULTD_FORECAST_URL` | unset | The address of the service, such as `http://forecastd:8700`. Unset means the built-in model. A value that is not an `http` or `https` URL stops the start |
| `TUMULTD_FORECAST_COOLDOWN_S` | `30` | For how many seconds `tumultd` leaves a service that failed alone. `0` means that it asks each time |

## Settings of the service

| Setting | Default | What it does |
|---|---|---|
| `FORECASTD_BIND` | `0.0.0.0:8700` | The address and the port it listens on |
| `FORECASTD_MODEL` | `timestral` | `stub` is a stand-in for tests: a straight line, with no model. It calls itself `stub` in each answer |
| `FORECASTD_MODEL_SIZE` | `5M` | `5M`, `28M`, `123M` or `209M`. See [Another size](#another-size) |
| `FORECASTD_MODEL_ID` | `mistralai/Timestral-<size>` | The repository on Hugging Face |
| `FORECASTD_MODEL_REVISION` | `bdd20cfc15a3fea0e4cb5ccef37f8d3ca7aa335f` | The exact version of the files in that repository |
| `FORECASTD_WEIGHTS_SHA256` | `577236a804ccb3c2b02638c94b6b433920acf8edd248c9f7a6a32eb50104d63e` | The fingerprint that the files must have |
| `FORECASTD_WEIGHTS_PATH` | unset | A folder with the two files. The service then downloads nothing |
| `FORECASTD_THREADS` | `4`, or fewer on a smaller machine | Threads of the processor. The size `5M` gains nothing from more than four. The Kubernetes file sets `2` |
| `FORECASTD_MAX_CONCURRENT` | `4` | Requests at the same time. One more is told to come back |
| `FORECASTD_LOG_FORMAT` | `json` | `json`, or `text` for reading in a terminal |
| `FORECASTD_LOG_LEVEL` | `INFO` | `DEBUG`, `INFO`, `WARNING`, `ERROR` or `CRITICAL` |
| `HF_HOME` | `/cache/hf` in the image | Where a downloaded model is kept |
| `TMPDIR` | `/tmp` | Where the files are copied for the check. It needs room for one copy |

In the demo, `.env` takes `FORECASTD_MODEL`, `FORECASTD_MODEL_SIZE`,
`FORECASTD_MODEL_REVISION`, `FORECASTD_WEIGHTS_SHA256`,
`FORECASTD_WEIGHTS_PATH` and `FORECASTD_THREADS`. For the others, and for the
folder of `FORECASTD_WEIGHTS_PATH`, edit the service `forecastd` in
`docker/docker-compose.kronika.yml`.

## Memory and speed

Tumult is tested with the size `5M`. It loads in about two seconds. It held
about 220 MB in the demo, and about 300 MB in an earlier test with long
histories. The time of one forecast, on a processor with four threads:

| Readings | Steps ahead | Middle time |
|---|---|---|
| 512 | 24 | 25 ms |
| 4,096 | 96 | 105 ms |
| 32,768 | 24 | 508 ms |

The page **Metrics** makes up to six forecasts: one for the line ahead and one
for each of five tests.

## Another size

| Size | Its file | Room in `/tmp` on Kubernetes | Tested with Tumult |
|---|---|---|---|
| `5M` | 21 MB | 512 Mi | Yes |
| `28M` | 111 MB | 512 Mi | No |
| `123M` | 490 MB | 1 Gi | No |
| `209M` | 837 MB | 2 Gi | No |

We did not measure the memory and the speed of the larger three. Mistral AI
reports slightly better results for them. To try one:

1. Open its page, such as
   [Timestral-28M](https://huggingface.co/mistralai/Timestral-28M/tree/main),
   and copy the full id of the newest commit. That is the revision.
2. Download its two files, as in [a host without
   internet](#a-host-without-internet), with that name and that revision.
3. [Compute the fingerprint](#compute-a-fingerprint).
4. Set `FORECASTD_MODEL_SIZE`, `FORECASTD_MODEL_REVISION` and
   `FORECASTD_WEIGHTS_SHA256` together. With one of them left out, the service
   does not start.
5. On Kubernetes, raise `sizeLimit` of the volume `tmp` to the room in the
   table.

## A host without internet

You need two things from a machine that has internet: the image and the
model.

1. On that machine, in the folder of the source, build the image and download
   the model:

   ```bash
   docker build -t tumult-forecastd:0.1.0 forecastd
   docker save tumult-forecastd:0.1.0 | gzip > tumult-forecastd.tar.gz
   REV=bdd20cfc15a3fea0e4cb5ccef37f8d3ca7aa335f
   mkdir -p timestral-5m
   for f in config.json model.safetensors LICENSE; do
     curl -fL -o "timestral-5m/$f" "https://huggingface.co/mistralai/Timestral-5M/resolve/$REV/$f"
   done
   ```

2. Copy `tumult-forecastd.tar.gz` and the folder `timestral-5m` to the host.

3. On the host, load the image:

   ```bash
   docker load < tumult-forecastd.tar.gz
   ```

4. In the `forecast.yml` of
   [Turn on Timestral](turn-on-timestral.md#on-your-own-server-with-docker-compose),
   take out the line `build:`, and let the service read the folder:

   ```yaml
       environment:
         FORECASTD_WEIGHTS_PATH: /weights
       volumes:
         - ./timestral-5m:/weights:ro
   ```

   Take out the last two lines too, `volumes:` and `model:`.

5. Start it with `docker compose -f forecast.yml up -d --wait`.

`/healthz` then shows `"revision": "local"`, as a folder has no revision. The
fingerprint is the same as that of a download. The Kubernetes file works
without internet as it is: see
[Turn on Timestral](turn-on-timestral.md#on-kubernetes).

## The fingerprint of the model files

A changed model could give wrong forecasts, and nobody would see it. So the
service takes a fingerprint (SHA-256) of the two files, `config.json` and
`model.safetensors`, at each start.

| The fingerprint | The service |
|---|---|
| Is the expected one | Loads the model from the copy that it checked. A later change of the files does nothing |
| Is another one | Does not start. The log says `startup.failed` and shows both |

Each forecast carries the fingerprint, as `provenance.weights_hash`. So you can
prove later which model made it.

### Compute a fingerprint

For a folder `timestral-5m` with the two files:

```bash
docker run --rm -v "$PWD/timestral-5m:/weights:ro" tumult-forecastd:0.1.0 python -c \
  'from forecastd.model import CHECKPOINT_FILES, hash_weights; print(hash_weights("/weights", CHECKPOINT_FILES))'
```

For the size `5M` it must print the value in the
[settings](#settings-of-the-service). It is not the sum that `sha256sum`
prints, since it covers both files with their names and lengths.

## Update the model

Nothing updates by itself. The revision is fixed until you change it.

| You want | Do this |
|---|---|
| The model that a new Tumult was tested with | Update the source of Tumult, and build the image and start the service again. Do you set the revision and the fingerprint yourself? Change both to the new defaults |
| Another revision of your choice | Read what changed at the source. Then do the steps of [Another size](#another-size), and compare it [on your own numbers](forecast-quality.md#do-it-yourself) first |

## When the service is away

There is always a forecast. When the service fails once, `tumultd` leaves it
alone for 30 seconds, so that your pages do not wait for it.

```mermaid
flowchart TD
    accTitle: What tumultd does when the forecast service is away
    accDescr: While the service works, tumultd asks it for each forecast. When it fails, the built-in model answers, and for 30 seconds tumultd does not ask the service. After that, one request tries it again. If the service answers, all requests go to it again. If not, tumultd waits for another 30 seconds.
    asks[tumultd asks<br/>the service] -->|it answers| asks
    asks -->|it fails| wait[30 seconds without it:<br/>the built-in model answers]
    wait --> try[One request<br/>tries again]
    try -->|it answers| asks
    try -->|it fails| wait
```

We tried it in the demo. With the service stopped, the first forecast said
`timeout` and the next ones `circuit_open`, all from the built-in model. About
30 seconds after the service was back, the forecasts came from Timestral again.

The page **Metrics** says only that the service did not answer. The page of a
run and the API give the reason:

| `fallback_reason` | What happened | Does `tumultd` wait 30 seconds? |
|---|---|---|
| `unreachable` | No connection | Yes |
| `timeout` | No connection in 3 seconds, or no answer in 15 | Yes |
| `bad_response` | An answer that is not a forecast, such as one of a wrong address | Yes |
| `circuit_open` | It failed a moment ago, and `tumultd` waits | It waits now |
| `busy` | Four requests are under way | Only after eight in a row, or when it lasts longer than 30 seconds |
| `rejected` | The service refused this one request | No |

## Stored answers

`tumultd` stores the line ahead of **Metrics**, so that a page that loads again
does not ask again. A stored answer names the model that made it. So the page
can still name Timestral shortly after the service stopped. It holds until the
next step begins:

| Range | At most |
|---|---|
| 1 hour, 6 hours | 1 minute |
| 24 hours | 5 minutes |
| 7 days | 30 minutes |
| 14 days | 1 hour |

To ask for a new one, choose another range. The bands of the tests are not
stored. When you take `TUMULTD_FORECAST_URL` away and start `tumultd` again, the
stored answers of Timestral are not used any more.

## Logs

The service writes one JSON object for each line, to the log of the container:

```json
{"timestamp": "2026-12-31T14:33:54.910Z", "level": "INFO", "logger": "forecastd", "event": "http.access", "message": "request served", "fields": {"client": "127.0.0.1", "method": "POST", "path": "/forecast", "status": 200}}
```

| `event` | It means |
|---|---|
| `model.loaded` | It is ready. `fields` has the size, the revision and the fingerprint |
| `startup.failed` | It did not start. `error.message` says why |
| `http.access` | It answered a request |
| `forecast.busy` | It sent a request away, as four were under way |
| `model.refused` | The model did not take a request |
| `forecast.failed` | An error while it made a forecast |

`tumultd` writes a warning, "forecast sidecar failed; using the built-in
provider", with the reason. It counts them in the metric
`tumult.forecast.fallbacks`.

## Security

| Fact | So |
|---|---|
| The service asks for no password and has no TLS | Never open port 8700 to a network. Keep it on `127.0.0.1`, in the network of Docker, or behind the network rule of the Kubernetes file |
| On Kubernetes the rule lets only the pod of `tumultd` in, and nothing out | It works only when the network of your cluster enforces such rules (`NetworkPolicy`) |
| It runs as the user 10002, not as root, and can write only to its cache and `/tmp` | The settings are in the Compose and Kubernetes files. Keep them |
| `tumultd` does not trust the answer | It takes at most 8 MiB, with exactly the steps it asked for and only real numbers. Else the built-in model answers |
| The service does not trust the request | It takes at most 8 MiB, 32,768 readings and 4,096 steps, and waits at most 30 seconds for the text to arrive |

## Next

- [Turn on Timestral](turn-on-timestral.md), with a table for when it does not work
- [How good are the forecasts?](forecast-quality.md)
- [The README of the service](https://github.com/mwigge/tumult/blob/main/forecastd/README.md):
  its API, and how to run it without Docker

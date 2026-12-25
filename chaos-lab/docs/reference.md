# Lab behavior and data

| Lesson            | Actual change in the teaching API                             | What to compare                                                |
| ----------------- | ------------------------------------------------------------- | -------------------------------------------------------------- |
| Slow responses    | Adds 400 ms before returning a response                       | A successful HTTP status can still violate a latency objective |
| HTTP failures     | Returns HTTP 503 during the fault window                      | Low latency does not imply availability                        |
| Unavailable cache | Simulates an unavailable cache dependency and returns failure | Dependency coupling and graceful degradation                   |
| Database timeout  | Waits 600 ms and returns HTTP 503                             | Timeout budgets and combined latency / availability impact     |

These are **application-level dependency simulations with real HTTP responses and timings**. There is no real Redis or PostgreSQL server to break. The lab does not inject kernel packet loss, stress the host, stop arbitrary containers, or contact a user-selected fault target. It uses a fixed catalogue executed by the real Tumult binary.

A result of **deviated** is an expected learning outcome: the objective failed during the injected fault and recovered afterward. **Inconclusive** means the evidence does not support the intended comparison, for example because baseline or recovery failed or the run was stopped. The Tumult journal of a fault run reads `deviated` too: Tumult judges the probe that runs during the fault. See [interpreting results](learning-guide.md#interpret-the-two-results).

## Data, privacy, and the local boundary

- The only published port is `127.0.0.1:8089` by default. The target has no published host port and runs on an internal Docker network.
- This is a **shared local workstation lab**, not a multiuser SaaS. There are no accounts, RBAC, or tenant boundaries. Anyone who can access this local lab can view its history and control the sandbox.
- AI credentials are scoped to a browser session and held in server memory. They are absent from browser local/session storage, evidence files, and exports. The browser session cookie expires up to one hour after creation. Server sessions also have a one-hour idle timeout and expired entries are removed during subsequent requests. Closing the browser alone does not promise immediate removal. **Disconnect** clears a connection, and restarting the lab clears all in-memory connections.
- Experiment records, measured samples, generated definitions, and native journals persist in the `evidence` Docker volume. The generated target-control secret persists in a separate `control` volume. It is not an AI-provider credential.
- History is limited to 200 saved runs. Export evidence before intentionally resetting storage when that limit is reached.
- Cloud tutors receive the question and run context when you press **Ask tutor**. Guided experiments need no model traffic. Live paid-provider inference has not been validated with customer credentials.

For each completed run, use **Export evidence** for JSON, **Experiment definition** for the generated `.toon` definition, and **Tumult journal** for native execution evidence when available. Download files before resetting storage. The native format is described in the [Tumult experiment-format guide](https://github.com/mwigge/tumult/blob/v3.0.10/docs/guides/experiment-format.md).

## Runtime configuration

The lab runs two services: `lab` serves the browser/API and executes Tumult; `target` is the teaching API. A one-shot `setup` service generates their private control secret.

| Setting           | Default                             | Purpose                           |
| ----------------- | ----------------------------------- | --------------------------------- |
| `LAB_PORT`        | `8089`                              | Browser port on localhost         |
| `OLLAMA_BASE_URL` | `http://host.docker.internal:11434` | Operator-selected Ollama endpoint |

Set optional overrides in `chaos-lab/.env`, then run `docker compose up -d --wait` from `chaos-lab/`. Enter AI keys in the browser, not in `.env`.

The lab downloads a Tumult release with a pinned checksum; it does not compile the Rust source of the repository. The bundle of a release runs the Tumult of that release. In a checkout of the repository, the pin is the newest release, and a lesson that needs a newer tool fails until the next one: CI builds the Tumult of the tree for its tests. The labs shell of `make demo` runs the same lessons with the Tumult it builds from the source. To move the pin, set the version and the two `unknown-linux-musl` checksums of the `SHA256SUMS.txt` of the release in `scripts/install_tumult.py`.

The pin follows the newest release. After each release, move it once the release is published. CI runs `scripts/check-lab-pin.py` at the root of the repository, which fails when the pin is behind the newest release in the changelog of Tumult (the root `CHANGELOG.md`). While the version of the tree is still that newest release, the release before it passes too: the new release has no checksums until its tag is built.

The `lab` image also takes the shared lab kit from `labs/kit`, next to `chaos-lab/`. The kit holds the parts every lab shares: the local access guard, sessions, the run lifecycle, the tutor and the page shell. Keep both folders together when you copy the lab.

The four lessons are data in `agent/lessons.json`, in the [lesson manifest](../../labs/kit/README.md#lesson-manifest) format of the kit. The lab reads the file at start. A broken file stops the lab, and the message names each broken field.

After a run, the lab reads the native Tumult journal of the run and judges the [journal checks](../../labs/kit/README.md#journal-checks) of the lesson on it. Each lesson checks the status, that the baseline held before the fault, and that both rollback steps ran without a failure. The run panel lists each check with pass or fail and the value of the journal. A failed check, or a journal the lab cannot read, fails the run.

Before a run the page asks for your prediction. The lab writes it into the experiment of the run as its `estimate` block, and the run record keeps it in `estimate`: `{"expected_outcome": "deviated", "accuracy": 1.0}` once Tumult judged it, from `analysis.estimate_accuracy` of the journal. `accuracy` is `null` while the run goes on and for a run Tumult did not judge, such as a stopped one. See [Predictions](../../labs/kit/README.md#predictions).

The progress of each lesson comes from the saved runs: **Done** once a run passed the checks of the lesson, **Tried** while it has runs and none passed, **Not started** with no run. It lives in the `evidence` volume with the runs, so it outlasts a reload and a restart; `docker compose down -v` erases it.

All checkouts use the Compose project name `tumult-chaos-lab`. Starting the repo copy reuses an existing lab’s evidence volumes on the same Docker host. Run one copy at a time; use the repo copy for subsequent start/stop commands.

## Erase lab data

Export anything you want to keep first. From `chaos-lab/`, the following command removes **all saved runs and the generated control secret**:

```sh
docker compose down -v
```

Normal `docker compose down` keeps your saved runs.

[Back to the lab setup](../README.md).

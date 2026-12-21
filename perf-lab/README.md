# Performance and load lab

The performance lab puts a small shop under load with oha, and Tumult judges
each run on its journal. It runs in the labs shell of the demo stack:
`make demo`, then open <http://localhost:8088/perf/>. Each run is saved in
Krönika, in the environment `lab`, under Tumult Learning Lab.

## The lessons

Each lesson opens once the one before it is done. The learner predicts the
result, and one call starts the run with the prediction
(`POST api/lessons/<id>/runs` with `{"choice": 1}`). Once the run has its
numbers, the run panel shows the answer and why; a run that ended with no
numbers keeps the answer for the next run.

| Lesson | Build, users, seconds | What the run shows |
|---|---|---|
| Measure a baseline | 1.0.0, 4, 30 | About 200 checkouts a second, p95 near 20 ms, no error |
| Find the slow tail with p99 | 1.1.1, 4, 30 | p50 and p95 as before, p99 near 400 ms |
| Find a leak with a soak | 1.3.0, 4, 60 | p95 of the run near 23 ms, and a drift near 20 % |
| Find the capacity of the shop | 1.0.0, 32, 30 | About 390 checkouts a second, p95 near 80 ms, no error |
| Load the shop during a fault | 1.0.0, 4, 30 | 6 of 8 workers lost for 20 s: p95 near 40 ms in those windows, no checkout fails |
| Catch a regression between builds | 1.1.0, 4, 30 | Every promise met, p95 near 26 ms; `tumult perf` says regressed against 1.0.0 |
| Set an SLO and spend its budget | 1.0.0, 48, 30 | 8 users past the queue get 503 at once: most checkouts of the probe fail, and `tumult slo check` says the run missed the SLO of the shop |
| Read your runs as DORA evidence | Nothing runs | The row of RTS 2024/1774 Art. 9 of Tumult Learning Lab lists each run of the shop: 2 passed, 5 failed at half |

These are the numbers of runs on a laptop with Tumult and oha of this tree.
The checks of a lesson use bands and the states of objectives, so the
numbers may move some.

The last lesson is a read lesson of the kit (`kind: read`): it links to the
DORA view of Tumult Learning Lab in Krönika, and asks five questions whose
answers that view shows. It has no `predict`, `compare` or experiment, and
`POST api/lessons/art9/runs` answers 400. The tests of tumult-api
(`lab_evidence.rs`) score the recorded runs of the first six lessons on a
real lake, and check the answers against the row.

## The SLO of the shop

The shop has one SLO file, [perflab/slos/checkout.slo.yaml](perflab/slos/checkout.slo.yaml):
99.5 % of the checkouts work over 30 days. The resilience lab uses the same
file. Once a run ended, the lab checks it against the SLO with
`tumult slo check` (`labkit.slo`), and the run panel says the result in
words. Each sample of the probe `checkout` is one event. Only the SLO lesson
has that probe: a probe that buys each second spends a little of the time
the load measures, and the other lessons teach those numbers, so their
line says the SLO has nothing to judge.

The SLO lesson (`slo`) names the SLO in an objective, so the run gets the
file (`tumult run --slo`) and its journal says what the run cost the
budget. Before the prediction it asks which journey the SLO is for
(`journey`): the page posts the choice to `api/lessons/slo/journey`, and the
lab says whether it is right and why, and keeps the answer of a wrong pick.
The page shows the candidate SLIs of the newest baseline run of the
learner with RED, and the SLO file.

The lessons are data in [perflab/lessons.json](perflab/lessons.json), in
the lesson manifest of the lab kit (`tumult-lab-lessons/v2`, see
[labs/kit/README.md](../labs/kit/README.md)). Each lesson that runs has:

- a `before` hook that switches the build of the shop, and for some an
  `after` hook that puts the shop back (build 1.0.0, no fault);
- an experiment in [perflab/experiments](perflab/experiments): oha against
  `${shop}/checkout` with a soak profile of 2 second windows, a hypothesis
  that waits until the shop runs the build of the lesson, and the
  objectives the run is judged on;
- checks on facts of the journal: the status, the numbers of the load
  (`load.latency_p95_ms` and the others) and the state of each objective;
- `predict`: a question with the right choice and why.

The regression lesson also has `compare`: the build to compare with (`baseline`),
the earlier `lesson` that ran it under the same load, and the `verdict` a
good run gets. Once the journal passes the checks, the lab runs this with
the Krönika settings of the run:

```bash
tumult perf shop --env lab --baseline 1.0.0 --candidate 1.1.0 --min-runs 1 --min-samples 10 --json
```

The run panel shows the two builds side by side and the verdict in words,
and the lesson is done when the verdict is `regressed`. `tumult perf` wants 3 runs and 20
windows of each build by default; the times of the shop are fixed waits,
so the lab asks for one run of 15 windows. A lab with no Krönika cannot
compare, and says so. The lab refuses a manifest whose `compare` names a
lesson that ran another build, names no version, or put another load on
the shop.

A new build is a restart of the shop: it answers the build call, then
answers the next request of each open connection and closes it, and
starts the new build on the same listening socket. A client that connects
meanwhile waits in the queue of the kernel for a moment (about 70 ms on a
laptop, longer in a container with one CPU) and is not refused, so a
build call under load loses no request: the GameDay of the resilience lab
switches the shop between its runs this way. The lab still waits until
the shop runs the build it asked for, up to 30 seconds, before a run
starts, and a run ends only once the shop is back.

The experiments run only the tools Tumult provides: `tumult-http` waits
until the shop runs a build, sets a fault and ends the faults, and
`tumult-hold` holds while the load runs. A fault or a reset sends the
control token as `${secrets.lab.control_token}`, which Tumult reads from
`LAB_CONTROL_TOKEN` of the run, and only to the shop: the lab lists the
shop in the tool policy of the run (see the lab kit). Only the baseline, the tail, the
soak and the regression name a version (`target.version`), so the
Performance page of Krönika does not take a run under 32 users or a fault
as a baseline of build 1.0.0.

### Tests

The tests use a stub shop and a fake Tumult, and judge the lessons on
journals of real runs of the seven experiments (`tests/journals`). The fake
`tumult perf` prints answers that a real `tumult perf` got from a real
daemon on those runs (`tests/journals/*.perf.json`), and the fake
`tumult slo check` prints what the real one printed on them
(`tests/journals/*.slo-check.txt`). From `perf-lab`, with
the Python of the lab checks:

```bash
python -m pytest
```

### Live proof

[scripts/proof/perf-lab/proof.sh](../scripts/proof/perf-lab/proof.sh)
starts the demo stack from a clean copy of the tree, runs the seven lessons
through the labs shell, checks each verdict, its SLO check and that each
run is in Krönika under Tumult Learning Lab, checks the three SLOs of the
labs in Krönika, runs the SLO lesson in the browser, checks the regression verdict against
Krönika itself, checks that the row of RTS 2024/1774 Art. 9 of Tumult
Learning Lab counts each run, then answers the last lesson in the browser
and removes the stack. It needs Docker.

```bash
bash scripts/proof/perf-lab/proof.sh 1
```

`make lab-check`, the check of all the learn labs, runs the seven lessons
that run too, in order, each with the right prediction. It fails when a
run fails, when the lab refuses a lesson, or when Krönika does not hold
the run. The last lesson runs nothing, so lab-check has no run of it to
find, and the table does not list it. See
[the lab table](../labs/kit/README.md#the-lab-table-and-the-reset-of-a-lab).

## The shop

The shop ([targets/shop](targets/shop)) is a small HTTP service that behaves
like a real one under load. It is a teaching target, not a real shop. It has 8
workers and a queue of 32. When the queue is full it answers 503 at once.

| Build | What it does |
|---|---|
| 1.0.0 | 20 ms a request |
| 1.1.0 | 26 ms a request: 30 % slower |
| 1.1.1 | 20 ms, and every 50th request takes 400 ms |
| 1.2.0 | 15 ms a request |
| 1.3.0 | Starts at 20 ms and slows 1 ms for every 2,000 requests |
| 1.4.0 | 20 ms, with a timeout and a fallback for its downstream |
| 1.5.0 | 1.4.0 with a breaker: after 3 failed calls in a row it stops calling for 5 seconds |

`POST /admin/build` with the control token starts the shop again with another
build. Faults are leases that end on their own after at most 30 seconds.

## Downstream mode

In downstream mode each checkout also calls one other service, the downstream,
once with GET. The resilience lab uses it to teach dependency failure: a slow
payment provider, or a database that is lost.

| Setting | What it is | Default |
|---|---|---|
| `SHOP_DOWNSTREAM_URL` | `http://host[:port][/path]` to call | None: the mode is off |
| `SHOP_DOWNSTREAM_TIMEOUT_MS` | The timeout of builds 1.4.0 and 1.5.0, 1 to 10000 | 300 |
| `SHOP_DOWNSTREAM_MODE` | `on` or `off`: whether the shop calls its downstream from the start | `on` |
| `SHOP_PAYMENT_URL` | `http://host[:port][/path]` of a payment provider, which a build call may pick instead of the downstream | None |

A build call can turn the mode on or off for the new build:
`{"build": "1.0.0", "downstream": true}`. With `"downstream": "payment"`
the new build calls the payment provider instead, in the same way. A build
call that does not say goes back to the mode of the start. The shop of the
demo stack starts with the orders app of the DR lab as its downstream, the
teaching API of the chaos lab as its payment provider, and the mode off, so
the performance lab sees the shop alone. The resilience lab turns the mode
on for its run and off again after it. A checkout and `/health` name the
service the shop calls: `downstream` or `payment`.

The call comes after the service time, while the request holds its worker. So
a slow downstream keeps workers busy, and the queue fills.

| Build | Downstream fine | Downstream fails | Downstream slow |
|---|---|---|---|
| 1.0.0 to 1.3.0 | 200 `ok` | 503 `downstream_failed` | Waits up to 10 s, then 503 |
| 1.4.0 | 200 `ok` | 200 `fallback` | 200 `fallback` after the timeout |
| 1.5.0 | 200 `ok` | 200 `fallback` | 200 `fallback` after the timeout; after 3 in a row, at once for 5 s |

A failure is an answer outside 200 to 299, or no answer at all. The answer of
`/checkout` has a `downstream` block: the `outcome` (`ok`, `failed`,
`timeout`, or `skipped` when the breaker answered without a call), the HTTP
`status` of the downstream, and the time of the call in `ms`. `/health` shows
the downstream, the timeout of the running build, and how many calls failed,
timed out or got the fallback. For build 1.5.0 it also shows the breaker,
`closed` or `open`, and how many checkouts it answered without a call.

A timeout bounds the damage but does not remove it. While the downstream is
slow, a checkout of build 1.4.0 takes the service time plus the timeout: about
320 ms with the defaults. The breaker of build 1.5.0 removes most of it: after
3 slow calls in a row it answers the fallback at once for 5 seconds, then
tries one call again. Only those few calls wait the timeout.

With the mode off every build answers as before, and 1.4.0 and 1.5.0 are the
same as 1.0.0.

## Live proof of downstream mode

[scripts/proof/shop-downstream/proof.sh](../scripts/proof/shop-downstream/proof.sh)
starts the shop with a stub downstream as the compose project `r311-shop`, on
two free loopback ports from 8095 up. It checks build 1.0.0 and then build
1.4.0 with a fine, a failing and a slow downstream, 16 checkouts at once on
the slow one, and a fault lease that ends on its own. It needs Docker and
python3.

```bash
bash scripts/proof/shop-downstream/proof.sh 1
```

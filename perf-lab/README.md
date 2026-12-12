# Performance and load lab

The performance and load lab is being built in round 3.1.1. This page covers
its target, the shop. The lessons, the lab page and the quick start come in
later units.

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

`POST /admin/build` with the control token starts the shop again with another
build. Faults are leases that end on their own after at most 30 seconds.

## Downstream mode

In downstream mode each checkout also calls one other service, the downstream,
once with GET. The resilience lab uses it to teach dependency failure: a slow
payment provider, or a database that is lost.

| Setting | What it is | Default |
|---|---|---|
| `SHOP_DOWNSTREAM_URL` | `http://host[:port][/path]` to call | None: the mode is off |
| `SHOP_DOWNSTREAM_TIMEOUT_MS` | The timeout of build 1.4.0, 1 to 10000 | 300 |

The call comes after the service time, while the request holds its worker. So
a slow downstream keeps workers busy, and the queue fills.

| Build | Downstream fine | Downstream fails | Downstream slow |
|---|---|---|---|
| 1.0.0 to 1.3.0 | 200 `ok` | 503 `downstream_failed` | Waits up to 10 s, then 503 |
| 1.4.0 | 200 `ok` | 200 `fallback` | 200 `fallback` after the timeout |

A failure is an answer outside 200 to 299, or no answer at all. The answer of
`/checkout` has a `downstream` block: the `outcome` (`ok`, `failed` or
`timeout`), the HTTP `status` of the downstream, and the time of the call in
`ms`. `/health` shows the downstream, the timeout of the running build, and
how many calls failed, timed out or got the fallback.

A timeout bounds the damage but does not remove it. While the downstream is
slow, a checkout of build 1.4.0 takes the service time plus the timeout: about
320 ms with the defaults.

With the mode off every build answers as before, and 1.4.0 is the same as
1.0.0.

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

---
title: A slow third party
parent: The resilience lab
grand_parent: Get started
nav_order: 2
summary: "Load the checkout while the payment provider of the shop gets slow, once on a build that waits for each payment and once on a build with a timeout, a fallback and a breaker"
---

# A slow third party

The second and the third lesson of [the resilience lab](resilience-lab.md).
The shop pays at a payment provider for each checkout. The provider is the
teaching API of the
[chaos lab](open-the-learn-labs.md#3-open-the-chaos-lab). 4 users buy in the shop for
30 seconds. After 4 seconds the provider gets slow: each payment takes
400 ms more. You run the same load twice:

- **A slow third party**: build 1.0.0 waits for each payment as long as it
  takes.
- **A timeout and a fallback**: build 1.5.0 waits at most 300 ms for a
  payment, then takes the order with its fallback. After 3 slow payments
  in a row its breaker stops asking the provider for 5 seconds.

You read the p95 of each window of the load, the failed checkouts, and how
the shop paid.

```mermaid
flowchart LR
  accTitle: The slow third party lessons
  accDescr: The lab ends any fault of the payment provider and has the shop pay there. oha loads the checkout for 30 seconds. After 4 seconds the payment provider gets slow. Build 1.0.0 waits for each payment, so each checkout takes about 420 ms. Build 1.5.0 times out after 300 ms, takes the order with its fallback, and its breaker stops asking, so each checkout takes about 20 ms. After the run the lab puts the shop and the provider back.
  load["oha loads<br/>the checkout"] --> slow["The provider<br/>gets slow"]
  slow --> waits["Build 1.0.0<br/>waits: about 420 ms"]
  slow --> fallback["Build 1.5.0<br/>falls back: about 20 ms"]
  waits --> read["p95 of each<br/>window"]
  fallback --> read
```

You need the demo stack: run `make demo`, then open
<http://localhost:8088/resilience/>. Finish
[Payday failover](resilience-lesson-payday-failover.md) first: it opens
these lessons.

## 1. Open the lesson

Select **A slow third party**. Under the title the page shows
**4 users for 30 s** and **Shop build 1.0.0**. **What the run promises**
lists **p95 at most 50 ms** and **Failed checkouts at most 1 %**.
**Your lab** says the payment provider answers, with no fault.

<!-- Screenshot to come: docs/images/3.0/screenshots/resilience-slow.png,
the lesson with its steps and its promises. -->

## 2. Predict

Under **Predict first**, answer the question: each checkout of build 1.0.0
takes 20 ms, then waits for the payment provider as long as it takes. The
provider gets 400 ms slower. What p95 do the 4 users see? Choose one
answer.

<!-- Screenshot to come: docs/images/3.0/screenshots/resilience-slow-predict.png,
the question of the lesson. -->

## 3. Run the lesson

Select **Run the lesson**. The lab ends any fault of the payment provider
and has the shop pay there. Then Tumult runs the load and the six steps.
**Your lab** says the shop pays at the payment provider, and after 4
seconds that the provider runs the fault latency. The run takes about a
minute.

<!-- Screenshot to come: docs/images/3.0/screenshots/resilience-slow-run.png,
Your lab during the run. -->

## 4. Read the p95 of each window

When the run ends, **The p95 of each window** shows one bar for each 2
second window of the load. The first two bars are low: a checkout takes
about 21 ms. From the third window on each bar is about 420 ms, marked
over the promise of 50 ms. The numbers at the top of the run say the same:

| Number | About |
|---|---|
| p95 | 120 to 150 ms, promise 50 ms: breached |
| Before the fault | About 21 ms |
| Failed checkouts | 0 % |
| Checkouts a second | About 34, where the baseline has about 190 |

No checkout fails, so the error rate looks fine. The shop is as slow as
the slowest service it waits for.

<!-- Screenshot to come: docs/images/3.0/screenshots/resilience-slow-windows.png,
the p95 of each window, most of them over the promise. -->

## 5. Read the checks

**Journal checks** says Tumult marked the run deviated, the promise of the
p95 is breached, the promise of the failed checkouts is met, and the step
**How the shop paid** says `waited`. **The target the run missed** says
the p95 in plain words. Select **Next lesson: A timeout and a fallback**.

<!-- Screenshot to come: docs/images/3.0/screenshots/resilience-slow-checks.png,
the journal checks of the run. -->

## 6. Run A timeout and a fallback

The page shows **Shop build 1.5.0**: the same load and the same slow
provider. Predict what p95 the users see, then select **Run the lesson**.

<!-- Screenshot to come: docs/images/3.0/screenshots/resilience-fallback.png,
the lesson on build 1.5.0 with its question. -->

## 7. Compare the two runs

The bars stay low in every window, also while the provider is slow. The
p95 is about 21 ms: at most 1.5 times the baseline of about 22 ms, and no
checkout fails. **How the shop paid** says `fallback`. Only the 3 payments
that open the breaker, and one try every 5 seconds, wait 300 ms: far fewer
than 5 % of the checkouts, so the p95 does not see them. A timeout alone
would make every checkout wait 300 ms.

<!-- Screenshot to come: docs/images/3.0/screenshots/resilience-fallback-windows.png,
the p95 of each window on build 1.5.0. -->

## 8. See the targets put back

After each run the lab has the shop work alone again on build 1.0.0 and
ends the fault of the payment provider, as **Reset the lab** does. **Your
lab** says the shop works alone and the payment provider answers, with no
fault. **Open the run in Krönika** under **Saved in Krönika** shows each
run in the environment `lab`.

<!-- Screenshot to come: docs/images/3.0/screenshots/resilience-fallback-after.png,
the run on build 1.5.0 and the targets put back. -->

## Next

Select **Next lesson: The GameDay**, and follow
[The GameDay](resilience-lesson-gameday.md). To start the targets of the lab again from
nothing, see [Reset a lab](reset-a-lab.md).

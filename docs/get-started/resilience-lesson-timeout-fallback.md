---
title: A timeout and a fallback
parent: The resilience lab
grand_parent: Learn labs
nav_order: 2.5
summary: "Load the checkout while the payment provider gets slow, on a build with a timeout, a fallback and a breaker, and compare with the build that waits"
---

# A timeout and a fallback

The third lesson of [the resilience lab](resilience-lab.md). It runs the
same load and the same slow payment provider as
[A slow third party](resilience-lesson-slow-third-party.md), on build
1.5.0 of the shop:

- It waits at most 300 ms for a payment.
- Then it takes the order with its fallback.
- After 3 slow payments in a row, its breaker stops asking the provider
  for 5 seconds.

## What you get

A second run to compare with the first: the p95 of each window, the
failed checkouts, and how the shop paid.

## Before you start

- You did [A slow third party](resilience-lesson-slow-third-party.md): it
  opens this lesson.
- The demo stack is up, and <http://localhost:8088/resilience/> is open.

## The steps

1. Select **A timeout and a fallback**. The page shows **Shop build
   1.5.0**: the same load and the same slow provider.
2. Under **Predict first**, predict what p95 the users see.
3. Select **Run the lesson**. The run takes about a minute.

![The lesson on build 1.5.0 with its question](../images/3.0/screenshots/resilience-fallback.png)

## What you see

The bars of **The p95 of each window** stay low in every window, also
while the provider is slow.

- The p95 is about 21 ms: at most 1.5 times the baseline of about 22 ms.
- No checkout fails.
- **How the shop paid** says `fallback`.

![The p95 of each window on build 1.5.0](../images/3.0/screenshots/resilience-fallback-windows.png)

Only the 3 payments that open the breaker, and one try every 5 seconds,
wait 300 ms. That is far fewer than 5 % of the checkouts, so the p95 does
not see them. A timeout alone would make every checkout wait 300 ms.

After the run the lab has the shop work alone again on build 1.0.0 and
ends the fault of the payment provider, as **Reset the lab** does. **Your
lab** says the shop works alone and the payment provider answers, with no
fault. **Open the run in Krönika** under **Saved in Krönika** shows the
run in the environment `lab`.

![Your lab after the run: the shop works alone on build 1.0.0 and the payment provider has no fault](../images/3.0/screenshots/resilience-fallback-after.png)

## What to learn from it

A timeout bounds each wait. A fallback keeps the checkout working. A
breaker stops the waiting. Together they keep the p95 near the baseline
while a third party is slow.

## What next

Select **Next lesson: The GameDay**, and follow
[The GameDay](resilience-lesson-gameday.md). To start the targets of the
lab again from nothing, see [Reset a lab](reset-a-lab.md).

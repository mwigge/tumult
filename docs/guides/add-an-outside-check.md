---
title: "How-to: add an outside check"
parent: Run experiments
grand_parent: Guides
nav_order: 1.5
summary: "In the demo: a test passes while the shop sells nothing. Add one check, and the test sees it"
---

# Add an outside check

A test can pass while your users get nothing, because it asks only `/health`.
Here you see that happen in the demo, and add the check that was missing. It
takes about ten minutes. Why it matters:
[Where did the test look from?](../concepts/where-the-test-looked-from.md)

```mermaid
flowchart TD
    accTitle: From a gap to an outside check
    accDescr: Run a test that asks only for the health page. It passes, and Resilience shows a gap. Add a check of the orders and run again. The test now fails, as the orders were away, and the gap is gone.
    one["Run a test that<br/>asks /health only"] --> pass["It passes"]
    pass --> gap["Resilience:<br/>× gap, Outside"]
    gap --> add["Add a check<br/>of /orders"]
    add --> fail["It fails: nobody<br/>got the orders"]
    fail --> gone["Resilience:<br/>✓ checked, Outside"]
```

## 1. Start the demo

You need [what the install needs](../get-started/index.md). In the `tumult`
folder:

```bash
make demo
```

Open <http://localhost:14318/> and sign in as `admin` with the password `admin`.

## 2. Bring a test that asks only for the health

Open **Author**, then **Open or paste your experiment file**. Paste this and
select **Validate & register**:

```toon
title: My shop, asked for its health
description: Lock the orders for 3 seconds, and ask the shop if it is healthy

target:
  system: my-shop
  environment: demo
blast_radius: "The orders of demo-app, for 3 seconds"

steady_state_hypothesis:
  title: The shop says it is healthy
  probes[1]:
    - name: shop-is-healthy
      activity_type: probe
      provider:
        type: native
        plugin: tumult-http
        function: check
        arguments:
          url: "http://demo-app:8080/health"
          timeout_s: 5

method[2]:
  - name: lock-the-orders
    activity_type: action
    background: true
    provider:
      type: script
      plugin: tumult-db-postgres
      function: lock-table
      arguments:
        pg_host: demo-postgres
        pg_user: demo
        pg_password: demo
        pg_database: orders
        pg_table: orders
        duration: 3
      timeout_s: 20.0
  - name: healthy-while-locked
    activity_type: probe
    pause_before_s: 1.0
    provider:
      type: native
      plugin: tumult-http
      function: check
      arguments:
        url: "http://demo-app:8080/health"
        timeout_s: 1
```

It locks the orders of the shop for 3 seconds. Meanwhile it asks the shop if it
is healthy. The target has a name of its own, `my-shop`, so that the other tests
of the demo do not count for it.

**You should see:** the file is valid. Nothing has started.

## 3. Run it

1. Select **Dry run it now**. Under **Environment**, write `demo`.
2. Select **Dry run**, then **Start run**.
3. Go down to **Approval chain**, and select **Approve**.

**You should see:** **passed**. But for 3 seconds nobody could read an order.

## 4. See the gap

Open **Resilience**. In the panel **Coverage gaps**, select **By layer**.

| Target | Outside | Told | Inside |
|---|---|---|---|
| my-shop | × gap | ✓ checked | none |

Below the table it says what to do: "Add a check of a page or a request."

<!-- Screenshot to come: docs/images/3.2.0/screenshots/outside-check-gap.png, the table By layer after the first test: my-shop has a gap at Outside, and below the table stands what to add. -->

Some other services of the demo have a gap too. They are small stand-ins that
have no page to ask.

## 5. Add the check

Paste the test again in **Author**, with three changes:

1. Give it a new `title`, such as `My shop, asked for its orders`.
2. Write `method[3]:` in place of `method[2]:`, as it has three steps now.
3. Add this step at the end:

```toon
  - name: orders-while-locked
    activity_type: probe
    provider:
      type: native
      plugin: tumult-http
      function: check
      arguments:
        url: "http://demo-app:8080/orders"
        timeout_s: 1
```

Select **Validate & register**, and run it as in step 3.

**You should see:** **deviated**. The step `orders-while-locked` failed. The fault
is the same as before. Only now the test sees what a user sees.

<!-- Screenshot to come: docs/images/3.2.0/screenshots/run-looked-at.png, the panel What this test looked at on the page of a run: Outside and Told are checked, and what the test acted on. -->

## 6. See that the gap is gone

Open **Resilience**, **By layer** again.

| Target | Outside | Told | Inside |
|---|---|---|---|
| my-shop | ✓ checked | ✓ checked | none |

The gap is gone although the test failed. It asks if somebody *looked* from
outside, not if all was well.

## In your own test

Ask for what a user asks for: a page, or a request of your API. Not `/health`.

| Where you put it | It sees |
|---|---|
| In `method`, while the fault is on | What users get during the fault |
| In `steady_state_hypothesis` | That it works before, and again after |

`tumult validate` says it before you run:

```text
Looks from: Outside (1 check), Told (2 checks)
```

Two things to know:

- The check counts for the `target` of the test. So name the service you ask.
- A [load test](load-testing-guide.md) is an outside check too.

### Your own script

Tumult cannot know what your own script looks at, and says "Not said". Say it
with one line, `layer:`

```toon
  - name: checkout-works
    activity_type: probe
    layer: black
    provider:
      type: process
      path: /usr/local/bin/checkout-works
```

| Your script | Write |
|---|---|
| Uses the service as a user does | `layer: black` |
| Reads a status, a metric or a log | `layer: grey` |
| Reads the traces of its code | `layer: white` |
| Looks at no service, such as a wait | `layer: none` |

Only a probe can have it. An admin allows the script once, with
[`tumult tools allow-step`](cli-reference.md#tumult-tools).

**A Tumult older than 3.2.0 refuses a file with `layer:`.** Take the line out for
such a version. Files without it work in both.

## It looks different

| You see | Do this |
|---|---|
| The first test failed too | The shop was busy, and its health page was slow. Run it again |
| No row `my-shop` | The run is not over, or the page shows another environment. Choose `demo` at the top |
| Outside is checked after the first test | Somebody did these steps in the last 30 days. Take another name than `my-shop` |
| Nothing at port 14318 | Use the address that `make demo` prints |

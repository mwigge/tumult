---
title: Re-test after a change
parent: Read the evidence
grand_parent: Guides
nav_order: 2.7
summary: "Record a deploy, see the test it asks for, and hold the release until it runs"
---

# Re-test after a change

DORA Art. 11(6)(a) asks you to test the continuity and recovery plans of a
critical or important function after a substantive change to its systems.
This page walks a team through it, from the org file to the CI job that
holds a release. The rules that decide what is substantive are in the
[DORA score guide](dora-retest-rows.md#re-test-after-a-change).

```mermaid
flowchart LR
  accTitle: From a deploy to a release after a re-test
  accDescr: The deploy job records the new version. The change asks for a re-test of the function, which the DR page, the risk list and the gate show. A dr or chaos run after the change answers it, and then the gate lets the next release through.
  deploy["Deploy job:<br/>tumult change record"] --> asked["Re-test asked<br/>for the function"]
  asked --> shown["DR page, finding<br/>and gate"]
  shown --> test["A dr or chaos run<br/>after the change"]
  test --> release["The gate lets<br/>the release through"]
```

## 1. Name the function and its services

In the org file, give the function its tier and the services behind it.
Only a critical or important function of an entity under the full
framework asks for a re-test.

```yaml
legal_entities:
  - lei: 529900T8BM49AURSDO55
    name: Example Bank
    profile: full
functions:
  - id: cif-0001
    name: Payments
    tier: critical
    services: [payments-api]
```

## 2. Record each deploy

Tumult sees a new `service.version` in the telemetry on its own. A CI job
can also record the change when it deploys. That works before the first
span arrives, and it names the commit.

```bash
tumult change record --service payments-api --service-version 1.5.0 \
  --env prod --source ci --reference "$GITHUB_SHA"
```

Without `--previous-version`, the new version is compared with the
change recorded before it in that environment, else with the version the
telemetry saw. So 1.5.0 to 1.5.1 asks for no re-test. The first change
recorded for a service, with no telemetry, has nothing to compare with:
it asks for one.

The token needs the operator role. For a change that needs no test, such
as a fix of a typo, add `--substantive false`. It also cancels the change
the telemetry shows for that version.

## 3. See what is due

A substantive change asks for a re-test, due 30 days later. You see it in
three places:

- **The DR page.** The due register names the change under the day the
  next DR test is due, for each target of the function in that
  environment. When the re-test is due before the interval asks for a
  test, the target is due by that day. `GET /api/dr` says
  `"cause": "change"` and holds the re-test in `retest`.
- **The Resilience page.** The finding `retest_after_change`.
- **The gate.** `tumult gate payments-api --env prod` warns.

![The due register of the DR page: ledger is due on the day of its re-test after ledger-api 2.4.0](../images/3.0/screenshots/dr-retest.png)

Autopilot reads the recorded changes too. A change of a service that a
playbook names gives a candidate that checks the article of the playbook
again, behind the policy gate. A change recorded as not substantive gives
none.

Autopilot opens the lake file itself, and a lake has one writer. Beside a
running tumultd, `tumult autopilot once` stops with an error that says the
lake is in use, so it reads no change. Record the changes through tumultd
first. Then stop tumultd, run the pass and start tumultd again. See
[one writer per lake](cli-reference.md#one-writer-per-lake).

## 4. Run the test

A `dr` or a `chaos` run of the function after the change answers the
re-test. It runs in the same environment, or in staging when it recorded
the new version. Run it as you run any test, by hand or on a schedule. A
change does not start a schedule early.

## 5. Hold the release in CI

The templates in `deploy/ci/` record the change and run the gate for you:

| Job | When | What it runs |
|---|---|---|
| `resilience-gate` | Before the deploy | `tumult gate --retest fail`: the job fails while a re-test is open |
| `record-change` | After the deploy | `tumult change record` with the version and the commit |

So a release waits until a test answered the last change. Set the
variable `TUMULT_GATE_RETEST` to `warn` to show an open re-test without a
failed job, or to `off` to leave it out. The variables of each template
are at the top of its file.

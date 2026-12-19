---
title: Re-test rows
parent: Read the evidence
grand_parent: Guides
nav_order: 2.35
summary: "How a new version of a service asks for a re-test, and the rows that read it"
---

# Re-test rows

DORA Art. 11(6)(a) asks you to test the continuity and recovery plans after
a substantive change to the ICT systems behind a critical or important
function. This page shows how Tumult sees a change and when it asks for a
re-test. For the steps of a team, from a deploy to a release, read
[Re-test after a change](retest-after-change.md).

![A change of a service and the re-test it asks for: telemetry or a recorded change gives a change, a substantive change asks for a re-test, a test answers it, an open re-test shows in the risk list and the CI gate](../images/3.0/diagrams/model-dora-change.svg)

| Row | Profile | Functions | Window | Counts |
|---|---|---|---|---|
| `dora.art11.6.a.change` | full | Critical or important | 365 days | A `dr` or `chaos` test after each substantive change |
| `rts1774.art17.2` | full, flag `ccp` or `csd` | Critical or important | 365 days | A `performance` or `chaos` test after each substantive change |

Under `simplified` both rows are not applicable.

## Re-test after a change

Tumult sees a change in two ways:

- **Observed**: a service of the function reports a new `service.version`
  in an environment, and keeps it for 15 minutes. A canary rolled back
  sooner asks nothing.
- **Recorded**: a person or a CI job sends it with `tumult change record`
  or `POST /api/changes`. It is kept in `service_changes`.

```bash
tumult change record --service payments-api --service-version 1.5.0 \
  --env prod --source ci --reference "$GITHUB_SHA"
```

| Field of `POST /api/changes` | Column of `service_changes` | Type | Example |
|---|---|---|---|
| `service` | `service_name` | text | `payments-api` |
| `environment` | `environment` | text, optional | `prod` |
| `version` | `service_version` | text | `1.5.0` |
| `previous_version` | `previous_version` | text, optional | `1.4.2` |
| `changed_at_ns` | `changed_at_ns` | nanoseconds, default now | `1765530000000000000` |
| `source` | `source` | `ci`, `deploy`, `manual`, `webhook` | `ci` |
| `reference` | `reference` | text, optional | a commit hash |
| `substantive` | `substantive` | `true`, `false` or left out | left out |

### Which changes are substantive

| Previous | New | Substantive | Why |
|---|---|---|---|
| `1.4.2` | `1.5.0` | yes | A new minor number (`version_part: minor`) |
| `1.4.2` | `1.4.3` | no | Only the patch number |
| `1.4.2` | `2.0.0` | yes | A new major number |
| `1.4.2+build7` | `1.4.2+build8` | no | Build metadata never counts |
| `a1b2c3d` | `e4f5a6b` | yes | Not a semantic version, and it differs |
| none known | `1.5.0` | yes | Nothing to compare with |
| any | any, recorded `substantive: true` | yes | You said so |
| any | any, recorded `substantive: false` | no | It also cancels every change of that service, environment and version |

A change with no previous version takes the version recorded before it for
the same service and environment, else the version the telemetry saw. A
change asks nothing when a passing test of the row already recorded that
version: a rollback, or a version tested in staging first.

```mermaid
flowchart LR
  accTitle: How a change asks for a re-test
  accDescr: A new version of a service of a critical or important function asks for a re-test when it is substantive and its version was not tested yet. The changes of one day and one environment ask for one re-test. A test of the row after the change, in the same environment or on the new version, answers it. Unanswered after 30 days, the re-test is overdue and holds the row at 0.
  change["New version of a service"] --> sub{"Substantive?"}
  sub -->|no| none["Asks nothing"]
  sub -->|yes| tested{"Version tested<br/>before?"}
  tested -->|yes| none
  tested -->|no| asked["Re-test asked"]
  asked --> test{"Test after the change,<br/>same environment or version?"}
  test -->|yes| done["The value of that test"]
  test -->|"no, after 30 days"| overdue["Overdue: the row is 0"]
```

### A re-test, day by day

`payments-api` serves a critical function. It goes from `1.4.2` to `1.5.0`
in `prod` on day 0:

| Day | What happens | The re-test | The row for the function |
|---|---|---|---|
| 0 | `1.5.0` reports in `prod` for 15 minutes | asked, due day 30 | keeps the value of the test before |
| 0 | `1.5.1` reports in `prod` 3 hours later | the same re-test: within 24 hours of the first | unchanged |
| 12 | A passing `chaos` run in `prod` | answered | the value of that run |
| 40 | `1.6.0` reports in `prod` | a new re-test, due day 70 | keeps the value of day 12 |
| 70 | No test yet | overdue | **0** |

- A test answers when it started after the last change, and ran in the
  same environment or recorded the new version.
- The weakest environment sets the value of the function.
- With no `service.version` and no recorded change, the row is unknown. A
  change in spans with no environment never counts.
- A plan or a schedule does not declare the row. Name it in `declared` of
  the function to make it Designed.

Change the rule in the `score.retest` section of the org file:

| Key | Default | Meaning |
|---|---|---|
| `version_part` | `minor` | The least part of a semantic version that makes a change substantive: `major`, `minor`, `patch` or `any` |
| `settle_minutes` | 15 | Minutes a new version must keep speaking, at most 1440 |
| `debounce_hours` | 24 | Changes of one environment within this many hours ask for one re-test, at most 720 |
| `grace_days` | 30 | Days to run the re-test before it is overdue, 1 to 3650 |

### The finding and the gate

An unanswered re-test is open. Each row, function and environment has at
most one. It shows in two places:

| Where | What it shows | Severity or verdict |
|---|---|---|
| Risk list (`GET /api/risks`, Resilience page) | The finding `retest_after_change`: the service, the changes, the function, the row, the day it is due, the test kind to run | High for a critical function, medium for an important one, one step more when overdue |
| CI gate (`GET /api/gate/{target}`, [`tumult gate`](cli-reference.md#tumult-gate)) | The functions behind the target, the status of their DORA rows, each open re-test with its finding id | `warn` by default. `retest=fail` gives `fail`, `retest=off` leaves it alone |

Accept the finding to snooze it: the row keeps its value, since an
accepted finding is not a test. The DORA rows never change the pipeline
`verdict`. A function whose versions nothing tells is listed under
`unknown` and does not warn.

To ask before a deploy whether a version would ask for a re-test:

```bash
tumult gate payments-api --env prod --service-version 1.6.0 --fail-on never
```

The answer compares `1.6.0` with the version deployed last in `prod`, and
names the rows that would ask.

<!-- Screenshot to come: docs/images/3.1.2/screenshots/retest-finding.png, the Resilience page with an open retest_after_change finding: the service, the changes, the function, the row and the day it is due. -->

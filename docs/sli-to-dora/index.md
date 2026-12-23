---
title: From SLI to DORA
nav_order: 1.6
has_children: true
# The page links its six steps, so no list of child pages at the end.
has_toc: false
summary: "One path in six steps: from the number your users feel to the file your supervisor reads"
---

# From SLI to DORA

This series walks one path, one step a page. You start with the number
your users feel. You end with the file your supervisor reads.

## Why test by the error budget

An SLO says how good a service must be for its users. The error budget is
what the SLO lets you lose. A test that breaks something spends some of
that budget.

So the budget tells you how hard you may test now. Tumult reads it and
gives you test advice before you run.

The run keeps that advice and what the test cost. The DORA evidence cites
both. So a supervisor sees that you tested, why you tested then, and what
it cost.

## The whole path

![From SLI to DORA in six steps](../images/3.0/diagrams/flow-sli-to-dora.svg)

![The SLOs page in Krönika: each SLO with its error budget left, its burn rate and its test advice](../images/3.0/screenshots/slos.png)

## The six steps

| Step | What you do | Where |
|---|---|---|
| [1. Pick an SLI](1-pick-an-sli.md) | Find the number your users feel | `tumult slo suggest`, **New SLO** |
| [2. Set an SLO and its budget](2-set-an-slo.md) | Pick a target and a window, and get it approved | **New SLO**, the page of the SLO |
| [3. Test it](3-test-it.md) | Read the test advice, then run a test that names the SLO | Krönika, the CLI, a lab or an agent |
| [4. Read the evidence](4-read-the-evidence.md) | See what the run cost the SLO | The run page, `tumult slo check` |
| [5. See the budget and the score move](5-see-budget-and-score-move.md) | Find the run on the SLO page and in the DORA view | **SLOs**, **DORA** |
| [6. Export for DORA](6-export-for-dora.md) | Get the files for your authority, your auditor and your board | **Reporting readiness**, `tumult dora export`, `tumult roi` |

## One example all the way

Every step uses the same example, so you can follow it in the demo:

- the demo stack of `make demo`;
- the legal entity Demo Firm;
- the service api-worker;
- its SLO **Jobs are accepted** (`api-worker-jobs-availability`), with 14
  days of made-up requests and one bad day.

Each step ends with two short parts:

- **In the lab**: the same step in the performance lab or the resilience
  lab.
- **On your system**: the command or the page to use on your own services.

## What you need

- The demo stack: `make demo`, from the root of a clone. See
  [Your first hour with Tumult](../get-started/first-hour.md).
- Krönika at <http://localhost:14318/>. Sign in as `admin` with
  `KRONIKA_BOOTSTRAP_ADMIN_PASSWORD` of `.env`.
- For the commands: the `tumult` CLI. See [Get started](../get-started/index.md).

## The words

| Word | What it is | Example |
|---|---|---|
| SLI | Good events divided by valid events, from 0 to 100 % | Jobs accepted, of all jobs sent |
| SLO | A target for an SLI over a rolling window | 99.5 % over 28 days |
| Error budget | What the target lets you lose: 100 % minus the target | 0.5 % of the jobs in 28 days |
| Test advice | A band that says how hard you may test now | room, care, protect or freeze |

The full reference is [SLIs and SLOs](../guides/slis-and-slos.md). What
each DORA row reads is in [DORA score](../guides/dora-score.md).

## Start

Go to [1. Pick an SLI](1-pick-an-sli.md).

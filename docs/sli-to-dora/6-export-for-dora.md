---
title: 6. Export for DORA
parent: From SLI to DORA
nav_order: 6
summary: "Get the register of information, the OSCAL files and the testing year report, each with its button, route and command"
---

# 6. Export for DORA

## What you get

Three sets of files, each for one reader:

| Reader | File | What it holds |
|---|---|---|
| Your authority | Template B_06.01 of the register of information, CSV | Your functions, one row each |
| Your auditor | OSCAL results, JSON | The evidence behind the DORA view of one legal entity, with the SLO facts of each run |
| Your management body | The testing year report (R6), PDF | The tests of one function in one year, and each SLO that serves it |

The files hold evidence, not a verdict. No export names a person.

## Before you start

- The demo stack is up, and the run of [3. Test it](3-test-it.md) is in
  Krönika.
- For the commands, set the daemon and a token, as in
  [1. Pick an SLI](1-pick-an-sli.md#ask-from-the-command-line):

  ```sh
  export TUMULT_DAEMON_URL=http://localhost:14318
  export TUMULT_DAEMON_TOKEN=kro_...
  ```

## Task 1: the register of information

1. Open **DORA** in the sidebar. Scroll to **Reporting readiness**.
2. Select **Download B_06.01**. The file has one row for each active
   function of the org file.

   ![Reporting readiness on the DORA view: the RoI code of each function, the Download B_06.01 button and the links to the files for auditors](../images/3.0/screenshots/dora-exports.png)

3. Or write the same file from the org file, with no daemon:

   ```sh
   tumult roi export demo/kronika/org.yaml --out b_06.01.csv
   ```

   <!-- Screenshot to come: docs/images/3.1.2/screenshots/terminal-roi-export.png,
   tumult roi export of the demo org file in a terminal. -->

4. Bring in the register you file with your authority: the report
   package zip of your RoI tool, its folder, or one table file. You need
   the operator role.

   ```sh
   tumult roi import <ZIP, FOLDER OR FILE>
   ```

   Add `--lei <LEI>` for a single table file.

   <!-- Screenshot to come: docs/images/3.1.2/screenshots/roi-import.png,
   tumult roi import in a terminal, with the rows of each template and the
   register in force. Krönika has no import button. -->

5. Set the register against the peers your functions call:

   ```sh
   tumult roi reconcile --lei 529900T8BM49AURSDO55
   ```

   Each peer is covered by a provider, is your own, or is not in the
   register. A peer not in the register is a risk. See
   [Reconcile the register](../guides/dora-register.md#reconcile-the-register-with-what-tumult-sees).

## Task 2: the OSCAL files for an auditor

1. Under **Reporting readiness**, select **OSCAL results**. You get the
   results of the legal entity on show.
2. Or ask the daemon from the command line:

   ```sh
   tumult dora export results --lei 529900T8BM49AURSDO55 --out results.json
   ```

   <!-- Screenshot to come: docs/images/3.1.2/screenshots/terminal-dora-export-results.png,
   tumult dora export results for Demo Firm in a terminal. -->

3. When your run sets the value of the cell of Art. 25(1) and `cif-0001`,
   its observation cites the SLO, with the props `slo-id`,
   `band-at-start` and `budget-burned`.

The links next to it give the catalogue of the rows, the OSCAL catalog and
its two profiles. Each file is in
[Exports for auditors and authorities](../guides/dora-exports.md).

## Task 3: the testing year report

The page **Reports** has no template for this report yet. Make it with the
API, as an operator:

```sh
curl -X POST "$TUMULT_DAEMON_URL/api/reports/v2/generate" \
  -H "Authorization: Bearer $TUMULT_DAEMON_TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"type": "testing-year", "function": "cif-0001"}'
```

<!-- Screenshot to come: docs/images/3.1.2/screenshots/reports-r6.png, the
call that makes the testing year report in a terminal, and the report in
the list of the page Reports. -->

Without `year`, it covers this year. Then open **Reports**: the report is
in the list. Its section on the SLO **Jobs are accepted** lists your run,
with its band at start and the budget it burned.

![A testing year report](../images/3.0/screenshots/report-testing-year.png)

`tumultd report --template testing-year --function cif-0001 --out year.pdf`
makes the same report where the daemon runs. See
[Testing year report (R6)](../reference/kronika-reports.md#testing-year-report-r6).

## In the lab

The lesson [Read your runs as DORA evidence](../get-started/perf-lesson-art9.md)
of the performance lab reads the runs of the lab under Art. 9 of RTS
2024/1774. The DORA view of Tumult Learning Lab has the same export links.

## On your system

- Put a `roi_code` and the licensed activities on each function of your
  org file first. See
  [Export template B_06.01](../guides/dora-register.md#export-template-b_0601).
- Import the register you file: see
  [Import the register of information](../guides/dora-register.md#import-the-register-of-information).

## What next

You walked the whole path. Keep it going after each change to a system.
[Re-test after a change](../guides/retest-after-change.md) records a
deploy and shows the test it asks for. It can hold the release until that
test ran.

Back to [From SLI to DORA](index.md).

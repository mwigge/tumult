#!/usr/bin/env python3
"""From SLO to DORA on the live demo stack: the worked example of the Tour.

The Tour step From SLO to DORA reads the test advice of two SLOs of
api-worker, asks the daemon for demo/kronika/experiments/api-worker-jobs-slo.toon
through tumult-mcp, and follows the run to the page of the SLO and to the
DORA evidence of Demo Firm. In the Tour a person approves the run. This
check approves it as admin, another user than the one who asks, and says so
(scripts/stack_run.py).
`scripts/demo-check.sh` calls this to walk the same path:

    scripts/slo-dora-check.py KRONIKA_URL --mcp http://127.0.0.1:3100 \\
        --journal DIR/api-worker-jobs-slo.journal.toon [--wait 60]

The token of admin of Krönika is read from TUMULT_DAEMON_TOKEN, and the
token for MCP that tumult-mcp gets from MCP_TOKEN. The check holds when:

- `GET /api/slos/<id>` gives the availability SLO a band the Tour tests
  (room or care), and the latency SLO one it leaves alone (protect or
  freeze);
- the daemon takes the request, runs it once admin approved it, and its
  evidence keeps the band of the SLO at the start of the run. The evidence
  goes to `--journal`, so the caller can compare it with the expectations of
  its set;
- Krönika holds the run in the environment demo (`GET /api/experiments/<id>`),
  and its evidence has the row of `run_slo_impacts` of the SLO with the
  budget the run burned;
- `GET /api/slos/<id>/runs` (`{"runs": [...]}`) lists the run with the band
  at its start and the budget burned;
- `GET /api/dora/25` of Demo Firm lists the run in the evidence of
  Art. 25(1) for the function of api-worker;
- that evidence row cites the SLO in its `slos` with the band at the start
  and the budget burned.

The lines after the run are read again until they hold or `--wait` seconds
have passed: the DORA view is served from a cache for a few seconds.

Each line starts with `ok  ` or `FAIL`. Exit 0 when no line fails, 1
otherwise.
"""

import argparse
import json
import os
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import stack_run  # noqa: E402

TIMEOUT_S = 60
POLL_S = 1.0
SLO = "api-worker-jobs-availability"
LATENCY_SLO = "api-worker-jobs-latency"
EXPERIMENT = "/demo/kronika/experiments/api-worker-jobs-slo.toon"
ENVIRONMENT = "demo"
# Demo Firm, the function of api-worker and the DORA row the run cites
# (demo/kronika/org.yaml and the regulatory block of the experiment).
LEI = "529900T8BM49AURSDO55"
FUNCTION = "cif-0001"
ARTICLE = "25"
ROW = "dora.art25.1"
# The list of the runs that named an SLO.
RUNS_ROUTE = f"/api/slos/{SLO}/runs"
TESTED = ("room", "care")
SPARED = ("protect", "freeze")
# What a daemon or a server that is absent, or one that answers something
# other than the documented answer, raises somewhere in a check.
UNEXPECTED = (
    urllib.error.URLError,
    OSError,
    ValueError,
    LookupError,
    TypeError,
    AttributeError,
)
MARK = {True: "ok  ", False: "FAIL"}


def read(base, path, token):
    """The HTTP status and the JSON answer of one read; an answer that is
    not 200 has no body. A read asks for a fresh answer."""
    headers = {"Cache-Control": "no-cache"}
    if token:
        headers["Authorization"] = f"Bearer {token}"
    request = urllib.request.Request(base + path, headers=headers)
    try:
        with urllib.request.urlopen(request, timeout=TIMEOUT_S) as response:
            return response.status, json.loads(response.read().decode())
    except urllib.error.HTTPError as error:
        return error.code, None


def page_of(base, token, slo):
    status, page = read(base, f"/api/slos/{slo}", token)
    if status != 200:
        raise LookupError(f"GET /api/slos/{slo} answered HTTP {status}")
    return page["slo"]["test_advice"]


def advice_lines(base, token):
    """The advice of both SLOs before the run, and the band of the one the
    run names."""
    tested = page_of(base, token, SLO)
    spared = page_of(base, token, LATENCY_SLO)
    band, other = tested["band"], spared["band"]
    return band, [
        (
            band in TESTED,
            f"slo: {SLO} reads {band} before the run, so the Tour tests it:"
            f" {tested['reason']}",
        ),
        (
            other in SPARED,
            f"slo: {LATENCY_SLO} reads {other}, so the Tour leaves it alone:"
            f" {spared['reason']}",
        ),
    ]


def impact_of(slos, slo):
    return next((row for row in slos if row.get("slo_id") == slo), None)


def run_lines(base, token, args, band):
    """Ask for the run, approve it and keep its evidence. The id of the run,
    and the lines of each step and of the band at its start."""
    lines = []
    mcp = stack_run.Mcp(args.mcp, os.environ.get("MCP_TOKEN", ""))
    kronika = stack_run.Kronika(base, token)
    try:
        detail = stack_run.run_approved(
            mcp,
            kronika,
            EXPERIMENT,
            lambda said: lines.append((True, f"slo: {said}")),
            args.run_wait,
        )
        journal = stack_run.write_journal(args.journal, detail)
    except stack_run.NoRun as error:
        return None, [*lines, (False, f"slo: {error}")]
    run_id = journal["experiment_id"]
    kept = (impact_of(journal["slo_impacts"], SLO) or {}).get("band_at_start")
    return run_id, [
        *lines,
        (
            True,
            f"slo: the daemon ran {Path(EXPERIMENT).name}: {journal['status']},"
            f" run {run_id}",
        ),
        (
            kept == band,
            f"slo: the run keeps the band of the SLO at its start: {kept}"
            f" (the SLO read {band})",
        ),
    ]


def held_lines(base, token, run_id):
    status, detail = read(base, f"/api/experiments/{run_id}", token)
    if status != 200:
        return [(False, f"slo: Krönika holds no run {run_id} (HTTP {status})")]
    where = detail["experiment"]["target_environment"]
    impact = impact_of(detail["evidence"]["slos"], SLO)
    burned = (impact or {}).get("budget_burned")
    return [
        (
            where == ENVIRONMENT,
            f"slo: Krönika holds the run in the environment {where}",
        ),
        (
            burned is not None,
            f"slo: run_slo_impacts of the run for {SLO}: budget burned {burned}",
        ),
    ]


def runs_line(base, token, run_id, band):
    """The SLO page lists the run with the band at its start."""
    status, listed = read(base, RUNS_ROUTE, token)
    if status != 200:
        return (False, f"slo: GET {RUNS_ROUTE} answered HTTP {status}")
    row = next((r for r in listed["runs"] if r["run_id"] == run_id), None)
    if row is None:
        return (False, f"slo: the page of {SLO} does not list the run {run_id}")
    kept, burned = row.get("band_at_start"), row.get("budget_burned")
    return (
        kept == band and burned is not None,
        f"slo: the page of {SLO} lists the run with the band at start {kept}"
        f" and budget burned {burned}",
    )


def dora_lines(base, token, run_id, band):
    """The DORA row lists the run, and cites the SLO in its `slos`."""
    query = urllib.parse.urlencode({"lei": LEI, "entity": FUNCTION})
    status, doc = read(base, f"/api/dora/{ARTICLE}?{query}", token)
    if status != 200:
        return [(False, f"slo: GET /api/dora/{ARTICLE} answered HTTP {status}")]
    row = next(r for r in doc["requirements"] if r["id"] == ROW)
    cell = next(e for e in row["entities"] if e["entity_id"] == FUNCTION)
    found = next((e for e in cell["evidence"] if e["evidence_id"] == run_id), None)
    listed = (
        found is not None,
        f"slo: {ROW} of Demo Firm lists the run {run_id} for {FUNCTION}",
    )
    if found is None:
        return [listed]
    cited = next((c for c in found.get("slos", []) if c["slo_id"] == SLO), {})
    kept, burned = cited.get("band_at_start"), cited.get("budget_burned")
    return [
        listed,
        (
            kept == band and burned is not None,
            f"slo: the evidence of the run cites {SLO} with the band at start"
            f" {kept} and budget burned {burned}",
        ),
    ]


def chain_lines(base, token, run_id, band):
    return [
        *held_lines(base, token, run_id),
        runs_line(base, token, run_id, band),
        *dora_lines(base, token, run_id, band),
    ]


def settled(check, wait_s):
    """Read until no line fails or the wait is over."""
    deadline = time.monotonic() + wait_s
    while True:
        lines = check()
        if all(holds is not False for holds, _ in lines):
            return lines
        if time.monotonic() >= deadline:
            return lines
        time.sleep(POLL_S)


def checked(base, token, args):
    """Every line of the check, or a failed line where the path broke."""
    try:
        band, lines = advice_lines(base, token)
    except UNEXPECTED as error:
        return [(False, f"slo: {base} did not give the test advice: {error!r}")]
    try:
        run_id, ran = run_lines(base, token, args, band)
    except UNEXPECTED as error:
        return [*lines, (False, f"slo: the daemon did not run the example: {error!r}")]
    if run_id is None:
        return [*lines, *ran]
    try:
        after = settled(lambda: chain_lines(base, token, run_id, band), args.wait)
    except UNEXPECTED as error:
        after = [(False, f"slo: {base} did not answer as documented: {error!r}")]
    return [*lines, *ran, *after]


def main():
    parser = argparse.ArgumentParser(
        description="Walk the worked example From SLO to DORA on the demo stack."
    )
    parser.add_argument("url", help="base URL of Krönika, e.g. http://127.0.0.1:14318")
    parser.add_argument(
        "--mcp", default="http://127.0.0.1:3100", help="base URL of tumult-mcp"
    )
    parser.add_argument(
        "--journal", required=True, help="where to keep the journal of the run"
    )
    parser.add_argument(
        "--wait", type=float, default=60.0, help="seconds to wait for a read to hold"
    )
    parser.add_argument(
        "--run-wait",
        type=float,
        default=float(stack_run.WAIT_S),
        help="seconds to wait for the run to end",
    )
    args = parser.parse_args()
    args.mcp = args.mcp.rstrip("/")
    token = os.environ.get("TUMULT_DAEMON_TOKEN", "")
    lines = checked(args.url.rstrip("/"), token, args)
    for holds, text in lines:
        print(f"{MARK[holds]} {text}")
    return 1 if any(holds is False for holds, _ in lines) else 0


if __name__ == "__main__":
    sys.exit(main())

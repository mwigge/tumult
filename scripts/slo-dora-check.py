#!/usr/bin/env python3
"""From SLO to DORA on the live demo stack: the worked example of the Tour.

The Tour step From SLO to DORA reads the test advice of two SLOs of
api-worker, runs demo/kronika/experiments/api-worker-jobs-slo.toon through
tumult-mcp with the file of the SLO it names, and follows the run to the
page of the SLO and to the DORA evidence of Demo Firm.
`scripts/demo-check.sh` calls this to walk the same path:

    scripts/slo-dora-check.py KRONIKA_URL --mcp http://127.0.0.1:3100 \\
        --journal DIR/api-worker-jobs-slo.journal.toon [--wait 60]

The token of Krönika is read from TUMULT_DAEMON_TOKEN, and the token of
tumult-mcp from TUMULT_MCP_TOKEN. The check holds when:

- `GET /api/slos/<id>` gives the availability SLO a band the Tour tests
  (room or care), and the latency SLO one it leaves alone (protect or
  freeze);
- tumult-mcp runs the experiment, and its journal keeps the band of the SLO
  at the start of the run. The journal goes to `--journal`, so the caller
  can compare it with the expectations of its set;
- Krönika holds the run in the environment demo (`GET /api/experiments/<id>`),
  and its evidence has the row of `run_slo_impacts` of the SLO with the
  budget the run burned;
- `GET /api/slos/<id>/runs` lists the run with the band at its start and
  the budget burned. While the route answers 404, this line is skipped and
  says why: the list of the runs of an SLO comes with unit Q2;
- `GET /api/dora/25` of Demo Firm lists the run in the evidence of
  Art. 25(1) for the function of api-worker;
- that evidence row cites the SLO with the band at the start and the budget
  burned. While no evidence row of the article cites an SLO, this line is
  skipped and says why: the citation comes with unit Q3.

The lines after the run are read again until they hold or `--wait` seconds
have passed: the journal reaches the lake through the single writer of the
daemon, and the DORA view is served from a cache for a few seconds.

Each line starts with `ok  `, `FAIL` or `skip`. Exit 0 when no line fails,
1 otherwise.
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

TIMEOUT_S = 60
# A run of the experiment takes seconds; a slow host gets room to spare.
RUN_TIMEOUT_S = 300
POLL_S = 1.0
SLO = "api-worker-jobs-availability"
LATENCY_SLO = "api-worker-jobs-latency"
EXPERIMENT = "/demo/kronika/experiments/api-worker-jobs-slo.toon"
SLO_FILE = "/demo/kronika/slos/jobs-availability.json"
JOURNAL = "/journals/api-worker-jobs-slo.journal.toon"
ENVIRONMENT = "demo"
# Demo Firm, the function of api-worker and the DORA row the run cites
# (demo/kronika/org.yaml and the regulatory block of the experiment).
LEI = "529900T8BM49AURSDO55"
FUNCTION = "cif-0001"
ARTICLE = "25"
ROW = "dora.art25.1"
# The list of the runs that named an SLO, from unit Q2.
RUNS_ROUTE = f"/api/slos/{SLO}/runs"
TESTED = ("room", "care")
SPARED = ("protect", "freeze")
PROTOCOL_VERSION = "2025-11-25"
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
MARK = {True: "ok  ", False: "FAIL", None: "skip"}


class NoRun(RuntimeError):
    """tumult-mcp did not run the experiment: the message says why."""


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


def message(body):
    """The JSON-RPC answer in `body`: plain JSON, or the data of an event."""
    text = body.lstrip()
    if text.startswith("{"):
        return json.loads(text)
    data = [
        line.removeprefix("data:").strip()
        for line in body.splitlines()
        if line.startswith("data:")
    ]
    if not data:
        raise ValueError("tumult-mcp gave an answer that is not JSON-RPC")
    return json.loads(data[-1])


def post(mcp, token, session, payload):
    """One message to tumult-mcp; its answer and the id of its session."""
    headers = {
        "Content-Type": "application/json",
        "Accept": "application/json, text/event-stream",
        "Authorization": f"Bearer {token}",
    }
    if session:
        headers["mcp-session-id"] = session
    request = urllib.request.Request(
        f"{mcp}/mcp", data=json.dumps(payload).encode(), headers=headers
    )
    with urllib.request.urlopen(request, timeout=RUN_TIMEOUT_S) as response:
        return response.read().decode(), response.headers.get("mcp-session-id")


def run_through_mcp(mcp, token):
    """Run the experiment as the Tour does; the result of the tool call."""
    hello = {
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": {"name": "slo-dora-check", "version": "1.0.0"},
        },
    }
    _, session = post(mcp, token, None, hello)
    if not session:
        raise NoRun("tumult-mcp opened no session")
    post(mcp, token, session, {"jsonrpc": "2.0", "method": "notifications/initialized"})
    arguments = {
        "experiment_path": EXPERIMENT,
        "slo_paths": [SLO_FILE],
        "journal_path": JOURNAL,
        "force": True,
        "format": "toon",
    }
    call = {
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/call",
        "params": {
            "name": "tumult_run_experiment",
            "arguments": arguments,
            "_meta": {"authorization": f"Bearer {token}"},
        },
    }
    body, _ = post(mcp, token, session, call)
    answer = message(body)
    if "error" in answer:
        raise NoRun(f"tumult-mcp refused the call: {answer['error']}")
    result = answer["result"]
    if result.get("isError"):
        said = " ".join(block.get("text", "") for block in result.get("content", []))
        raise NoRun(f"tumult_run_experiment did not run: {said}")
    return result


def impact_of(slos, slo):
    return next((row for row in slos if row.get("slo_id") == slo), None)


def journal_lines(result, band, path):
    """Keep the journal at `path`; the lines of the run and its band at the
    start, and the id of the run."""
    text = "\n".join(
        block["text"] for block in result["content"] if block.get("type") == "text"
    )
    Path(path).write_text(text + "\n")
    journal = result["structuredContent"]["journal"]
    run_id = journal["experiment_id"]
    impact = impact_of(journal.get("slo_impacts") or [], SLO) or {}
    kept = (impact.get("advice_at_start") or {}).get("band")
    return run_id, [
        (
            True,
            f"slo: tumult-mcp ran {Path(EXPERIMENT).name}: {journal['status']},"
            f" run {run_id}",
        ),
        (
            kept == band,
            f"slo: the journal keeps the band at the start of the run: {kept}"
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
    """The SLO page lists the run (the route of unit Q2)."""
    status, listed = read(base, RUNS_ROUTE, token)
    if status == 404:
        return (
            None,
            f"slo: GET {RUNS_ROUTE} answers 404: this Krönika does not list the"
            " runs of an SLO yet (unit Q2), so the SLO page is not checked",
        )
    rows = listed.get("runs", []) if isinstance(listed, dict) else listed
    row = next((r for r in rows if run_id in r.values()), None)
    if row is None:
        return (False, f"slo: the page of {SLO} does not list the run {run_id}")
    kept, burned = row.get("band_at_start"), row.get("budget_burned")
    return (
        kept == band and burned is not None,
        f"slo: the page of {SLO} lists the run with the band at start {kept}"
        f" and budget burned {burned}",
    )


def citations(value):
    """Every object under `value` that names an SLO with `slo_id`."""
    if isinstance(value, dict):
        own = [value] if "slo_id" in value else []
        return own + [c for item in value.values() for c in citations(item)]
    if isinstance(value, list):
        return [c for item in value for c in citations(item)]
    return []


def dora_lines(base, token, run_id, band):
    """The DORA row lists the run, and cites the SLO (unit Q3)."""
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
    if not citations(doc["requirements"]):
        return [
            listed,
            (
                None,
                f"slo: no evidence of Art. {ARTICLE} cites an SLO in this Krönika"
                " yet (unit Q3), so the citation is not checked",
            ),
        ]
    cited = next((c for c in citations(found) if c["slo_id"] == SLO), {})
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
    mcp_token = os.environ.get("TUMULT_MCP_TOKEN", "")
    try:
        run_id, ran = journal_lines(
            run_through_mcp(args.mcp, mcp_token), band, args.journal
        )
    except NoRun as error:
        return [*lines, (False, f"slo: {error}")]
    except UNEXPECTED as error:
        return [*lines, (False, f"slo: tumult-mcp did not run the example: {error!r}")]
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
    args = parser.parse_args()
    args.mcp = args.mcp.rstrip("/")
    token = os.environ.get("TUMULT_DAEMON_TOKEN", "")
    lines = checked(args.url.rstrip("/"), token, args)
    for holds, text in lines:
        print(f"{MARK[holds]} {text}")
    return 1 if any(holds is False for holds, _ in lines) else 0


if __name__ == "__main__":
    sys.exit(main())

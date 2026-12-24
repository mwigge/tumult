#!/usr/bin/env python3
"""Ask the demo stack for a run as an agent does, approve it as admin, and
keep what Krönika holds of it.

    scripts/stack_run.py KRONIKA_URL --mcp http://127.0.0.1:3100 \\
        --experiment /demo/experiments/demo-net.toon \\
        --journal DIR/demo-net.journal.toon [--definition FILE] [--wait 300]

tumult-mcp starts no step over HTTP. It asks the daemon of Krönika, and the
daemon runs what a person approved. So a check of the stack has two users:

- the one who asks, by the token for MCP in MCP_TOKEN: `tumult_dry_run`, then
  `tumult_submit_run` for exactly that plan;
- the one who approves, by the token of admin in TUMULT_DAEMON_TOKEN:
  `POST /api/runs/<id>/approve`.

The daemon refuses the approval of the one who asked. The check says both
names. It approves here, in the open, since it is a check: the Tour and make
demo never approve a run of the daemon.

A run that is refused, rejected, expired or still waiting is a failure with
its reason. So is a run that started with no approval, or whose names in
Krönika are not those two users: every demo run is tier T3. For a run that
needs none, tier T0, say `--no-approval`. The daemon writes no journal file. `--journal` gets the evidence
of the run in the layout of a journal, read back from Krönika
(`GET /api/experiments/<id>`), so the checks of a journal judge what the lake
holds. `--definition` names the file of the experiment, for the plan
scenarios it tests.

It prints a line for each step, `ok   ` or `FAIL `, and exits 1 when the run
gave no evidence. scripts/slo-dora-check.py, scripts/lab-check.py and the
proofs import it.
"""

import argparse
import importlib.util
import json
import os
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
import uuid
from pathlib import Path

TIMEOUT_S = 60
WAIT_S = 300
POLL_S = 1.0
ENVIRONMENT = "demo"
PROTOCOL_VERSION = "2025-11-25"
CLIENT = {"name": "tumult-stack-check", "version": "1.0.0"}
NOTE = "approved by a check of the demo stack"
WAITING = "pending_approval"
# The states of a run that goes on by itself.
MOVING = ("queued", "validating", "running", "stopping", "orphaned")
# The stack is on this machine: no proxy of the caller sees a token.
OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}))
READER = Path(__file__).resolve().parents[1] / "labs/kit/labkit/journal_reader.py"


class NoRun(RuntimeError):
    """The run did not go through: the message says where it stopped and why."""


def read_answer(request, timeout=TIMEOUT_S):
    """The status, the headers and the text of an answer; NoRun when nothing
    answers."""
    try:
        with OPENER.open(request, timeout=timeout) as answer:
            return answer.status, answer.headers, answer.read().decode()
    except urllib.error.HTTPError as error:
        return error.code, error.headers, error.read().decode(errors="replace")
    except OSError as error:
        raise NoRun(f"nothing answers at {request.full_url}: {error}") from error


class Kronika:
    """Krönika of the stack, asked with the token of admin."""

    def __init__(self, url, token):
        self.url = url.rstrip("/")
        self.token = token

    def ask(self, path, body=None):
        """The status and the JSON answer: GET, or POST of `body`."""
        data = None if body is None else json.dumps(body).encode()
        headers = {"Authorization": f"Bearer {self.token}", "Cache-Control": "no-cache"}
        if data is not None:
            headers["Content-Type"] = "application/json"
        request = urllib.request.Request(self.url + path, data=data, headers=headers)
        status, _, text = read_answer(request)
        try:
            return status, json.loads(text)
        except ValueError:
            return status, {"error": text[:200] or "no reason given"}

    def get(self, path):
        """The JSON answer of a read; NoRun with the reason of any other."""
        status, answer = self.ask(path)
        if status != 200:
            raise NoRun(f"GET {path} answered HTTP {status}: {answer.get('error')}")
        return answer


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


class Mcp:
    """tumult-mcp of the stack, called with a token for MCP."""

    def __init__(self, url, token):
        self.url = url.rstrip("/")
        self.token = token

    def post(self, session, payload):
        """One message; its answer and the id of its session."""
        headers = {
            "Content-Type": "application/json",
            "Accept": "application/json, text/event-stream",
            "Authorization": f"Bearer {self.token}",
        }
        if session:
            headers["mcp-session-id"] = session
        request = urllib.request.Request(
            f"{self.url}/mcp", data=json.dumps(payload).encode(), headers=headers
        )
        status, given, text = read_answer(request)
        if status not in (200, 202):
            raise NoRun(f"tumult-mcp answered HTTP {status}: {text[:200]}")
        return text, given.get("mcp-session-id")

    def call(self, tool, arguments):
        """The result of a tool, in a session of its own; NoRun when it is
        refused."""
        hello = {
            "protocolVersion": PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": CLIENT,
        }
        _, session = self.post(
            None, {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": hello}
        )
        if not session:
            raise NoRun("tumult-mcp opened no session")
        try:
            return self.call_in(session, tool, arguments)
        finally:
            self.end(session)

    def end(self, session):
        """End a session: tumult-mcp keeps a bounded number of them. The tool
        has answered already, so a failure is told and not raised."""
        request = urllib.request.Request(
            f"{self.url}/mcp",
            method="DELETE",
            headers={
                "Authorization": f"Bearer {self.token}",
                "mcp-session-id": session,
            },
        )
        try:
            status, _, _ = read_answer(request)
            failed = None if status in (200, 202, 204) else f"HTTP {status}"
        except NoRun as error:
            failed = str(error)
        if failed:
            print(f"tumult-mcp did not end a session: {failed}", file=sys.stderr)

    def call_in(self, session, tool, arguments):
        """The result of a tool in `session`; NoRun when it is refused."""
        self.post(session, {"jsonrpc": "2.0", "method": "notifications/initialized"})
        params = {"name": tool, "arguments": arguments}
        body, _ = self.post(
            session,
            {"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": params},
        )
        answer = message(body)
        if "error" in answer:
            raise NoRun(f"tumult-mcp refused {tool}: {answer['error']}")
        result = answer["result"]
        if result.get("isError"):
            blocks = result.get("content", [])
            said = " ".join(block.get("text", "") for block in blocks)
            raise NoRun(f"{tool} was refused: {said}")
        return result

    def facts(self, tool, arguments):
        """The facts of a tool that asks the daemon."""
        return self.call(tool, arguments)["structuredContent"]["facts"]


def reasons(told):
    """The reasons of the refusals of an answer, in one line."""
    said = [str(refusal.get("reason")) for refusal in told.get("refusals") or []]
    return " ".join(said) or "no reason given"


def ask_for(mcp, experiment, environment=ENVIRONMENT):
    """Ask for the run of `experiment`, a file as tumult-mcp sees it, for
    exactly the plan of its dry run. The request, and the tier of the run."""
    wanted = {"experiment_path": experiment, "environment": environment}
    seen = mcp.facts("tumult_dry_run", wanted)
    if seen.get("allowed") is not True:
        raise NoRun(f"the daemon refuses the run: {reasons(seen)}")
    asked = mcp.facts(
        "tumult_submit_run",
        {
            **wanted,
            "execution_hash": seen["execution_hash"],
            "request_key": f"check-{uuid.uuid4()}",
        },
    )
    return {"run_id": asked["run_id"], "tier": seen.get("tier")}


def run_path(run_id):
    return f"/api/runs/{urllib.parse.quote(run_id, safe='')}"


def approve(kronika, run_id):
    """Approve the run as the user of the token of admin, who is not the one
    who asked. What happened, in one line. NoRun for a run that waits for no
    approval: it started, or may start, with nobody's yes."""
    told = kronika.get(run_path(run_id))
    run, approval = told["run"], told.get("approval") or {}
    asked_by = run.get("requested_by")
    if run["state"] != WAITING:
        raise NoRun(
            f"the run {run_id} of {asked_by} did not wait for an approval: it is"
            f" {run['state']}"
        )
    blocked = approval.get("cannot_approve")
    if blocked:
        raise NoRun(f"no one can approve the run {run_id}: {blocked.get('hint')}")
    admin = kronika.get("/api/me").get("username")
    if not admin or admin == asked_by:
        raise NoRun(
            f"the one who asked for the run {run_id} ({asked_by}) can not approve it"
        )
    request = approval["request"]
    body = {
        "pin": request["pin_hash"],
        "binding": request["binding"],
        "note": NOTE,
    }
    status, answer = kronika.ask(run_path(run_id) + "/approve", body)
    if status not in (200, 202):
        raise NoRun(
            f"{admin} could not approve the run {run_id}: HTTP {status}:"
            f" {answer.get('error')}"
        )
    return (
        f"{asked_by} asked for the run and {admin}, another user, approved it"
        f" (tier {request.get('tier')})"
    )


def check_people(kronika, run_id, asker):
    """The run in Krönika says that `asker` asked for it, and the user of the
    token of admin approved it. NoRun when it names anyone else, or no one."""
    run = kronika.get(run_path(run_id))["run"]
    admin = kronika.get("/api/me").get("username")
    asked_by, approved_by = run.get("requested_by"), run.get("approved_by")
    if not admin or approved_by != admin:
        raise NoRun(f"the run {run_id} was approved by {approved_by}, not by {admin}")
    if asked_by != asker or asked_by == approved_by:
        raise NoRun(f"the run {run_id} was asked for by {asked_by}, not by {asker}")


def why_not(told):
    """Why a run left no evidence, from its state and its trail."""
    run = told["run"]
    state = run["state"]
    events = [event for event in told.get("audit") or [] if event.get("event") == state]
    detail = run.get("error") or (events[-1].get("detail") if events else None)
    return f"it is {state}" + (f": {detail}" if detail else "")


def ended(kronika, run_id, wait_s=WAIT_S):
    """The run once it ended with evidence. NoRun with the reason when it
    ended without, or did not end in `wait_s` seconds."""
    deadline = time.monotonic() + wait_s
    while True:
        told = kronika.get(run_path(run_id))
        run = told["run"]
        goes_on = run["state"] in (WAITING, *MOVING)
        if not goes_on and run.get("experiment_id"):
            return run
        if not goes_on:
            raise NoRun(f"the run {run_id} ran no step: {why_not(told)}")
        if time.monotonic() >= deadline:
            raise NoRun(
                f"the run {run_id} did not end in {wait_s:g} s: {why_not(told)}"
            )
        time.sleep(POLL_S)


def as_journal(detail, scenarios=()):
    """The evidence of a run in Krönika, by the names of a journal. Only what
    a check of a journal reads."""
    experiment, evidence = detail["experiment"], detail.get("evidence")
    if not evidence:
        raise NoRun(f"Krönika holds no evidence of the run {experiment['id']}")

    def steady(met):
        return None if met is None else {"met": met}

    undone = [step for step in evidence["steps"] if step["phase"] == "rollback"]
    recovery, hypothesis = evidence["recovery"], evidence["hypothesis"]
    load = evidence.get("load")
    return {
        "experiment_id": experiment["id"],
        "experiment_title": experiment["name"],
        "kind": evidence.get("kind"),
        "status": experiment["status"],
        "target": {
            "system": experiment.get("target_system"),
            "environment": experiment.get("target_environment"),
        },
        "steady_state_before": steady(hypothesis["before_met"]),
        "steady_state_after": steady(hypothesis["after_met"]),
        "rollback_results": [
            {"name": step["name"], "status": step["status"]} for step in undone
        ],
        "rollback_failures": sum(step["status"] != "succeeded" for step in undone),
        "load_result": (
            None if load is None else {k: v for k, v in load.items() if k != "windows"}
        ),
        "objectives": {
            **{
                name: recovery.get(name)
                for name in (
                    "rto_target_s",
                    "rto_measured_s",
                    "rpo_target_s",
                    "rpo_measured_s",
                )
                if recovery.get(name) is not None
            },
            "verdicts": [
                {"nfr_id": row["nfr_id"], "state": row["state"]}
                for row in evidence.get("objectives") or []
            ],
        },
        "slo_impacts": [
            {
                "slo_id": row["slo_id"],
                "budget_burned": row.get("budget_burned"),
                "band_at_start": row.get("band_at_start"),
            }
            for row in evidence.get("slos") or []
        ],
        "regulatory": {"scenarios": list(scenarios)},
    }


def toon_lines(value, indent=0):
    """The lines of a dict in the layout that journal_reader.py reads."""
    pad = " " * indent
    for key, item in value.items():
        if isinstance(item, dict) and item:
            yield f"{pad}{key}:"
            yield from toon_lines(item, indent + 2)
        elif isinstance(item, list) and item and isinstance(item[0], dict):
            yield f"{pad}{key}[{len(item)}]:"
            for entry in item:
                first, *rest = toon_lines(entry, indent + 4)
                yield f"{pad}  - {first.strip()}"
                yield from rest
        elif isinstance(item, list):
            cells = ",".join(json.dumps(cell, ensure_ascii=False) for cell in item)
            yield f"{pad}{key}[{len(item)}]:" + (f" {cells}" if cells else "")
        else:
            yield f"{pad}{key}: {json.dumps(item, ensure_ascii=False)}"


def scenarios_of(definition):
    """The plan scenarios that the experiment file `definition` names."""
    if definition is None:
        return []
    spec = importlib.util.spec_from_file_location("journal_reader", READER)
    reader = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(reader)
    regulatory = reader.read_toon(Path(definition).read_text()).get("regulatory")
    return (regulatory or {}).get("scenarios") or []


def settled_detail(kronika, evidence_id, wait_s=30):
    """The run in Krönika, read again while its evidence is not there yet."""
    deadline = time.monotonic() + wait_s
    path = f"/api/experiments/{urllib.parse.quote(evidence_id, safe='')}"
    while True:
        status, detail = kronika.ask(path)
        experiment = detail.get("experiment") or {}
        if status == 200 and experiment.get("status") and detail.get("evidence"):
            return detail
        if time.monotonic() >= deadline:
            raise NoRun(f"Krönika holds no run {evidence_id} (HTTP {status})")
        time.sleep(POLL_S)


def write_journal(path, detail, definition=None):
    """Keep the evidence of a run at `path`; the journal as a dict."""
    journal = as_journal(detail, scenarios_of(definition))
    Path(path).write_text("\n".join(toon_lines(journal)) + "\n")
    return journal


def run_approved(mcp, kronika, experiment, say, wait_s=WAIT_S, *, needs_approval=True):
    """Ask for `experiment`, approve it, and follow it to its evidence: the
    detail of the run in Krönika. `say` gets a line for each step. A caller
    that expects a run of tier T0 says needs_approval=False: such a run must
    then have no approval."""
    asker = Kronika(kronika.url, mcp.token).get("/api/mcp/principal")["username"]
    asked = ask_for(mcp, experiment)
    run_id = asked["run_id"]
    say(f"tumult-mcp asked the daemon for the run {run_id}, tier {asked['tier']}")
    if needs_approval:
        say(approve(kronika, run_id))
    elif asked["tier"] != "T0":
        raise NoRun(f"the run {run_id} is tier {asked['tier']}, not T0")
    run = ended(kronika, run_id, wait_s)
    if needs_approval:
        check_people(kronika, run_id, asker)
    detail = settled_detail(kronika, run["experiment_id"])
    say(f"the run ended {run['state']}, its evidence is {run['experiment_id']}")
    return detail


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("url", help="base URL of Krönika, e.g. http://127.0.0.1:14318")
    parser.add_argument("--mcp", required=True, help="base URL of tumult-mcp")
    parser.add_argument("--experiment", required=True, help="as tumult-mcp sees it")
    parser.add_argument("--journal", required=True, help="where to keep the evidence")
    parser.add_argument("--definition", help="the file of the experiment here")
    parser.add_argument(
        "--wait", type=float, default=WAIT_S, help="seconds for the run"
    )
    parser.add_argument(
        "--no-approval",
        action="store_true",
        help="the run is tier T0 and needs no approval",
    )
    args = parser.parse_args()
    name = Path(args.experiment).name.removesuffix(".toon")
    mcp = Mcp(args.mcp, os.environ.get("MCP_TOKEN", ""))
    kronika = Kronika(args.url, os.environ.get("TUMULT_DAEMON_TOKEN", ""))

    def say(line):
        print(f"ok   {name}: {line}", flush=True)

    try:
        detail = run_approved(
            mcp,
            kronika,
            args.experiment,
            say,
            args.wait,
            needs_approval=not args.no_approval,
        )
        journal = write_journal(args.journal, detail, args.definition)
    except NoRun as error:
        print(f"FAIL {name}: {error}")
        return 1
    except (LookupError, TypeError, ValueError, OSError) as error:
        print(f"FAIL {name}: the stack did not answer as documented: {error!r}")
        return 1
    print(f"Status: {journal['status']}")
    return 0


if __name__ == "__main__":
    sys.exit(main())

#!/usr/bin/env python3
"""GameDay assertions against the Krönika daemon of the demo.

The seed of the Krönika demo registers a GameDay and runs one campaign of it
(demo/kronika/gamedays/seed-gameday.sh). `scripts/demo-check.sh` then calls
this:

    scripts/seed-check.py URL \\
        --expectations demo/kronika/gamedays/expectations.json [--wait 30]

The API token is read from TUMULT_DAEMON_TOKEN. The check holds when:

- a GameDay is registered, and it has a campaign;
- no campaign is still open, as one is whose step waits for an approval;
- each step ran and came to a verdict. A run that failed by an error of its
  own, such as a missing program, has none, whatever its state says;
- each step ended as the file expects, and for the reason it expects. One of
  them fails by design. The steady state before and after, the number of
  rollbacks and the fault itself tell why: a step of the method succeeded, or
  it printed what `fault` of the file says.

Both are read again until they hold or `--wait` seconds have passed.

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

TIMEOUT_S = 60
POLL_S = 1.0
# The state of a run whose journal ends with the status of the file.
STATE_OF = {"completed": "passed", "deviated": "deviated", "failed": "failed"}
# What a daemon that is absent, or one that answers something other than
# the documented answer, raises somewhere in a check.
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
    """The JSON answer of one read."""
    headers = {"Authorization": f"Bearer {token}"} if token else {}
    request = urllib.request.Request(base + path, headers=headers)
    with urllib.request.urlopen(request, timeout=TIMEOUT_S) as response:
        return json.loads(response.read().decode())


def runs_of(base, token, key, value):
    query = urllib.parse.urlencode({key: value, "limit": 500})
    return read(base, f"/api/runs?{query}", token)["runs"]


def step_text(step):
    return f"{step['definition_name']} is {step['state']}"


def other_reason(evidence, expected):
    """Why the run of a step did not end for the reason that its entry
    `expected` of the file gives, or None."""
    facts = {
        "hypothesis_before": evidence["hypothesis"]["before_met"],
        "hypothesis_after": evidence["hypothesis"]["after_met"],
        "rollbacks": sum(s["phase"] == "rollback" for s in evidence["steps"]),
    }
    for name, seen in facts.items():
        wanted = expected["expect"][name]
        if seen != wanted:
            seen, wanted = json.dumps(seen), json.dumps(wanted)
            return f"{name} is {seen}, and it has to be {wanted}"
    method = [s for s in evidence["steps"] if s["phase"] == "method"]
    if not method:
        return "it ran no fault"
    prints = expected.get("fault", {})
    for fault in method:
        name = fault["name"]
        if name in prints:
            worked = fault["output"] == prints[name]
        else:
            worked = fault["status"] == "succeeded"
        if not worked:
            return f"its fault {name} did not do its work"
    return None


def step_fault(step, entry, evidence_of):
    """What is wrong with how `step` ended, or None. `entry` is what the file
    says of it, or None for a step the file does not name. `evidence_of`
    reads what a run left."""
    expected = STATE_OF[entry["expect"]["status"]] if entry else None
    if step["error"] or not step["experiment_id"]:
        said = step["error"] or f"it is {step['state']} and has no evidence"
        return f"{step['definition_name']} came to no verdict: {said}"
    if step["state"] != expected:
        return f"{step_text(step)}, and it has to be {expected}"
    reason = other_reason(evidence_of(step["experiment_id"]), entry)
    if reason:
        return f"{step['definition_name']} ended for another reason: {reason}"
    return None


def campaign_line(name, campaign, steps, planned, evidence_of):
    """The line about one campaign of the GameDay `name`, whose plan has the
    steps `planned`: what the file says of each, by its registry id."""
    state = campaign["state"]
    said = f"gameday: {name}: campaign {campaign['id']}"
    if campaign["ended_at_ns"] is None:
        waits = [step_text(s) for s in steps if s["ended_at_ns"] is None]
        return (False, f"{said} is still open ({state}): " + (", ".join(waits) or "-"))
    faults = [step_fault(s, planned.get(s["registry_id"]), evidence_of) for s in steps]
    faults = [fault for fault in faults if fault]
    if faults:
        return (False, f"{said}: {'; '.join(faults)}")
    if len(steps) != len(planned):
        return (False, f"{said} ran {len(steps)} of its {len(planned)} steps")
    return (True, f"{said} ended {state}, each of its {len(planned)} steps as expected")


def lines_of(base, token, expected):
    def evidence_of(run):
        path = f"/api/experiments/{urllib.parse.quote(run, safe='')}"
        return read(base, path, token)["evidence"]

    lines = []
    for gameday in read(base, "/api/gamedays", token)["gamedays"]:
        path = f"/api/gamedays/{urllib.parse.quote(gameday['id'], safe='')}"
        plan = read(base, path, token)["experiments"]
        planned = {s["registry_id"]: expected.get(s["path"]) for s in plan}
        campaigns = runs_of(base, token, "registry_id", gameday["id"])
        if not campaigns:
            lines.append((False, f"gameday: {gameday['name']} has no campaign"))
        for campaign in campaigns:
            steps = runs_of(base, token, "gameday_id", campaign["id"])
            lines.append(
                campaign_line(gameday["name"], campaign, steps, planned, evidence_of)
            )
    return lines or [(False, "gameday: the seed registered no GameDay")]


def checked(base, token, expected, wait_s):
    """Read until every line holds or the wait is over. One failed line when
    the daemon did not answer as documented."""
    deadline = time.monotonic() + wait_s
    while True:
        try:
            lines = lines_of(base, token, expected)
        except UNEXPECTED as error:
            lines = [
                (False, f"gameday: {base} did not answer as documented: {error!r}")
            ]
        if all(holds for holds, _ in lines) or time.monotonic() >= deadline:
            return lines
        time.sleep(POLL_S)


def main():
    parser = argparse.ArgumentParser(
        description="Assertions for the campaign the seed of the demo ran."
    )
    parser.add_argument(
        "url", help="base URL of the daemon, e.g. http://127.0.0.1:14318"
    )
    parser.add_argument(
        "--expectations",
        required=True,
        help="demo/kronika/gamedays/expectations.json",
    )
    parser.add_argument(
        "--wait", type=float, default=30.0, help="seconds to wait for a read to hold"
    )
    args = parser.parse_args()
    token = os.environ.get("TUMULT_DAEMON_TOKEN", "")
    expected = json.loads(Path(args.expectations).read_text())["experiments"]
    lines = checked(args.url.rstrip("/"), token, expected, args.wait)
    for holds, text in lines:
        print(f"{MARK[holds]} {text}")
    return 1 if any(not holds for holds, _ in lines) else 0


if __name__ == "__main__":
    sys.exit(main())

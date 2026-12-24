#!/usr/bin/env python3
"""GameDay assertions against the Krönika daemon of the demo.

The seed of the Krönika demo registers a GameDay and runs one campaign of it
(demo/kronika/gamedays/seed-gameday.sh). `scripts/demo-check.sh` then calls
this:

    scripts/seed-check.py URL [--wait 30]

The API token is read from TUMULT_DAEMON_TOKEN. The check holds when:

- a GameDay is registered, and it has a campaign;
- no campaign is still open, as one is whose step waits for an approval;
- each step of each campaign ran to a verdict. A step that failed by design
  has one. A step that was rejected, expired or stopped has none.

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

TIMEOUT_S = 60
POLL_S = 1.0
VERDICTS = {"passed", "deviated", "failed"}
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


def campaign_line(name, campaign, steps, planned):
    """The line about one campaign of the GameDay `name`."""
    state = campaign["state"]
    said = f"gameday: {name}: campaign {campaign['id']}"
    if campaign["ended_at_ns"] is None:
        waits = [step_text(s) for s in steps if s["ended_at_ns"] is None]
        return (False, f"{said} is still open ({state}): " + (", ".join(waits) or "-"))
    without = [step_text(s) for s in steps if s["state"] not in VERDICTS]
    if without:
        return (False, f"{said} has a step with no verdict: {', '.join(without)}")
    if len(steps) != planned:
        return (False, f"{said} ran {len(steps)} of its {planned} steps")
    return (True, f"{said} ended {state}, each of its {planned} steps with a verdict")


def lines_of(base, token):
    lines = []
    for gameday in read(base, "/api/gamedays", token)["gamedays"]:
        path = f"/api/gamedays/{urllib.parse.quote(gameday['id'], safe='')}"
        planned = len(read(base, path, token)["experiments"])
        campaigns = runs_of(base, token, "registry_id", gameday["id"])
        if not campaigns:
            lines.append((False, f"gameday: {gameday['name']} has no campaign"))
        for campaign in campaigns:
            steps = runs_of(base, token, "gameday_id", campaign["id"])
            lines.append(campaign_line(gameday["name"], campaign, steps, planned))
    return lines or [(False, "gameday: the seed registered no GameDay")]


def checked(base, token, wait_s):
    """Read until every line holds or the wait is over. One failed line when
    the daemon did not answer as documented."""
    deadline = time.monotonic() + wait_s
    while True:
        try:
            lines = lines_of(base, token)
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
        "--wait", type=float, default=30.0, help="seconds to wait for a read to hold"
    )
    args = parser.parse_args()
    token = os.environ.get("TUMULT_DAEMON_TOKEN", "")
    lines = checked(args.url.rstrip("/"), token, args.wait)
    for holds, text in lines:
        print(f"{MARK[holds]} {text}")
    return 1 if any(not holds for holds, _ in lines) else 0


if __name__ == "__main__":
    sys.exit(main())

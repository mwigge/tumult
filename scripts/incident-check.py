#!/usr/bin/env python3
"""Incident assertions against the Krönika daemon of the demo.

The seed of the Krönika demo imports demo/kronika/incidents/demo-incident.json
through `POST /api/incidents/import`. `scripts/demo-check.sh` then calls
this:

    scripts/incident-check.py URL --file demo/kronika/incidents/demo-incident.json \\
        [--wait 30]

The API token is read from TUMULT_DAEMON_TOKEN. The file names the legal
entity, the incident, its reports and its links. The check holds when:

- `GET /api/incidents?lei=LEI` says the incident feed is connected, with a
  last import;
- it lists the incident with at least the reports of the file, and every
  link of its `tumult` block;
- the incident is closed: the seed ran its linked test after it;
- its intermediate report reads as late: the demo file sends it after its
  deadline;
- `GET /api/dora?lei=LEI` lists the incident feed as connected.

Both are read again until they hold or `--wait` seconds have passed: the
score is served from a cache for a few seconds.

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
FEED = "incident"
LATE_REPORT = "intermediate report"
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


class Expected:
    """What the daemon holds once the demo file is imported. The days of
    the file are left as the seed fills them: the check reads none."""

    def __init__(self, path):
        doc = json.loads(Path(path).read_text())
        incident = doc["incidents"][0]
        self.lei = doc["lei"]
        self.reference = incident["reports"][0]["its"]["2.1"]
        self.reports = len(incident["reports"])
        block = incident.get("tumult") or {}
        # `functions` in the file is a link of kind `function`, and so on.
        self.links = [
            (kind.removesuffix("s"), target)
            for kind, targets in block.items()
            for target in targets
        ]


def read(base, path, token):
    """The JSON answer of one read. A read asks for a fresh answer."""
    headers = {"Cache-Control": "no-cache"}
    if token:
        headers["Authorization"] = f"Bearer {token}"
    request = urllib.request.Request(base + path, headers=headers)
    with urllib.request.urlopen(request, timeout=TIMEOUT_S) as response:
        return json.loads(response.read().decode())


def feed_line(listed, lei):
    feed = listed["feed"] or {}
    last = feed.get("last_import")
    if feed.get("connected") is True and last:
        return (
            True,
            f"incidents: the incident feed of {lei} is connected,"
            f" last import {last['imported_at']}",
        )
    return (
        False,
        f"incidents: the incident feed of {lei} is not connected:"
        f" {feed.get('reason')}",
    )


def links_line(found, expected):
    held = {(link["kind"], link["target"]) for link in found["links"]}
    missing = [link for link in expected.links if link not in held]
    if missing:
        named = ", ".join(f"{kind} {target}" for kind, target in missing)
        return (False, f"incidents: {expected.reference} lacks the link {named}")
    named = ", ".join(f"{kind} {target}" for kind, target in expected.links)
    return (True, f"incidents: {expected.reference} links {named}")


def closed_line(state, reference):
    if state.get("closed") is True:
        return (
            True,
            f"incidents: {reference} is closed: every linked test passed after"
            " it was over",
        )
    return (
        False,
        f"incidents: {reference} is open: a linked test has not passed since it"
        " was over",
    )


def late_line(state, reference):
    prefix = f"{reference}: {LATE_REPORT} sent "
    late = [line for line in state.get("late") or [] if line.startswith(prefix)]
    if late:
        return (True, f"incidents: the {LATE_REPORT} reads as late: {late[0]}")
    return (
        False,
        f"incidents: the {LATE_REPORT} of {reference} does not read as late",
    )


def incident_lines(listed, expected):
    """The lines about the incident of the file in the list of its entity."""
    reference = expected.reference
    found = next((i for i in listed["incidents"] if i["reference"] == reference), None)
    if found is None:
        return [(False, f"incidents: {reference} of {expected.lei} is not listed")]
    state = found["state"] or {}
    return [
        (
            found["versions"] >= expected.reports,
            f"incidents: {reference} is listed with {found['versions']} reports"
            f" (the file sends {expected.reports}), stage {found['stage']}",
        ),
        links_line(found, expected),
        closed_line(state, reference),
        late_line(state, reference),
    ]


def dora_line(doc):
    feed = next((f for f in doc["feeds"] if f["name"] == FEED), {})
    connected = feed.get("connected") is True
    said = "connected" if connected else "not connected"
    return (connected, f"incidents: GET /api/dora lists the {FEED} feed as {said}")


def lines_of(base, token, expected):
    query = urllib.parse.urlencode({"lei": expected.lei})
    listed = read(base, f"/api/incidents?{query}", token)
    lines = [feed_line(listed, expected.lei), *incident_lines(listed, expected)]
    lines.append(dora_line(read(base, f"/api/dora?{query}", token)))
    return lines


def settled(check, wait_s):
    """Read until every line holds or the wait is over."""
    deadline = time.monotonic() + wait_s
    while True:
        lines = check()
        if all(holds for holds, _ in lines) or time.monotonic() >= deadline:
            return lines
        time.sleep(POLL_S)


def checked(base, token, args):
    """Every line of the check, or one failed line when the daemon did not
    answer as documented."""
    expected = Expected(args.file)
    try:
        return settled(lambda: lines_of(base, token, expected), args.wait)
    except UNEXPECTED as error:
        return [(False, f"incidents: {base} did not answer as documented: {error!r}")]


def main():
    parser = argparse.ArgumentParser(
        description="Incident assertions for the demo incident of the seed."
    )
    parser.add_argument(
        "url", help="base URL of the daemon, e.g. http://127.0.0.1:24318"
    )
    parser.add_argument(
        "--file", required=True, help="demo/kronika/incidents/demo-incident.json"
    )
    parser.add_argument(
        "--wait", type=float, default=30.0, help="seconds to wait for a read to hold"
    )
    args = parser.parse_args()
    base = args.url.rstrip("/")
    token = os.environ.get("TUMULT_DAEMON_TOKEN", "")
    lines = checked(base, token, args)
    for holds, text in lines:
        print(f"{MARK[holds]} {text}")
    return 1 if any(not holds for holds, _ in lines) else 0


if __name__ == "__main__":
    sys.exit(main())

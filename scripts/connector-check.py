#!/usr/bin/env python3
"""Whether the Krönika of the demo reads its SigNoz and tells it of runs.

`make demo` gives Krönika a key to read SigNoz with. `scripts/demo-check.sh`
then calls this:

    scripts/connector-check.py URL --name signoz-demo --service demo-app [--wait 180]

The API token is read from TUMULT_DAEMON_TOKEN; it needs the role Operator to
see why a feed fails. The check holds when:

- each feed of the connector is up on `GET /api/connectors`, and at least one
  finished run was sent back;
- the service is on the Star Map with the connector among those who saw it;
- a call of that service is there with the connector too.

Both are read again until they hold or `--wait` seconds have passed: the
connector reads each minute, and the map is served from a cache.

Each line starts with `ok  ` or `FAIL`. Exit 0 when no line fails, 1
otherwise.
"""

import argparse
import json
import os
import sys
import time
import urllib.error
import urllib.request

TIMEOUT_S = 60
POLL_S = 3.0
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
    """The JSON answer of one read. A read asks for a fresh answer."""
    headers = {"Cache-Control": "no-cache"}
    if token:
        headers["Authorization"] = f"Bearer {token}"
    request = urllib.request.Request(base + path, headers=headers)
    with urllib.request.urlopen(request, timeout=TIMEOUT_S) as response:
        return json.loads(response.read().decode())


def feed_line(feed):
    """The line of one feed of the connector."""
    name = feed["feed"]
    if feed["state"] != "up":
        why = feed["problem"] or "it was not tried yet"
        return False, f"connector: {name} is {feed['state']}: {why}"
    if name == "runs" and not feed["facts"]:
        return False, "connector: no finished run was sent back yet"
    note = f" ({feed['note']})" if feed["note"] else ""
    return True, f"connector: {name} is up, {feed['facts']} in all{note}"


def connector_lines(answer, name):
    if answer["file"] == "not_taken":
        return [(False, "connector: the connectors file was not taken. See the log")]
    found = next((c for c in answer["connectors"] if c["name"] == name), None)
    if found is None:
        return [(False, f"connector: the daemon has no connector {name}")]
    return [feed_line(feed) for feed in found["feeds"]]


def seen(thing, name):
    return any(by["source"] == name for by in thing.get("seen_by") or [])


def map_lines(star_map, name, service):
    node = next((n for n in star_map["nodes"] if n["id"] == f"svc:{service}"), None)
    calls = [
        edge["to"]
        for edge in star_map["edges"]
        if edge["from"] == f"svc:{service}" and seen(edge, name)
    ]
    if node is not None and seen(node, name):
        first = True, f"star map: {name} saw {service}"
    else:
        first = False, f"star map: {service} is not there as seen by {name}"
    if calls:
        return [first, (True, f"star map: {name} saw {service} call {calls[0]}")]
    return [first, (False, f"star map: no call of {service} is seen by {name}")]


def check(base, token, name, service):
    """Each line of one look, and whether it holds."""
    try:
        return [
            *connector_lines(read(base, "/api/connectors", token), name),
            *map_lines(read(base, "/api/starmap?range=24h", token), name, service),
        ]
    except UNEXPECTED as error:
        return [(False, f"connector: the daemon gave no answer to use: {error!r}")]


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("url")
    parser.add_argument("--name", required=True)
    parser.add_argument("--service", required=True)
    parser.add_argument("--wait", type=float, default=0)
    args = parser.parse_args()
    token = os.environ.get("TUMULT_DAEMON_TOKEN", "")
    deadline = time.monotonic() + args.wait
    while True:
        lines = check(args.url.rstrip("/"), token, args.name, args.service)
        holds = all(ok for ok, _ in lines)
        if holds or time.monotonic() >= deadline:
            break
        time.sleep(min(POLL_S, max(0.0, deadline - time.monotonic())))
    for ok, line in lines:
        print(f"{MARK[ok]} {line}")
    return 0 if holds else 1


if __name__ == "__main__":
    sys.exit(main())

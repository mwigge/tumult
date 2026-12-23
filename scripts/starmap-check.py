#!/usr/bin/env python3
"""Star Map step 1 assertions against a running Krönika daemon.

The daemon must hold the demo: demo/kronika/org.yaml, the workload manifests
in demo/kronika/manifests and one run of each experiment in
demo/kronika/experiments. `scripts/demo-check.sh` brings that up and calls
this; `scripts/proof/starmap-step1/proof.sh` calls it against its own daemon.

    scripts/starmap-check.py http://127.0.0.1:14318 [--wait 60] [--write] [--ext-peers] [--hosts]
                             [--topology demo/kronika/topology.toml]

The API token, when the daemon asks for one, is read from STARMAP_TOKEN.
The map must show at least: the organisation, 3 teams, 4 workloads with a
`runs_on` edge, 8 experiment definitions with a `tested_by` edge, 1 gap
node, 1 node with a failed run and 1 suppressed risk, and no retired `tgt:`
id. With `--ext-peers`, for a daemon that gets the traces of the demo
app, it must also show the database of the app: an external peer of
technology postgresql that a service calls. No external peer may be
called by the runner or be named after a system it tests. With `--hosts`,
for a daemon with entity events on that gets the host entity events of the
demo collector, it must show a host whose liveness is `live`, and a
`runs_on` edge from the demo app to such a host. With `--topology FILE`,
for a daemon whose seed sent it that topology file, every service of the
file must be a service on the map and every dependency a `depends_on`
edge. Telemetry lands a moment
after a run ends, so the map is read again until it holds or `--wait`
seconds have passed.

Without `--write` the check only reads. When nothing is suppressed yet the
suppressed-risk line cannot be shown that way: it is printed as `skip` and
does not fail the check. With `--write`, one open risk is then suppressed
for a week and the map is read once more. Nothing undoes that, so pass
`--write` only for a daemon that is thrown away afterwards.

Each line starts with `ok  `, `FAIL` or `skip`. Exit 0 when no line fails,
1 otherwise.
"""

import argparse
import json
import os
import sys
import time
import tomllib
import urllib.error
import urllib.request

TIMEOUT_S = 15
POLL_S = 1.0
MIN_TEAMS = 3
MIN_WORKLOADS = 4
MIN_DEFINITIONS = 8
# The service names the runner reports as. The Star Map leaves out their
# client spans (RUNNER_SERVICES in tumult-api/src/handlers/starmap.rs).
RUNNERS = ("tumult", "tumult-mcp", "tumultd")
TECHNOLOGY = "postgresql"
# The service of the demo app, as its spans name it (demo/app).
DEMO_APP = "svc:demo-app"


def call(base, path, token, body=None):
    """One JSON request; a read always asks for a fresh answer."""
    headers = {"Cache-Control": "no-cache"}
    if token:
        headers["Authorization"] = f"Bearer {token}"
    data = None
    if body is not None:
        headers["Content-Type"] = "application/json"
        data = json.dumps(body).encode()
    request = urllib.request.Request(base + path, data=data, headers=headers)
    with urllib.request.urlopen(request, timeout=TIMEOUT_S) as response:
        return json.load(response)


def edge_ends(star, rel):
    return {
        end for e in star["edges"] if e["rel"] == rel for end in (e["from"], e["to"])
    }


def structure(star):
    """The checks that do not need a write: (holds, text) per line."""
    nodes = star["nodes"]
    by_kind = {}
    for node in nodes:
        by_kind.setdefault(node["kind"], []).append(node)
    orgs = by_kind.get("org", [])
    teams = [n for n in orgs if n.get("org_kind") == "team"]
    hosted = edge_ends(star, "runs_on")
    workloads = [n for n in by_kind.get("workload", []) if n["id"] in hosted]
    tested = edge_ends(star, "tested_by")
    definitions = [n for n in by_kind.get("def", []) if n["id"] in tested]
    gaps = [n for n in nodes if n["gap"]]
    failed = [n for n in nodes if n["kind"] != "def" and n["evidence"]["failed"] > 0]
    ids = [n["id"] for n in nodes] + [
        e[end] for e in star["edges"] for end in ("from", "to")
    ]
    retired = sorted({i for i in ids if i.startswith("tgt:")})
    return [
        (any(n["id"] == "org:" for n in orgs), "the organisation is the root"),
        (len(teams) >= MIN_TEAMS, f"{len(teams)} teams (at least {MIN_TEAMS})"),
        (
            len(workloads) >= MIN_WORKLOADS,
            f"{len(workloads)} workloads with a runs_on edge (at least {MIN_WORKLOADS})",
        ),
        (
            len(definitions) >= MIN_DEFINITIONS,
            f"{len(definitions)} definitions with a tested_by edge (at least {MIN_DEFINITIONS})",
        ),
        (bool(gaps), f"{len(gaps)} gap nodes (at least 1)"),
        (bool(failed), f"{len(failed)} nodes with a failed run (at least 1)"),
        (not retired, f"no retired tgt: ids {retired if retired else ''}".rstrip()),
    ]


def ext_peers(star):
    """The external peer lines: (holds, text) per line."""
    nodes = {n["id"]: n for n in star["nodes"]}
    runners = {f"svc:{name}" for name in RUNNERS}
    callers = {}
    for e in star["edges"]:
        if e["rel"] == "calls" and e["to"].startswith("ext:"):
            callers.setdefault(e["to"], set()).add(e["from"])
    peers = [n for n in nodes.values() if n["kind"] == "ext"]
    called = sorted(
        n["id"]
        for n in peers
        if n.get("technology") == TECHNOLOGY
        and any(
            c.startswith("svc:") and c not in runners for c in callers.get(n["id"], ())
        )
    )
    tested = {
        nodes[e["from"]]["label"] for e in star["edges"] if e["rel"] == "tested_by"
    }
    wrong = sorted(
        n["id"]
        for n in peers
        if callers.get(n["id"], set()) & runners or n["label"] in tested
    )
    return [
        (
            bool(called),
            f"{len(called)} external peers of technology {TECHNOLOGY} called by a "
            f"service (at least 1) {called if called else ''}".rstrip(),
        ),
        (
            not wrong,
            "no external peer called by the runner or named after a system it "
            f"tests {wrong if wrong else ''}".rstrip(),
        ),
    ]


def hosts(star):
    """The host lines: (holds, text) per line."""
    live = sorted(
        n["id"]
        for n in star["nodes"]
        if n["kind"] == "host" and n.get("liveness") == "live"
    )
    hosting = sorted(
        {
            e["to"]
            for e in star["edges"]
            if e["rel"] == "runs_on" and e["from"] == DEMO_APP and e["to"] in live
        }
    )
    return [
        (
            bool(live),
            f"{len(live)} hosts with liveness live (at least 1) "
            f"{live if live else ''}".rstrip(),
        ),
        (
            bool(hosting),
            f"{len(hosting)} live hosts that {DEMO_APP} runs on (at least 1) "
            f"{hosting if hosting else ''}".rstrip(),
        ),
    ]


def declared(path):
    """The services of a topology file and its dependencies, as the ids and
    the edges the map shows them by. A name is taken as written: the demo
    names hold nothing the daemon would rewrite (a scheme, a port, a path)."""
    with open(path, "rb") as file:
        listed = tomllib.load(file)["service"]

    def service_id(name):
        return f"svc:{name}"

    services = sorted(service_id(s["name"]) for s in listed)
    edges = sorted(
        (service_id(s["name"]), service_id(d))
        for s in listed
        for d in s.get("depends_on", [])
    )
    return services, edges


def topology(path, base, token):
    """The declared topology lines of the file at `path`, as a check of a
    map: (holds, text) per line. A declared service has no environment, so
    the lines read the map of every environment, not the demo's alone."""
    services, edges = declared(path)

    def lines(_star):
        star = call(base, "/api/starmap", token)
        on_map = {n["id"] for n in star["nodes"] if n["kind"] == "service"}
        drawn = {
            (e["from"], e["to"]) for e in star["edges"] if e["rel"] == "depends_on"
        }
        no_node = [s for s in services if s not in on_map]
        no_edge = [f"{a} -> {b}" for a, b in edges if (a, b) not in drawn]
        return [
            (
                not no_node,
                f"{len(services) - len(no_node)} of {len(services)} declared "
                f"services on the map {no_node if no_node else ''}".rstrip(),
            ),
            (
                not no_edge,
                f"{len(edges) - len(no_edge)} of {len(edges)} declared "
                f"dependencies on the map {no_edge if no_edge else ''}".rstrip(),
            ),
        ]

    return lines


def settled_map(base, token, wait_s, extras):
    """Read the map until its lines, and those of each of `extras`, hold or
    the wait is over."""
    deadline = time.monotonic() + wait_s
    while True:
        star = call(base, "/api/starmap?env=demo", token)
        lines = structure(star) + [line for extra in extras for line in extra(star)]
        if all(holds for holds, _ in lines) or time.monotonic() >= deadline:
            return star, lines
        time.sleep(POLL_S)


def suppress_one(base, token):
    """Suppress the first open demo risk; its id, or None when there is none."""
    risks = call(base, "/api/risks?env=demo", token)["risks"]
    open_ids = sorted(r["id"] for r in risks if not r.get("suppression"))
    if not open_ids:
        return None
    body = {
        "reason": "demo-check: accepted for the demo",
        "expires_in_days": 7,
        "actor": "demo-check",
    }
    call(base, f"/api/risks/{open_ids[0]}/suppress", token, body)
    return open_ids[0]


SKIPPED = None
NOT_WRITTEN = (
    SKIPPED,
    "suppressed risk not checked: none is suppressed yet, and suppressing one "
    "needs --write (only for a daemon that is thrown away)",
)


def suppression(base, token, star, write):
    """The suppressed-risk line. With `write`, suppresses one risk when none is yet."""
    if star["counts"]["risks_suppressed"] == 0:
        if not write:
            return NOT_WRITTEN
        if suppress_one(base, token) is None:
            return False, "no open risk to suppress and none suppressed"
        star = call(base, "/api/starmap?env=demo", token)
    count = star["counts"]["risks_suppressed"]
    dimmed = [n for n in star["nodes"] if n["risks"]["suppressed"] > 0]
    holds = count >= 1 and bool(dimmed)
    return holds, f"{count} suppressed risks on {len(dimmed)} nodes (at least 1)"


# What a daemon that is absent, or one that answers something other than
# the documented JSON, raises somewhere in the checks.
UNEXPECTED = (
    urllib.error.URLError,
    OSError,
    ValueError,
    LookupError,
    TypeError,
    AttributeError,
)
MARK = {True: "ok  ", False: "FAIL", SKIPPED: "skip"}


def checked(base, token, wait_s, write, extras):
    """Every line of the check: (holds, text), `holds` None when skipped."""
    star, lines = settled_map(base, token, wait_s, extras)
    if all(holds for holds, _ in lines):
        lines.append(suppression(base, token, star, write))
    return lines


def main():
    parser = argparse.ArgumentParser(
        description="Star Map step 1 assertions for the demo."
    )
    parser.add_argument(
        "url", help="base URL of the daemon, e.g. http://127.0.0.1:14318"
    )
    parser.add_argument(
        "--wait", type=float, default=60.0, help="seconds to wait for telemetry"
    )
    parser.add_argument(
        "--write",
        action="store_true",
        help="suppress one open risk when none is suppressed yet (not undone)",
    )
    parser.add_argument(
        "--ext-peers",
        action="store_true",
        help="the map must show the database of the demo app as an external peer",
    )
    parser.add_argument(
        "--hosts",
        action="store_true",
        help="the map must show a live host that the demo app runs on",
    )
    parser.add_argument(
        "--topology",
        metavar="FILE",
        help="the map must show every service and dependency of this topology file",
    )
    args = parser.parse_args()
    base = args.url.rstrip("/")
    token = os.environ.get("STARMAP_TOKEN", "")
    asked = ((ext_peers, args.ext_peers), (hosts, args.hosts))
    extras = [lines_of for lines_of, wanted in asked if wanted]
    try:
        if args.topology:
            extras.append(topology(args.topology, base, token))
        lines = checked(base, token, args.wait, args.write, extras)
    except UNEXPECTED as error:
        print(f"FAIL star map: {base} did not answer as expected: {error!r}")
        return 1
    for holds, text in lines:
        print(f"{MARK[holds]} star map: {text}")
    return 1 if any(holds is False for holds, _ in lines) else 0


if __name__ == "__main__":
    sys.exit(main())

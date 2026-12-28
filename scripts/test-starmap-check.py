#!/usr/bin/env python3
"""Hermetic checks of scripts/starmap-check.py against a fake daemon, and of
scripts/demo-check.sh (the clean start, the seed, the sweep, the examples,
the DR check, the demo GameDay and the Star Map part) against a fake
`docker` and a stand-in for scripts/demo-up.sh."""

import importlib.util
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path

SCRIPT = Path(__file__).with_name("starmap-check.py")
# The topology file the seed of the web UI demo sends its daemon.
DEMO_TOPOLOGY = Path(__file__).parent.parent / "demo" / "kronika" / "topology.toml"
DEMO_CHECK = Path(__file__).with_name("demo-check.sh")
JOURNAL_CHECK = Path(__file__).with_name("check-proof-journals.py")
JOURNAL_READER = Path(__file__).parent.parent / "labs/kit/labkit/journal_reader.py"
DR_CHECK = Path(__file__).with_name("dr-check.py")
INCIDENT_CHECK = Path(__file__).with_name("incident-check.py")
CONNECTOR_CHECK = Path(__file__).with_name("connector-check.py")
SEED_CHECK = Path(__file__).with_name("seed-check.py")
SLO_DORA_CHECK = Path(__file__).with_name("slo-dora-check.py")
STACK_RUN = Path(__file__).with_name("stack_run.py")
COMPOSE_FILE = Path(__file__).parent.parent / "docker" / "docker-compose.kronika.yml"
# The compose file that made the collector of the demo send to a second
# Krönika while the check ran. The one stack has no use for it.
CHECK_OVERLAY = (
    Path(__file__).parent.parent / "docker" / "docker-compose.demo-check.yml"
)
# The token of admin in the .env of a checkout, as scripts/demo-up.sh
# writes it.
ENV_TOKEN = "kro_env_of_the_stack_0123456789abcdef"
# The token for MCP of demo-tour, as the fake docker reads it from labs.
TOUR_TOKEN = "kro_of_demo_tour_for_the_tests"
# The container of the seed of the stack, as `compose ps -aq seed` names it.
SEED_ID = "c0ffee5eed"
# Records each call (arguments and the Krönika and daemon variables) and
# plays what demo-check.sh asks of Docker. `compose ps -aq seed` names the
# container of the seed (FAKE_SEED_ID), `wait` of it prints FAKE_SEED_EXIT,
# and `cp` of its journals copies the journals of FAKE_JOURNALS/seed to the
# directory it names. `exec cat` of a journal prints the one of that name
# in the directory of FAKE_JOURNALS that stands for its directory in the
# container: sweep for the one where the warm-up writes, and gameday for the
# directory the demo GameDay runs in.
# A run in the demo takes FAKE_RUN_SECONDS and exits FAKE_RUN_EXIT. Every
# container it is asked about is healthy.
FAKE_DOCKER = r"""
import json, os, shutil, sys, time
from pathlib import Path
args = sys.argv[1:]
in_container = {"/tmp/demo-warm-up": "sweep", "/tmp/demo-check-gameday": "gameday"}
kept = ("KRONIKA_", "TUMULT_DAEMON_")
env = {k: v for k, v in os.environ.items() if k.startswith(kept)}
with open(os.environ["FAKE_DOCKER_RECORD"], "a") as out:
    out.write(json.dumps({"args": args, "env": env}) + "\n")
journals = Path(os.environ["FAKE_JOURNALS"])
seed = os.environ["FAKE_SEED_ID"]
if args[:1] == ["inspect"]:
    print("healthy")
    sys.exit(0)
if args[-3:] == ["ps", "-aq", "seed"]:
    print(seed)
    sys.exit(0)
if args == ["wait", seed]:
    print(os.environ.get("FAKE_SEED_EXIT", "0"))
    sys.exit(0)
if args[:2] == ["cp", f"{seed}:/tmp/journals/."]:
    for journal in (journals / "seed").iterdir():
        shutil.copy(journal, args[2])
    sys.exit(0)
if args[-3:] == ["labs", "cat", "/lab-daemon/demo-tour.token"]:
    token = os.environ.get("FAKE_TOUR_TOKEN", "kro_of_demo_tour_for_the_tests")
    print(token)
    sys.exit(0 if token else 1)
if args[-5:] == ["docker-proxy", "python", "-B", "/proxy.py", "--status"]:
    print(os.environ.get("FAKE_PROXY_ROW", "docker-proxy: up"))
    sys.exit(int(os.environ.get("FAKE_PROXY_EXIT", "0")))
if "exec" in args and "clickhouse" in args:
    asks_runs = "tumult.run" in args[-1]
    name, count = ("RUNS", "8") if asks_runs else ("SPANS", "42")
    print(os.environ.get(f"FAKE_SIGNOZ_{name}", count))
    sys.exit(0)
if "exec" in args and "cat" in args:
    path = Path(args[-1])
    if str(path.parent) not in in_container:
        sys.exit(1)
    wanted = journals / in_container[str(path.parent)] / path.name
    if not wanted.is_file():
        sys.exit(1)
    sys.stdout.write(wanted.read_text())
if "exec" in args and "run" in args:
    time.sleep(float(os.environ.get("FAKE_RUN_SECONDS", "0")))
    print("Status: " + os.environ.get("FAKE_RUN_EXIT", "0"))
    sys.exit(int(os.environ.get("FAKE_RUN_EXIT", "0")))
if "exec" in args and "tumult gameday run" in args[-1]:
    print("GameDay score: 0.81\n  Recovery:         0.75")
    sys.exit(int(os.environ.get("FAKE_RUN_EXIT", "0")))
if "logs" in args:
    print("ResourceSpans")
"""

# Stands in for scripts/stack_run.py, which asks for a run, approves it and
# keeps its evidence. It adds its arguments and both tokens to the record of
# the fake docker, so its place among the calls shows. It takes
# FAKE_RUN_SECONDS, and gives the journal of FAKE_JOURNALS/sweep with the
# name of the experiment; from its second time on the one with `.again` after
# its name, if there is one. With no journal the run failed.
FAKE_STACK_RUN = r"""
import json, os, shutil, sys, time
from pathlib import Path
args = sys.argv[1:]
given = dict(zip(args[1::2], args[2::2]))
kept = {k: os.environ.get(k) for k in ("TUMULT_DAEMON_TOKEN", "MCP_TOKEN")}
record = os.environ["FAKE_DOCKER_RECORD"]
with open(record, "a") as out:
    out.write(json.dumps({"args": ["stack_run.py", *args], "env": kept}) + "\n")
time.sleep(float(os.environ.get("FAKE_RUN_SECONDS", "0")))
name = Path(given["--journal"]).name
wanted = Path(os.environ["FAKE_JOURNALS"]) / "sweep" / name
again = wanted.with_name(name + ".again")
with open(record) as lines:
    asked = [line for line in lines if json.loads(line)["args"][1:] == args]
if len(asked) > 1 and again.is_file():
    wanted = again
if not wanted.is_file():
    print(f"FAIL {name}: the daemon refuses the run: no reason of the stand-in")
    sys.exit(1)
print("ok   demo-tour asked for the run and admin, another user, approved it")
shutil.copy(wanted, given["--journal"])
print("Status: completed")
"""

# Stands in for scripts/dr-check.py: keeps its arguments and the token it
# was given in FAKE_DR_RECORD, and prints FAKE_DR_LINE.
FAKE_DR_CHECK = r"""
import json, os, sys
asked = {"args": sys.argv[1:], "token": os.environ.get("TUMULT_DAEMON_TOKEN")}
with open(os.environ["FAKE_DR_RECORD"], "a") as out:
    out.write(json.dumps(asked) + "\n")
line = os.environ.get("FAKE_DR_LINE", "ok   dr: the stand-in holds")
print(line)
sys.exit(0 if line.startswith("ok") else 1)
"""

# Stands in for scripts/incident-check.py: keeps its arguments and the
# token it was given in FAKE_INCIDENT_RECORD, and prints FAKE_INCIDENT_LINE.
FAKE_INCIDENT_CHECK = r"""
import json, os, sys
asked = {"args": sys.argv[1:], "token": os.environ.get("TUMULT_DAEMON_TOKEN")}
with open(os.environ["FAKE_INCIDENT_RECORD"], "a") as out:
    out.write(json.dumps(asked) + "\n")
line = os.environ.get("FAKE_INCIDENT_LINE", "ok   incidents: the stand-in holds")
print(line)
sys.exit(0 if line.startswith("ok") else 1)
"""

# Stands in for scripts/connector-check.py: prints its arguments after
# FAKE_CONNECTOR_LINE.
FAKE_CONNECTOR_CHECK = r"""
import os, sys
line = os.environ.get("FAKE_CONNECTOR_LINE", "ok   connector: the stand-in holds")
held = os.environ.get("TUMULT_DAEMON_TOKEN") == os.environ["FAKE_CONNECTOR_TOKEN"]
print(line, *sys.argv[1:], "with its token" if held else "with no token")
sys.exit(0 if line.startswith("ok") else 1)
"""

# Stands in for scripts/seed-check.py: keeps its arguments and the token it
# was given in FAKE_SEED_CHECK_RECORD, and prints FAKE_SEED_CHECK_LINE.
FAKE_SEED_CHECK = r"""
import json, os, sys
asked = {"args": sys.argv[1:], "token": os.environ.get("TUMULT_DAEMON_TOKEN")}
with open(os.environ["FAKE_SEED_CHECK_RECORD"], "a") as out:
    out.write(json.dumps(asked) + "\n")
line = os.environ.get("FAKE_SEED_CHECK_LINE", "ok   gameday: the stand-in holds")
print(line)
sys.exit(0 if line.startswith("ok") else 1)
"""

# Stands in for scripts/slo-dora-check.py: keeps its arguments and both
# tokens it was given in FAKE_SLO_DORA_RECORD, writes the journal of the
# SLO example where --journal says (from FAKE_JOURNALS), and prints FAKE_SLO_DORA_LINES, one line per line.
FAKE_SLO_DORA_CHECK = r"""
import json, os, shutil, sys
args = sys.argv[1:]
asked = {
    "args": args,
    "token": os.environ.get("TUMULT_DAEMON_TOKEN"),
    "mcp_token": os.environ.get("MCP_TOKEN"),
}
with open(os.environ["FAKE_SLO_DORA_RECORD"], "a") as out:
    out.write(json.dumps(asked) + "\n")
journal = os.path.join(os.environ["FAKE_JOURNALS"], "seed", "api-worker-jobs-slo.journal.toon")
shutil.copy(journal, args[args.index("--journal") + 1])
lines = os.environ.get("FAKE_SLO_DORA_LINES", "ok   slo: the stand-in holds")
print(lines)
sys.exit(1 if any(line.startswith("FAIL") for line in lines.splitlines()) else 0)
"""

# Stands in for scripts/demo-up.sh, which demo-check.sh runs with `sh`. It
# adds its arguments and the settings it was given to the record of the
# fake docker, so its place among the calls shows. With FAKE_LAUNCHER_PORT
# it moves Krönika to that port in .env, as the start does when another
# container holds 14318. It exits FAKE_LAUNCHER_EXIT.
FAKE_LAUNCHER = r"""#!/bin/sh
printf '{"args": ["demo-up.sh", "%s"], "env": {"SIGNOZ": "%s", "KRONIKA_ENTITY_EVENTS": "%s"}}\n' \
    "$*" "${SIGNOZ:-}" "${KRONIKA_ENTITY_EVENTS:-}" >> "$FAKE_DOCKER_RECORD"
if [ -n "${FAKE_LAUNCHER_PORT:-}" ]; then
    printf 'KRONIKA_HOST_HTTP_PORT=%s\n' "$FAKE_LAUNCHER_PORT" >> "$(dirname "$0")/../.env"
fi
exit "${FAKE_LAUNCHER_EXIT:-0}"
"""

COMPLETED = {
    "status": "completed",
    "hypothesis_before": True,
    "hypothesis_after": True,
    "rollbacks": 0,
    "objectives": {},
}
DEVIATED = {**COMPLETED, "status": "deviated", "hypothesis_after": False}
HALTED = {**COMPLETED, "status": "halted", "hypothesis_after": None, "rollbacks": 1}
SEED_EXPECTATIONS = {
    "one.toon": {"proof": "kronika-seed", "expect": COMPLETED},
    "two.toon": {"proof": "kronika-seed", "expect": DEVIATED},
    # The SLO example of the Tour, which demo-check asks for.
    "api-worker-jobs-slo.toon": {"proof": "demo-check", "expect": COMPLETED},
}
SWEEP_EXPECTATIONS = {
    "demo-net.toon": {"proof": "demo-check", "expect": COMPLETED},
    "demo-guard-halt.toon": {"proof": "demo-check", "expect": HALTED},
    "demo-elsewhere.toon": {"proof": "validate-only", "reason": "not in the demo"},
}
EXAMPLE_EXPECTATIONS = {
    "pg-failover.toon": {"proof": "demo-check", "expect": COMPLETED},
    "pg-load.toon": {"proof": "examples-proof", "expect": COMPLETED},
    "k8s-zone.toon": {"proof": "validate-only", "reason": "needs a cluster"},
}
# demo-check.sh runs the demo GameDay by this name.
GAMEDAY = "platform-resilience.gameday.toon"
GAMEDAY_STEPS = {
    "freeze.toon": {"proof": "demo-check", "within": GAMEDAY, "expect": COMPLETED},
    "partition.toon": {"proof": "demo-check", "within": GAMEDAY, "expect": DEVIATED},
}
GAMEDAY_SCORE = {"overall": 0.81, "recovery_compliance": 0.75}


def journal(expect):
    """The lines of a journal that the journal check reads."""
    status, rollbacks = expect["status"], expect["rollbacks"]
    after = expect["hypothesis_after"]
    after_block = " null" if after is None else f"\n  met: {json.dumps(after)}"
    undo = "  - name: undo\n    status: succeeded\n" * rollbacks
    return (
        f"status: {status}\n"
        "steady_state_before:\n  met: true\n"
        f"steady_state_after:{after_block}\n"
        f"rollback_results[{rollbacks}]:\n{undo}"
        "rollback_failures: 0\n"
    )


def record(expect):
    """A journal as one record of a GameDay journal."""
    first, *rest = journal(expect).splitlines()
    return "".join([f"  - {first}\n", *(f"    {line}\n" for line in rest)])


def gameday_definition(steps):
    """A GameDay file that runs the steps in order."""
    paths = "".join(f"  - path: {name}\n" for name in steps)
    return f"title: Platform resilience\nexperiments[{len(steps)}]:\n{paths}"


def gameday_journal(steps, score):
    """The lines of a GameDay journal: a record of each step, and the score."""
    records = "".join(record(step["expect"]) for step in steps.values())
    return (
        "title: Platform resilience\n"
        f"experiment_journals[{len(steps)}]:\n{records}"
        "load_result: null\n"
        "resilience_score:\n  pass_rate: 0.5\n"
        f"  recovery_compliance: {score['recovery_compliance']}\n"
        f"  overall: {score['overall']}\n"
    )


def node(node_id, kind, **over):
    base = {
        "id": node_id,
        "kind": kind,
        "label": node_id.split(":", 1)[-1].rsplit("/", 1)[-1],
        "gap": False,
        "evidence": {"failed": 0},
        "risks": {"open": 0, "suppressed": 0},
    }
    return {**base, **over}


def demo_map(suppressed):
    """The smallest map every structural line holds for."""
    nodes = [node("org:", "org", org_kind="org")]
    nodes += [node(f"org:team-{i}", "org", org_kind="team") for i in range(3)]
    nodes += [node(f"wl:demo/w{i}", "workload") for i in range(4)]
    nodes += [node(f"def:name/d{i}", "def") for i in range(8)]
    nodes.append(node("sys:demo/cache", "system", gap=True))
    nodes.append(
        node(
            "sys:demo/queue",
            "system",
            evidence={"failed": 1},
            risks={"open": 1 - suppressed, "suppressed": suppressed},
        )
    )
    edges = [
        {"from": "sys:demo/queue", "rel": "runs_on", "to": f"wl:demo/w{i}"}
        for i in range(4)
    ]
    edges += [
        {"from": "sys:demo/queue", "rel": "tested_by", "to": f"def:name/d{i}"}
        for i in range(8)
    ]
    # The declared topology of TOPOLOGY, which the seed of the demo sends.
    nodes += [node("svc:shop", "service"), node("svc:orders-db", "service")]
    edges.append({"from": "svc:shop", "rel": "depends_on", "to": "svc:orders-db"})
    counts = {"risks_open": 1 - suppressed, "risks_suppressed": suppressed}
    return {"nodes": nodes, "edges": edges, "counts": counts}


# A topology file of two services and one dependency: demo_map shows it.
TOPOLOGY = """\
[[service]]
name = "shop"
depends_on = ["orders-db"]

[[service]]
name = "orders-db"
"""
SERVICES_OK = "ok   star map: 2 of 2 declared services on the map"
EDGES_OK = "ok   star map: 1 of 1 declared dependencies on the map"


def starmap_check():
    """The check as a module, for what it reads from a file."""
    spec = importlib.util.spec_from_file_location("starmap_check", SCRIPT)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def without(star, node_id=None, edge=None):
    """The map with that node, or the edge between those two nodes, left out."""
    star["nodes"] = [n for n in star["nodes"] if n["id"] != node_id]
    star["edges"] = [e for e in star["edges"] if (e["from"], e["to"]) != edge]
    return star


def ext_map(
    suppressed=0, peer="orders", technology="postgresql", caller="svc:demo-app"
):
    """The demo map with an external peer of the technology, called by the
    caller (by no node when the caller is None)."""
    star = demo_map(suppressed)
    star["nodes"].append(node(f"ext:{peer}", "ext", technology=technology))
    if caller is not None:
        star["nodes"].append(node(caller, "service"))
        star["edges"].append({"from": caller, "rel": "calls", "to": f"ext:{peer}"})
    return star


def with_peer(star, peer, caller):
    """The map with one more external peer, called by the caller."""
    star["nodes"].append(node(f"ext:{peer}", "ext", technology=None))
    if not any(n["id"] == caller for n in star["nodes"]):
        star["nodes"].append(node(caller, "service"))
    star["edges"].append({"from": caller, "rel": "calls", "to": f"ext:{peer}"})
    return star


HOST = "host:4c4c4544004d"


def with_host(star, host, liveness, service):
    """The map with one more host of that liveness, which the service runs
    on (no edge when the service is None)."""
    star["nodes"].append(node(host, "host", liveness=liveness))
    if service is None:
        return star
    if not any(n["id"] == service for n in star["nodes"]):
        star["nodes"].append(node(service, "service"))
    star["edges"].append({"from": service, "rel": "runs_on", "to": host})
    return star


def host_map(suppressed=0, liveness="live", service="svc:demo-app"):
    """The map of a daemon that gets the traces of the demo and the host
    entity events of its collector: the demo map with the database of the
    demo app, and a host of that liveness that the service runs on."""
    return with_host(ext_map(suppressed), HOST, liveness, service)


class FakeDaemon:
    """Serves a star map and a risk list; a suppress request moves the risk.
    A star that is a function is called with the suppressed count; `later`
    is the star from the second read on. `tokens` holds the authorization
    header of each request to the API."""

    def __init__(self, suppressed=0, star=None, later=None):
        self.suppressed = suppressed
        self.star = star
        self.later = later
        self.reads = 0
        self.writes = []
        self.tokens = []
        daemon = self

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *args):
                pass

            def answer(self, body):
                if self.path.startswith("/api/"):
                    daemon.tokens.append(self.headers.get("Authorization"))
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.end_headers()
                self.wfile.write(json.dumps(body).encode())

            def do_GET(self):
                if self.path.startswith("/api/starmap"):
                    daemon.reads += 1
                    star = daemon.star
                    if daemon.later is not None and daemon.reads > 1:
                        star = daemon.later
                    if callable(star):
                        star = star(daemon.suppressed)
                    self.answer(star or demo_map(daemon.suppressed))
                    return
                suppression = {"reason": "accepted"} if daemon.suppressed else None
                self.answer({"risks": [{"id": "r_1", "suppression": suppression}]})

            def do_POST(self):
                length = int(self.headers.get("Content-Length", "0"))
                daemon.writes.append((self.path, json.loads(self.rfile.read(length))))
                daemon.suppressed = 1
                self.answer({"ok": True})

        self.server = HTTPServer(("127.0.0.1", 0), Handler)
        self.url = f"http://127.0.0.1:{self.server.server_address[1]}"
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)

    def __enter__(self):
        self.thread.start()
        return self

    def __exit__(self, *exc):
        self.server.shutdown()
        self.server.server_close()
        self.thread.join()


def check(daemon, *flags, wait="0"):
    return subprocess.run(
        [sys.executable, str(SCRIPT), daemon.url, "--wait", wait, *flags],
        capture_output=True,
        text=True,
        timeout=60,
        check=False,
    )


PEER_OK = (
    "ok   star map: 1 external peers of technology postgresql called by a "
    "service (at least 1) ['ext:orders']"
)
NO_PEER = (
    "FAIL star map: 0 external peers of technology postgresql called by a "
    "service (at least 1)"
)
RUNNER_OK = (
    "ok   star map: no external peer called by the runner or named after a "
    "system it tests"
)
RUNNER_FAIL = (
    "FAIL star map: no external peer called by the runner or named after a "
    "system it tests"
)
RUST_STARMAP = SCRIPT.parent.parent / "tumult-api" / "src" / "handlers" / "starmap.rs"


class ExternalPeerCheckTests(unittest.TestCase):
    def test_the_database_of_the_demo_app_is_a_peer_and_the_runner_calls_none(self):
        with FakeDaemon(star=ext_map()) as daemon:
            result = check(daemon, "--ext-peers")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        lines = result.stdout.splitlines()
        self.assertIn(PEER_OK, lines)
        self.assertIn(RUNNER_OK, lines)
        self.assertEqual(sum(line.startswith("ok  ") for line in lines), 9, lines)

    def test_without_the_flag_no_peer_is_asked_for(self):
        # A guard: a map with no peer passes, as before.
        with FakeDaemon() as daemon:
            result = check(daemon)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertNotIn("external peer", result.stdout)

    def test_a_map_without_a_postgresql_peer_of_a_service_fails(self):
        maps = {
            "no peer": demo_map(0),
            "another technology": ext_map(technology="mysql"),
            "no technology": ext_map(technology=None),
            "called by no one": ext_map(caller=None),
            "called by a system": ext_map(caller="sys:demo/queue"),
        }
        for name, star in maps.items():
            with self.subTest(name), FakeDaemon(star=star) as daemon:
                result = check(daemon, "--ext-peers")
            self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
            self.assertIn(NO_PEER, result.stdout.splitlines())

    def test_a_peer_called_by_the_runner_fails(self):
        for runner in ("svc:tumult", "svc:tumult-mcp", "svc:tumultd"):
            with self.subTest(runner):
                star = with_peer(ext_map(), "demo-sshd", runner)
                with FakeDaemon(star=star) as daemon:
                    result = check(daemon, "--ext-peers")
                self.assertEqual(result.returncode, 1, result.stdout)
                self.assertIn(f"{RUNNER_FAIL} ['ext:demo-sshd']", result.stdout)
                self.assertIn(PEER_OK, result.stdout.splitlines())

    def test_a_peer_of_the_runner_alone_is_not_the_database_of_the_demo(self):
        with FakeDaemon(star=ext_map(caller="svc:tumult-mcp")) as daemon:
            result = check(daemon, "--ext-peers")
        self.assertEqual(result.returncode, 1, result.stdout)
        self.assertIn(NO_PEER, result.stdout.splitlines())
        self.assertIn(f"{RUNNER_FAIL} ['ext:orders']", result.stdout)

    def test_a_peer_named_after_a_system_the_runner_tests_fails(self):
        # sys:demo/queue has tested_by edges in the demo map.
        star = with_peer(ext_map(), "queue", "svc:demo-app")
        with FakeDaemon(star=star) as daemon:
            result = check(daemon, "--ext-peers")
        self.assertEqual(result.returncode, 1, result.stdout)
        self.assertIn(f"{RUNNER_FAIL} ['ext:queue']", result.stdout)

    def test_the_map_is_read_again_until_the_peer_shows(self):
        with FakeDaemon(star=demo_map(0), later=ext_map()) as daemon:
            result = check(daemon, "--ext-peers", wait="30")
            reads = daemon.reads
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn(PEER_OK, result.stdout.splitlines())
        self.assertGreaterEqual(reads, 2)

    def test_the_runner_names_are_the_ones_the_star_map_leaves_out(self):
        rust = re.search(
            r"const RUNNER_SERVICES: &\[&str\] = &\[([^\]]*)\];",
            RUST_STARMAP.read_text(),
        )
        self.assertIsNotNone(rust, "RUNNER_SERVICES in the Star Map handler")
        python = re.search(r"^RUNNERS = \(([^)]*)\)$", SCRIPT.read_text(), re.M)
        self.assertIsNotNone(python, "RUNNERS in starmap-check.py")
        self.assertEqual(
            re.findall(r'"([^"]+)"', rust[1]), re.findall(r'"([^"]+)"', python[1])
        )


LIVE_HOST_OK = f"ok   star map: 1 hosts with liveness live (at least 1) ['{HOST}']"
NO_LIVE_HOST = "FAIL star map: 0 hosts with liveness live (at least 1)"
APP_HOST_OK = (
    f"ok   star map: 1 live hosts that svc:demo-app runs on (at least 1) ['{HOST}']"
)
NO_APP_HOST = "FAIL star map: 0 live hosts that svc:demo-app runs on (at least 1)"


class HostCheckTests(unittest.TestCase):
    def test_a_live_host_that_the_demo_app_runs_on_holds(self):
        with FakeDaemon(star=host_map()) as daemon:
            result = check(daemon, "--hosts")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        lines = result.stdout.splitlines()
        self.assertIn(LIVE_HOST_OK, lines)
        self.assertIn(APP_HOST_OK, lines)
        self.assertEqual(sum(line.startswith("ok  ") for line in lines), 9, lines)

    def test_without_the_flag_no_host_is_asked_for(self):
        # A guard: a map with no host passes, as before.
        with FakeDaemon() as daemon:
            result = check(daemon)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertNotIn("host", result.stdout)

    def test_a_map_without_a_live_host_that_the_demo_app_runs_on_fails(self):
        expired_and_live = with_host(
            host_map(liveness="expired"), "host:other", "live", None
        )
        maps = {
            "no host": (demo_map(0), NO_LIVE_HOST),
            "an expired host": (host_map(liveness="expired"), NO_LIVE_HOST),
            "a gone host": (host_map(liveness="gone"), NO_LIVE_HOST),
            "a host with no liveness": (host_map(liveness=None), NO_LIVE_HOST),
            "a live host nothing runs on": (host_map(service=None), LIVE_HOST_OK),
            "a live host of the runner only": (
                host_map(service="svc:tumult-mcp"),
                LIVE_HOST_OK,
            ),
            "the demo app on an expired host only": (
                expired_and_live,
                "ok   star map: 1 hosts with liveness live (at least 1) ['host:other']",
            ),
        }
        for name, (star, first) in maps.items():
            with self.subTest(name), FakeDaemon(star=star) as daemon:
                result = check(daemon, "--hosts")
            self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
            lines = result.stdout.splitlines()
            self.assertIn(first, lines)
            self.assertIn(NO_APP_HOST, lines)

    def test_the_map_is_read_again_until_the_host_shows(self):
        with FakeDaemon(star=demo_map(0), later=host_map()) as daemon:
            result = check(daemon, "--hosts", wait="30")
            reads = daemon.reads
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn(APP_HOST_OK, result.stdout.splitlines())
        self.assertGreaterEqual(reads, 2)

    def test_the_hosts_and_the_peers_are_asked_for_together(self):
        with FakeDaemon(star=host_map()) as daemon:
            result = check(daemon, "--ext-peers", "--hosts")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        lines = result.stdout.splitlines()
        self.assertIn(PEER_OK, lines)
        self.assertIn(APP_HOST_OK, lines)
        self.assertEqual(sum(line.startswith("ok  ") for line in lines), 11, lines)


class TopologyCheckTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.file = Path(directory.name) / "topology.toml"
        self.file.write_text(TOPOLOGY)

    def test_a_map_with_every_declared_service_and_dependency_holds(self):
        with FakeDaemon() as daemon:
            result = check(daemon, "--topology", str(self.file))
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        lines = result.stdout.splitlines()
        self.assertIn(SERVICES_OK, lines)
        self.assertIn(EDGES_OK, lines)

    def test_without_the_flag_no_topology_is_asked_for(self):
        star = without(demo_map(0), "svc:shop", ("svc:shop", "svc:orders-db"))
        with FakeDaemon(star=star) as daemon:
            result = check(daemon)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertNotIn("declared", result.stdout)

    def test_a_declared_service_that_is_not_on_the_map_fails(self):
        with FakeDaemon(star=without(demo_map(0), "svc:shop")) as daemon:
            result = check(daemon, "--topology", str(self.file))
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn(
            "FAIL star map: 1 of 2 declared services on the map ['svc:shop']",
            result.stdout.splitlines(),
        )

    def test_a_declared_dependency_that_is_not_on_the_map_fails(self):
        star = without(demo_map(0), edge=("svc:shop", "svc:orders-db"))
        with FakeDaemon(star=star) as daemon:
            result = check(daemon, "--topology", str(self.file))
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        lines = result.stdout.splitlines()
        self.assertIn(SERVICES_OK, lines)
        self.assertIn(
            "FAIL star map: 0 of 1 declared dependencies on the map "
            "['svc:shop -> svc:orders-db']",
            lines,
        )

    def test_a_calls_edge_is_not_a_declared_dependency(self):
        star = without(demo_map(0), edge=("svc:shop", "svc:orders-db"))
        star["edges"].append(
            {"from": "svc:shop", "rel": "calls", "to": "svc:orders-db"}
        )
        with FakeDaemon(star=star) as daemon:
            result = check(daemon, "--topology", str(self.file))
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)

    def test_a_topology_file_that_is_not_there_is_one_clear_failure(self):
        with FakeDaemon() as daemon:
            result = check(daemon, "--topology", str(self.file) + ".absent")
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertEqual(len(result.stdout.splitlines()), 1, result.stdout)
        self.assertIn("did not answer as expected", result.stdout)

    def test_the_file_the_seed_sends_is_one_this_check_reads(self):
        services, edges = starmap_check().declared(DEMO_TOPOLOGY)
        self.assertIn("svc:demo-postgres", services)
        self.assertIn(("svc:demo-app", "svc:demo-postgres"), edges)


class StarMapCheckTests(unittest.TestCase):
    def test_without_write_nothing_is_suppressed_and_the_output_says_so(self):
        with FakeDaemon() as daemon:
            result = check(daemon)
            self.assertEqual(daemon.writes, [])
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        lines = result.stdout.splitlines()
        self.assertEqual(
            sum(line.startswith("ok  ") for line in lines), 7, result.stdout
        )
        skipped = [line for line in lines if line.startswith("skip")]
        self.assertEqual(len(skipped), 1, result.stdout)
        self.assertIn("--write", skipped[0])
        self.assertNotIn("FAIL", result.stdout)

    def test_with_write_one_open_risk_is_suppressed(self):
        with FakeDaemon() as daemon:
            result = check(daemon, "--write")
            self.assertEqual(
                [path for path, _ in daemon.writes], ["/api/risks/r_1/suppress"]
            )
            self.assertEqual(daemon.writes[0][1]["expires_in_days"], 7)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("ok   star map: 1 suppressed risks on 1 nodes", result.stdout)
        self.assertNotIn("skip", result.stdout)

    def test_a_risk_suppressed_already_is_checked_without_a_write(self):
        for flags in ((), ("--write",)):
            with FakeDaemon(suppressed=1) as daemon:
                result = check(daemon, *flags)
                self.assertEqual(daemon.writes, [])
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertIn("ok   star map: 1 suppressed risks on 1 nodes", result.stdout)

    def test_an_unexpected_answer_is_one_clear_failure(self):
        shapes = [
            ["not", "a", "map"],
            {"nodes": ["a string"], "edges": [], "counts": {}},
            {"nodes": None, "edges": [], "counts": {}},
            {"nodes": [], "edges": [[1, 2]], "counts": {}},
            {
                "nodes": [
                    {"id": "org:", "kind": "org", "gap": False, "evidence": None}
                ],
                "edges": [],
            },
        ]
        for star in shapes:
            with FakeDaemon(star=star) as daemon:
                result = check(daemon, "--write")
                self.assertEqual(daemon.writes, [])
            self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
            self.assertEqual(result.stderr, "", "no traceback")
            lines = result.stdout.splitlines()
            self.assertEqual(len(lines), 1, result.stdout)
            self.assertTrue(lines[0].startswith("FAIL star map: "), lines[0])
            self.assertIn("did not answer as expected", lines[0])

    def test_a_daemon_that_is_not_there_is_one_clear_failure(self):
        with FakeDaemon() as daemon:
            pass
        result = check(daemon)
        self.assertEqual(result.returncode, 1)
        self.assertEqual(len(result.stdout.splitlines()), 1, result.stdout)


def compose_services(text):
    """The `image` and `container_name` values of each service, by name."""
    services, name, inside = {}, None, False
    for line in text.splitlines():
        if re.match(r"\S", line):
            inside = line.startswith("services:")
            continue
        header = re.match(r"  ([\w-]+):\s*$", line)
        if inside and header:
            name = header.group(1)
            services[name] = {"image": [], "container_name": []}
            continue
        value = re.match(r"\s+(image|container_name):\s*(.*?)\s*$", line)
        if not value:
            continue
        if not inside or name is None:
            raise AssertionError(f"outside any service: {line.strip()}")
        services[name][value.group(1)].append(value.group(2))
    return services


class KronikaComposeTests(unittest.TestCase):
    """A second copy of Krönika stays apart from the stack of a user by
    setting KRONIKA_NAME_PREFIX and KRONIKA_IMAGE. That holds only while every name that is global to the Docker host is built
    from them."""

    def test_every_container_name_and_image_follows_the_variables(self):
        services = compose_services(COMPOSE_FILE.read_text())
        # The job that opens the folder of the reports has no name of its own.
        self.assertEqual(services.pop("report-folder")["container_name"], [])
        self.assertEqual(sorted(services), ["forecastd", "report", "seed", "tumultd"])
        # The opt-in forecast sidecar is built from its own pinned image.
        images = {"forecastd": "tumult-forecastd:0.1.0"}
        for name, found in services.items():
            self.assertEqual(
                found["container_name"],
                ["${KRONIKA_NAME_PREFIX:-tumult-kronika}-" + name],
                name,
            )
            self.assertEqual(
                found["image"],
                [images.get(name, "${KRONIKA_IMAGE:-tumult-kronika:latest}")],
                name,
            )

    def test_the_seed_lets_the_host_read_each_journal(self):
        # tumult writes a journal for its owner alone, and the seed user is
        # not the user that mounted /tmp/journals.
        self.assertIn(
            'chmod a+r "/tmp/journals/$$n.journal.toon"', COMPOSE_FILE.read_text()
        )

    def test_a_fixed_name_would_be_found(self):
        text = COMPOSE_FILE.read_text()
        fixed_name = text.replace(
            "${KRONIKA_NAME_PREFIX:-tumult-kronika}-seed", "tumult-kronika-seed"
        )
        self.assertEqual(
            compose_services(fixed_name)["seed"]["container_name"],
            ["tumult-kronika-seed"],
        )
        fixed_image = text.replace(
            "image: ${KRONIKA_IMAGE:-tumult-kronika:latest}",
            "image: tumult-kronika:latest",
            1,
        )
        self.assertEqual(
            compose_services(fixed_image)["tumultd"]["image"],
            ["tumult-kronika:latest"],
        )


class Checkout:
    """A copy of the scripts under a path with a space, the .env that
    scripts/demo-up.sh writes, a fake `docker` and a stand-in for
    scripts/demo-up.sh. `name` names the folder of the copy."""

    def __init__(self, directory, name="a checkout"):
        self.root = Path(directory) / name
        (self.root / "scripts").mkdir(parents=True)
        # What the seed of the stack sends its daemon; the fake daemon shows it.
        (self.root / "demo" / "kronika").mkdir(parents=True)
        (self.root / "demo" / "kronika" / "topology.toml").write_text(TOPOLOGY)
        for script in (DEMO_CHECK, SCRIPT, JOURNAL_CHECK):
            shutil.copy(script, self.root / "scripts" / script.name)
        (self.root / "scripts" / "demo-up.sh").write_text(FAKE_LAUNCHER)
        # The .env of the start. Krönika is on port 1, where nothing
        # listens: a check that asks a Krönika the test did not give it
        # fails at once, and never reaches a stack of this machine.
        self.env_file = self.root / ".env"
        self.env_file.write_text(
            f"KRONIKA_BOOTSTRAP_TOKEN={ENV_TOKEN}\nKRONIKA_HOST_HTTP_PORT=1\n"
            "TUMULT_MCP_DAEMON_TOKEN=kro_of_demo_mcp\n"
        )
        # The journal check reads journals with the reader the labs share.
        reader = self.root / JOURNAL_READER.relative_to(JOURNAL_CHECK.parents[1])
        reader.parent.mkdir(parents=True)
        shutil.copy(JOURNAL_READER, reader)
        # scripts/test-stack-run.py checks the script itself.
        (self.root / "scripts" / STACK_RUN.name).write_text(FAKE_STACK_RUN)
        # scripts/test-dr-check.py checks the DR check itself.
        (self.root / "scripts" / DR_CHECK.name).write_text(FAKE_DR_CHECK)
        self.dr_record = Path(directory) / "dr-calls"
        self.dr_record.write_text("")
        # scripts/test-incident-check.py checks the incident check itself.
        (self.root / "scripts" / INCIDENT_CHECK.name).write_text(FAKE_INCIDENT_CHECK)
        self.incident_record = Path(directory) / "incident-calls"
        self.incident_record.write_text("")
        # scripts/test-connector-check.py checks the connector check itself.
        connector_check = self.root / "scripts" / CONNECTOR_CHECK.name
        connector_check.write_text(FAKE_CONNECTOR_CHECK)
        # scripts/test-demo-seed.py checks the check of the seed itself.
        (self.root / "scripts" / SEED_CHECK.name).write_text(FAKE_SEED_CHECK)
        self.seed_check_record = Path(directory) / "seed-check-calls"
        self.seed_check_record.write_text("")
        # scripts/test-slo-dora-check.py checks the SLO walk itself.
        (self.root / "scripts" / SLO_DORA_CHECK.name).write_text(FAKE_SLO_DORA_CHECK)
        self.slo_dora_record = Path(directory) / "slo-dora-calls"
        self.slo_dora_record.write_text("")
        # What the fake docker hands out: journals that are as expected.
        self.journals = Path(directory) / "journals"
        self.expect("demo/kronika/experiments", "seed", SEED_EXPECTATIONS)
        self.expect("demo/experiments", "sweep", SWEEP_EXPECTATIONS)
        # The stand-in of stack_run.py gives both from one directory.
        self.expect("examples", "sweep", EXAMPLE_EXPECTATIONS)
        self.expect_gameday(GAMEDAY_STEPS, GAMEDAY_SCORE)
        self.bin = Path(directory) / "bin"
        self.bin.mkdir()
        docker = self.bin / "docker"
        docker.write_text(f"#!{sys.executable}\n{FAKE_DOCKER}")
        docker.chmod(0o755)
        self.record = Path(directory) / "docker-calls"
        self.record.write_text("")
        # The TMPDIR of demo-check.sh: never the host's own /tmp.
        self.tmp = Path(directory) / "tmp"
        self.tmp.mkdir()

    def expect(self, directory, kind, experiments):
        """Write an expectations file, and a journal for each `expect` in it."""
        (self.root / directory).mkdir(parents=True)
        (self.root / directory / "expectations.json").write_text(
            json.dumps({"experiments": experiments})
        )
        (self.journals / kind).mkdir(parents=True, exist_ok=True)
        for name, entry in experiments.items():
            if "expect" in entry:
                self.journal(kind, name).write_text(journal(entry["expect"]))

    def expect_gameday(self, steps, score):
        """Write the expectations and the file of the demo GameDay, and the
        journal of its run."""
        directory = self.root / "demo" / "kronika" / "gamedays"
        directory.mkdir(parents=True)
        expect = {"load_result": False, "score": score}
        gamedays = {GAMEDAY: {"proof": "demo-check", "expect": expect}}
        (directory / "expectations.json").write_text(
            json.dumps({"experiments": steps, "gamedays": gamedays})
        )
        (directory / GAMEDAY).write_text(gameday_definition(steps))
        (self.journals / "gameday").mkdir()
        self.journal("gameday", GAMEDAY).write_text(gameday_journal(steps, score))

    def journal(self, kind, name):
        """Where the fake docker keeps the journal of one experiment."""
        stem = name.removesuffix(".toon")
        return self.journals / kind / f"{stem}.journal.toon"

    def replace_checker(self, body):
        """Stand a script that only does `body` in for starmap-check.py."""
        (self.root / "scripts" / SCRIPT.name).write_text(body)

    def env(self, **over):
        env = {
            k: v
            for k, v in os.environ.items()
            if not k.startswith(("KRONIKA_", "STARMAP_", "FAKE_", "TUMULT_MCP_"))
        }
        for name in ("COMPOSE_DEMO", "SIGNOZ"):
            env.pop(name, None)
        env["PATH"] = f"{self.bin}{os.pathsep}{env['PATH']}"
        env["FAKE_DOCKER_RECORD"] = str(self.record)
        env["FAKE_DR_RECORD"] = str(self.dr_record)
        env["FAKE_INCIDENT_RECORD"] = str(self.incident_record)
        env["FAKE_CONNECTOR_TOKEN"] = ENV_TOKEN
        env["FAKE_SEED_CHECK_RECORD"] = str(self.seed_check_record)
        env["FAKE_SLO_DORA_RECORD"] = str(self.slo_dora_record)
        env["FAKE_JOURNALS"] = str(self.journals)
        env["FAKE_SEED_ID"] = SEED_ID
        env["STARMAP_WAIT"] = "0"
        env["SIGNOZ_WAIT"] = "0"
        env["TMPDIR"] = str(self.tmp)
        return {**env, **over}

    def start(self, *arguments, **over):
        return subprocess.Popen(
            ["bash", str(self.root / "scripts" / "demo-check.sh"), *arguments],
            env=self.env(**over),
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
        )

    def ended(self, *arguments, **over):
        """Run demo-check.sh to its end: its exit status and its output."""
        process = self.start(*arguments, **over)
        output, _ = process.communicate(timeout=120)
        return process.returncode, output

    def full(self, daemon, *arguments, **over):
        """Run the full check on the stack, whose Krönika is the fake daemon.
        It waits for no container unless `arguments` leave out --no-wait."""
        port = daemon.url.rsplit(":", 1)[1]
        settings = {
            "COMPOSE_DEMO": "docker compose -f demo.yml",
            "COLLECTOR_METRICS_URL": f"{daemon.url}/metrics",
            "KRONIKA_HOST_HTTP_PORT": port,
            **over,
        }
        return self.ended("--mode", "full", *(arguments or ("--no-wait",)), **settings)

    def calls(self):
        """Each call of docker and of the stand-in of demo-up.sh, in order."""
        return [json.loads(line) for line in self.record.read_text().splitlines()]

    def docker_calls(self):
        """The calls of docker alone."""
        others = (["demo-up.sh"], ["stack_run.py"])
        return [c for c in self.calls() if c["args"][:1] not in others]

    def asked(self):
        """The options of each run that the check asked for, in order, with
        the tokens it gave."""
        calls = [c for c in self.calls() if c["args"][:1] == ["stack_run.py"]]
        return [{**flags(c["args"][1:]), **c["env"]} for c in calls]

    def dr_calls(self):
        """Each call of the DR check: its arguments and its token."""
        lines = self.dr_record.read_text().splitlines()
        return [json.loads(line) for line in lines]

    def incident_calls(self):
        """Each call of the incident check: its arguments and its token."""
        lines = self.incident_record.read_text().splitlines()
        return [json.loads(line) for line in lines]

    def seed_check_calls(self):
        """Each call of the check of the seed: its arguments and its token."""
        lines = self.seed_check_record.read_text().splitlines()
        return [json.loads(line) for line in lines]

    def slo_dora_calls(self):
        """Each call of the SLO walk: its arguments and its tokens."""
        lines = self.slo_dora_record.read_text().splitlines()
        return [json.loads(line) for line in lines]

    def left_behind(self):
        """What demo-check.sh made in its TMPDIR and did not remove."""
        return list(self.tmp.iterdir())

    def runs(self, directory="/demo/experiments"):
        """Each experiment of `directory` that the check asked for, in order."""
        paths = [asked["--experiment"] for asked in self.asked()]
        return [path for path in paths if path.startswith(f"{directory}/")]

    def cli_runs(self):
        """The arguments of each `tumult run` in a container, in order."""
        return [c["args"] for c in self.docker_calls() if "tumult" in c["args"]]

    def cli_files(self):
        """The experiment of each `tumult run` in a container, in order."""
        return [args[args.index("run") + 1] for args in self.cli_runs()]


# How demo-check.sh starts the stack: scripts/demo-up.sh deletes all its
# data and starts it again.
LAUNCH = ["demo-up.sh", "--check"]
# The compose command the tests give demo-check.sh for the stack.
DEMO_COMPOSE = ["compose", "-f", "demo.yml"]
PEER_LINE = (
    "star map: 1 external peers of technology postgresql called by a service "
    "(at least 1) ['ext:orders']"
)
HOST_LINE = f"star map: 1 live hosts that svc:demo-app runs on (at least 1) ['{HOST}']"


def stack_daemon():
    """A daemon with the map of the Krönika of the stack: the seed, the
    traces of the demo app and the host it runs on."""
    return FakeDaemon(star=host_map)


def port_of(daemon):
    return daemon.url.rsplit(":", 1)[1]


class DemoCheckStartTests(unittest.TestCase):
    def test_the_first_line_says_the_check_deletes_the_data_of_the_demo(self):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            status, output = checkout.full(daemon)
        self.assertEqual(status, 0, output)
        first = output.splitlines()[0]
        self.assertIn("deletes all the data of the demo stack", first)

    def test_the_stack_starts_from_nothing_before_the_check_asks_anything(self):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            status, output = checkout.full(daemon, "--mode", "full")
            calls = [c["args"] for c in checkout.calls()]
        self.assertEqual(status, 0, output)
        self.assertEqual(calls[0], LAUNCH, output)
        self.assertEqual(calls.count(LAUNCH), 1, output)
        # The health wait comes once the stack is up.
        self.assertEqual(calls[1][0], "inspect", calls[:3])
        self.assertIn("the stack started from nothing", output)

    def test_the_daemon_of_the_stack_stores_entity_events_whatever_the_caller_says(
        self,
    ):
        for given in ({}, {"KRONIKA_ENTITY_EVENTS": "off"}):
            with (
                self.subTest(given=given),
                tempfile.TemporaryDirectory() as directory,
                stack_daemon() as daemon,
            ):
                checkout = Checkout(directory)
                status, output = checkout.full(daemon, **given)
                launch = checkout.calls()[0]
            self.assertEqual(status, 0, output)
            self.assertEqual(launch["env"]["KRONIKA_ENTITY_EVENTS"], "on", output)

    def test_a_stack_that_does_not_start_is_one_failure_and_nothing_else_runs(self):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            status, output = checkout.full(daemon, FAKE_LAUNCHER_EXIT="1")
            calls = [c["args"] for c in checkout.calls()]
            reads = daemon.reads
            asked = checkout.dr_calls() + checkout.incident_calls()
            left = checkout.left_behind()
        self.assertEqual(status, 1, output)
        self.assertEqual(calls, [LAUNCH], output)
        self.assertIn("the stack did not start", output)
        self.assertIn("1 check(s) failed", output)
        self.assertEqual((reads, asked), (0, []))
        self.assertEqual(left, [])

    def test_there_is_no_second_kronika_no_network_trick_and_no_lock(self):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            status, output = checkout.full(daemon)
            calls = [c["args"] for c in checkout.docker_calls()]
            left = checkout.left_behind()
        self.assertEqual(status, 0, output)
        # Docker is asked about the containers of the stack, the seed and
        # its journals, and every compose call is one of the stack.
        self.assertLessEqual(
            {args[0] for args in calls}, {"compose", "inspect", "wait", "cp"}, calls
        )
        for args in (a for a in calls if a[0] == "compose"):
            with self.subTest(call=args):
                self.assertEqual(args[:3], DEMO_COMPOSE)
                self.assertNotIn("-p", args)
                self.assertNotIn("down", args)
                # The collector of the demo is never made again.
                self.assertFalse("up" in args and "tumult-collector" in args)
        # No lock file: one stack, and the check starts it from nothing.
        self.assertEqual(left, [])

    def test_the_pieces_of_the_second_kronika_stay_deleted(self):
        self.assertFalse(CHECK_OVERLAY.exists())
        script = DEMO_CHECK.read_text()
        for gone in (
            "tumult-demo-check-kronika",
            "network connect",
            "docker-compose.demo-check.yml",
            ".lock",
            "fcntl",
            "COMPOSE_KRONIKA",
        ):
            with self.subTest(gone=gone):
                self.assertNotIn(gone, script)

    def test_an_interrupted_check_leaves_nothing_behind(self):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            process = checkout.start(
                "--mode",
                "full",
                "--no-wait",
                COMPOSE_DEMO="docker compose -f demo.yml",
                COLLECTOR_METRICS_URL=f"{daemon.url}/metrics",
                KRONIKA_HOST_HTTP_PORT=port_of(daemon),
                FAKE_RUN_SECONDS="3",
            )
            deadline = time.monotonic() + 60
            while not checkout.runs():
                self.assertIsNone(process.poll(), "it ended and never ran")
                self.assertLess(time.monotonic(), deadline, "it never ran")
                time.sleep(0.05)
            process.send_signal(signal.SIGTERM)
            output, _ = process.communicate(timeout=60)
            left = checkout.left_behind()
        self.assertEqual(process.returncode, 143, output)
        self.assertEqual(left, [])


class DemoCheckSeedTests(unittest.TestCase):
    def test_the_seed_of_the_stack_is_judged_by_the_journals_in_its_container(self):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            status, output = checkout.full(daemon)
            calls = [c["args"] for c in checkout.calls()]
            left = checkout.left_behind()
        self.assertEqual(status, 0, output)
        listed = calls.index([*DEMO_COMPOSE, "ps", "-aq", "seed"])
        waited = calls.index(["wait", SEED_ID])
        copied = next(i for i, a in enumerate(calls) if a[0] == "cp")
        self.assertLess(calls.index(LAUNCH), listed)
        self.assertLess(listed, waited)
        self.assertLess(waited, copied)
        source, into = calls[copied][1:]
        self.assertEqual(source, f"{SEED_ID}:/tmp/journals/.")
        self.assertTrue(into.startswith(f"{checkout.tmp}/"), into)
        # The seed is judged by its journals, one line for each.
        self.assertRegex(output, r"PASS.*seed: one\.toon")
        self.assertRegex(output, r"PASS.*seed: two\.toon")
        self.assertEqual(left, [])

    def test_a_seed_journal_that_is_not_as_expected_fails_the_check(self):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            checkout.journal("seed", "two.toon").write_text(journal(COMPLETED))
            status, output = checkout.full(daemon)
            left = checkout.left_behind()
        self.assertEqual(status, 1, output)
        self.assertRegex(output, r"PASS.*seed: one\.toon")
        self.assertRegex(output, r"FAIL.*seed: two\.toon")
        self.assertIn("status: expected deviated, journal has completed", output)
        self.assertIn("1 check(s) failed", output)
        self.assertEqual(len(left), 1, output)
        self.assertIn(f"kept in {left[0]}", output)

    def test_a_seed_that_leaves_no_journal_fails_the_check(self):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            checkout.journal("seed", "one.toon").unlink()
            status, output = checkout.full(daemon)
        self.assertEqual(status, 1, output)
        self.assertIn("no journal one.journal.toon", output)

    def test_a_seed_that_ended_with_an_error_fails_the_check(self):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            status, output = checkout.full(daemon, FAKE_SEED_EXIT="3")
            calls = [c["args"] for c in checkout.calls()]
        self.assertEqual(status, 1, output)
        self.assertIn("seed: it ended with exit 3", output)
        self.assertIn("1 check(s) failed", output)
        self.assertFalse([a for a in calls if a[0] == "cp"], "no journal to judge")


class DemoCheckStarMapTests(unittest.TestCase):
    def test_the_full_check_asks_the_kronika_of_the_stack_with_the_token_of_env(self):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            status, output = checkout.full(daemon)
            writes = list(daemon.writes)
            tokens = set(daemon.tokens)
        self.assertEqual(status, 0, output)
        self.assertEqual(tokens, {f"Bearer {ENV_TOKEN}"})
        # It deleted the data of the stack, so it may write: one risk is
        # suppressed to show a suppressed one.
        self.assertEqual([path for path, _ in writes], ["/api/risks/r_1/suppress"])
        self.assertIn("1 suppressed risks on 1 nodes", output)
        # The seed sent the declared topology, the collector the traces of
        # the demo app and the host it runs on.
        self.assertIn("2 of 2 declared services on the map", output)
        self.assertIn("1 of 1 declared dependencies on the map", output)
        self.assertIn(PEER_LINE, output)
        self.assertIn(HOST_LINE, output)
        self.assertNotIn("FAIL", output)

    def test_the_port_the_start_moved_kronika_to_is_the_one_asked(self):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            status, output = checkout.ended(
                "--mode",
                "full",
                "--no-wait",
                COMPOSE_DEMO="docker compose -f demo.yml",
                COLLECTOR_METRICS_URL=f"{daemon.url}/metrics",
                FAKE_LAUNCHER_PORT=port_of(daemon),
            )
            reads = daemon.reads
            asked = checkout.dr_calls()
        self.assertEqual(status, 0, output)
        self.assertGreater(reads, 0)
        self.assertEqual(asked[0]["args"][0], f"http://127.0.0.1:{port_of(daemon)}")

    def test_a_full_check_fails_on_a_map_without_the_host_of_the_demo_app(self):
        with (
            tempfile.TemporaryDirectory() as directory,
            FakeDaemon(star=ext_map) as daemon,
        ):
            checkout = Checkout(directory)
            status, output = checkout.full(daemon)
        self.assertEqual(status, 1, output)
        self.assertIn(PEER_LINE, output)
        self.assertRegex(output, r"FAIL.*star map: 0 hosts with liveness live")
        self.assertRegex(output, r"FAIL.*star map: 0 live hosts that svc:demo-app")

    def test_starmap_only_reads_the_kronika_of_the_running_stack_and_starts_nothing(
        self,
    ):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            status, output = checkout.ended(
                "--starmap-only", KRONIKA_HOST_HTTP_PORT=port_of(daemon)
            )
            calls = checkout.calls()
            writes = list(daemon.writes)
            tokens = set(daemon.tokens)
        self.assertEqual(status, 0, output)
        self.assertEqual(calls, [], "nothing started, nothing deleted")
        self.assertEqual(writes, [])
        self.assertEqual(tokens, {f"Bearer {ENV_TOKEN}"})
        self.assertNotIn("deletes", output)
        self.assertIn("suppressed risk not checked", output)
        self.assertIn("2 of 2 declared services on the map", output)
        self.assertIn(PEER_LINE, output)
        self.assertIn(HOST_LINE, output)

    def test_a_daemon_that_is_not_its_own_is_only_read(self):
        with tempfile.TemporaryDirectory() as directory, FakeDaemon() as daemon:
            checkout = Checkout(directory)
            status, output = checkout.ended("--starmap-only", STARMAP_URL=daemon.url)
            calls = checkout.calls()
            writes = list(daemon.writes)
        self.assertEqual(status, 0, output)
        self.assertEqual(calls, [])
        self.assertEqual(writes, [])
        self.assertIn("suppressed risk not checked", output)
        # No seed of the stack sent that daemon a topology.
        self.assertNotIn("declared", output)
        self.assertNotIn("FAIL", output)

    def test_without_docker_there_is_one_clear_message(self):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            status, output = checkout.full(
                daemon, COMPOSE_DEMO="no-such-docker compose -f x"
            )
            calls = checkout.calls()
        self.assertEqual(status, 1, output)
        self.assertEqual(calls, [], "the stack is not touched")
        told = [line for line in output.splitlines() if "no-such-docker" in line]
        self.assertEqual(len(told), 1, output)
        self.assertIn("is not installed or not on PATH", told[0])
        self.assertIn("--starmap-only", told[0])
        self.assertIn("STARMAP_URL", told[0])
        self.assertNotIn("WARN", output)

    def test_a_running_daemon_is_checked_without_docker(self):
        with tempfile.TemporaryDirectory() as directory, FakeDaemon() as daemon:
            checkout = Checkout(directory)
            status, output = checkout.ended(
                "--starmap-only",
                COMPOSE_DEMO="no-such-docker compose -f x",
                STARMAP_URL=daemon.url,
            )
        self.assertEqual(status, 0, output)

    def test_a_check_that_prints_nothing_is_a_failure(self):
        with tempfile.TemporaryDirectory() as directory:
            checkout = Checkout(directory)
            checkout.replace_checker("")
            status, output = checkout.ended(
                "--starmap-only", STARMAP_URL="http://127.0.0.1:1"
            )
        self.assertEqual(status, 1, output)
        self.assertIn("the check printed nothing", output)
        self.assertIn("1 check(s) failed", output)

    def test_a_failed_line_fails_the_check_whatever_the_exit_status(self):
        with tempfile.TemporaryDirectory() as directory:
            checkout = Checkout(directory)
            checkout.replace_checker(
                'print("ok   star map: one")\nprint("FAIL star map: two")\n'
            )
            status, output = checkout.ended(
                "--starmap-only", STARMAP_URL="http://127.0.0.1:1"
            )
        self.assertEqual(status, 1, output)
        self.assertIn("star map: two", output)
        self.assertIn("1 check(s) failed", output)


class DemoCheckSweepTests(unittest.TestCase):
    def test_the_sweep_runs_what_the_expectations_give_this_proof(self):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            status, output = checkout.full(daemon)
            runs = checkout.runs()
            left = checkout.left_behind()
        self.assertEqual(status, 0, output)
        self.assertEqual(
            runs,
            [
                "/demo/experiments/demo-net.toon",
                "/demo/experiments/demo-guard-halt.toon",
                "/demo/experiments/demo-net.toon",
            ],
        )
        self.assertRegex(output, r"PASS.*demo-net\.toon")
        self.assertRegex(output, r"PASS.*demo-guard-halt\.toon")
        self.assertNotIn("FAIL", output)
        self.assertEqual(left, [])

    def test_the_first_runs_again_in_the_same_stack_and_that_run_is_judged(self):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            first = checkout.journal("sweep", "demo-net.toon")
            failed = journal({**COMPLETED, "status": "failed"})
            first.with_name(first.name + ".again").write_text(failed)
            status, output = checkout.full(daemon)
        self.assertEqual(status, 1, output)
        self.assertRegex(output, r"FAIL.*demo-net\.toon")
        self.assertIn("status: expected completed, journal has failed", output)

    def test_each_run_is_asked_for_as_the_tour_and_approved_as_admin_in_the_open(self):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            status, output = checkout.full(daemon)
            asked = checkout.asked()
            in_containers = checkout.cli_files()
        self.assertEqual(status, 0, output)
        for run in asked:
            with self.subTest(run=run["--experiment"]):
                # Two users: the one who asks, and admin who approves.
                self.assertEqual(run["MCP_TOKEN"], TOUR_TOKEN)
                self.assertEqual(run["TUMULT_DAEMON_TOKEN"], ENV_TOKEN)
                self.assertEqual(run["--mcp"], "http://127.0.0.1:3100")
                self.assertTrue(run["--definition"].startswith(str(checkout.root)))
        self.assertIn("approved by this check as admin, another user", output)
        self.assertIn("demo-tour asked for the run and admin, another user", output)
        # No run of the sweep goes past the daemon. The daemon refuses the
        # recovery drills from an agent, so a person runs them.
        self.assertTrue(asked)
        self.assertEqual(in_containers, ["/demo/examples/pg-failover.toon"])

    def test_a_run_that_is_refused_says_why(self):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            checkout.journal("sweep", "demo-net.toon").unlink()
            status, output = checkout.full(daemon)
        self.assertEqual(status, 1, output)
        self.assertIn("the daemon refuses the run: no reason of the stand-in", output)

    def test_a_stack_with_no_token_of_the_tour_asks_for_no_run(self):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            status, output = checkout.full(daemon, FAKE_TOUR_TOKEN="")
            asked = checkout.asked()
        self.assertEqual(status, 1, output)
        self.assertEqual(asked, [])
        self.assertRegex(output, r"FAIL.*labs has no /lab-daemon/demo-tour\.token")

    def test_a_journal_that_is_not_as_expected_fails_and_is_kept(self):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            failed = journal({**COMPLETED, "status": "failed"})
            checkout.journal("sweep", "demo-net.toon").write_text(failed)
            status, output = checkout.full(daemon)
            left = checkout.left_behind()
            kept = [path.name for path in left[0].glob("sweep/*")] if left else []
        self.assertEqual(status, 1, output)
        self.assertRegex(output, r"FAIL.*demo-net\.toon")
        self.assertIn("status: expected completed, journal has failed", output)
        self.assertRegex(output, r"PASS.*demo-guard-halt\.toon")
        self.assertIn("1 check(s) failed", output)
        self.assertEqual(len(left), 1, output)
        self.assertIn(f"kept in {left[0]}", output)
        self.assertIn("demo-net.journal.toon", kept)
        self.assertIn("demo-net.log", kept)

    def test_the_evidence_of_an_earlier_run_is_not_judged(self):
        # The second run of the first experiment leaves none.
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            script = checkout.root / "scripts" / STACK_RUN.name
            script.write_text(
                FAKE_STACK_RUN.replace(
                    "    wanted = again\n",
                    "    wanted = again\nif len(asked) > 1:\n    sys.exit(1)\n",
                )
            )
            status, output = checkout.full(daemon)
        self.assertEqual(status, 1, output)
        self.assertIn("no journal demo-net.journal.toon", output)

    def test_a_run_that_leaves_no_journal_fails_the_check(self):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            checkout.journal("sweep", "demo-net.toon").unlink()
            status, output = checkout.full(daemon)
        self.assertEqual(status, 1, output)
        self.assertIn("no journal demo-net.journal.toon", output)
        self.assertIn("1 check(s) failed", output)

    def test_no_expectations_file_is_one_clear_failure(self):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            (checkout.root / "demo/experiments/expectations.json").unlink()
            status, output = checkout.full(daemon)
            runs = checkout.runs()
        self.assertEqual(status, 1, output)
        self.assertEqual(runs, [])
        self.assertIn("sweep — nothing to run", output)


STANDBY_OUT = ["rm", "-sfv", "demo-postgres-standby"]
PAIR_UP = ["up", "-d", "--wait", "demo-postgres", "demo-postgres-standby"]


def example_steps(calls):
    """What the examples step did in the demo, in order: each reset of the
    PostgreSQL pair, and each run of an example."""
    steps = []
    for args in (call["args"] for call in calls):
        ran = args[args.index("run") + 1] if "tumult" in args else ""
        if args[3:] in (STANDBY_OUT, PAIR_UP):
            steps.append(" ".join(args[3:]))
        elif ran.startswith("/demo/examples/"):
            steps.append(ran)
    return steps


def kept_files(left, part):
    """The names of the files of `part` in the one directory that was kept."""
    return sorted(path.name for path in left[0].glob(f"{part}/*")) if left else []


class DemoCheckExamplesTests(unittest.TestCase):
    def test_the_examples_of_this_proof_run_each_on_a_fresh_pair(self):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            status, output = checkout.full(daemon)
            steps = example_steps(checkout.calls())
            left = checkout.left_behind()
        self.assertEqual(status, 0, output)
        reset = [" ".join(STANDBY_OUT), " ".join(PAIR_UP)]
        self.assertEqual(
            steps, [*reset, "/demo/examples/pg-failover.toon", *reset], output
        )
        self.assertRegex(output, r"PASS.*example: pg-failover\.toon")
        self.assertNotIn("FAIL", output)
        self.assertEqual(left, [])

    def test_the_rto_and_the_rpo_of_an_example_are_printed_with_their_targets(self):
        recovery = {
            "rto_target_s: 30\n  rpo_target_s: 10\n": "RTO measured 3.5 s, target 30 s;"
            " RPO measured 4.2 s, target 10 s",
            "rto_target_s: 30\n": "RTO measured 3.5 s, target 30 s",
            "rpo_target_s: 10\n": "RPO measured 4.2 s, target 10 s",
        }
        for targets, line in recovery.items():
            with self.subTest(targets=targets):
                with (
                    tempfile.TemporaryDirectory() as directory,
                    stack_daemon() as daemon,
                ):
                    checkout = Checkout(directory)
                    path = checkout.journal("sweep", "pg-failover.toon")
                    measured = "  rto_measured_s: 3.5\n  rpo_measured_s: 4.2\n"
                    objectives = f"objectives:\n  {targets}{measured}"
                    path.write_text(path.read_text() + objectives)
                    status, output = checkout.full(daemon)
                self.assertEqual(status, 0, output)
                self.assertRegex(output, rf"(?m)----  pg-failover: {line}$")

    def test_a_run_without_a_recovery_target_prints_no_recovery(self):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            status, output = checkout.full(daemon)
        self.assertEqual(status, 0, output)
        self.assertNotIn("pg-failover: R", output)

    def test_an_example_journal_that_is_not_as_expected_fails_and_is_kept(self):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            checkout.journal("sweep", "pg-failover.toon").write_text(journal(DEVIATED))
            status, output = checkout.full(daemon)
            left = checkout.left_behind()
            kept = kept_files(left, "examples")
        self.assertEqual(status, 1, output)
        self.assertRegex(output, r"FAIL.*example: pg-failover\.toon")
        self.assertIn("status: expected completed, journal has deviated", output)
        self.assertIn("1 check(s) failed", output)
        self.assertEqual(len(left), 1, output)
        self.assertIn(f"kept in {left[0]}", output)
        self.assertIn("pg-failover.journal.toon", kept)
        self.assertIn("pg-failover.log", kept)

    def test_an_example_that_leaves_no_journal_fails_the_check(self):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            checkout.journal("sweep", "pg-failover.toon").unlink()
            status, output = checkout.full(daemon)
        self.assertEqual(status, 1, output)
        self.assertRegex(output, r"FAIL.*example: pg-failover\.toon")
        self.assertIn("no journal pg-failover.journal.toon", output)
        self.assertIn("1 check(s) failed", output)


def flags(arguments):
    """The `--name value` pairs of a command line, by name."""
    return dict(zip(arguments[1::2], arguments[2::2]))


class DemoCheckDrTests(unittest.TestCase):
    def test_the_examples_run_with_the_cli_and_the_stack_is_asked_for_their_evidence(
        self,
    ):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            status, output = checkout.full(daemon)
            runs = checkout.cli_files()
            asked = checkout.dr_calls()
        self.assertEqual(status, 0, output)
        self.assertEqual(runs, ["/demo/examples/pg-failover.toon"], output)
        self.assertEqual(len(asked), 1, output)
        self.assertEqual(asked[0]["args"][0], f"http://127.0.0.1:{port_of(daemon)}")
        given = flags(asked[0]["args"])
        self.assertEqual(
            given["--expectations"],
            str(checkout.root / "examples" / "expectations.json"),
        )
        self.assertTrue(given["--journals"].startswith(f"{checkout.tmp}/"), given)
        self.assertTrue(given["--journals"].endswith("/examples"), given)
        self.assertEqual(given["--function"], "cif-0001")
        self.assertEqual(asked[0]["token"], ENV_TOKEN)
        self.assertRegex(output, r"PASS.*dr: the stand-in holds")
        self.assertNotIn("FAIL", output)

    def test_a_failed_dr_line_fails_the_check_and_keeps_the_journals(self):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            line = "FAIL dr: the stand-in does not hold"
            status, output = checkout.full(daemon, FAKE_DR_LINE=line)
            left = checkout.left_behind()
            kept = kept_files(left, "examples")
        self.assertEqual(status, 1, output)
        self.assertRegex(output, r"FAIL.*dr: the stand-in does not hold")
        self.assertIn("1 check(s) failed", output)
        self.assertEqual(len(left), 1, output)
        self.assertIn("pg-failover.journal.toon", kept)


class DemoCheckIncidentTests(unittest.TestCase):
    def test_the_full_check_asks_the_stack_for_the_seeded_incident(self):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            status, output = checkout.full(daemon, INCIDENT_WAIT="7")
            asked = checkout.incident_calls()
        self.assertEqual(status, 0, output)
        self.assertEqual(len(asked), 1, output)
        self.assertEqual(asked[0]["args"][0], f"http://127.0.0.1:{port_of(daemon)}")
        given = flags(asked[0]["args"])
        self.assertEqual(
            given["--file"],
            str(
                checkout.root / "demo" / "kronika" / "incidents" / "demo-incident.json"
            ),
        )
        self.assertEqual(given["--wait"], "7")
        self.assertEqual(asked[0]["token"], ENV_TOKEN)
        self.assertRegex(output, r"PASS.*incidents: the stand-in holds")

    def test_a_failed_incident_line_fails_the_check(self):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            line = "FAIL incidents: the stand-in does not hold"
            status, output = checkout.full(daemon, FAKE_INCIDENT_LINE=line)
        self.assertEqual(status, 1, output)
        self.assertRegex(output, r"FAIL.*incidents: the stand-in does not hold")
        self.assertIn("1 check(s) failed", output)


class DemoCheckConnectorTests(unittest.TestCase):
    def test_the_full_check_asks_what_kronika_reads_from_signoz_and_sends_there(self):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            status, output = checkout.full(daemon, CONNECTOR_WAIT="7")
        self.assertEqual(status, 0, output)
        asked = (
            f"connector: the stand-in holds http://127.0.0.1:{port_of(daemon)}"
            " --name signoz-demo --service demo-app --wait 7 with its token"
        )
        self.assertIn(asked, output)
        self.assertRegex(output, r"PASS.*SigNoz holds 8 runs that Krönika told it of")

    def test_a_connector_that_fails_or_a_signoz_without_runs_fails_the_check(self):
        for over in (
            {"FAKE_CONNECTOR_LINE": "FAIL connector: the stand-in does not hold"},
            {"FAKE_SIGNOZ_RUNS": "0"},
        ):
            with (
                self.subTest(over=over),
                tempfile.TemporaryDirectory() as directory,
                stack_daemon() as daemon,
            ):
                status, output = Checkout(directory).full(daemon, **over)
                self.assertEqual(status, 1, output)
                self.assertIn("1 check(s) failed", output)

    def test_without_signoz_there_is_no_connector_to_check(self):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            line = "FAIL connector: it was asked"
            status, output = checkout.full(
                daemon, SIGNOZ="0", FAKE_CONNECTOR_LINE=line, FAKE_SIGNOZ_RUNS="0"
            )
        self.assertEqual(status, 0, output)
        self.assertNotIn("connector:", output)


class DemoCheckSeedGameDayTests(unittest.TestCase):
    def test_the_full_check_asks_the_stack_for_the_gameday_of_the_seed(self):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            status, output = checkout.full(daemon, SEED_WAIT="7")
            asked = checkout.seed_check_calls()
        self.assertEqual(status, 0, output)
        self.assertEqual(len(asked), 1, output)
        self.assertEqual(asked[0]["args"][0], f"http://127.0.0.1:{port_of(daemon)}")
        given = flags(asked[0]["args"])
        self.assertEqual(
            given["--expectations"],
            str(checkout.root / "demo" / "kronika" / "gamedays" / "expectations.json"),
        )
        self.assertEqual(given["--wait"], "7")
        self.assertEqual(asked[0]["token"], ENV_TOKEN)
        self.assertRegex(output, r"PASS.*gameday: the stand-in holds")

    def test_a_failed_line_of_the_gameday_of_the_seed_fails_the_check(self):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            line = "FAIL gameday: the stand-in does not hold"
            status, output = checkout.full(daemon, FAKE_SEED_CHECK_LINE=line)
        self.assertEqual(status, 1, output)
        self.assertRegex(output, r"FAIL.*gameday: the stand-in does not hold")
        self.assertIn("1 check(s) failed", output)


class DemoCheckSigNozTests(unittest.TestCase):
    def full(self, **over):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            return Checkout(directory).full(daemon, **over)

    def test_the_spans_that_signoz_holds_are_shown(self):
        code, output = self.full()
        self.assertEqual(code, 0, output)
        self.assertRegex(output, r"PASS.*SigNoz holds 42 spans of demo-app")

    def test_an_empty_signoz_fails_the_check(self):
        for spans in ("0", ""):
            code, output = self.full(FAKE_SIGNOZ_SPANS=spans)
            self.assertEqual(code, 1, output)
            self.assertRegex(output, r"FAIL.*SigNoz holds no span of demo-app")

    def test_a_stack_without_signoz_is_not_asked(self):
        code, output = self.full(SIGNOZ="0", FAKE_SIGNOZ_SPANS="0")
        self.assertEqual(code, 0, output)
        self.assertNotIn("SigNoz holds", output)


class DemoCheckDockerProxyTests(unittest.TestCase):
    def test_the_full_check_shows_the_row_of_the_docker_proxy(self):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            code, output = Checkout(directory).full(daemon)
        self.assertEqual(code, 0, output)
        self.assertRegex(output, r"PASS\S*  docker-proxy: up\n")

    def test_a_docker_proxy_that_misses_its_slo_fails_the_check(self):
        row = "docker-proxy: up; 1 of 2 calls answered (50.0 %, SLO 99 %, missed)"
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            code, output = Checkout(directory).full(
                daemon, FAKE_PROXY_ROW=row, FAKE_PROXY_EXIT="1"
            )
        self.assertEqual(code, 1, output)
        self.assertRegex(output, r"FAIL\S*  " + re.escape(row))


class DemoCheckSloDoraTests(unittest.TestCase):
    def test_the_full_check_walks_the_tour_step_and_judges_its_journal(self):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            status, output = checkout.full(daemon, SLO_DORA_WAIT="9")
            asked = checkout.slo_dora_calls()
        self.assertEqual(status, 0, output)
        self.assertEqual(len(asked), 1, output)
        self.assertEqual(asked[0]["args"][0], f"http://127.0.0.1:{port_of(daemon)}")
        given = flags(asked[0]["args"])
        self.assertEqual(given["--mcp"], "http://127.0.0.1:3100")
        self.assertEqual(given["--wait"], "9")
        self.assertTrue(given["--journal"].startswith(f"{checkout.tmp}/"), given)
        self.assertTrue(
            given["--journal"].endswith("/slo/api-worker-jobs-slo.journal.toon"), given
        )
        self.assertEqual(asked[0]["token"], ENV_TOKEN)
        # The token for MCP that lab-setup made for demo-tour.
        self.assertEqual(asked[0]["mcp_token"], TOUR_TOKEN)
        self.assertRegex(output, r"PASS.*slo: the stand-in holds")
        self.assertRegex(output, r"PASS.*slo: journal api-worker-jobs-slo\.toon")

    def test_the_walk_never_takes_a_shared_token_of_tumult_mcp(self):
        # A shared token only reads, and the walk starts a run. The .env of a
        # start before 3.1.2 still has one.
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            with checkout.env_file.open("a") as env:
                env.write("TUMULT_MCP_TOKEN=a-shared-token\n")
            status, output = checkout.full(daemon, TUMULT_MCP_TOKEN="another")
            asked = checkout.slo_dora_calls()
        self.assertEqual(status, 0, output)
        self.assertEqual(asked[0]["mcp_token"], TOUR_TOKEN)

    def test_the_token_of_the_tour_is_in_no_output_and_no_argument(self):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            status, output = checkout.full(daemon)
            asked = checkout.slo_dora_calls()
        self.assertEqual(status, 0, output)
        self.assertNotIn(TOUR_TOKEN, output)
        self.assertNotIn(TOUR_TOKEN, " ".join(asked[0]["args"]))

    def test_a_stack_with_no_token_of_the_tour_fails_the_walk_and_says_where_to_look(
        self,
    ):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            status, output = checkout.full(daemon, FAKE_TOUR_TOKEN="")
            asked = checkout.slo_dora_calls()
        self.assertNotEqual(status, 0, output)
        # The walk asks tumult-mcp nothing.
        self.assertEqual(asked, [])
        self.assertRegex(
            output,
            r"FAIL.*labs has no /lab-daemon/demo-tour\.token, the token for "
            r"tumult-mcp\. See: .* logs lab-setup",
        )

    def test_a_skipped_line_warns_and_does_not_fail_the_check(self):
        lines = "ok   slo: one\nskip slo: GET /api/slos/x/runs answers 404"
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            status, output = checkout.full(daemon, FAKE_SLO_DORA_LINES=lines)
        self.assertEqual(status, 0, output)
        self.assertRegex(output, r"WARN.*slo: GET /api/slos/x/runs answers 404")

    def test_a_failed_line_of_the_walk_fails_the_check_and_keeps_the_journal(self):
        lines = "ok   slo: one\nFAIL slo: the journal keeps no band"
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            status, output = checkout.full(daemon, FAKE_SLO_DORA_LINES=lines)
            left = checkout.left_behind()
            kept = kept_files(left, "slo")
        self.assertEqual(status, 1, output)
        self.assertRegex(output, r"FAIL.*slo: the journal keeps no band")
        self.assertIn("1 check(s) failed", output)
        self.assertIn("api-worker-jobs-slo.journal.toon", kept)


class DemoCheckStackTests(unittest.TestCase):
    def warm_up(self, checkout, daemon, *arguments, **over):
        """Run the warm-up of make demo; the containers asked about, in order."""
        status, output = checkout.ended(
            "--mode",
            "populate",
            *arguments,
            COLLECTOR_METRICS_URL=f"{daemon.url}/metrics",
            **over,
        )
        self.assertEqual(status, 0, output)
        return output, [
            c["args"][-1] for c in checkout.calls() if "inspect" in c["args"]
        ]

    def health_of_full(self, checkout, daemon, **over):
        """Run the full check with its health wait; the containers asked about."""
        status, output = checkout.full(daemon, "--mode", "full", **over)
        self.assertEqual(status, 0, output)
        return [c["args"][-1] for c in checkout.calls() if "inspect" in c["args"]]

    def test_the_check_waits_for_the_demo_and_for_signoz(self):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            output, asked = self.warm_up(
                checkout, daemon, COMPOSE_DEMO="docker compose -f demo.yml"
            )
        self.assertIn("all services healthy", output)
        self.assertIn("demo-mcp", asked)
        self.assertIn("demo-signoz", asked)

    def test_with_signoz_0_the_check_does_not_wait_for_signoz(self):
        # SIGNOZ=0 leaves SigNoz out of the stack.
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            output, asked = self.warm_up(
                checkout, daemon, COMPOSE_DEMO="docker compose -f demo.yml", SIGNOZ="0"
            )
        self.assertIn("all services healthy", output)
        self.assertIn("demo-mcp", asked)
        self.assertNotIn("demo-signoz", asked)

    def test_signoz_0_of_the_env_file_leaves_signoz_out_of_the_full_check(self):
        # scripts/demo-up.sh keeps SIGNOZ in .env, and starts the stack
        # without SigNoz when it is 0 there.
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            checkout.env_file.write_text(checkout.env_file.read_text() + "SIGNOZ=0\n")
            asked = self.health_of_full(checkout, daemon)
        self.assertIn("demo-mcp", asked)
        self.assertNotIn("demo-signoz", asked)

    def test_signoz_of_the_caller_wins_over_the_env_file(self):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            checkout.env_file.write_text(checkout.env_file.read_text() + "SIGNOZ=0\n")
            asked = self.health_of_full(checkout, daemon, SIGNOZ="1")
            launch = checkout.calls()[0]
        self.assertIn("demo-signoz", asked)
        # The start gets the setting of the caller too.
        self.assertEqual(launch["env"]["SIGNOZ"], "1")

    def test_the_warm_up_never_starts_or_deletes_the_stack(self):
        # scripts/demo-up.sh runs the warm-up: a start from here would run
        # the start again.
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            checkout.journal("sweep", "demo-net.toon").unlink()
            output, _ = self.warm_up(
                checkout,
                daemon,
                "--no-wait",
                COMPOSE_DEMO="docker compose -f demo.yml",
                FAKE_RUN_EXIT="1",
            )
            calls = [c["args"] for c in checkout.calls()]
            runs = checkout.cli_runs()
            asked = checkout.asked()
            left = checkout.left_behind()
        self.assertNotIn(LAUNCH, calls)
        self.assertFalse([a for a in calls if "down" in a], calls)
        self.assertNotIn("deletes", output)
        # It leaves out the halting run and never fails.
        self.assertEqual(len(runs), 1, runs)
        self.assertIn("/demo/experiments/demo-net.toon", runs[0])
        # The CLI there gets the policy of the demo in a home it may write.
        policy = next(i for i, a in enumerate(calls) if "$TUMULT_TOOL_POLICY" in str(a))
        self.assertLess(policy, calls.index(runs[0]))
        self.assertIn("HOME=/tmp/demo-warm-up", runs[0])
        # The person who typed make demo runs it, in the one container that
        # has the socket. No script approves a run for them.
        self.assertIn("tumultd", runs[0])
        self.assertEqual(asked, [])
        self.assertNotIn("FAIL", output)
        self.assertEqual(left, [])

    def test_without_compose_demo_it_drives_the_one_project_with_the_values_of_env(
        self,
    ):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory, name="checkout")
            self.warm_up(checkout, daemon, "--no-wait")
            runs = [c["args"] for c in checkout.calls() if "exec" in c["args"]]
        root = Path(directory) / "checkout"
        self.assertTrue(runs)
        self.assertEqual(
            runs[0][: runs[0].index("exec")],
            [
                "compose",
                "--env-file",
                f"{root}/.env",
                "-p",
                "tumult-demo",
                "-f",
                f"{root}/docker/docker-compose.demo.yml",
                "-f",
                f"{root}/docker/docker-compose.kronika.yml",
                "-f",
                f"{root}/docker/docker-compose.labs.yml",
            ],
        )


class DemoCheckGameDayTests(unittest.TestCase):
    def test_the_demo_gameday_runs_in_the_demo_and_its_journal_is_judged(self):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            status, output = checkout.full(daemon)
            commands = [c["args"][-1] for c in checkout.calls() if "sh" in c["args"]]
            shells = [text for text in commands if "gameday run" in text]
            left = checkout.left_behind()
        self.assertEqual(status, 0, output)
        self.assertEqual(len(shells), 1, commands)
        self.assertIn(
            f"tumult gameday run /tmp/demo-check-gameday/{GAMEDAY}", shells[0]
        )
        self.assertIn("GameDay score 0.81, 0.75 recovery", output)
        for line in ("", ": freeze.toon", ": partition.toon"):
            self.assertRegex(
                output, rf"(?m)PASS.*gameday: {re.escape(GAMEDAY + line)}$"
            )
        self.assertNotIn("FAIL", output)
        self.assertEqual(left, [])

    def test_without_the_token_of_the_cli_the_gameday_does_not_run_and_says_why(self):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            env = checkout.env_file.read_text()
            checkout.env_file.write_text(env.replace("=kro_of_demo_mcp", "="))
            status, output = checkout.full(daemon)
            calls = [c["args"] for c in checkout.calls()]
        self.assertEqual(status, 1, output)
        self.assertRegex(output, r"FAIL.*gameday: there is no TUMULT_MCP_DAEMON_TOKEN")
        self.assertFalse([a for a in calls if "gameday run" in a[-1]])

    def test_a_gameday_journal_that_is_not_as_expected_fails_and_is_kept(self):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            higher = {**GAMEDAY_SCORE, "overall": 0.95}
            checkout.journal("gameday", GAMEDAY).write_text(
                gameday_journal(GAMEDAY_STEPS, higher)
            )
            status, output = checkout.full(daemon)
            left = checkout.left_behind()
            kept = kept_files(left, "gameday")
        self.assertEqual(status, 1, output)
        self.assertRegex(output, rf"(?m)FAIL.*gameday: {re.escape(GAMEDAY)}$")
        self.assertIn("score overall: expected 0.81, journal has 0.95", output)
        self.assertIn("1 check(s) failed", output)
        self.assertEqual(len(left), 1, output)
        self.assertIn(f"kept in {left[0]}", output)
        self.assertIn("platform-resilience.gameday.journal.toon", kept)
        self.assertIn("platform-resilience.log", kept)

    def test_a_gameday_that_leaves_no_journal_fails_the_check(self):
        with tempfile.TemporaryDirectory() as directory, stack_daemon() as daemon:
            checkout = Checkout(directory)
            checkout.journal("gameday", GAMEDAY).unlink()
            status, output = checkout.full(daemon)
        self.assertEqual(status, 1, output)
        self.assertRegex(output, rf"(?m)FAIL.*gameday: {re.escape(GAMEDAY)}$")
        self.assertIn("no journal platform-resilience.gameday.journal.toon", output)
        self.assertIn("1 check(s) failed", output)


if __name__ == "__main__":
    unittest.main()

#!/usr/bin/env python3
"""Hermetic checks of scripts/starmap-check.py against a fake daemon, and of
scripts/demo-check.sh (the sweep, the examples, the DR check, the demo
GameDay, the seed and the Star Map part) against a fake `docker`."""

import fcntl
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
DR_CHECK = Path(__file__).with_name("dr-check.py")
INCIDENT_CHECK = Path(__file__).with_name("incident-check.py")
COMPOSE_FILE = Path(__file__).parent.parent / "docker" / "docker-compose.kronika.yml"
PROJECT = "tumult-demo-check-kronika"
# Records each call (arguments and the Kronika variables) and plays the
# compose subcommands demo-check.sh uses. The seed leaves the journals of
# FAKE_JOURNALS/seed in the directory mounted at /tmp/journals. `exec cat`
# of a journal prints the one of that name in the directory of FAKE_JOURNALS
# that stands for its directory in the container: sweep for /journals, where
# the sweep and the examples write, and gameday for the directory the demo
# GameDay runs in. From its second time on it prints the one with `.again`
# after its name, if there is one. A run in the demo takes FAKE_RUN_SECONDS
# and exits FAKE_RUN_EXIT. The Krönika stack comes up with the exit status
# FAKE_KRONIKA_UP_EXIT, the collector with the pipeline to its daemon with
# FAKE_COLLECTOR_UP_EXIT, and a network connect exits FAKE_CONNECT_EXIT.
# Every container it is asked about is healthy.
FAKE_DOCKER = r"""
import json, os, shutil, sys, time
from pathlib import Path
args = sys.argv[1:]
in_container = {"/journals": "sweep", "/tmp/demo-check-gameday": "gameday"}
kept = ("KRONIKA_", "TUMULT_DAEMON_")
env = {k: v for k, v in os.environ.items() if k.startswith(kept)}
with open(os.environ["FAKE_DOCKER_RECORD"], "a") as out:
    out.write(json.dumps({"args": args, "env": env}) + "\n")
journals = Path(os.environ["FAKE_JOURNALS"])
if args[:1] == ["inspect"]:
    print("healthy")
    sys.exit(0)
if args[:2] == ["network", "connect"]:
    sys.exit(int(os.environ.get("FAKE_CONNECT_EXIT", "0")))
if "up" in args:
    time.sleep(float(os.environ.get("FAKE_UP_SECONDS", "0")))
    if "tumult-demo-check-kronika" in args:
        sys.exit(int(os.environ.get("FAKE_KRONIKA_UP_EXIT", "0")))
    if any(a.endswith("/docker-compose.demo-check.yml") for a in args):
        sys.exit(int(os.environ.get("FAKE_COLLECTOR_UP_EXIT", "0")))
if "run" in args and "exec" not in args:
    mount = next(a for a in args if a.endswith(":/tmp/journals"))
    for journal in (journals / "seed").iterdir():
        shutil.copy(journal, mount.rsplit(":", 1)[0])
if "exec" in args and "cat" in args:
    path = Path(args[-1])
    if str(path.parent) not in in_container:
        sys.exit(1)
    wanted = journals / in_container[str(path.parent)] / path.name
    again = wanted.with_name(wanted.name + ".again")
    with open(os.environ["FAKE_DOCKER_RECORD"]) as record:
        cats = [line for line in record if json.loads(line)["args"][-2:] == args[-2:]]
    if len(cats) > 1 and again.is_file():
        wanted = again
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
    is the star from the second read on."""

    def __init__(self, suppressed=0, star=None, later=None):
        self.suppressed = suppressed
        self.star = star
        self.later = later
        self.reads = 0
        self.writes = []
        daemon = self

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *args):
                pass

            def answer(self, body):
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
        for runner in ("svc:tumult", "svc:tumult-mcp"):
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
    """demo-check.sh keeps its stack apart from a user's Krönika demo by
    setting KRONIKA_NAME_PREFIX and KRONIKA_IMAGE. That holds only while
    every name that is global to the Docker host is built from them."""

    def test_every_container_name_and_image_follows_the_variables(self):
        services = compose_services(COMPOSE_FILE.read_text())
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
    """A copy of the scripts under a path with a space, and a fake `docker`.
    `name` names the folder of the copy."""

    def __init__(self, directory, name="a checkout"):
        self.root = Path(directory) / name
        (self.root / "scripts").mkdir(parents=True)
        (self.root / "docker").mkdir()
        (self.root / "docker" / "docker-compose.kronika.yml").write_text(
            "services: {}\n"
        )
        # What the seed of the stack sends its daemon; the fake daemon shows it.
        (self.root / "demo" / "kronika").mkdir(parents=True)
        (self.root / "demo" / "kronika" / "topology.toml").write_text(TOPOLOGY)
        for script in (DEMO_CHECK, SCRIPT, JOURNAL_CHECK):
            shutil.copy(script, self.root / "scripts" / script.name)
        # scripts/test-dr-check.py checks the DR check itself.
        (self.root / "scripts" / DR_CHECK.name).write_text(FAKE_DR_CHECK)
        self.dr_record = Path(directory) / "dr-calls"
        self.dr_record.write_text("")
        # scripts/test-incident-check.py checks the incident check itself.
        (self.root / "scripts" / INCIDENT_CHECK.name).write_text(FAKE_INCIDENT_CHECK)
        self.incident_record = Path(directory) / "incident-calls"
        self.incident_record.write_text("")
        # What the fake docker hands out: journals that are as expected.
        self.journals = Path(directory) / "journals"
        self.expect("demo/kronika/experiments", "seed", SEED_EXPECTATIONS)
        self.expect("demo/experiments", "sweep", SWEEP_EXPECTATIONS)
        # The examples write their journals to /journals, as the sweep does.
        self.expect("examples", "sweep", EXAMPLE_EXPECTATIONS)
        self.expect_gameday(GAMEDAY_STEPS, GAMEDAY_SCORE)
        self.bin = Path(directory) / "bin"
        self.bin.mkdir()
        docker = self.bin / "docker"
        docker.write_text(f"#!{sys.executable}\n{FAKE_DOCKER}")
        docker.chmod(0o755)
        self.record = Path(directory) / "docker-calls"
        self.record.write_text("")
        # Where demo-check.sh keeps its lock: never the host's own /tmp.
        self.tmp = Path(directory) / "tmp"
        self.tmp.mkdir()
        self.lock = self.tmp / f"{PROJECT}.lock"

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
            if not k.startswith(("KRONIKA_", "STARMAP_"))
        }
        for name in ("COMPOSE_KRONIKA", "COMPOSE_DEMO", "SIGNOZ"):
            env.pop(name, None)
        env["PATH"] = f"{self.bin}{os.pathsep}{env['PATH']}"
        env["FAKE_DOCKER_RECORD"] = str(self.record)
        env["FAKE_DR_RECORD"] = str(self.dr_record)
        env["FAKE_INCIDENT_RECORD"] = str(self.incident_record)
        env["FAKE_JOURNALS"] = str(self.journals)
        env["STARMAP_WAIT"] = "0"
        env["TMPDIR"] = str(self.tmp)
        return {**env, **over}

    def start(self, *arguments, **over):
        arguments = arguments or ("--starmap-only",)
        return subprocess.Popen(
            ["bash", str(self.root / "scripts" / "demo-check.sh"), *arguments],
            env=self.env(**over),
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
        )

    def calls(self):
        return [json.loads(line) for line in self.record.read_text().splitlines()]

    def dr_calls(self):
        """Each call of the DR check: its arguments and its token."""
        lines = self.dr_record.read_text().splitlines()
        return [json.loads(line) for line in lines]

    def incident_calls(self):
        """Each call of the incident check: its arguments and its token."""
        lines = self.incident_record.read_text().splitlines()
        return [json.loads(line) for line in lines]

    def left_behind(self):
        """The directories demo-check.sh made for itself and did not remove."""
        return [path for path in self.tmp.iterdir() if path.is_dir()]

    def sweep(self, daemon, mode="full", **over):
        """Run the sweep against the fake docker; the Star Map is only read."""
        process = self.start(
            "--mode",
            mode,
            "--no-wait",
            COMPOSE_DEMO="docker compose -f demo.yml",
            COLLECTOR_METRICS_URL=f"{daemon.url}/metrics",
            STARMAP_URL=daemon.url,
            **over,
        )
        output, _ = process.communicate(timeout=120)
        return process.returncode, output

    def full(self, daemon, **over):
        """Run the full check on its own Krönika stack, whose daemon is the
        fake one."""
        port = daemon.url.rsplit(":", 1)[1]
        process = self.start(
            "--mode",
            "full",
            "--no-wait",
            COMPOSE_DEMO="docker compose -f demo.yml",
            COLLECTOR_METRICS_URL=f"{daemon.url}/metrics",
            KRONIKA_HOST_HTTP_PORT=port,
            **over,
        )
        output, _ = process.communicate(timeout=120)
        return process.returncode, output

    def runs(self, directory="/demo/experiments"):
        """The experiment of each `tumult run` of `directory` in the demo, in
        order."""
        ran = [c["args"] for c in self.calls() if "tumult" in c["args"]]
        paths = [args[args.index("run") + 1] for args in ran]
        return [path for path in paths if path.startswith(f"{directory}/")]


def verb(call):
    """The compose subcommand of one recorded call."""
    return next(a for a in call["args"] if a in ("up", "down", "run"))


class DemoCheckStarMapTests(unittest.TestCase):
    def test_its_own_stack_is_isolated_written_to_and_removed(self):
        with tempfile.TemporaryDirectory() as directory, FakeDaemon() as daemon:
            checkout = Checkout(directory)
            port = daemon.url.rsplit(":", 1)[1]
            process = checkout.start(KRONIKA_HOST_HTTP_PORT=port)
            output, _ = process.communicate(timeout=120)
            calls = checkout.calls()
            writes = list(daemon.writes)
        self.assertEqual(process.returncode, 0, output)
        self.assertEqual(
            [verb(c) for c in calls], ["down", "up", "run", "down"], output
        )
        compose_file = str(checkout.root / "docker" / "docker-compose.kronika.yml")
        for call in calls:
            self.assertEqual(call["args"][:3], ["compose", "-f", compose_file])
            self.assertEqual(call["args"][3:5], ["-p", PROJECT])
            # Neither the containers nor the image of a user's own stack.
            self.assertEqual(call["env"]["KRONIKA_NAME_PREFIX"], PROJECT)
            self.assertEqual(call["env"]["KRONIKA_IMAGE"], f"{PROJECT}:latest")
            self.assertEqual(call["env"]["KRONIKA_HOST_GRPC_PORT"], "24317")
            # The daemon refuses to start on a bootstrap token of another shape.
            self.assertRegex(call["env"]["KRONIKA_BOOTSTRAP_TOKEN"], r"^kro_.{20,}$")
            self.assertGreaterEqual(
                len(call["env"]["KRONIKA_BOOTSTRAP_ADMIN_PASSWORD"]), 12
            )
        self.assertEqual([path for path, _ in writes], ["/api/risks/r_1/suppress"])
        self.assertIn("1 suppressed risks on 1 nodes", output)
        # Its seed sent the declared topology, so the map is asked for it.
        self.assertIn("2 of 2 declared services on the map", output)
        self.assertIn("1 of 1 declared dependencies on the map", output)
        self.assertNotIn("FAIL", output)
        # The seed is judged by its journals, one line for each.
        self.assertRegex(output, r"PASS.*seed — one\.toon")
        self.assertRegex(output, r"PASS.*seed — two\.toon")

    def test_the_daemon_of_its_stack_has_entity_events_on_whatever_the_caller_says(
        self,
    ):
        for given in ({}, {"KRONIKA_ENTITY_EVENTS": "off"}):
            with (
                self.subTest(given=given),
                tempfile.TemporaryDirectory() as directory,
                FakeDaemon() as daemon,
            ):
                checkout = Checkout(directory)
                port = daemon.url.rsplit(":", 1)[1]
                process = checkout.start(KRONIKA_HOST_HTTP_PORT=port, **given)
                output, _ = process.communicate(timeout=120)
                calls = checkout.calls()
            self.assertEqual(process.returncode, 0, output)
            up = next(c for c in calls if verb(c) == "up")
            self.assertEqual(up["env"].get("KRONIKA_ENTITY_EVENTS"), "on", output)

    def test_the_journals_of_the_seed_are_in_a_directory_that_is_removed(self):
        with tempfile.TemporaryDirectory() as directory, FakeDaemon() as daemon:
            checkout = Checkout(directory)
            port = daemon.url.rsplit(":", 1)[1]
            process = checkout.start(KRONIKA_HOST_HTTP_PORT=port)
            output, _ = process.communicate(timeout=120)
            seed = next(c["args"] for c in checkout.calls() if verb(c) == "run")
            left = checkout.left_behind()
        self.assertEqual(process.returncode, 0, output)
        mount = seed[seed.index("-v") + 1]
        self.assertTrue(mount.startswith(f"{checkout.tmp}/"), mount)
        self.assertTrue(mount.endswith(":/tmp/journals"), mount)
        self.assertLess(seed.index("-v"), seed.index("seed"))
        self.assertEqual(left, [])

    def test_a_seed_journal_that_is_not_as_expected_fails_the_check(self):
        with tempfile.TemporaryDirectory() as directory, FakeDaemon() as daemon:
            checkout = Checkout(directory)
            checkout.journal("seed", "two.toon").write_text(journal(COMPLETED))
            port = daemon.url.rsplit(":", 1)[1]
            process = checkout.start(KRONIKA_HOST_HTTP_PORT=port)
            output, _ = process.communicate(timeout=120)
            calls = checkout.calls()
        self.assertEqual(process.returncode, 1, output)
        self.assertRegex(output, r"PASS.*seed — one\.toon")
        self.assertRegex(output, r"FAIL.*seed — two\.toon")
        self.assertIn("status: expected deviated, journal has completed", output)
        self.assertNotIn("suppressed risks", output, "the map was not checked")
        self.assertEqual([verb(c) for c in calls], ["down", "up", "run", "down"])

    def test_a_seed_that_leaves_no_journal_fails_the_check(self):
        with tempfile.TemporaryDirectory() as directory, FakeDaemon() as daemon:
            checkout = Checkout(directory)
            checkout.journal("seed", "one.toon").unlink()
            port = daemon.url.rsplit(":", 1)[1]
            process = checkout.start(KRONIKA_HOST_HTTP_PORT=port)
            output, _ = process.communicate(timeout=120)
        self.assertEqual(process.returncode, 1, output)
        self.assertIn("no journal one.journal.toon", output)

    def test_a_daemon_that_is_not_its_own_is_only_read(self):
        with tempfile.TemporaryDirectory() as directory, FakeDaemon() as daemon:
            checkout = Checkout(directory)
            process = checkout.start(STARMAP_URL=daemon.url)
            output, _ = process.communicate(timeout=120)
            calls = checkout.calls()
            writes = list(daemon.writes)
        self.assertEqual(process.returncode, 0, output)
        self.assertEqual(calls, [])
        self.assertEqual(writes, [])
        self.assertIn("suppressed risk not checked", output)
        self.assertNotIn("FAIL", output)

    def test_an_interrupted_check_still_removes_its_stack(self):
        with tempfile.TemporaryDirectory() as directory:
            checkout = Checkout(directory)
            process = checkout.start(FAKE_UP_SECONDS="3")
            deadline = time.monotonic() + 30
            while "up" not in [verb(c) for c in checkout.calls()]:
                self.assertLess(
                    time.monotonic(), deadline, "the stack was never started"
                )
                time.sleep(0.05)
            process.send_signal(signal.SIGTERM)
            output, _ = process.communicate(timeout=60)
            calls = checkout.calls()
            left = checkout.left_behind()
        self.assertEqual(process.returncode, 143, output)
        self.assertEqual([verb(c) for c in calls], ["down", "up", "down"], output)
        self.assertEqual(left, [])

    def test_two_checks_at_once_take_turns(self):
        with tempfile.TemporaryDirectory() as directory, FakeDaemon() as daemon:
            checkout = Checkout(directory)
            port = daemon.url.rsplit(":", 1)[1]
            both = [
                checkout.start(KRONIKA_HOST_HTTP_PORT=port, FAKE_UP_SECONDS="1")
                for _ in range(2)
            ]
            outputs = [process.communicate(timeout=120)[0] for process in both]
            calls = checkout.calls()
        for process, output in zip(both, outputs):
            self.assertEqual(process.returncode, 0, output)
            self.assertNotIn("FAIL", output)
        # Neither removed the stack the other was using.
        self.assertEqual(
            [verb(c) for c in calls],
            ["down", "up", "run", "down"] * 2,
            "\n".join(outputs),
        )
        self.assertEqual(
            sum("waiting for another demo check" in o for o in outputs), 1, outputs
        )

    def test_a_check_that_cannot_have_its_turn_touches_nothing(self):
        with tempfile.TemporaryDirectory() as directory, FakeDaemon() as daemon:
            checkout = Checkout(directory)
            port = daemon.url.rsplit(":", 1)[1]
            with open(checkout.lock, "w") as held:
                fcntl.flock(held, fcntl.LOCK_EX)
                process = checkout.start(
                    KRONIKA_HOST_HTTP_PORT=port, STARMAP_LOCK_WAIT="0"
                )
                output, _ = process.communicate(timeout=120)
            calls = checkout.calls()
        self.assertEqual(process.returncode, 1, output)
        self.assertEqual(calls, [], "the other check's stack is left alone")
        self.assertIn("another demo check still holds", output)
        self.assertIn(str(checkout.lock), output)

    def test_a_check_interrupted_while_it_waits_ends_at_once(self):
        with tempfile.TemporaryDirectory() as directory:
            checkout = Checkout(directory)
            with open(checkout.lock, "w") as held:
                fcntl.flock(held, fcntl.LOCK_EX)
                process = checkout.start(STARMAP_LOCK_WAIT="60")
                waiting = process.stdout.readline()
                while waiting and "waiting for another demo check" not in waiting:
                    waiting = process.stdout.readline()
                self.assertTrue(waiting, "the check never said it was waiting")
                asked = time.monotonic()
                process.send_signal(signal.SIGTERM)
                output, _ = process.communicate(timeout=30)
                took = time.monotonic() - asked
            calls = checkout.calls()
        self.assertEqual(process.returncode, 143, output)
        self.assertLess(took, 10, "it did not wait out the lock")
        self.assertEqual(calls, [], "the other check's stack is left alone")

    def test_a_lock_file_that_cannot_be_opened_is_one_clear_failure(self):
        with tempfile.TemporaryDirectory() as directory:
            checkout = Checkout(directory)
            nowhere = str(checkout.tmp / "not there")
            process = checkout.start(TMPDIR=nowhere)
            output, _ = process.communicate(timeout=120)
            calls = checkout.calls()
        self.assertEqual(process.returncode, 1, output)
        self.assertEqual(calls, [])
        self.assertIn("cannot open the lock file", output)
        self.assertIn("1 check(s) failed", output)

    def test_a_lock_file_nobody_holds_is_no_obstacle(self):
        with tempfile.TemporaryDirectory() as directory, FakeDaemon() as daemon:
            checkout = Checkout(directory)
            checkout.lock.write_text("")
            port = daemon.url.rsplit(":", 1)[1]
            process = checkout.start(KRONIKA_HOST_HTTP_PORT=port, STARMAP_LOCK_WAIT="0")
            output, _ = process.communicate(timeout=120)
        self.assertEqual(process.returncode, 0, output)
        self.assertNotIn("waiting", output)

    def test_without_docker_there_is_one_clear_message(self):
        with tempfile.TemporaryDirectory() as directory:
            checkout = Checkout(directory)
            process = checkout.start(COMPOSE_KRONIKA="no-such-docker compose -f x")
            output, _ = process.communicate(timeout=120)
            calls = checkout.calls()
        self.assertEqual(process.returncode, 1, output)
        self.assertEqual(calls, [])
        told = [line for line in output.splitlines() if "no-such-docker" in line]
        self.assertEqual(len(told), 1, output)
        self.assertIn("is not installed or not on PATH", told[0])
        self.assertIn("STARMAP_URL", told[0])
        self.assertNotIn("WARN", output)
        self.assertNotIn("did not come up", output)

    def test_a_running_daemon_is_checked_without_docker(self):
        with tempfile.TemporaryDirectory() as directory, FakeDaemon() as daemon:
            checkout = Checkout(directory)
            process = checkout.start(
                COMPOSE_KRONIKA="no-such-docker compose -f x", STARMAP_URL=daemon.url
            )
            output, _ = process.communicate(timeout=120)
        self.assertEqual(process.returncode, 0, output)
        # No seed of this check sent that daemon a topology.
        self.assertNotIn("declared", output)

    def test_a_check_that_prints_nothing_is_a_failure(self):
        with tempfile.TemporaryDirectory() as directory:
            checkout = Checkout(directory)
            checkout.replace_checker("")
            process = checkout.start(STARMAP_URL="http://127.0.0.1:1")
            output, _ = process.communicate(timeout=120)
        self.assertEqual(process.returncode, 1, output)
        self.assertIn("the check printed nothing", output)
        self.assertIn("1 check(s) failed", output)

    def test_a_failed_line_fails_the_check_whatever_the_exit_status(self):
        with tempfile.TemporaryDirectory() as directory:
            checkout = Checkout(directory)
            checkout.replace_checker(
                'print("ok   star map: one")\nprint("FAIL star map: two")\n'
            )
            process = checkout.start(STARMAP_URL="http://127.0.0.1:1")
            output, _ = process.communicate(timeout=120)
        self.assertEqual(process.returncode, 1, output)
        self.assertIn("star map: two", output)
        self.assertIn("1 check(s) failed", output)


class DemoCheckSweepTests(unittest.TestCase):
    def test_the_sweep_runs_what_the_expectations_give_this_proof(self):
        with tempfile.TemporaryDirectory() as directory, FakeDaemon() as daemon:
            checkout = Checkout(directory)
            status, output = checkout.sweep(daemon)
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
        with tempfile.TemporaryDirectory() as directory, FakeDaemon() as daemon:
            checkout = Checkout(directory)
            first = checkout.journal("sweep", "demo-net.toon")
            failed = journal({**COMPLETED, "status": "failed"})
            first.with_name(first.name + ".again").write_text(failed)
            status, output = checkout.sweep(daemon)
        self.assertEqual(status, 1, output)
        self.assertRegex(output, r"FAIL.*demo-net\.toon")
        self.assertIn("status: expected completed, journal has failed", output)

    def test_a_run_is_judged_by_its_journal_not_by_its_exit_status(self):
        with tempfile.TemporaryDirectory() as directory, FakeDaemon() as daemon:
            checkout = Checkout(directory)
            status, output = checkout.sweep(daemon, FAKE_RUN_EXIT="1")
        self.assertEqual(status, 0, output)
        self.assertNotIn("FAIL", output)

    def test_a_journal_that_is_not_as_expected_fails_and_is_kept(self):
        with tempfile.TemporaryDirectory() as directory, FakeDaemon() as daemon:
            checkout = Checkout(directory)
            failed = journal({**COMPLETED, "status": "failed"})
            checkout.journal("sweep", "demo-net.toon").write_text(failed)
            status, output = checkout.sweep(daemon)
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

    def test_a_journal_of_an_earlier_run_is_not_judged(self):
        with tempfile.TemporaryDirectory() as directory, FakeDaemon() as daemon:
            checkout = Checkout(directory)
            status, output = checkout.sweep(daemon)
            calls = [c["args"] for c in checkout.calls() if "exec" in c["args"]]
        self.assertEqual(status, 0, output)
        journal_path = "/journals/demo-net.journal.toon"
        removed = next(
            i for i, a in enumerate(calls) if a[-3:] == ["rm", "-f", journal_path]
        )
        ran = next(
            i for i, a in enumerate(calls) if "tumult" in a and journal_path in a
        )
        self.assertLess(removed, ran)

    def test_a_run_that_leaves_no_journal_fails_the_check(self):
        with tempfile.TemporaryDirectory() as directory, FakeDaemon() as daemon:
            checkout = Checkout(directory)
            checkout.journal("sweep", "demo-net.toon").unlink()
            status, output = checkout.sweep(daemon)
        self.assertEqual(status, 1, output)
        self.assertIn("no journal demo-net.journal.toon", output)
        self.assertIn("1 check(s) failed", output)

    def test_no_expectations_file_is_one_clear_failure(self):
        with tempfile.TemporaryDirectory() as directory, FakeDaemon() as daemon:
            checkout = Checkout(directory)
            (checkout.root / "demo/experiments/expectations.json").unlink()
            status, output = checkout.sweep(daemon)
            runs = checkout.runs()
        self.assertEqual(status, 1, output)
        self.assertEqual(runs, [])
        self.assertIn("sweep — nothing to run", output)

    def test_the_warm_up_leaves_out_the_halting_run_and_never_fails(self):
        with tempfile.TemporaryDirectory() as directory, FakeDaemon() as daemon:
            checkout = Checkout(directory)
            checkout.journal("sweep", "demo-net.toon").unlink()
            status, output = checkout.sweep(daemon, mode="populate", FAKE_RUN_EXIT="1")
            runs = checkout.runs()
            left = checkout.left_behind()
        self.assertEqual(status, 0, output)
        self.assertEqual(runs, ["/demo/experiments/demo-net.toon"])
        self.assertNotIn("FAIL", output)
        self.assertEqual(left, [])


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
        with tempfile.TemporaryDirectory() as directory, FakeDaemon() as daemon:
            checkout = Checkout(directory)
            status, output = checkout.sweep(daemon)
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
                with tempfile.TemporaryDirectory() as directory, FakeDaemon() as daemon:
                    checkout = Checkout(directory)
                    path = checkout.journal("sweep", "pg-failover.toon")
                    measured = "  rto_measured_s: 3.5\n  rpo_measured_s: 4.2\n"
                    objectives = f"objectives:\n  {targets}{measured}"
                    path.write_text(path.read_text() + objectives)
                    status, output = checkout.sweep(daemon)
                self.assertEqual(status, 0, output)
                self.assertRegex(output, rf"(?m)----  pg-failover: {line}$")

    def test_a_run_without_a_recovery_target_prints_no_recovery(self):
        with tempfile.TemporaryDirectory() as directory, FakeDaemon() as daemon:
            checkout = Checkout(directory)
            status, output = checkout.sweep(daemon)
        self.assertEqual(status, 0, output)
        self.assertNotIn("pg-failover: R", output)

    def test_an_example_journal_that_is_not_as_expected_fails_and_is_kept(self):
        with tempfile.TemporaryDirectory() as directory, FakeDaemon() as daemon:
            checkout = Checkout(directory)
            checkout.journal("sweep", "pg-failover.toon").write_text(journal(DEVIATED))
            status, output = checkout.sweep(daemon)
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
        with tempfile.TemporaryDirectory() as directory, FakeDaemon() as daemon:
            checkout = Checkout(directory)
            checkout.journal("sweep", "pg-failover.toon").unlink()
            status, output = checkout.sweep(daemon)
        self.assertEqual(status, 1, output)
        self.assertRegex(output, r"FAIL.*example: pg-failover\.toon")
        self.assertIn("no journal pg-failover.journal.toon", output)
        self.assertIn("1 check(s) failed", output)


DAEMON = f"{PROJECT}-tumultd"
REPORT_TO_IT = ["-e", "TUMULT_DAEMON_URL", "-e", "TUMULT_DAEMON_TOKEN"]


def example_runs(calls):
    """The calls that ran an example in the demo."""
    return [c for c in calls if "/demo/examples/pg-failover.toon" in c["args"]]


def exec_options(call):
    """What a call gives `exec` before the service it runs in."""
    args = call["args"]
    return args[args.index("-T") + 1 : args.index("tumult-mcp")]


def flags(arguments):
    """The `--name value` pairs of a command line, by name."""
    return dict(zip(arguments[1::2], arguments[2::2]))


class DemoCheckDrTests(unittest.TestCase):
    def test_the_examples_report_to_the_daemon_of_its_stack_and_the_dr_check_asks_it(
        self,
    ):
        with (
            tempfile.TemporaryDirectory() as directory,
            FakeDaemon(star=host_map) as daemon,
        ):
            checkout = Checkout(directory)
            status, output = checkout.full(daemon)
            calls = checkout.calls()
            asked = checkout.dr_calls()
        self.assertEqual(status, 0, output)
        args = [c["args"] for c in calls]
        up = next(i for i, a in enumerate(args) if PROJECT in a and "up" in a)
        joined = args.index(["network", "connect", "tumult-demo", DAEMON])
        runs = example_runs(calls)
        self.assertEqual(len(runs), 1, output)
        self.assertLess(up, joined)
        self.assertLess(joined, calls.index(runs[0]))
        token = calls[up]["env"]["KRONIKA_BOOTSTRAP_TOKEN"]
        self.assertEqual(exec_options(runs[0]), REPORT_TO_IT)
        self.assertEqual(runs[0]["env"]["TUMULT_DAEMON_URL"], f"http://{DAEMON}:4318")
        self.assertEqual(runs[0]["env"]["TUMULT_DAEMON_TOKEN"], token)
        # The demo experiments of the sweep report to no daemon.
        swept = [c for c in calls if "/demo/experiments/demo-net.toon" in c["args"]]
        self.assertTrue(swept, output)
        self.assertEqual({tuple(exec_options(c)) for c in swept}, {()})
        self.assertEqual(len(asked), 1, output)
        port = daemon.url.rsplit(":", 1)[1]
        self.assertEqual(asked[0]["args"][0], f"http://127.0.0.1:{port}")
        given = flags(asked[0]["args"])
        self.assertEqual(
            given["--expectations"],
            str(checkout.root / "examples" / "expectations.json"),
        )
        self.assertTrue(given["--journals"].startswith(f"{checkout.tmp}/"), given)
        self.assertTrue(given["--journals"].endswith("/examples"), given)
        self.assertEqual(given["--function"], "cif-0001")
        self.assertEqual(asked[0]["token"], token)
        self.assertRegex(output, r"PASS.*dr: the stand-in holds")
        self.assertIn("its daemon joined the network tumult-demo", output)
        # One stack serves the examples, the DR check and the Star Map.
        stack = [verb(c) for c in calls if PROJECT in c["args"]]
        self.assertEqual(stack, ["down", "up", "run", "down"], output)
        self.assertIn("1 suppressed risks on 1 nodes", output)
        self.assertNotIn("FAIL", output)

    def test_a_failed_dr_line_fails_the_check_and_keeps_the_journals(self):
        with (
            tempfile.TemporaryDirectory() as directory,
            FakeDaemon(star=host_map) as daemon,
        ):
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

    def test_a_daemon_that_is_not_its_own_gets_no_run_and_is_not_asked(self):
        with tempfile.TemporaryDirectory() as directory, FakeDaemon() as daemon:
            checkout = Checkout(directory)
            status, output = checkout.sweep(daemon)
            calls = checkout.calls()
            asked = checkout.dr_calls()
        self.assertEqual(status, 0, output)
        self.assertFalse([c for c in calls if c["args"][0] == "network"])
        self.assertEqual(exec_options(example_runs(calls)[0]), [])
        self.assertEqual(asked, [])
        self.assertRegex(output, r"WARN.*dr: not checked: .*STARMAP_URL")

    def test_a_daemon_that_cannot_join_the_demo_network_gets_no_run(self):
        with tempfile.TemporaryDirectory() as directory, FakeDaemon() as daemon:
            checkout = Checkout(directory)
            status, output = checkout.full(daemon, FAKE_CONNECT_EXIT="1")
            calls = checkout.calls()
            asked = checkout.dr_calls()
        self.assertEqual(status, 1, output)
        self.assertIn("its daemon did not join the network tumult-demo", output)
        self.assertEqual(exec_options(example_runs(calls)[0]), [])
        self.assertEqual(asked, [])
        self.assertRegex(
            output, r"FAIL.*dr: not checked: the DR examples reported to no daemon"
        )
        self.assertIn("2 check(s) failed", output)
        # The Star Map is still checked on the stack.
        self.assertIn("1 suppressed risks on 1 nodes", output)

    def test_a_stack_that_does_not_come_up_is_tried_once(self):
        with tempfile.TemporaryDirectory() as directory, FakeDaemon() as daemon:
            checkout = Checkout(directory)
            status, output = checkout.full(daemon, FAKE_KRONIKA_UP_EXIT="1")
            calls = checkout.calls()
            asked = checkout.dr_calls()
            left = checkout.left_behind()
        self.assertEqual(status, 1, output)
        stack = [verb(c) for c in calls if PROJECT in c["args"]]
        self.assertEqual(stack, ["down", "up", "down"], output)
        self.assertEqual(exec_options(example_runs(calls)[0]), [])
        self.assertEqual(asked, [])
        self.assertIn("the Krönika daemon did not come up", output)
        self.assertRegex(output, r"FAIL.*dr: not checked")
        self.assertRegex(output, r"FAIL.*incidents: not checked")
        self.assertRegex(output, r"FAIL.*star map: not checked")
        self.assertIn("4 check(s) failed", output)
        self.assertEqual(left, [], "nothing is left behind")


class DemoCheckIncidentTests(unittest.TestCase):
    def test_the_full_check_asks_the_daemon_of_its_stack_for_the_seeded_incident(self):
        with (
            tempfile.TemporaryDirectory() as directory,
            FakeDaemon(star=host_map) as daemon,
        ):
            checkout = Checkout(directory)
            status, output = checkout.full(daemon, INCIDENT_WAIT="7")
            calls = checkout.calls()
            asked = checkout.incident_calls()
        self.assertEqual(status, 0, output)
        up = next(c for c in calls if PROJECT in c["args"] and "up" in c["args"])
        self.assertEqual(len(asked), 1, output)
        port = daemon.url.rsplit(":", 1)[1]
        self.assertEqual(asked[0]["args"][0], f"http://127.0.0.1:{port}")
        given = flags(asked[0]["args"])
        self.assertEqual(
            given["--file"],
            str(
                checkout.root / "demo" / "kronika" / "incidents" / "demo-incident.json"
            ),
        )
        self.assertEqual(given["--wait"], "7")
        self.assertEqual(asked[0]["token"], up["env"]["KRONIKA_BOOTSTRAP_TOKEN"])
        self.assertRegex(output, r"PASS.*incidents: the stand-in holds")
        # The same stack serves the incident check and the Star Map.
        stack = [verb(c) for c in calls if PROJECT in c["args"]]
        self.assertEqual(stack, ["down", "up", "run", "down"], output)

    def test_a_failed_incident_line_fails_the_check(self):
        with (
            tempfile.TemporaryDirectory() as directory,
            FakeDaemon(star=host_map) as daemon,
        ):
            checkout = Checkout(directory)
            line = "FAIL incidents: the stand-in does not hold"
            status, output = checkout.full(daemon, FAKE_INCIDENT_LINE=line)
        self.assertEqual(status, 1, output)
        self.assertRegex(output, r"FAIL.*incidents: the stand-in does not hold")
        self.assertIn("1 check(s) failed", output)

    def test_a_daemon_that_is_not_its_own_is_not_asked_for_the_incident(self):
        with tempfile.TemporaryDirectory() as directory, FakeDaemon() as daemon:
            checkout = Checkout(directory)
            status, output = checkout.sweep(daemon)
            asked = checkout.incident_calls()
        self.assertEqual(status, 0, output)
        self.assertEqual(asked, [])
        self.assertRegex(output, r"WARN.*incidents: not checked: .*STARMAP_URL")


COLLECTOR_UP = ["up", "-d", "--no-deps", "tumult-collector"]
PEER_LINE = (
    "star map: 1 external peers of technology postgresql called by a service "
    "(at least 1) ['ext:orders']"
)
HOST_LINE = f"star map: 1 live hosts that svc:demo-app runs on (at least 1) ['{HOST}']"


def collector_steps(checkout):
    """Where in the calls the collector of the demo was made again: with
    the pipeline to the daemon of the stack, and without it."""
    args = [c["args"] for c in checkout.calls()]
    overlay = str(checkout.root / "docker" / "docker-compose.demo-check.yml")
    routed = ["compose", "-f", "demo.yml", "-f", overlay, *COLLECTOR_UP]
    restored = ["compose", "-f", "demo.yml", *COLLECTOR_UP]
    return (
        [i for i, a in enumerate(args) if a == routed],
        [i for i, a in enumerate(args) if a == restored],
    )


class DemoCheckTracesTests(unittest.TestCase):
    def test_the_traces_of_the_demo_reach_the_daemon_of_its_stack_while_it_runs(self):
        with (
            tempfile.TemporaryDirectory() as directory,
            FakeDaemon(star=host_map) as daemon,
        ):
            checkout = Checkout(directory)
            status, output = checkout.full(daemon)
            calls = checkout.calls()
            routed, restored = collector_steps(checkout)
        self.assertEqual(status, 0, output)
        self.assertEqual((len(routed), len(restored)), (1, 1), output)
        args = [c["args"] for c in calls]
        joined = args.index(["network", "connect", "tumult-demo", DAEMON])
        removed = max(i for i, a in enumerate(args) if PROJECT in a and "down" in a)
        self.assertLess(joined, routed[0])
        self.assertLess(routed[0], calls.index(example_runs(calls)[0]))
        # The collector lets go of the daemon before the daemon goes.
        self.assertLess(routed[0], restored[0])
        self.assertLess(restored[0], removed)
        up = next(c for c in calls if PROJECT in c["args"] and "up" in c["args"])
        env = calls[routed[0]]["env"]
        self.assertEqual(env["KRONIKA_NAME_PREFIX"], PROJECT)
        self.assertEqual(env["KRONIKA_INGEST_TOKEN"], up["env"]["KRONIKA_INGEST_TOKEN"])
        self.assertRegex(output, r"PASS.*collector: the traces of the demo go to")
        self.assertIn(PEER_LINE, output)
        self.assertIn(HOST_LINE, output)
        self.assertNotIn("FAIL", output)

    def test_the_collector_set_back_takes_the_ingest_token_of_the_stack(self):
        # The collector of the demo sends to the daemon of the stack again.
        # Compose reads the token of that daemon from .env only when the
        # token of the check is not in the environment of the call.
        with (
            tempfile.TemporaryDirectory() as directory,
            FakeDaemon(star=host_map) as daemon,
        ):
            checkout = Checkout(directory)
            status, output = checkout.full(daemon)
            calls = checkout.calls()
            routed, restored = collector_steps(checkout)
        self.assertEqual(status, 0, output)
        self.assertIn("KRONIKA_INGEST_TOKEN", calls[routed[0]]["env"])
        self.assertNotIn("KRONIKA_INGEST_TOKEN", calls[restored[0]]["env"])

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

    def test_a_check_of_another_daemon_leaves_the_collector_alone(self):
        with tempfile.TemporaryDirectory() as directory, FakeDaemon() as daemon:
            checkout = Checkout(directory)
            status, output = checkout.sweep(daemon)
            calls = checkout.calls()
        self.assertEqual(status, 0, output)
        self.assertFalse([c for c in calls if c["args"][-4:] == COLLECTOR_UP])
        self.assertNotIn("external peer", output)
        self.assertNotIn("hosts", output)

    def test_a_collector_that_takes_no_pipeline_fails_the_check_and_is_set_back(self):
        with (
            tempfile.TemporaryDirectory() as directory,
            FakeDaemon(star=ext_map) as daemon,
        ):
            checkout = Checkout(directory)
            status, output = checkout.full(daemon, FAKE_COLLECTOR_UP_EXIT="1")
            routed, restored = collector_steps(checkout)
        self.assertEqual(status, 1, output)
        self.assertEqual((len(routed), len(restored)), (1, 1), output)
        self.assertLess(routed[0], restored[0])
        self.assertRegex(output, r"FAIL.*collector: .*pipeline to the daemon")
        self.assertNotIn("external peer", output, "the map is not asked for peers")
        self.assertNotIn("hosts", output, "the map is not asked for hosts")
        self.assertIn("1 check(s) failed", output)

    def test_an_interrupted_check_sets_the_collector_back(self):
        with tempfile.TemporaryDirectory() as directory, FakeDaemon() as daemon:
            checkout = Checkout(directory)
            port = daemon.url.rsplit(":", 1)[1]
            process = checkout.start(
                "--mode",
                "full",
                "--no-wait",
                COMPOSE_DEMO="docker compose -f demo.yml",
                COLLECTOR_METRICS_URL=f"{daemon.url}/metrics",
                KRONIKA_HOST_HTTP_PORT=port,
                FAKE_RUN_SECONDS="2",
            )
            deadline = time.monotonic() + 60
            while not collector_steps(checkout)[0]:
                self.assertIsNone(process.poll(), "it ended and never routed")
                self.assertLess(time.monotonic(), deadline, "never routed")
                time.sleep(0.05)
            process.send_signal(signal.SIGTERM)
            output, _ = process.communicate(timeout=60)
            routed, restored = collector_steps(checkout)
        self.assertEqual(process.returncode, 143, output)
        self.assertEqual(len(restored), 1, output)
        self.assertLess(routed[0], restored[0])


class DemoCheckStackTests(unittest.TestCase):
    def warm_up(self, checkout, daemon, *arguments, **over):
        """Run the warm-up of make demo; the containers asked about, in order."""
        process = checkout.start(
            "--mode",
            "populate",
            *arguments,
            COLLECTOR_METRICS_URL=f"{daemon.url}/metrics",
            STARMAP_URL=daemon.url,
            **over,
        )
        output, _ = process.communicate(timeout=120)
        self.assertEqual(process.returncode, 0, output)
        return output, [
            c["args"][-1] for c in checkout.calls() if "inspect" in c["args"]
        ]

    def test_the_check_waits_for_the_demo_and_for_signoz(self):
        with tempfile.TemporaryDirectory() as directory, FakeDaemon() as daemon:
            checkout = Checkout(directory)
            output, asked = self.warm_up(
                checkout, daemon, COMPOSE_DEMO="docker compose -f demo.yml"
            )
        self.assertIn("all services healthy", output)
        self.assertIn("demo-mcp", asked)
        self.assertIn("demo-signoz", asked)

    def test_with_signoz_0_the_check_does_not_wait_for_signoz(self):
        # SIGNOZ=0 leaves SigNoz out of the stack.
        with tempfile.TemporaryDirectory() as directory, FakeDaemon() as daemon:
            checkout = Checkout(directory)
            output, asked = self.warm_up(
                checkout, daemon, COMPOSE_DEMO="docker compose -f demo.yml", SIGNOZ="0"
            )
        self.assertIn("all services healthy", output)
        self.assertIn("demo-mcp", asked)
        self.assertNotIn("demo-signoz", asked)

    def test_without_compose_demo_it_drives_the_one_project_with_the_values_of_env(
        self,
    ):
        with tempfile.TemporaryDirectory() as directory, FakeDaemon() as daemon:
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
            ],
        )


class DemoCheckGameDayTests(unittest.TestCase):
    def test_the_demo_gameday_runs_in_the_demo_and_its_journal_is_judged(self):
        with tempfile.TemporaryDirectory() as directory, FakeDaemon() as daemon:
            checkout = Checkout(directory)
            status, output = checkout.sweep(daemon)
            shells = [c["args"][-1] for c in checkout.calls() if "sh" in c["args"]]
            left = checkout.left_behind()
        self.assertEqual(status, 0, output)
        self.assertEqual(len(shells), 1, shells)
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

    def test_a_gameday_journal_that_is_not_as_expected_fails_and_is_kept(self):
        with tempfile.TemporaryDirectory() as directory, FakeDaemon() as daemon:
            checkout = Checkout(directory)
            higher = {**GAMEDAY_SCORE, "overall": 0.95}
            checkout.journal("gameday", GAMEDAY).write_text(
                gameday_journal(GAMEDAY_STEPS, higher)
            )
            status, output = checkout.sweep(daemon)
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
        with tempfile.TemporaryDirectory() as directory, FakeDaemon() as daemon:
            checkout = Checkout(directory)
            checkout.journal("gameday", GAMEDAY).unlink()
            status, output = checkout.sweep(daemon)
        self.assertEqual(status, 1, output)
        self.assertRegex(output, rf"(?m)FAIL.*gameday: {re.escape(GAMEDAY)}$")
        self.assertIn("no journal platform-resilience.gameday.journal.toon", output)
        self.assertIn("1 check(s) failed", output)


if __name__ == "__main__":
    unittest.main()

#!/usr/bin/env python3
"""The seed of the Krönika demo ends with 1 when a part of it did not end
well, its GameDay campaign is approved by who may approve each step, and
`make demo-check` fails on a seed that failed or a campaign that is open.

Usage: scripts/test-demo-seed.py
"""

import json
import os
import re
import subprocess
import sys
import tempfile
import threading
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, urlsplit

ROOT = Path(__file__).resolve().parent.parent
KRONIKA = ROOT / "docker/docker-compose.kronika.yml"
DEMO_CHECK = ROOT / "scripts/demo-check.sh"
SEED_CHECK = ROOT / "scripts/seed-check.py"
SEED_GAMEDAY = ROOT / "demo/kronika/gamedays/seed-gameday.sh"
ADMIN = "Authorization: Bearer admin-token"
BOB = "Authorization: Bearer bob-token"
WAITING = "pending_approval"


class FakeDaemon:
    """The routes of tumultd that the seed of the GameDay and its check use:
    a campaign of the steps `tiers`, each waiting for the role of its tier.
    `alone` is whether the one who asked may approve."""

    def __init__(self, tiers=("T1", "T3"), alone=True, ends="passed"):
        self.tiers = list(tiers)
        self.alone = alone
        self.ends = ends
        self.states = []
        self.approved = []
        self.launched = False
        daemon = self

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *args):
                pass

            def answer(self, status, body):
                body = json.dumps(body, separators=(",", ":")).encode()
                self.send_response(status)
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def do_GET(self):
                self.answer(*daemon.get(self.path))

            def do_POST(self):
                self.rfile.read(int(self.headers.get("Content-Length", 0)))
                self.answer(*daemon.post(self.path, self.headers["Authorization"]))

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.url = f"http://127.0.0.1:{self.server.server_address[1]}"
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)

    def __enter__(self):
        self.thread.start()
        return self

    def __exit__(self, *exc):
        self.server.shutdown()
        self.server.server_close()
        self.thread.join()

    def launch(self):
        self.launched = True
        self.states = [WAITING]

    def campaign(self):
        done = self.states.count(self.ends) == len(self.tiers)
        return {
            "id": "c-1",
            "definition_name": "a day",
            "state": self.ends if done else "running",
            "ended_at_ns": 1 if done else None,
        }

    def step(self, n):
        state = self.states[n]
        return {
            "id": f"s-{n}",
            "gameday_id": "c-1",
            "definition_name": f"step {n}",
            "state": state,
            "ended_at_ns": None if state == WAITING else 1,
        }

    def get(self, path):
        url = urlsplit(path)
        query = parse_qs(url.query)
        if url.path == "/api/approvals":
            waits = [n for n, state in enumerate(self.states) if state == WAITING]
            return 200, {"queue": [{"run_id": f"s-{n}"} for n in waits]}
        if url.path == "/api/gamedays":
            return 200, {"gamedays": [{"id": "g-1", "name": "a day"}]}
        if url.path == "/api/gamedays/g-1":
            return 200, {"experiments": [{} for _ in self.tiers]}
        if url.path == "/api/runs" and "registry_id" in query:
            return 200, {"runs": [self.campaign()] if self.launched else []}
        if url.path == "/api/runs":
            return 200, {"runs": [self.step(n) for n in range(len(self.states))]}
        if url.path == "/api/runs/c-1":
            return 200, {"run": self.campaign()}
        n = int(url.path.rsplit("-", 1)[1])
        role = "admin" if self.tiers[n] == "T3" else "approver"
        request = {"approver_role": role, "pin_hash": "p", "binding": 1}
        return 200, {"run": self.step(n), "approval": {"request": request}}

    def post(self, path, who):
        if path == "/api/gamedays/validate":
            step = {"path": "a.toon", "registry_id": "r-1"}
            return 200, {"gameday_registry_id": "g-1", "experiments": [step]}
        if path == "/api/runs/dry-run":
            return 200, {"binding_hash": "f" * 64}
        if path == "/api/gamedays/g-1/runs":
            self.launch()
            return 202, {"run_id": "c-1"}
        n = int(re.fullmatch(r"/api/runs/s-(\d+)/approve", path)[1])
        admin = f"Authorization: {who}" == ADMIN
        if self.tiers[n] == "T3" and not admin:
            return 403, {"error": "a run of tier T3 is approved by an admin"}
        if admin and not self.alone:
            return 403, {"error": "another person has to approve it"}
        self.approved.append((self.tiers[n], "admin" if admin else "bob"))
        self.states[n] = self.ends
        if n + 1 < len(self.tiers):
            self.states.append(WAITING)
        return 200, {"state": "queued"}


def seed_gameday(daemon):
    """Run the GameDay seed against `daemon`."""
    with tempfile.TemporaryDirectory() as folder:
        folder = Path(folder)
        (folder / "a.toon").write_text("title: a\n")
        (folder / "day.toon").write_text("experiments[1]:\n  - path: a.toon\n")
        return subprocess.run(
            ["sh", str(SEED_GAMEDAY), f"{daemon.url}/api", ADMIN, BOB],
            env={
                "PATH": os.environ["PATH"],
                "TMPDIR": str(folder),
                "TUMULT_LAKE_PATH": str(folder / "lake.duckdb"),
                "GAMEDAY_FILE": str(folder / "day.toon"),
                "EXPERIMENTS_DIR": str(folder),
                "GAMEDAY_WAIT_S": "20",
            },
            capture_output=True,
            text=True,
            timeout=60,
            check=False,
        )


def seed_check(daemon):
    return subprocess.run(
        [sys.executable, str(SEED_CHECK), daemon.url, "--wait", "0"],
        env={"PATH": "/usr/bin:/bin", "TUMULT_DAEMON_TOKEN": "admin-token"},
        capture_output=True,
        text=True,
        timeout=60,
        check=False,
    )


class SeedGameDayTests(unittest.TestCase):
    def test_bob_approves_t1_and_t2_and_admin_approves_t3(self):
        with FakeDaemon(("T1", "T3", "T2")) as daemon:
            done = seed_gameday(daemon)
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertEqual(
            daemon.approved, [("T1", "bob"), ("T3", "admin"), ("T2", "bob")]
        )
        self.assertIn("approved by admin, who asked for it", done.stdout)
        self.assertIn("-> passed (3 steps approved)", done.stdout)

    def test_a_step_that_admin_may_not_approve_fails_the_seed(self):
        with FakeDaemon(("T3",), alone=False) as daemon:
            done = seed_gameday(daemon)
        self.assertEqual(done.returncode, 1, done.stdout)
        self.assertIn("gameday FAILED", done.stderr)
        self.assertIn("another person has to approve it", done.stderr)


class SeedCheckTests(unittest.TestCase):
    def check(self, daemon, launch=True):
        if launch:
            daemon.launch()
        done = seed_check(daemon)
        return done.returncode, done.stdout

    def test_a_campaign_that_ended_with_a_verdict_for_each_step_passes(self):
        for ends in ("passed", "failed"):
            with FakeDaemon(("T1",), ends=ends) as daemon:
                daemon.launch()
                daemon.states = [ends]
                status, said = self.check(daemon, launch=False)
            self.assertEqual(status, 0, said)
            self.assertIn(f"ok   gameday: a day: campaign c-1 ended {ends}", said)

    def test_a_campaign_that_is_open_fails_and_names_the_step_that_waits(self):
        with FakeDaemon() as daemon:
            status, said = self.check(daemon)
        self.assertEqual(status, 1, said)
        self.assertIn("is still open (running): step 0 is pending_approval", said)

    def test_a_step_without_a_verdict_fails(self):
        with FakeDaemon(("T1",), ends="rejected") as daemon:
            daemon.launch()
            daemon.states = ["rejected"]
            status, said = self.check(daemon, launch=False)
        self.assertEqual(status, 1, said)
        self.assertIn("no verdict: step 0 is rejected", said)

    def test_a_gameday_with_no_campaign_fails_and_so_does_no_daemon(self):
        with FakeDaemon() as daemon:
            status, said = self.check(daemon, launch=False)
        self.assertEqual(status, 1, said)
        self.assertIn("has no campaign", said)
        done = seed_check(daemon)
        self.assertEqual(done.returncode, 1, done.stdout)
        self.assertIn("did not answer as documented", done.stdout)


def seed_command():
    """The shell text of the seed service, as its container runs it."""
    text = KRONIKA.read_text().split("\n  seed:\n", 1)[1]
    text = text.split("      - |\n", 1)[1].split("\n    depends_on:", 1)[0]
    return text.replace("$$", "$")


class SeedServiceTests(unittest.TestCase):
    """The command of the seed service, with stand-ins for the daemon and
    for its three scripts."""

    def run_seed(self, broken=(), curl_fails_on="nothing"):
        with tempfile.TemporaryDirectory() as folder:
            folder = Path(folder)
            for name in ("incidents", "gamedays", "slos"):
                (folder / name).mkdir()
            for path in (
                "incidents/seed-incidents.sh",
                "gamedays/seed-gameday.sh",
                "slos/seed-slos.sh",
            ):
                code = int(path.split("/")[0] in broken)
                (folder / path).write_text(f"exit {code}\n")
            curl = folder / "curl"
            curl.write_text(
                "#!/bin/sh\n"
                f'case "$*" in *{curl_fails_on}*) exit 22 ;; esac\n'
                'echo \'{"id":"u-1","username":"bob","token":"t"}\'\n'
            )
            curl.chmod(0o755)
            script = seed_command()
            for name in ("experiments", "incidents", "gamedays", "slos"):
                script = script.replace(f" /{name}/", f" {folder}/{name}/")
            script = script.replace("/tmp/journals", f"{folder}/journals")
            # There is no experiment here: the loop over them runs nothing.
            script = script.replace(
                f"{folder}/experiments/*.toon", f"$(ls {folder}/*.toon 2>/dev/null)"
            )
            return subprocess.run(
                ["sh", "-c", script],
                env={
                    "PATH": f"{folder}:{os.environ['PATH']}",
                    "TUMULT_DAEMON_TOKEN": "admin-token",
                },
                capture_output=True,
                text=True,
                timeout=60,
                check=False,
            )

    def test_a_seed_whose_parts_all_end_well_ends_with_0(self):
        done = self.run_seed()
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertIn("=== seed: complete", done.stdout)

    def test_a_part_that_fails_ends_the_seed_with_1_and_the_next_parts_still_run(self):
        for part in ("incidents", "gamedays", "slos"):
            with self.subTest(part=part):
                done = self.run_seed(broken=(part,))
                self.assertEqual(done.returncode, 1, done.stdout)
                named = {"gamedays": "gameday"}.get(part, part)
                self.assertIn(f"These parts failed: {named}.", done.stderr)

    def test_a_refused_call_of_the_seed_itself_ends_it_with_1(self):
        for path, part in (("/topology", "topology"), ("/verify", "manual-verified")):
            with self.subTest(path=path):
                done = self.run_seed(curl_fails_on=path)
                self.assertEqual(done.returncode, 1, done.stdout)
                self.assertIn(part, done.stderr)


class DemoCheckTests(unittest.TestCase):
    def function(self, name):
        text = DEMO_CHECK.read_text()
        return re.search(rf"^{name}\(\) \{{\n.*?^\}}\n", text, re.M | re.S)[0]

    def bash(self, call, functions, **variables):
        with tempfile.TemporaryDirectory() as folder:
            docker = Path(folder) / "docker"
            docker.write_text(
                "#!/bin/sh\n"
                'case "$1" in\n'
                "  wait) echo 1 ;;\n"
                "  logs) echo '=== seed: gameday FAILED: HTTP 403' >&2 ;;\n"
                "esac\n"
            )
            docker.chmod(0o755)
            script = "\n".join(
                [
                    "set -euo pipefail",
                    'fail() { echo "FAIL $*"; }; pass() { echo "ok $*"; }',
                    'warn() { echo "skip $*"; }; work_dir() { WORK="$PWD"; }',
                    "stack() { echo seed-container; }; COMPOSE=stack",
                    *(self.function(name) for name in functions),
                    call,
                ]
            )
            return subprocess.run(
                ["bash", "-c", script],
                env={"PATH": f"{folder}:{os.environ['PATH']}", **variables},
                cwd=folder,
                capture_output=True,
                text=True,
                timeout=60,
                check=False,
            )

    def test_a_seed_that_ended_with_1_fails_the_check_with_its_reason(self):
        done = self.bash("check_seed", ["check_seed", "seed_said"])
        self.assertEqual(done.returncode, 1, done.stderr)
        self.assertIn("FAIL seed: it ended with exit 1: ", done.stdout)
        self.assertIn("gameday FAILED: HTTP 403", done.stdout)

    def test_an_open_campaign_fails_the_check(self):
        for state, code in ((WAITING, 1), ("passed", 0)):
            with FakeDaemon(("T1",)) as daemon:
                daemon.launch()
                daemon.states = [state]
                done = self.bash(
                    "assert_seed_gameday",
                    ["report_lines", "assert_seed_gameday"],
                    KRONIKA_URL=daemon.url,
                    KRONIKA_TOKEN="admin-token",
                    SEED_CHECK=str(SEED_CHECK),
                    SEED_WAIT="0",
                )
            self.assertEqual(done.returncode, code, done.stdout + done.stderr)

    def test_the_full_check_counts_both_as_failures(self):
        text = DEMO_CHECK.read_text()
        self.assertIn("\ncheck_seed || FAILURES=", text)
        self.assertIn("\nassert_seed_gameday || record_fail\n", text)


if __name__ == "__main__":
    unittest.main()

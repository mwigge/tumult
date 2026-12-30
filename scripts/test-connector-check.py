#!/usr/bin/env python3
"""Hermetic checks of scripts/connector-check.py, against a fake daemon that
answers `GET /api/connectors` and `GET /api/starmap` as Krönika does, cut to
the parts the check reads."""

import copy
import json
import subprocess
import sys
import threading
import unittest
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path

SCRIPT = Path(__file__).with_name("connector-check.py")
TOKEN = "kro_0123456789abcdef0123456789abcdef"


def feed(name, state="up", facts=2, note=None, problem=None):
    return {
        "feed": name,
        "state": state,
        "facts": facts,
        "note": note,
        "problem": problem,
    }


CONNECTORS = {
    "file": "taken",
    "view": "full",
    "connectors": [
        {
            "name": "signoz-demo",
            "state": "up",
            "feeds": [feed("services"), feed("alerts", facts=0), feed("runs")],
        }
    ],
}
SEEN = [{"source": "signoz-demo", "last_seen_ns": 1}]
STAR_MAP = {
    "nodes": [{"id": "svc:demo-app", "seen_by": SEEN}, {"id": "ext:db", "seen_by": []}],
    "edges": [
        {"from": "svc:demo-app", "to": "ext:db", "rel": "calls", "seen_by": SEEN}
    ],
}


def run_check(connectors, star_map=STAR_MAP, wait="0"):
    """The result of the check against a daemon that gives each of
    `connectors` in turn, then the last one again."""
    answers = [json.dumps(one).encode() for one in connectors]

    class Handler(BaseHTTPRequestHandler):
        def do_GET(self):
            allowed = self.headers.get("Authorization") == f"Bearer {TOKEN}"
            body = b"{}"
            if self.path == "/api/connectors":
                body = answers.pop(0) if len(answers) > 1 else answers[0]
            elif self.path.startswith("/api/starmap"):
                body = json.dumps(star_map).encode()
            self.send_response(200 if allowed else 401)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, *_args):
            pass

    server = HTTPServer(("127.0.0.1", 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    try:
        return subprocess.run(
            [
                sys.executable,
                str(SCRIPT),
                f"http://127.0.0.1:{server.server_port}",
                *("--name", "signoz-demo", "--service", "demo-app", "--wait", wait),
            ],
            env={"TUMULT_DAEMON_TOKEN": TOKEN, "no_proxy": "127.0.0.1"},
            capture_output=True,
            text=True,
            timeout=60,
        )
    finally:
        server.shutdown()
        server.server_close()


def with_feeds(*feeds):
    answer = copy.deepcopy(CONNECTORS)
    answer["connectors"][0]["feeds"] = list(feeds)
    return answer


class ConnectorCheckTests(unittest.TestCase):
    def failed(self, result, words):
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        lines = [ln for ln in result.stdout.splitlines() if ln.startswith("FAIL ")]
        self.assertTrue(any(words in line for line in lines), result.stdout)

    def test_a_connector_that_works_and_is_on_the_map_passes(self):
        result = run_check([CONNECTORS])
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("ok   connector: services is up, 2 in all", result.stdout)
        self.assertIn("star map: signoz-demo saw demo-app call ext:db", result.stdout)
        self.assertNotIn("FAIL", result.stdout)

    def test_a_feed_that_fails_says_why(self):
        broken = feed("calls", "degraded", problem="the server does not take the key")
        self.failed(
            run_check([with_feeds(feed("services"), broken)]),
            "calls is degraded: the server does not take the key",
        )

    def test_a_connector_without_a_run_sent_back_fails(self):
        self.failed(
            run_check([with_feeds(feed("runs", facts=0))]), "no finished run was sent"
        )

    def test_no_connector_and_a_file_that_was_not_taken_fail(self):
        none = {"file": "none", "view": "full", "connectors": []}
        self.failed(run_check([none]), "has no connector signoz-demo")
        self.failed(run_check([{**none, "file": "not_taken"}]), "was not taken")

    def test_a_map_without_what_the_connector_saw_fails(self):
        bare = {"nodes": [{"id": "svc:demo-app", "seen_by": []}], "edges": []}
        result = run_check([CONNECTORS], bare)
        self.failed(result, "demo-app is not there as seen by signoz-demo")
        self.failed(result, "no call of demo-app")

    def test_the_check_waits_for_the_first_read(self):
        late = with_feeds(feed("services", "unknown", facts=None))
        result = run_check([late, CONNECTORS], wait="20")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def test_an_answer_of_another_form_is_a_line_and_no_traceback(self):
        result = run_check([{"error": "no"}])
        self.failed(result, "gave no answer to use")
        self.assertEqual(result.stderr, "")


if __name__ == "__main__":
    unittest.main()

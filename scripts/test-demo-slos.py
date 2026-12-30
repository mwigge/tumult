#!/usr/bin/env python3
"""The demo SLOs of Krönika (demo/kronika/slos): the requests the seed sends
decode as OTLP, and counted the way the daemon counts them they give the
three states the demo is there to show.

Usage: scripts/test-demo-slos.py
"""

import json
import re
import struct
import subprocess
import tempfile
import threading
import unittest
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SLOS = ROOT / "demo/kronika/slos"
NOW_S = 1796896800  # 2026-12-10T10:00:00Z
DAYS = 14


def varint(data, at):
    value = shift = 0
    while True:
        byte = data[at]
        at += 1
        value |= (byte & 127) << shift
        shift += 7
        if not byte & 128:
            return value, at


def fields(data):
    """(number, value) of each field of a protobuf message."""
    at = 0
    out = []
    while at < len(data):
        tag, at = varint(data, at)
        number, wire = tag >> 3, tag & 7
        if wire == 0:
            value, at = varint(data, at)
        elif wire == 1:
            value = struct.unpack("<Q", data[at : at + 8])[0]
            at += 8
        elif wire == 2:
            size, at = varint(data, at)
            value = data[at : at + size]
            at += size
            assert len(value) == size, "a field runs past the end of the message"
        else:
            raise AssertionError(f"wire type {wire}")
        out.append((number, value))
    return out


def attributes(pairs):
    """The attributes of a list of KeyValue messages."""
    out = {}
    for pair in pairs:
        key, value = fields(pair)
        _, inner = fields(value[1])[0]
        out[key[1].decode()] = inner.decode() if isinstance(inner, bytes) else inner
    return out


def day(ago):
    """The resource and the spans of the request of one day."""
    request = subprocess.run(
        ["sh", str(SLOS / "seed-slos.sh"), "--print-day", str(ago)],
        env={"PATH": "/usr/bin:/bin", "SEED_NOW_S": str(NOW_S)},
        capture_output=True,
        check=True,
        timeout=30,
    ).stdout
    ((number, resource_spans),) = fields(request)
    assert number == 1
    (_, resource), (_, scope_spans) = fields(resource_spans)
    resource = attributes([value for _, value in fields(resource)])
    spans = []
    for _, span in fields(scope_spans):
        got = {}
        for number, value in fields(span):
            got.setdefault(number, []).append(value)
        spans.append(
            {
                "ids": (got[1][0], got[2][0]),
                "name": got[5][0].decode(),
                "kind": got[6][0],
                "start_ns": got[7][0],
                "took_ms": (got[8][0] - got[7][0]) / 1e6,
                "error": 15 in got and fields(got[15][0]) == [(3, 2)],
                **attributes(got[9]),
            }
        )
    return resource, spans


def good(slo, span):
    """Is the span a good event of the SLO, as the daemon reads it?"""
    rule = slo["sli"]["good"]
    if slo["sli"]["kind"] == "latency":
        return span["took_ms"] <= rule["threshold_ms"]
    return (
        not span["error"]
        and span["http.response.status_code"] < rule["http_status_below"]
    )


class Daemon:
    """A stand-in that keeps the SLOs it is sent, and notes who sent what."""

    def __init__(self, known):
        self.known = set(known)
        self.sent = []
        daemon = self

        class Handler(BaseHTTPRequestHandler):
            def answer(self, status):
                self.send_response(status)
                self.end_headers()
                self.wfile.write(b"{}")

            def do_GET(self):
                slo = self.path.removeprefix("/api/slos/")
                self.answer(200 if slo in daemon.known else 404)

            def do_POST(self):
                body = self.rfile.read(int(self.headers.get("content-length", 0)))
                who = self.headers["authorization"]
                daemon.sent.append((who, self.path))
                if self.path == "/api/slos":
                    daemon.known.add(json.loads(body)["id"])
                self.answer(200)

            def log_message(self, *args):
                pass

        self.server = HTTPServer(("127.0.0.1", 0), Handler)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def seed(self):
        """Run the seed against the stand-in."""
        with tempfile.TemporaryDirectory() as scratch:
            return subprocess.run(
                [
                    "sh",
                    str(SLOS / "seed-slos.sh"),
                    f"http://127.0.0.1:{self.server.server_port}/api",
                    "Authorization: admin",
                    "Authorization: bob",
                ],
                env={
                    "PATH": "/usr/bin:/bin",
                    "KRONIKA_INGEST_TOKEN": "t",
                    "TMPDIR": scratch,
                },
                capture_output=True,
                text=True,
                timeout=30,
            )

    def stop(self):
        self.server.shutdown()
        self.server.server_close()


class DemoSloTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.days = {ago: day(ago) for ago in range(1, DAYS + 1)}
        cls.slos = {
            path.stem: json.loads(path.read_text()) for path in SLOS.glob("*.json")
        }

    def budget_left(self, name):
        slo = self.slos[name]
        valid = [
            span
            for _, spans in self.days.values()
            for span in spans
            if span["http.route"] in slo["sli"]["operations"]
        ]
        bad = sum(not good(slo, span) for span in valid)
        self.assertGreater(len(valid), 1000, name)
        return 1 - bad / ((1 - slo["objective"]["target"]) * len(valid))

    def test_the_spans_are_entry_spans_of_the_service_of_the_slos(self):
        ids = set()
        for ago, (resource, spans) in self.days.items():
            self.assertEqual(resource["service.name"], "api-worker")
            self.assertEqual(resource["deployment.environment.name"], "demo")
            # Made up, so nothing sends them on to SigNoz. 1 is protobuf's true.
            self.assertEqual(resource["tumult.synthetic"], 1)
            first = (NOW_S // 86400 - ago) * 86400 * 10**9
            for span in spans:
                self.assertEqual(span["kind"], 2, "a server span")
                self.assertEqual(span["name"], f"GET {span['http.route']}")
                self.assertTrue(first <= span["start_ns"] < first + 86400 * 10**9)
                self.assertEqual(
                    span["error"], span["http.response.status_code"] == 500
                )
                ids.add(span["ids"])
        self.assertEqual(len(ids), sum(len(s) for _, s in self.days.values()))

    def test_each_slo_names_the_service_and_an_operation_of_the_spans(self):
        routes = {
            span["http.route"] for _, spans in self.days.values() for span in spans
        }
        self.assertEqual(len(self.slos), 3)
        for name, slo in self.slos.items():
            self.assertEqual(slo["service"], "api-worker", name)
            self.assertEqual(slo["environment"], "demo", name)
            self.assertLessEqual(set(slo["sli"]["operations"]), routes, name)

    def test_the_three_slos_show_three_states(self):
        # Met with budget to spare, met with the budget nearly spent, missed.
        self.assertTrue(0.15 < self.budget_left("jobs-availability") < 0.5)
        self.assertTrue(0 < self.budget_left("jobs-latency") < 0.15)
        self.assertLess(self.budget_left("job-status-availability"), 0)

    def test_the_tour_reads_care_for_availability_and_protect_for_latency(self):
        # The bands of the test advice by default: protect under 20 % of the
        # budget left, care under 50 %. The Tour step From SLO to DORA tests
        # availability (care) and leaves latency alone (protect).
        self.assertTrue(0.2 <= self.budget_left("jobs-availability") < 0.5)
        self.assertTrue(0 < self.budget_left("jobs-latency") < 0.2)

    def test_the_seed_runs_no_experiment_that_names_an_slo(self):
        compose = (ROOT / "docker/docker-compose.kronika.yml").read_text()
        seed = compose.split("\n  seed:", 1)[1].split("\n  report:", 1)[0]
        skip = "if grep -q '^    slo: ' \"$$f\"; then"
        self.assertTrue(skip in seed, "the seed runs an experiment that names an SLO")
        self.assertLess(seed.index(skip), seed.index("tumult run "))
        experiments = ROOT / "demo/kronika/experiments"
        naming = [
            path.name
            for path in sorted(experiments.glob("*.toon"))
            if re.search(r"^\s+slo: ", path.read_text(), re.M)
        ]
        self.assertEqual(naming, ["api-worker-jobs-slo.toon"])
        for name in naming:
            text = (experiments / name).read_text()
            self.assertRegex(text, re.compile(r"^    slo: ", re.M), name)

    def test_the_limit_of_the_made_up_service_comes_once_also_in_an_old_demo(self):
        # A demo from before 3.1.4 has the other SLOs already.
        daemon = Daemon(["api-worker-jobs-availability"])
        self.addCleanup(daemon.stop)
        for start in ("first", "second"):
            seeded = daemon.seed()
            self.assertEqual(seeded.returncode, 0, seeded.stderr)
            with self.subTest(start=start):
                self.assertEqual(
                    daemon.sent,
                    [
                        ("admin", "/api/slos"),
                        ("bob", "/api/slos/made-up-search-speed/activate"),
                    ],
                )

    def test_the_seed_of_the_demo_runs_the_script(self):
        compose = (ROOT / "docker/docker-compose.kronika.yml").read_text()
        self.assertIn("- ../demo/kronika/slos:/slos:ro", compose)
        self.assertIn('sh /slos/seed-slos.sh "$$API" "$$AUTH" "$$BOB_AUTH"', compose)
        seed = compose.split("\n  seed:", 1)[1].split("\n  report:", 1)[0]
        self.assertIn("KRONIKA_INGEST_TOKEN:", seed)


if __name__ == "__main__":
    unittest.main()

#!/usr/bin/env python3
"""Hermetic checks of scripts/incident-check.py and of the demo incident.

The fake daemon answers `GET /api/incidents` and `GET /api/dora` as a
Krönika daemon does after the seed imported the demo incident, cut to the
parts the check reads. The demo file is filled in by its seed script, as
the seed of the demo does.
"""

import copy
import json
import re
import subprocess
import sys
import threading
import unittest
from datetime import datetime, timedelta, timezone
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
from urllib.parse import parse_qs, urlsplit

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = Path(__file__).with_name("incident-check.py")
DEMO = ROOT / "demo" / "kronika"
FILE = DEMO / "incidents" / "demo-incident.json"
SEED = DEMO / "incidents" / "seed-incidents.sh"
TOKEN = "kro_0123456789abcdef0123456789abcdef"
LEI = "529900T8BM49AURSDO55"
REFERENCE = "DEMO-INC-1"
TEST = "api-worker freeze — heartbeat recovers after SIGSTOP injection"
LATE = (
    "DEMO-INC-1: intermediate report sent 21 h 30 min after its deadline"
    " (2026-11-10 12:30 UTC)"
)
NOT_IMPORTED = (
    "no file of incidents of the legal entity was imported in the year before"
)


def link(kind, target):
    return {
        "kind": kind,
        "target": target,
        "added_by": "admin",
        "added_at": "2026-12-07T09:00:00Z",
        "import_id": "imp-1",
    }


LISTED = {
    "lei": LEI,
    "view": "full",
    "feed": {
        "connected": True,
        "reason": None,
        "last_import": {
            "import_id": "imp-1",
            "imported_at": "2026-12-07T09:00:00Z",
            "imported_by": "admin",
            "source_format": "tumult-v1",
            "period": {"from": "2026-11-07", "to": "2026-12-07"},
            "incidents": 1,
        },
    },
    "incidents": [
        {
            "reference": REFERENCE,
            "authority_reference": None,
            "stage": "final",
            "major": True,
            "submitted_at": "2026-11-25T15:00:00Z",
            "versions": 3,
            "dates": {"3.2": "2026-11-07T07:55:00Z"},
            "links": [
                link("function", "cif-0001"),
                link("service", "api-worker"),
                link("test", TEST),
            ],
            "state": {"closed": True, "tested_before": False, "late": [LATE]},
        }
    ],
}

DORA = {
    "lei": LEI,
    "feeds": [
        {"name": "incident", "declared": False, "connected": True, "reason": None},
        {"name": "slo", "declared": False, "connected": False, "reason": "no ingest"},
    ],
}


def listed(**over):
    """The list of the demo entity with its incident changed by `over`."""
    answer = copy.deepcopy(LISTED)
    answer["incidents"][0].update(over)
    return answer


def dora(connected):
    answer = copy.deepcopy(DORA)
    answer["feeds"][0]["connected"] = connected
    return answer


def answer(body, status=200):
    return status, json.dumps(body).encode()


class FakeDaemon:
    """Serves the answers of each route in turn, the last one again, and
    keeps each request it was sent."""

    def __init__(self, incidents=None, scores=None):
        self.answers = {
            "/api/incidents": incidents or [answer(LISTED)],
            "/api/dora": scores or [answer(DORA)],
        }
        self.requests = []
        daemon = self

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *args):
                pass

            def do_GET(self):
                daemon.requests.append(
                    {"path": self.path, "auth": self.headers.get("Authorization")}
                )
                status, body = daemon.reply_to(self.path)
                self.send_response(status)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

        self.server = HTTPServer(("127.0.0.1", 0), Handler)
        self.url = f"http://127.0.0.1:{self.server.server_address[1]}"
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)

    def reply_to(self, path):
        replies = self.answers.get(urlsplit(path).path)
        if replies is None:
            return answer({"error": "not found"}, 404)
        return replies.pop(0) if len(replies) > 1 else replies[0]

    def __enter__(self):
        self.thread.start()
        return self

    def __exit__(self, *exc):
        self.server.shutdown()
        self.server.server_close()
        self.thread.join()


def check(url, wait="0"):
    """Run the check against `url`; its exit status and its lines."""
    done = subprocess.run(
        [sys.executable, str(SCRIPT), url, "--file", str(FILE), "--wait", wait],
        env={"PATH": "/usr/bin:/bin", "TUMULT_DAEMON_TOKEN": TOKEN},
        capture_output=True,
        text=True,
        timeout=120,
        check=False,
    )
    return done.returncode, done.stdout.splitlines(), done.stderr


def failed(lines):
    return [line for line in lines if not line.startswith("ok   ")]


class IncidentCheckTests(unittest.TestCase):
    def run_check(self, wait="0", **answers):
        with FakeDaemon(**answers) as daemon:
            status, lines, errors = check(daemon.url, wait)
        self.daemon = daemon
        return status, lines, errors

    def test_the_seeded_incident_with_a_connected_feed_passes_each_line(self):
        status, lines, errors = self.run_check()
        self.assertEqual(status, 0, lines + [errors])
        self.assertEqual(
            lines,
            [
                "ok   incidents: the incident feed of 529900T8BM49AURSDO55 is"
                " connected, last import 2026-12-07T09:00:00Z",
                "ok   incidents: DEMO-INC-1 is listed with 3 reports (the file"
                " sends 3), stage final",
                "ok   incidents: DEMO-INC-1 links function cif-0001, service"
                f" api-worker, test {TEST}",
                "ok   incidents: DEMO-INC-1 is closed: every linked test passed"
                " after it was over",
                f"ok   incidents: the intermediate report reads as late: {LATE}",
                "ok   incidents: GET /api/dora lists the incident feed as connected",
            ],
        )

    def test_each_read_carries_the_token_and_names_the_legal_entity_of_the_file(self):
        self.run_check()
        self.assertEqual(
            [urlsplit(r["path"]).path for r in self.daemon.requests],
            ["/api/incidents", "/api/dora"],
        )
        for request in self.daemon.requests:
            self.assertEqual(parse_qs(urlsplit(request["path"]).query), {"lei": [LEI]})
            self.assertEqual(request["auth"], f"Bearer {TOKEN}")

    def test_an_incident_that_is_not_listed_fails(self):
        empty = copy.deepcopy(LISTED)
        empty["incidents"] = []
        status, lines, _ = self.run_check(incidents=[answer(empty)])
        self.assertEqual(status, 1)
        self.assertEqual(
            failed(lines),
            ["FAIL incidents: DEMO-INC-1 of 529900T8BM49AURSDO55 is not listed"],
        )

    def test_fewer_reports_than_the_file_sends_fails(self):
        status, lines, _ = self.run_check(incidents=[answer(listed(versions=2))])
        self.assertEqual(status, 1)
        self.assertEqual(
            failed(lines),
            [
                "FAIL incidents: DEMO-INC-1 is listed with 2 reports (the file"
                " sends 3), stage final"
            ],
        )

    def test_a_link_of_the_file_that_the_incident_lacks_fails_and_is_named(self):
        links = [link("function", "cif-0001"), link("test", TEST)]
        status, lines, _ = self.run_check(incidents=[answer(listed(links=links))])
        self.assertEqual(status, 1)
        self.assertEqual(
            failed(lines),
            ["FAIL incidents: DEMO-INC-1 lacks the link service api-worker"],
        )

    def test_an_open_incident_fails(self):
        state = {"closed": False, "tested_before": False, "late": [LATE]}
        status, lines, _ = self.run_check(incidents=[answer(listed(state=state))])
        self.assertEqual(status, 1)
        self.assertEqual(
            failed(lines),
            [
                "FAIL incidents: DEMO-INC-1 is open: a linked test has not passed"
                " since it was over"
            ],
        )

    def test_an_incident_the_score_does_not_read_fails_twice(self):
        status, lines, _ = self.run_check(incidents=[answer(listed(state=None))])
        self.assertEqual(status, 1)
        self.assertEqual(
            failed(lines),
            [
                "FAIL incidents: DEMO-INC-1 is open: a linked test has not passed"
                " since it was over",
                "FAIL incidents: the intermediate report of DEMO-INC-1 does not"
                " read as late",
            ],
        )

    def test_an_incident_with_only_another_late_report_fails(self):
        other = "DEMO-INC-1: final report not submitted, due 2026-12-11 10:00 UTC"
        state = {"closed": True, "tested_before": False, "late": [other]}
        status, lines, _ = self.run_check(incidents=[answer(listed(state=state))])
        self.assertEqual(status, 1)
        self.assertEqual(
            failed(lines),
            [
                "FAIL incidents: the intermediate report of DEMO-INC-1 does not"
                " read as late"
            ],
        )

    def test_a_feed_that_is_not_connected_fails_in_the_list_and_in_the_score(self):
        unfed = copy.deepcopy(LISTED)
        unfed["feed"] = {
            "connected": False,
            "reason": NOT_IMPORTED,
            "last_import": None,
        }
        status, lines, _ = self.run_check(
            incidents=[answer(unfed)], scores=[answer(dora(False))]
        )
        self.assertEqual(status, 1)
        self.assertEqual(
            failed(lines),
            [
                "FAIL incidents: the incident feed of 529900T8BM49AURSDO55 is not"
                f" connected: {NOT_IMPORTED}",
                "FAIL incidents: GET /api/dora lists the incident feed as not connected",
            ],
        )

    def test_the_reads_are_made_again_until_the_cached_score_holds(self):
        status, lines, _ = self.run_check(
            wait="10", scores=[answer(dora(False)), answer(dora(True))]
        )
        self.assertEqual(status, 0, lines)
        self.assertEqual(
            [urlsplit(r["path"]).path for r in self.daemon.requests],
            ["/api/incidents", "/api/dora", "/api/incidents", "/api/dora"],
        )

    def test_a_refused_read_is_one_clear_failure(self):
        status, lines, _ = self.run_check(
            incidents=[answer({"error": "invalid token"}, 401)]
        )
        self.assertEqual(status, 1)
        self.assertEqual(len(lines), 1, lines)
        self.assertRegex(lines[0], r"^FAIL incidents: http://127\.0\.0\.1:\d+ did not")
        self.assertIn("401", lines[0])

    def test_a_daemon_that_is_not_there_is_one_clear_failure(self):
        with FakeDaemon() as daemon:
            url = daemon.url
        status, lines, _ = check(url)
        self.assertEqual(status, 1)
        self.assertEqual(len(lines), 1, lines)
        self.assertRegex(lines[0], rf"^FAIL incidents: {re.escape(url)} did not answer")


def filled(today):
    """The demo file as the seed fills it in on the day `today`."""
    done = subprocess.run(
        ["sh", str(SEED), "--print"],
        env={"PATH": "/usr/bin:/bin", "SEED_TODAY": today},
        capture_output=True,
        text=True,
        timeout=60,
        check=True,
    )
    return done.stdout


def utc(text):
    return datetime.strptime(text, "%Y-%m-%dT%H:%M:%SZ").replace(tzinfo=timezone.utc)


class DemoIncidentTests(unittest.TestCase):
    def test_the_seed_fills_each_day_counted_back_from_its_day(self):
        doc = json.loads(filled("2026-03-02"))
        self.assertNotIn("@D-", json.dumps(doc))
        self.assertEqual(doc["period"], {"from": "2026-01-31", "to": "2026-03-02"})
        initial = doc["incidents"][0]["reports"][0]
        self.assertEqual(initial["submitted_at"], "2026-01-31T12:30:00Z")
        self.assertEqual(initial["its"]["3.2"], "2026-01-31T07:55:00Z")

    def test_the_seed_refuses_a_day_it_cannot_count_back_from(self):
        done = subprocess.run(
            ["sh", str(SEED), "--print"],
            env={"PATH": "/usr/bin:/bin", "SEED_TODAY": "not a day"},
            capture_output=True,
            text=True,
            timeout=60,
            check=False,
        )
        self.assertNotEqual(done.returncode, 0)
        self.assertIn("cannot count", done.stderr)

    def test_the_demo_incident_is_of_the_demo_entity_and_links_what_the_seed_runs(self):
        doc = json.loads(filled("2026-12-07"))
        org = (DEMO / "org.yaml").read_text()
        self.assertIn(f"- lei: {doc['lei']}", org)
        block = doc["incidents"][0]["tumult"]
        for function in block["functions"]:
            self.assertIn(f"- id: {function}", org)
        titles = [
            line.removeprefix("title: ")
            for path in (DEMO / "experiments").glob("*.toon")
            for line in path.read_text().splitlines()
            if line.startswith("title: ")
        ]
        self.assertEqual(block["tests"], [TEST])
        self.assertIn(TEST, titles)

    def test_every_time_of_the_demo_incident_is_in_its_period_and_before_the_seed(self):
        doc = json.loads(filled("2026-12-07"))
        start = utc(f"{doc['period']['from']}T00:00:00Z")
        seed = utc("2026-12-07T00:00:00Z")
        times = re.findall(r'"(\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z)"', json.dumps(doc))
        self.assertTrue(times)
        for text in times:
            self.assertTrue(start <= utc(text) < seed, text)

    def test_its_intermediate_report_is_sent_after_its_deadline_of_72_hours(self):
        reports = json.loads(filled("2026-12-07"))["incidents"][0]["reports"]
        stages = {r["its"]["1.1"]: utc(r["submitted_at"]) for r in reports}
        late = stages["intermediate_report"] - stages["initial_notification"]
        self.assertGreater(late, timedelta(hours=72))


if __name__ == "__main__":
    unittest.main()

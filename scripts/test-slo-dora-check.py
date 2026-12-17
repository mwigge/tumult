#!/usr/bin/env python3
"""Hermetic checks of scripts/slo-dora-check.py.

One fake server on loopback answers as the demo stack does after the seed:
tumult-mcp on `POST /mcp` (Streamable HTTP, with an event per answer), and
Krönika on `GET /api/slos/<id>`, `GET /api/experiments/<id>`,
`GET /api/slos/<id>/runs` and `GET /api/dora/25`. The runs of an SLO and
the evidence rows of Art. 25 have the shapes the daemon gives:
`{"runs": [...]}` with the columns of tumult-api/src/handlers/slo_runs.rs,
and the evidence row of tumult-compliance/src/dora/report.rs with its
`slos`. Each test changes one part and reads the lines of the check.
"""

import json
import subprocess
import sys
import tempfile
import threading
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

SCRIPT = Path(__file__).with_name("slo-dora-check.py")
TOKEN = "kro_0123456789abcdef0123456789abcdef"
MCP_TOKEN = "0123456789abcdef0123456789abcdef"
SLO = "api-worker-jobs-availability"
LATENCY = "api-worker-jobs-latency"
RUN = "run-of-the-slo-example"
CARE = "24 % of the error budget is left, under 50 %: test with care."
PROTECT = "6 % of the error budget is left, under 20 %: run only safe tests."
TOON = "experiment_id: run-of-the-slo-example\nstatus: completed"
STARTED_NS = 1796896800000000000


def advice(band, reason):
    return {"slo": {"test_advice": {"band": band, "reason": reason}}}


def impact(band="care"):
    return {
        "slo_id": SLO,
        "bad_events": 2,
        "valid_events": 5,
        "budget_burned": 0.0002,
        "advice_at_start": {"band": band, "reason": CARE} if band else None,
    }


def stack():
    """What the stack answers once the run is in Krönika."""
    # A row of GET /api/slos/<id>/runs, as tumult-api/tests/api/slo_tests.rs
    # pins it.
    run_row = {
        "run_id": RUN,
        "experiment": "api-worker jobs within the SLO",
        "started_at_ns": STARTED_NS,
        "status": "completed",
        "verdict": "pass",
        "band_at_start": "care",
        "budget_burned": 0.0002,
        "bad_events": 2,
    }
    # An evidence row of GET /api/dora/25, as evidence_json writes it, with
    # the SLOs the run named as tumult-compliance/tests/dora_slo_costs.rs
    # pins them.
    evidence = {
        "evidence_id": RUN,
        "source": "run",
        "kind": "chaos",
        "exercise_type": None,
        "experiment": "api-worker jobs within the SLO",
        "at_ns": STARTED_NS,
        "age_days": 0.0,
        "outcome": "passed",
        "phi": 1.0,
        "o": 1.0,
        "s": 1.0,
        "v": 1.0,
        "slos": [
            {
                "slo_id": SLO,
                "name": "Jobs are accepted",
                "band_at_start": "care",
                "budget_burned": 0.0002,
            }
        ],
    }
    return {
        f"/api/slos/{SLO}": advice("care", CARE),
        f"/api/slos/{LATENCY}": advice("protect", PROTECT),
        f"/api/experiments/{RUN}": {
            "experiment": {"id": RUN, "target_environment": "demo"},
            "evidence": {"slos": [{"slo_id": SLO, "budget_burned": 0.0002}]},
        },
        f"/api/slos/{SLO}/runs": {"runs": [run_row]},
        "/api/dora/25?lei=529900T8BM49AURSDO55&entity=cif-0001": {
            "requirements": [
                {"id": "dora.art24.6", "entities": []},
                {
                    "id": "dora.art25.1",
                    "entities": [
                        {"entity_id": "cif-0002", "evidence": []},
                        {"entity_id": "cif-0001", "evidence": [evidence]},
                    ],
                },
            ]
        },
    }


class Stack:
    """The fake stack: `pages` by path, the result of the run, and every
    request seen."""

    def __init__(self):
        self.pages = stack()
        self.result = {
            "content": [{"type": "text", "text": TOON}],
            "structuredContent": {
                "journal": {
                    "experiment_id": RUN,
                    "status": "completed",
                    "slo_impacts": [impact()],
                },
                "ingestion": "ingested",
            },
        }
        self.rpc_error = None
        self.seen = []
        fake = self

        class Handler(BaseHTTPRequestHandler):
            def do_GET(self):
                fake.seen.append(("GET", self.path, self.headers.get("Authorization")))
                page = fake.pages.get(self.path)
                self.answer(200 if page is not None else 404, page or {})

            def do_POST(self):
                size = int(self.headers.get("Content-Length", "0"))
                sent = json.loads(self.rfile.read(size))
                fake.seen.append(("POST", sent, self.headers.get("Authorization")))
                if sent["method"] == "notifications/initialized":
                    self.answer(202, None)
                    return
                if sent["method"] == "initialize":
                    self.answer(200, {"jsonrpc": "2.0", "id": 1, "result": {}}, True)
                    return
                reply = {"jsonrpc": "2.0", "id": sent["id"]}
                if fake.rpc_error:
                    reply["error"] = {"code": -32602, "message": fake.rpc_error}
                else:
                    reply["result"] = fake.result
                self.answer(200, reply)

            def answer(self, status, body, session=False):
                data = b""
                if body is not None and self.command == "POST":
                    data = f"event: message\ndata: {json.dumps(body)}\n\n".encode()
                elif body is not None:
                    data = json.dumps(body).encode()
                self.send_response(status)
                if session:
                    self.send_header("mcp-session-id", "session-1")
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)

            def log_message(self, *args):
                return

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.url = f"http://127.0.0.1:{self.server.server_port}"
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()

    def close(self):
        self.server.shutdown()
        self.server.server_close()


class SloDoraCheckTests(unittest.TestCase):
    def setUp(self):
        self.stack = Stack()
        self.addCleanup(self.stack.close)
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.journal = Path(folder.name) / "api-worker-jobs-slo.journal.toon"

    def check(self, url=None):
        """The exit code of the check and its lines."""
        done = subprocess.run(
            [
                sys.executable,
                str(SCRIPT),
                url or self.stack.url,
                "--mcp",
                self.stack.url,
                "--journal",
                str(self.journal),
                "--wait",
                "0",
            ],
            env={"TUMULT_DAEMON_TOKEN": TOKEN, "TUMULT_MCP_TOKEN": MCP_TOKEN},
            capture_output=True,
            text=True,
            timeout=60,
        )
        self.assertEqual(done.stderr, "")
        return done.returncode, done.stdout.splitlines()

    def test_the_whole_path_holds_on_a_stack_with_both_units(self):
        code, lines = self.check()

        self.assertEqual(
            lines,
            [
                f"ok   slo: {SLO} reads care before the run, so the Tour tests it:"
                f" {CARE}",
                f"ok   slo: {LATENCY} reads protect, so the Tour leaves it alone:"
                f" {PROTECT}",
                f"ok   slo: tumult-mcp ran api-worker-jobs-slo.toon: completed, run"
                f" {RUN}",
                "ok   slo: the journal keeps the band at the start of the run: care"
                " (the SLO read care)",
                "ok   slo: Krönika holds the run in the environment demo",
                f"ok   slo: run_slo_impacts of the run for {SLO}: budget burned"
                " 0.0002",
                f"ok   slo: the page of {SLO} lists the run with the band at start"
                " care and budget burned 0.0002",
                f"ok   slo: dora.art25.1 of Demo Firm lists the run {RUN} for cif-0001",
                f"ok   slo: the evidence of the run cites {SLO} with the band at"
                " start care and budget burned 0.0002",
            ],
        )
        self.assertEqual(code, 0)
        self.assertEqual(self.journal.read_text(), TOON + "\n")

    def test_the_run_goes_through_tumult_mcp_with_the_file_of_its_slo(self):
        self.check()

        posts = [(sent, auth) for verb, sent, auth in self.stack.seen if verb == "POST"]
        self.assertEqual(
            [sent["method"] for sent, _ in posts],
            ["initialize", "notifications/initialized", "tools/call"],
        )
        self.assertEqual({auth for _, auth in posts}, {f"Bearer {MCP_TOKEN}"})
        call = posts[2][0]["params"]
        self.assertEqual(call["name"], "tumult_run_experiment")
        self.assertEqual(
            call["arguments"],
            {
                "experiment_path": "/demo/kronika/experiments/api-worker-jobs-slo.toon",
                "slo_paths": ["/demo/kronika/slos/jobs-availability.json"],
                "journal_path": "/demo/journals/api-worker-jobs-slo.journal.toon",
                "force": True,
                "format": "toon",
            },
        )
        gets = {auth for verb, _, auth in self.stack.seen if verb == "GET"}
        self.assertEqual(gets, {f"Bearer {TOKEN}"})

    def test_no_line_is_skipped(self):
        _, lines = self.check()

        self.assertFalse([line for line in lines if not line.startswith("ok   ")])

    def test_an_slo_page_that_does_not_list_its_runs_fails(self):
        del self.stack.pages[f"/api/slos/{SLO}/runs"]

        code, lines = self.check()

        self.assertEqual(code, 1)
        self.assertIn(f"FAIL slo: GET /api/slos/{SLO}/runs answered HTTP 404", lines)

    def test_a_list_of_runs_in_another_shape_fails(self):
        self.stack.pages[f"/api/slos/{SLO}/runs"] = [{"run_id": RUN}]

        code, lines = self.check()

        self.assertEqual(code, 1)
        self.assertTrue(
            lines[-1].startswith(
                f"FAIL slo: {self.stack.url} did not answer as documented: "
            ),
            lines,
        )

    def test_an_evidence_row_that_cites_no_slo_fails(self):
        dora = self.stack.pages["/api/dora/25?lei=529900T8BM49AURSDO55&entity=cif-0001"]
        dora["requirements"][1]["entities"][1]["evidence"][0].pop("slos")

        code, lines = self.check()

        self.assertEqual(code, 1)
        self.assertEqual(
            lines[-1],
            f"FAIL slo: the evidence of the run cites {SLO} with the band at"
            " start None and budget burned None",
        )
        self.assertIn(
            f"ok   slo: dora.art25.1 of Demo Firm lists the run {RUN} for cif-0001",
            lines,
        )

    def test_a_journal_without_the_band_at_the_start_fails(self):
        self.stack.result["structuredContent"]["journal"]["slo_impacts"] = [
            impact(None)
        ]

        code, lines = self.check()

        self.assertEqual(code, 1)
        self.assertIn(
            "FAIL slo: the journal keeps the band at the start of the run: None"
            " (the SLO read care)",
            lines,
        )

    def test_an_availability_slo_in_protect_fails_the_first_line(self):
        self.stack.pages[f"/api/slos/{SLO}"] = advice("protect", PROTECT)

        code, lines = self.check()

        self.assertEqual(code, 1)
        self.assertEqual(
            lines[0],
            f"FAIL slo: {SLO} reads protect before the run, so the Tour tests it:"
            f" {PROTECT}",
        )

    def test_a_latency_slo_with_room_fails(self):
        self.stack.pages[f"/api/slos/{LATENCY}"] = advice("room", "Room.")

        code, lines = self.check()

        self.assertEqual(code, 1)
        self.assertEqual(
            lines[1],
            f"FAIL slo: {LATENCY} reads room, so the Tour leaves it alone: Room.",
        )

    def test_a_dora_row_without_the_run_fails(self):
        dora = self.stack.pages["/api/dora/25?lei=529900T8BM49AURSDO55&entity=cif-0001"]
        dora["requirements"][1]["entities"][1]["evidence"] = []

        code, lines = self.check()

        self.assertEqual(code, 1)
        self.assertEqual(
            lines[-1],
            f"FAIL slo: dora.art25.1 of Demo Firm lists the run {RUN} for cif-0001",
        )

    def test_a_citation_of_the_run_without_the_band_fails(self):
        dora = self.stack.pages["/api/dora/25?lei=529900T8BM49AURSDO55&entity=cif-0001"]
        cited = dora["requirements"][1]["entities"][1]["evidence"][0]["slos"][0]
        cited["band_at_start"] = None

        code, lines = self.check()

        self.assertEqual(code, 1)
        self.assertEqual(
            lines[-1],
            f"FAIL slo: the evidence of the run cites {SLO} with the band at start"
            " None and budget burned 0.0002",
        )

    def test_an_slo_page_that_does_not_list_the_run_fails(self):
        self.stack.pages[f"/api/slos/{SLO}/runs"] = {"runs": []}

        code, lines = self.check()

        self.assertEqual(code, 1)
        self.assertIn(f"FAIL slo: the page of {SLO} does not list the run {RUN}", lines)

    def test_a_run_krönika_does_not_hold_fails(self):
        del self.stack.pages[f"/api/experiments/{RUN}"]

        code, lines = self.check()

        self.assertEqual(code, 1)
        self.assertIn(f"FAIL slo: Krönika holds no run {RUN} (HTTP 404)", lines)

    def test_a_run_of_another_environment_and_with_no_budget_burned_fails(self):
        detail = self.stack.pages[f"/api/experiments/{RUN}"]
        detail["experiment"]["target_environment"] = "lab"
        detail["evidence"]["slos"] = []

        code, lines = self.check()

        self.assertEqual(code, 1)
        self.assertIn("FAIL slo: Krönika holds the run in the environment lab", lines)
        self.assertIn(
            f"FAIL slo: run_slo_impacts of the run for {SLO}: budget burned None", lines
        )

    def test_a_dora_view_that_refuses_fails(self):
        del self.stack.pages["/api/dora/25?lei=529900T8BM49AURSDO55&entity=cif-0001"]

        code, lines = self.check()

        self.assertEqual(code, 1)
        self.assertEqual(lines[-1], "FAIL slo: GET /api/dora/25 answered HTTP 404")

    def test_a_run_tumult_mcp_refuses_fails_and_reads_no_more(self):
        self.stack.rpc_error = "unknown tool"

        code, lines = self.check()

        self.assertEqual(code, 1)
        self.assertEqual(len(lines), 3, lines)
        self.assertTrue(
            lines[2].startswith("FAIL slo: tumult-mcp refused the call: "), lines
        )

    def test_a_run_that_did_not_run_says_what_tumult_mcp_said(self):
        self.stack.result = {
            "isError": True,
            "content": [{"type": "text", "text": "validation error: no SLO"}],
        }

        code, lines = self.check()

        self.assertEqual(code, 1)
        self.assertEqual(
            lines[2],
            "FAIL slo: tumult_run_experiment did not run: validation error: no SLO",
        )

    def test_an_slo_krönika_does_not_keep_fails_before_the_run(self):
        del self.stack.pages[f"/api/slos/{SLO}"]

        code, lines = self.check()

        self.assertEqual(code, 1)
        self.assertEqual(len(lines), 1, lines)
        self.assertTrue(
            lines[0].startswith(f"FAIL slo: {self.stack.url} did not give the test"),
            lines,
        )
        self.assertFalse([s for s in self.stack.seen if s[0] == "POST"])

    def test_a_krönika_that_answers_another_shape_fails_its_lines(self):
        self.stack.pages[f"/api/experiments/{RUN}"] = {"experiment": {}}

        code, lines = self.check()

        self.assertEqual(code, 1)
        self.assertTrue(
            lines[-1].startswith(
                f"FAIL slo: {self.stack.url} did not answer as documented: "
            ),
            lines,
        )


if __name__ == "__main__":
    unittest.main()

#!/usr/bin/env python3
"""Hermetic checks of scripts/slo-dora-check.py.

One fake server on loopback answers as the demo stack does after the seed:
tumult-mcp on `POST /mcp` (Streamable HTTP, with an event per answer), and
Krönika on `GET /api/slos/<id>`, `GET /api/experiments/<id>`,
`GET /api/slos/<id>/runs` and `GET /api/dora/25`. The runs of an SLO and
the evidence rows of Art. 25 have the shapes the daemon gives:
`{"runs": [...]}` with the columns of tumult-api/src/handlers/slo_runs.rs,
and the evidence row of tumult-compliance/src/dora/report.rs with its
`slos`. The check asks for the run and approves it with scripts/stack_run.py,
which scripts/test-stack-run.py checks. Each test changes one part and reads
the lines of the check.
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
MCP_TOKEN = "kro_mcp_6789abcdef0123456789abcdef"
SLO = "api-worker-jobs-availability"
LATENCY = "api-worker-jobs-latency"
RUN = "run-of-the-slo-example"
CARE = "24 % of the error budget is left, under 50 %: test with care."
PROTECT = "6 % of the error budget is left, under 20 %: run only safe tests."
REQUEST = "request-of-the-slo-example"
STARTED_NS = 1796896800000000000


def advice(band, reason):
    return {"slo": {"test_advice": {"band": band, "reason": reason}}}


def evidence_of(band="care"):
    """`GET /api/experiments/<id>` of the run."""
    return {
        "experiment": {
            "id": RUN,
            "name": "api-worker jobs within the SLO",
            "status": "completed",
            "target_system": "api-worker",
            "target_environment": "demo",
        },
        "evidence": {
            "kind": "chaos",
            "hypothesis": {"before_met": True, "after_met": True},
            "recovery": {},
            "steps": [],
            "objectives": [{"nfr_id": "jobs-accepted", "state": "breached"}],
            "load": None,
            "slos": [{"slo_id": SLO, "budget_burned": 0.0002, "band_at_start": band}],
        },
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
        f"/api/experiments/{RUN}": evidence_of(),
        "/api/me": {"username": "admin"},
        "/api/mcp/principal": {"username": "demo-tour"},
        f"/api/runs/{REQUEST}": {
            "run": {
                "id": REQUEST,
                "state": "pending_approval",
                "requested_by": "demo-tour",
            },
            "approval": {
                "request": {"pin_hash": "pin-1", "binding": 1, "tier": "T3"},
                "cannot_approve": None,
            },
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
    """The fake stack: `pages` by path, what the daemon says to the run, and
    every request seen."""

    def __init__(self):
        self.pages = stack()
        self.dry_run = {
            "allowed": True,
            "refusals": [],
            "tier": "T3",
            "execution_hash": "plan-1",
        }
        # The state of the run once it is approved.
        self.ends = "passed"
        self.rpc_error = None
        self.seen = []
        fake = self

        class Handler(BaseHTTPRequestHandler):
            def do_GET(self):
                fake.seen.append(("GET", self.path, self.headers.get("Authorization")))
                page = fake.pages.get(self.path)
                self.answer(200 if page is not None else 404, page or {})

            def do_DELETE(self):
                self.answer(202, None)

            def do_POST(self):
                size = int(self.headers.get("Content-Length", "0"))
                sent = json.loads(self.rfile.read(size))
                fake.seen.append(("POST", sent, self.headers.get("Authorization")))
                if self.path == f"/api/runs/{REQUEST}/approve":
                    run = fake.pages[f"/api/runs/{REQUEST}"]["run"]
                    run.update(state=fake.ends, approved_by="admin")
                    run["experiment_id"] = RUN if fake.ends == "passed" else None
                    self.answer(200, {"state": "queued"}, plain=True)
                    return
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
                    facts = {
                        "tumult_dry_run": fake.dry_run,
                        "tumult_submit_run": {"run_id": REQUEST},
                    }[sent["params"]["name"]]
                    reply["result"] = {"structuredContent": {"facts": facts}}
                self.answer(200, reply)

            def answer(self, status, body, session=False, plain=False):
                data = b""
                if body is not None and self.command == "POST" and not plain:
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
            env={"TUMULT_DAEMON_TOKEN": TOKEN, "MCP_TOKEN": MCP_TOKEN},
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
                f"ok   slo: tumult-mcp asked the daemon for the run {REQUEST},"
                " tier T3",
                "ok   slo: demo-tour asked for the run and admin, another user,"
                " approved it (tier T3)",
                f"ok   slo: the run ended passed, its evidence is {RUN}",
                "ok   slo: the daemon ran api-worker-jobs-slo.toon: completed, run"
                f" {RUN}",
                "ok   slo: the run keeps the band of the SLO at its start: care"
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
        self.assertIn(f'experiment_id: "{RUN}"\n', self.journal.read_text())

    def test_the_agent_asks_with_its_token_and_admin_approves_with_another(self):
        self.check()

        posts = [(sent, auth) for verb, sent, auth in self.stack.seen if verb == "POST"]
        calls = [
            (sent["params"]["name"], sent["params"]["arguments"], auth)
            for sent, auth in posts
            if sent.get("method") == "tools/call"
        ]
        self.assertEqual(
            [name for name, _, _ in calls], ["tumult_dry_run", "tumult_submit_run"]
        )
        for _, arguments, auth in calls:
            self.assertEqual(auth, f"Bearer {MCP_TOKEN}")
            self.assertEqual(
                arguments["experiment_path"],
                "/demo/kronika/experiments/api-worker-jobs-slo.toon",
            )
            self.assertEqual(arguments["environment"], "demo")
        approvals = [auth for sent, auth in posts if "pin" in sent]
        self.assertEqual(approvals, [f"Bearer {TOKEN}"])
        gets = {
            auth
            for verb, path, auth in self.stack.seen
            if verb == "GET" and path != "/api/mcp/principal"
        }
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

    def test_a_run_without_the_band_at_its_start_fails(self):
        self.stack.pages[f"/api/experiments/{RUN}"] = evidence_of(None)

        code, lines = self.check()

        self.assertEqual(code, 1)
        self.assertIn(
            "FAIL slo: the run keeps the band of the SLO at its start: None"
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

    def test_a_run_that_was_rejected_fails_with_its_reason_and_reads_no_more(self):
        self.stack.ends = "rejected"

        code, lines = self.check()

        self.assertEqual(code, 1)
        self.assertEqual(
            lines[-1], f"FAIL slo: the run {REQUEST} ran no step: it is rejected"
        )

    def test_a_run_of_another_environment_and_with_no_budget_burned_fails(self):
        detail = self.stack.pages[f"/api/experiments/{RUN}"]
        detail["experiment"]["target_environment"] = "lab"
        detail["evidence"]["slos"][0]["budget_burned"] = None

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
            lines[2].startswith("FAIL slo: tumult-mcp refused tumult_dry_run: "),
            lines,
        )

    def test_a_run_the_daemon_refuses_says_why(self):
        self.stack.dry_run = {"allowed": False, "refusals": [{"reason": "no SLO"}]}

        code, lines = self.check()

        self.assertEqual(code, 1)
        self.assertEqual(lines[2], "FAIL slo: the daemon refuses the run: no SLO")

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
        self.stack.pages[f"/api/runs/{REQUEST}"] = {"run": {}}

        code, lines = self.check()

        self.assertEqual(code, 1)
        self.assertTrue(
            lines[-1].startswith("FAIL slo: the daemon did not run the example: "),
            lines,
        )


if __name__ == "__main__":
    unittest.main()

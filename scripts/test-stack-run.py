#!/usr/bin/env python3
"""Hermetic checks of scripts/stack_run.py.

One stand-in on loopback answers as tumult-mcp on `POST /mcp` and as Krönika
on its API: a run that is asked for, waits, is approved by a second user and
ends with evidence. Each test changes one part and reads what the script
says. tumult-mcp/tests/requests.rs holds the shapes of the real ones.
"""

import importlib.util
import json
import subprocess
import sys
import tempfile
import threading
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "scripts/stack_run.py"
CHECK = ROOT / "scripts/check-proof-journals.py"
ADMIN = "kro_admin_of_the_stack_run_tests"
AGENT = "kro_agent_of_the_stack_run_tests"
RUN = "request-1"
EVIDENCE = "evidence-1"
RESTORE = ROOT / "examples/postgres-restore-rpo.toon"


def load(path, name):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


stack_run = load(SCRIPT, "stack_run")


def step(phase, name, status="succeeded"):
    return {"phase": phase, "name": name, "status": status}


def evidence():
    """`GET /api/experiments/<id>` of a run that ended."""
    return {
        "experiment": {
            "id": EVIDENCE,
            "name": 'Demo: a "slow" network, 300 ms',
            "status": "completed",
            "target_system": "demo-app",
            "target_environment": "demo",
        },
        "evidence": {
            "kind": "dr",
            "hypothesis": {"before_met": True, "after_met": True},
            "recovery": {
                "rto_target_s": 30.0,
                "rto_measured_s": 3.5,
                "rpo_target_s": None,
                "rpo_measured_s": None,
            },
            "steps": [step("method", "slow")],
            "objectives": [{"nfr_id": "rto", "state": "met", "threshold": 30.0}],
            "slos": [
                {"slo_id": "jobs", "budget_burned": 0.0002, "band_at_start": "care"}
            ],
            "load": None,
        },
    }


class Stack:
    """The stand-in: `states` are the states of the run after its approval,
    one for each look, the last one for ever."""

    def __init__(self):
        self.dry_run = {
            "allowed": True,
            "refusals": [],
            "tier": "T3",
            "execution_hash": "plan-1",
        }
        self.refused_tool = None
        self.run = {
            "id": RUN,
            "state": "pending_approval",
            "requested_by": "demo-tour",
            "experiment_id": None,
            "error": None,
        }
        self.audit = []
        self.cannot_approve = None
        self.states = ["queued", "running", "passed"]
        self.approved = False
        # Who Krönika says approved the run once it was approved.
        self.approver = "admin"
        self.approval_answer = (200, {"state": "queued"})
        self.me = "admin"
        self.detail = evidence()
        self.calls = []
        # The sessions the client opened, and those it ended.
        self.opened = []
        self.ended = []
        fake = self

        class Handler(BaseHTTPRequestHandler):
            def do_GET(self):
                fake.calls.append(
                    ("GET", self.path, None, self.headers["Authorization"])
                )
                self.answer(*fake.get(self.path))

            def do_DELETE(self):
                fake.ended.append(self.headers["mcp-session-id"])
                self.answer(202, {})

            def do_POST(self):
                size = int(self.headers.get("Content-Length", "0"))
                sent = json.loads(self.rfile.read(size))
                fake.calls.append(
                    ("POST", self.path, sent, self.headers["Authorization"])
                )
                if self.path != "/mcp":
                    self.answer(*fake.approve())
                    return
                if sent["method"] == "initialize":
                    fake.opened.append(f"session-{len(fake.opened) + 1}")
                    self.answer(200, {"id": 1, "result": {}}, fake.opened[-1])
                    return
                if "id" not in sent:
                    self.answer(202, {})
                    return
                self.answer(200, {"id": sent["id"], "result": fake.tool(sent)})

            def answer(self, status, body, session=None):
                data = json.dumps(body).encode()
                self.send_response(status)
                if session:
                    self.send_header("mcp-session-id", session)
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)

            def log_message(self, *args):
                return

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.url = f"http://127.0.0.1:{self.server.server_port}"
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def tool(self, sent):
        name = sent["params"]["name"]
        if self.refused_tool == name:
            return {"isError": True, "content": [{"type": "text", "text": "no"}]}
        told = {
            "tumult_dry_run": self.dry_run,
            "tumult_submit_run": {"run_id": RUN, "state": "pending_approval"},
        }[name]
        return {"content": [], "structuredContent": {"facts": told}}

    def approve(self):
        if self.approval_answer[0] == 200:
            self.approved = True
            self.run["approved_by"] = self.approver
        return self.approval_answer

    def get(self, path):
        if path == "/api/me":
            return 200, {"username": self.me, "authenticated": True}
        if path == "/api/mcp/principal":
            return 200, {"username": "demo-tour"}
        if path == f"/api/runs/{RUN}":
            if self.approved:
                self.run["state"] = self.states[0]
                self.states = self.states[1:] or self.states
            if self.run["state"] in ("passed", "aborted") and self.detail:
                self.run["experiment_id"] = EVIDENCE
            request = {"pin_hash": "pin-1", "binding": 2, "tier": "T3"}
            return 200, {
                "run": dict(self.run),
                "audit": self.audit,
                "approval": {"request": request, "cannot_approve": self.cannot_approve},
            }
        if path == f"/api/experiments/{EVIDENCE}" and self.detail:
            return 200, self.detail
        return 404, {"error": "unknown"}

    def posts(self, path):
        return [(body, token) for _, at, body, token in self.calls if at == path]

    def close(self):
        self.server.shutdown()
        self.server.server_close()


class StackRunTests(unittest.TestCase):
    def setUp(self):
        self.stack = Stack()
        self.addCleanup(self.stack.close)
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)
        self.journal = self.folder / "demo-net.journal.toon"

    def ask(self, *more, wait="5"):
        """The exit code of the script and its lines."""
        done = subprocess.run(
            [
                sys.executable,
                "-B",
                str(SCRIPT),
                self.stack.url,
                "--mcp",
                self.stack.url,
                "--experiment",
                "/demo/experiments/demo-net.toon",
                "--journal",
                str(self.journal),
                "--wait",
                wait,
                *more,
            ],
            env={"TUMULT_DAEMON_TOKEN": ADMIN, "MCP_TOKEN": AGENT},
            capture_output=True,
            text=True,
            timeout=60,
        )
        self.assertEqual(done.stderr, "")
        return done.returncode, done.stdout.splitlines()

    def refused(self, said, **asked):
        code, lines = self.ask(**asked)
        self.assertEqual(code, 1, lines)
        self.assertEqual(lines[-1], f"FAIL demo-net: {said}")
        self.assertFalse(self.journal.exists())
        return lines

    def test_each_session_is_ended_also_after_a_refused_tool(self):
        # tumult-mcp keeps at most 64 sessions of one user open.
        self.ask()
        self.assertEqual(len(self.stack.opened), 2)
        self.assertEqual(self.stack.ended, self.stack.opened)

        self.stack.refused_tool = "tumult_dry_run"
        self.ask()
        self.assertEqual(len(self.stack.opened), 3)
        self.assertEqual(self.stack.ended, self.stack.opened)

    def test_one_user_asks_and_another_approves_and_both_are_named(self):
        code, lines = self.ask()

        self.assertEqual(code, 0, lines)
        self.assertEqual(
            lines,
            [
                f"ok   demo-net: tumult-mcp asked the daemon for the run {RUN}, tier T3",
                "ok   demo-net: demo-tour asked for the run and admin, another user,"
                " approved it (tier T3)",
                f"ok   demo-net: the run ended passed, its evidence is {EVIDENCE}",
                "Status: completed",
            ],
        )
        # The agent asks for exactly the plan it saw.
        calls = [
            (body["params"]["name"], body["params"]["arguments"], token)
            for body, token in self.stack.posts("/mcp")
            if body["method"] == "tools/call"
        ]
        wanted = {
            "experiment_path": "/demo/experiments/demo-net.toon",
            "environment": "demo",
        }
        key = calls[1][1]["request_key"]
        self.assertEqual(
            calls,
            [
                ("tumult_dry_run", wanted, f"Bearer {AGENT}"),
                (
                    "tumult_submit_run",
                    {**wanted, "execution_hash": "plan-1", "request_key": key},
                    f"Bearer {AGENT}",
                ),
            ],
        )
        # Admin approves what the request says now, in the open.
        self.assertEqual(
            self.stack.posts(f"/api/runs/{RUN}/approve"),
            [
                (
                    {
                        "pin": "pin-1",
                        "binding": 2,
                        "note": "approved by a check of the demo stack",
                    },
                    f"Bearer {ADMIN}",
                )
            ],
        )

    def test_the_evidence_is_kept_in_the_layout_of_a_journal(self):
        code, lines = self.ask("--definition", str(RESTORE))

        self.assertEqual(code, 0, lines)
        reader = load(ROOT / "labs/kit/labkit/journal_reader.py", "journal_reader")
        journal = reader.read_toon(self.journal.read_text())
        facts = reader.facts(journal)
        self.assertEqual(facts["status"], "completed")
        self.assertIs(facts["hypothesis_before"], True)
        self.assertIs(facts["hypothesis_after"], True)
        self.assertEqual((facts["rollbacks"], facts["rollback_failures"]), (0, 0))
        self.assertEqual(facts["objectives"], {"rto": "met"})
        self.assertIs(facts["load_result"], False)
        self.assertEqual(facts["rto_measured_s"], 3.5)
        self.assertEqual(journal["experiment_id"], EVIDENCE)
        self.assertEqual(journal["experiment_title"], 'Demo: a "slow" network, 300 ms')
        self.assertEqual(journal["kind"], "dr")
        self.assertEqual(
            journal["target"], {"system": "demo-app", "environment": "demo"}
        )
        # The plan scenarios come from the file of the experiment.
        self.assertEqual(journal["regulatory"]["scenarios"], ["backup_restore"])
        # demo-check.sh reads the targets of a recovery with sed.
        self.assertIn("\n  rto_target_s: 30.0\n", self.journal.read_text())
        self.assertNotIn("rpo_target_s", self.journal.read_text())

    def test_a_halted_run_keeps_its_rollbacks_and_no_steady_state_after(self):
        self.stack.states = ["aborted"]
        held = self.stack.detail["evidence"]
        self.stack.detail["experiment"]["status"] = "halted"
        held["hypothesis"]["after_met"] = None
        held["steps"] += [step("rollback", "undo"), step("rollback", "x", "failed")]

        code, _ = self.ask()

        self.assertEqual(code, 0)
        said = json.loads(
            subprocess.run(
                [sys.executable, "-B", str(CHECK), "--describe", str(self.journal)],
                capture_output=True,
                text=True,
                check=True,
            ).stdout
        )
        self.assertEqual(said["status"], "halted")
        self.assertIsNone(said["hypothesis_after"])
        self.assertEqual((said["rollbacks"], said["rollback_failures"]), (2, 1))

    def test_a_plan_the_daemon_refuses_is_not_asked_for(self):
        self.stack.dry_run.update(
            allowed=False, refusals=[{"reason": "the target x is not listed"}]
        )
        self.refused("the daemon refuses the run: the target x is not listed")
        self.assertEqual(self.stack.posts(f"/api/runs/{RUN}/approve"), [])

    def test_a_tool_that_is_refused_says_what_it_said(self):
        self.stack.refused_tool = "tumult_submit_run"
        self.refused("tumult_submit_run was refused: no")

    def test_one_user_can_not_ask_and_approve(self):
        self.stack.me = "demo-tour"
        self.refused(
            f"the one who asked for the run {RUN} (demo-tour) can not approve it"
        )
        self.assertEqual(self.stack.posts(f"/api/runs/{RUN}/approve"), [])

    def test_a_run_no_one_can_approve_gives_the_hint(self):
        self.stack.cannot_approve = {"reason": "expired", "hint": "Start it again."}
        self.refused(f"no one can approve the run {RUN}: Start it again.")

    def test_an_approval_that_is_refused_gives_its_reason(self):
        self.stack.approval_answer = (422, {"error": "this run is held"})
        self.refused(
            f"admin could not approve the run {RUN}: HTTP 422: this run is held"
        )

    def test_a_run_that_ends_without_a_step_is_a_failure_with_its_reason(self):
        self.stack.detail = None
        for state, trail, error, said in (
            (
                "rejected",
                [{"event": "rejected", "detail": "not now"}],
                None,
                "it is rejected: not now",
            ),
            ("expired", [], None, "it is expired"),
            ("failed", [], "the policy changed", "it is failed: the policy changed"),
        ):
            with self.subTest(state=state):
                self.stack.approved = False
                self.stack.run.update(state="pending_approval", error=error)
                self.stack.states, self.stack.audit = [state], trail
                self.refused(f"the run {RUN} ran no step: {said}")

    def test_a_run_that_still_waits_is_a_failure_that_says_so(self):
        # The plan changed after the approval, so the run waits again.
        self.stack.states = ["pending_approval"]
        self.refused(
            f"the run {RUN} did not end in 0 s: it is pending_approval", wait="0"
        )

    def test_a_run_that_did_not_wait_for_an_approval_fails(self):
        for tier in ("T0", "T3"):
            with self.subTest(tier=tier):
                self.stack.dry_run["tier"] = tier
                self.stack.run["state"] = "queued"
                self.refused(
                    f"the run {RUN} of demo-tour did not wait for an approval: it is"
                    " queued"
                )

    def test_a_run_that_ended_with_other_names_fails(self):
        self.stack.approver = None
        self.refused(f"the run {RUN} was approved by None, not by admin")
        self.stack.approved = False
        self.stack.approver = "admin"
        self.stack.run.update(state="pending_approval", requested_by="olga")
        self.refused(f"the run {RUN} was asked for by olga, not by demo-tour")

    def test_a_caller_that_expects_no_approval_says_so_and_gets_tier_t0_only(self):
        self.stack.run["state"] = "queued"
        self.stack.states = ["passed"]
        self.stack.approved = True
        code, lines = self.ask("--no-approval")
        self.assertEqual(code, 1, lines)
        self.assertIn("is tier T3, not T0", lines[-1])
        self.stack.dry_run["tier"] = "T0"
        code, lines = self.ask("--no-approval")
        self.assertEqual(code, 0, lines)
        self.assertEqual(self.stack.posts(f"/api/runs/{RUN}/approve"), [])

    def test_a_stack_that_does_not_answer_is_one_line(self):
        self.stack.close()
        code, lines = self.ask()
        self.assertEqual((code, len(lines)), (1, 1), lines)
        self.assertTrue(lines[0].startswith("FAIL demo-net: nothing answers at"), lines)

    def test_no_token_is_in_the_output(self):
        _, lines = self.ask()
        for token in (ADMIN, AGENT):
            self.assertNotIn(token, "\n".join(lines))


if __name__ == "__main__":
    unittest.main()

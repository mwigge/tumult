#!/usr/bin/env python3
"""scripts/lab-check.py: make lab-check, the gate of the learn labs. It runs
here against a stand-in docker, a stand-in labs shell and a stand-in
Krönika, each on a loopback port."""

import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
DEMO_LEI = "529900T8BM49AURSDO55"
ADMIN = "kro_admin_token_of_the_lab_check_tests"
LEARNER = "kro_learner_token_of_the_lab_check_tests"
PASSWORD = "learner-password-of-the-tests"
READY = {
    "tumultd": "healthy",
    "tumult-mcp": "healthy",
    "labs": "healthy",
    "lab-setup": "exited 0",
    "seed": "exited 0",
    "chaos-setup": "exited 0",
    "chaos-target": "healthy",
    "shop": "healthy",
    "dr-setup": "exited 0",
    "lab-pg-primary": "healthy",
    "lab-pg-standby": "healthy",
    "dr-orders": "healthy",
    "demo-postgres": "healthy",
    "demo-postgres-standby": "healthy",
    "demo-app": "healthy",
    "demo-sshd": "healthy",
    "demo-traffic": "running",
}
CHAOS_LESSONS = ["latency", "http-errors", "cache-outage", "db-timeout"]
PERF_LESSONS = [
    "baseline",
    "tail",
    "soak",
    "saturation",
    "fault",
    "regression",
    "slo",
]
DR_LESSONS = ["backup-restore", "rto-rpo", "missed-target", "switchover", "failover"]
RESILIENCE_LESSONS = [
    "payday-failover",
    "slow-third-party",
    "timeout-and-fallback",
    "the-gameday",
]
# The lessons of each lab that starts a run with a prediction, in order.
PREDICT_LESSONS = {
    "perf": PERF_LESSONS,
    "dr": DR_LESSONS,
    "resilience": RESILIENCE_LESSONS,
}
# The lessons whose run misses its target on purpose: their checks expect
# Tumult to mark the run deviated.
MISSES = {"dr-missed-target", "resilience-slow-third-party"}


def right_choices(lessons_file="perf-lab/perflab/lessons.json"):
    """The place of the right answer of each lesson of a predict lab, as its
    own lessons say: the perf lab unless another file is named. A lesson
    with no run, such as the drill by hand of the DR lab, has no prediction."""
    lessons = json.loads((ROOT / lessons_file).read_text())
    return {
        lesson["id"]: lesson["predict"]["choices"].index(lesson["predict"]["answer"])
        for lesson in lessons["lessons"]
        if "predict" in lesson
    }


# A stand-in for docker: it logs each call to STUB_LOG, answers `compose ps`
# with the states of STUB_PS and `compose port labs 8000` with the port of
# the stand-in shell.
STUB_DOCKER = r"""
import json
import os
import sys

ARGS = sys.argv[1:]
with open(os.environ["STUB_LOG"], "a") as log:
    log.write("docker " + " ".join(ARGS) + "\n")
if "ps" in ARGS:
    for service, state in json.loads(os.environ["STUB_PS"]).items():
        row = {"Service": service, "State": "running", "Health": "", "ExitCode": 0}
        if state.startswith("exited "):
            row.update(State="exited", ExitCode=int(state.split()[1]))
        elif state != "running":
            row["Health"] = state
        print(json.dumps(row))
if "port" in ARGS:
    print("127.0.0.1:" + os.environ["STUB_SHELL_PORT"])
"""


class Stand:
    """The stand-in labs shell and Krönika, with one log of every request
    both saw, in order. `faults` makes one of them misbehave."""

    def __init__(self, faults=()):
        self.faults = set(faults)
        self.seen = []
        self.lock = threading.Lock()
        self.shell = self.serve(self.shell_answer)
        self.kronika = self.serve(self.kronika_answer)
        self.lab_runs = 0
        # The requests of the tour that wait for an approval.
        self.waiting = set()
        # The lesson and the body of each start of a perf lesson, and its run.
        self.posted = []
        self.perf_runs = {}
        # The same for the DR lab and the resilience lab.
        self.dr_posted = []
        self.dr_runs = {}
        self.res_posted = []
        self.res_runs = {}

    def serve(self, answer):
        stand = self

        class Handler(BaseHTTPRequestHandler):
            def do_GET(self):
                self.reply(None)

            def do_POST(self):
                size = int(self.headers.get("Content-Length", "0"))
                self.reply(json.loads(self.rfile.read(size) or b"null"))

            def reply(self, body):
                with stand.lock:
                    stand.seen.append((self.command, self.path))
                    status, value, cookie = answer(self, body)
                data = json.dumps(value).encode()
                self.send_response(status)
                self.send_header("Content-Type", "application/json")
                if cookie:
                    self.send_header("Set-Cookie", f"lab=1; Path={cookie}")
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)

            def log_message(self, *args):
                return

        server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        return server

    @property
    def kronika_url(self):
        return f"http://localhost:{self.kronika.server_port}"

    def shell_answer(self, request, body):
        path, method = request.path, request.command
        lab = path.split("/")[1]
        if method == "GET" and path.endswith("/api/status"):
            return 200, {}, f"/{lab}"
        if method == "POST":
            origin = f"http://127.0.0.1:{self.shell.server_port}"
            if request.headers.get("Origin") != origin:
                return 403, {"detail": "Cross-origin requests are not allowed."}, None
            if "lab=1" not in request.headers.get("Cookie", ""):
                return (
                    403,
                    {"detail": "Open or reload the lab before continuing."},
                    None,
                )
        if path.endswith("/api/reset"):
            return 200, {"message": f"Reset of {lab} done."}, None
        found = re.fullmatch(r"/tour/api/lessons/([\w-]+)/runs", path)
        if found:
            return 200, self.tour_asks(found[1], body), None
        found = re.fullmatch(
            r"/tour/api/lessons/([\w-]+)/runs/ask-[\w-]+\?experiment=([\w-]+)", path
        )
        if found:
            return 200, self.tour_run(found[1], found[2]), None
        if path == "/chaos/api/runs":
            assert body["armed"] is True
            self.lab_runs += 1
            return 202, {"id": f"run-{body['scenario_id']}"}, None
        found = re.fullmatch(r"/chaos/api/runs/run-([\w-]+)", path)
        if found:
            return 200, self.chaos_run(found[1]), None
        found = re.fullmatch(r"/(perf|dr|resilience)/api/lessons/([\w-]+)/runs", path)
        if found:
            return self.predict_start(found[1], found[2], body)
        found = re.fullmatch(
            r"/(perf|dr|resilience)/api/runs/(?:perf|dr|resilience)-([\w-]+)", path
        )
        runs = self.predict_runs(found[1]) if found else {}
        if found and found[2] in runs:
            return 200, runs[found[2]], None
        return 404, {"detail": "Not found"}, None

    def predict_runs(self, lab):
        """The runs of a lab that starts a run with a prediction, by lesson."""
        return {"perf": self.perf_runs, "dr": self.dr_runs}.get(lab, self.res_runs)

    def predict_start(self, lab, lesson, body):
        """The lesson route of the perf lab or the DR lab: a run starts with
        the prediction, and a lesson opens once the lesson before it is done."""
        posted = {"perf": self.posted, "dr": self.dr_posted}.get(lab, self.res_posted)
        runs = self.predict_runs(lab)
        posted.append((lesson, body))
        if set(body) != {"choice"} or not isinstance(body["choice"], int):
            return 422, {"detail": "Send the place of the chosen answer."}, None
        lessons = PREDICT_LESSONS[lab]
        place = lessons.index(lesson)
        before = lessons[place - 1] if place else None
        if before and runs.get(before, {}).get("status") != "completed":
            return 409, {"detail": f'Finish the lesson "{before}" first.'}, None
        run = {
            "id": f"{lab}-{lesson}",
            "status": "completed",
            "native_status": (
                "deviated" if f"{lab}-{lesson}" in MISSES else "completed"
            ),
            "finished_at": "2026-12-14T10:00:00Z",
            "explanation": "Every check of the lesson passed.",
            "checks": [{"fact": "status", "passed": True}],
            "prediction": {"choice": body["choice"]},
            "kronika": {
                "saved": True,
                "url": f"{self.kronika_url}/experiments/{lab}-{lesson}",
            },
        }
        if f"{lab}-{lesson}-fails" in self.faults:
            run["status"] = "failed"
            run["explanation"] = "1 of 5 checks failed: load.error_rate."
            run["checks"] = [{"fact": "load.error_rate", "passed": False}]
        if f"{lab}-{lesson}-not-saved" in self.faults:
            run["kronika"] = {"saved": False, "reason": "Krönika did not answer."}
        if f"{lab}-{lesson}-never-ends" in self.faults:
            run.update(status="running", finished_at=None)
        runs[lesson] = run
        return 202, {**run, "status": "running", "finished_at": None}, None

    def tour_asks(self, lesson, body):
        """The tour asks for the run of a lesson, or the daemon refuses it."""
        assert body["armed"] is True
        if "tour-refused" in self.faults:
            said = "The daemon refuses this run: the target x is not listed"
            return {"steps": [{"ok": False, "said": said}], "request": None}
        self.waiting.add(f"ask-{lesson}")
        return {
            "steps": [{"tool": "tumult_submit_run", "ok": True, "said": "Asked."}],
            "request": {"run_id": f"ask-{lesson}", "waits": True},
        }

    def tour_run(self, lesson, experiment):
        """What the tour says of the run: it goes on only once it is approved."""
        if f"ask-{lesson}" in self.waiting or "tour-never-ends" in self.faults:
            return {"done": False, "said": "The run waits for a person."}
        expect = "halted" if experiment == "guard-halt" else "completed"
        status = "failed" if "tour-fails" in self.faults else expect
        return {
            "done": True,
            "state": (
                "rollback_pending" if "tour-rollback" in self.faults else "passed"
            ),
            "said": f"{status} in 3.2 seconds",
            "run": {
                "id": f"tour-{lesson}",
                "status": status,
                "as_planned": status == expect,
            },
            "kronika": {
                "saved": True,
                "url": f"{self.kronika_url}/experiments/tour-{lesson}",
            },
        }

    def request_answer(self, run_id, body, token):
        """A request of the tour in Krönika: its page, or its approval."""
        assert token == ADMIN
        if body is None:
            waits = run_id in self.waiting
            return {
                "run": {
                    "id": run_id,
                    "state": "pending_approval" if waits else "queued",
                    "requested_by": "demo-tour",
                    "approved_by": (
                        None if waits or "no-approver" in self.faults else "admin"
                    ),
                },
                "approval": {
                    "request": {"pin_hash": "pin-1", "binding": 1, "tier": "T3"},
                    "cannot_approve": None,
                },
            }
        assert (body["pin"], body["binding"]) == ("pin-1", 1)
        self.waiting.discard(run_id)
        return {"state": "queued"}

    def chaos_run(self, lesson):
        saved = {"saved": True, "url": f"{self.kronika_url}/experiments/chaos-{lesson}"}
        if "lab-not-saved" in self.faults:
            saved = {"saved": False, "reason": "Krönika did not answer."}
        return {
            "id": f"run-{lesson}",
            "status": "completed",
            "finished_at": "2026-12-13T10:00:00Z",
            "explanation": "The objective held.",
            "checks": [{"fact": "status", "passed": True}],
            "kronika": saved,
        }

    def kronika_answer(self, request, body):
        path = request.path
        token = request.headers.get("Authorization", "").removeprefix("Bearer ")
        found = re.fullmatch(r"/api/runs/(ask-[\w-]+)(?:/approve)?", path)
        if found:
            if body is not None and "approval-refused" in self.faults:
                return 422, {"error": "this run is held"}, None
            return 200, self.request_answer(found[1], body, token), None
        if path == "/api/me":
            return 200, {"username": "admin"}, None
        if path == "/api/auth/login":
            ok = body == {"username": "learner", "password": PASSWORD}
            return (200 if ok else 401), {}, None
        if path == "/api/users":
            users = [{"id": "u-learner", "username": "learner"}]
            return 200, {"users": users}, None
        if path == "/api/tokens":
            assert token == ADMIN and body["user_id"] == "u-learner"
            # The token of the checks ends within the hour.
            left_s = (body.get("expires_at_ns", 0) - time.time_ns()) / 1e9
            if not 0 < left_s <= 3600:
                return 400, {"error": "the token of the checks never ends"}, None
            return 201, {"id": "t-lab-check", "token": LEARNER}, None
        if path == "/api/tokens/t-lab-check/revoke":
            assert token == ADMIN
            return 200, {}, None
        if path == f"/api/dora?lei={DEMO_LEI}":
            moved = "dora-moves" in self.faults and self.lab_runs
            # The view says when it was made: each look gets a later time.
            self.looks = getattr(self, "looks", 0) + 1
            return (
                200,
                {
                    "articles": ["art-24"],
                    "score": 71 + bool(moved),
                    "as_of_ns": self.looks,
                },
                None,
            )
        if path == "/api/experiments":
            rows = [{"id": "chaos-latency", "target_environment": "lab"}]
            if token == ADMIN or "learner-sees-demo" in self.faults:
                rows.append({"id": "tour-first-run", "target_environment": "demo"})
            return 200, {"experiments": rows}, None
        found = re.fullmatch(r"/api/experiments/([\w-]+)", path)
        if found:
            run = found[1]
            environment = (
                "lab"
                if run.startswith(("chaos-", "perf-", "dr-", "resilience-"))
                else "demo"
            )
            if "wrong-environment" in self.faults:
                environment = "demo"
            if token == LEARNER and environment != "lab":
                if "learner-sees-demo" not in self.faults:
                    return 404, {}, None
            return (
                200,
                {"experiment": {"id": run, "target_environment": environment}},
                None,
            )
        return 404, {}, None

    def close(self):
        for server in (self.shell, self.kronika):
            server.shutdown()
            server.server_close()


def run_check(faults=(), states=None, up_exit=0, journey=None, env=None):
    """Run make lab-check in a copy of the repository against the stand-ins.
    `env` adds to the environment of the run. Returns the result, the docker
    calls and the requests of the stand-ins."""
    stand = Stand(faults)
    try:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            repo = root / "repo"
            for name in (
                "scripts/lab-check.py",
                "labs/labs.json",
                "labs/kit/labkit/__init__.py",
                "labs/kit/labkit/table.py",
                "scripts/stack_run.py",
            ):
                (repo / name).parent.mkdir(parents=True, exist_ok=True)
                shutil.copy(ROOT / name, repo / name)
            log = root / "calls.log"
            log.write_text("")
            (repo / "scripts/demo-up.sh").write_text(
                f'echo "demo-up $*" >> "{log}"\nexit {up_exit}\n'
            )
            (repo / ".env").write_text(
                f"KRONIKA_BOOTSTRAP_TOKEN={ADMIN}\n"
                f"LAB_LEARNER_PASSWORD={PASSWORD}\n"
                f"KRONIKA_HOST_HTTP_PORT={stand.kronika.server_port}\n"
            )
            if journey is not None:
                (repo / "labs/journey").mkdir(parents=True)
                (repo / "labs/journey/run.sh").write_text(journey)
            stub = root / "bin"
            stub.mkdir()
            (stub / "docker").write_text(f"#!{sys.executable}\n{STUB_DOCKER}")
            (stub / "docker").chmod(0o755)
            result = subprocess.run(
                [sys.executable, str(repo / "scripts/lab-check.py")],
                cwd=root,
                env={
                    "PATH": f"{stub}:{os.environ['PATH']}",
                    "STUB_LOG": str(log),
                    "STUB_PS": json.dumps(states or READY),
                    "STUB_SHELL_PORT": str(stand.shell.server_port),
                    "JOURNEY_LOG": str(root / "journey.log"),
                    "LAB_CHECK_POLL": "0",
                    "LAB_CHECK_WAIT": "0",
                    "NO_PROXY": "*",
                    **(env or {}),
                },
                capture_output=True,
                text=True,
                timeout=60,
            )
            result.journey = (
                (root / "journey.log").read_text()
                if (root / "journey.log").exists()
                else ""
            )
            result.posted = list(stand.posted)
            result.dr_posted = list(stand.dr_posted)
            result.res_posted = list(stand.res_posted)
            return result, log.read_text(), list(stand.seen)
    finally:
        stand.close()


def lines(result, word):
    """The text of each line of the output marked `word`: PASS, FAIL or WARN."""
    plain = re.sub(r"\x1b\[[0-9;]*m", "", result.stdout)
    return [
        line.split(word, 1)[1].strip()
        for line in plain.splitlines()
        if f"  {word}  " in line
    ]


class LabCheckTests(unittest.TestCase):
    def test_it_starts_a_clean_stack_runs_every_lab_and_passes(self):
        result, calls, seen = run_check()
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertTrue(
            result.stdout.startswith(
                "lab-check deletes all the data of the demo stack, Krönika and "
                "SigNoz with it, and starts the stack again from nothing.\n"
            )
        )
        self.assertEqual(calls.splitlines()[0], "demo-up --check")
        passed = lines(result, "PASS")
        for line in (
            "the stack started from nothing",
            "tumultd is healthy",
            "seed is exited 0",
            "the services of the chaos lab are up: chaos-setup exited 0, chaos-target healthy",
            "tour: the lesson first-run with postgres: demo-tour asked for the run and admin, another user, approved it (tier T3)",
            "tour: the lesson first-run with postgres went as planned (completed) and is saved in Krönika",
            "tour: the lesson guardrail with guard-halt went as planned (halted) and is saved in Krönika",
            "tour: Krönika holds the run of first-run in the environment demo",
            "chaos: the lesson latency completed, its checks passed, and it is saved in Krönika",
            "chaos: Krönika holds the run of db-timeout in the environment lab",
            "chaos: Reset answers: Reset of chaos done.",
            "tour: Reset answers: Reset of tour done.",
            "the services of the dr lab are up: dr-setup exited 0, "
            "lab-pg-primary healthy, lab-pg-standby healthy, dr-orders healthy",
            "dr: the lesson backup-restore completed, its checks passed, and it is saved in Krönika",
            "dr: Krönika holds the run of backup-restore in the environment lab",
            "dr: Reset answers: Reset of dr done.",
            "the DORA view of Demo Firm is the same before and after the runs of the environment lab",
            "learner signs in with the password of .env",
            "learner lists the runs of the environment lab only (lab)",
            "learner does not see a run of the environment demo (404)",
            "ALL CHECKS PASSED",
        ):
            self.assertIn(line, passed)
        self.assertEqual(lines(result, "FAIL"), [])

    def test_the_runs_for_demo_firm_go_first_then_the_lab_runs_between_two_views(
        self,
    ):
        _, _, seen = run_check()
        order = [path for _, path in seen]
        dora = [i for i, path in enumerate(order) if path.startswith("/api/dora")]
        tour = [
            i for i, path in enumerate(order) if path.startswith("/tour/api/lessons")
        ]
        chaos = [i for i, path in enumerate(order) if path == "/chaos/api/runs"]
        perf = [
            i for i, path in enumerate(order) if path.startswith("/perf/api/lessons")
        ]
        self.assertEqual(len(chaos), len(CHAOS_LESSONS))
        self.assertEqual(len(perf), len(PERF_LESSONS))
        self.assertLess(max(tour), min(dora))
        self.assertLess(min(dora), min(chaos))
        self.assertGreater(max(dora), max(chaos))
        self.assertLess(max(chaos), min(perf))
        self.assertGreater(max(dora), max(perf))
        dr = [i for i, path in enumerate(order) if path.startswith("/dr/api/lessons")]
        self.assertEqual(len(dr), len(DR_LESSONS))
        self.assertLess(max(perf), min(dr))
        self.assertGreater(max(dora), max(dr))
        resilience = [
            i
            for i, path in enumerate(order)
            if path.startswith("/resilience/api/lessons")
        ]
        self.assertEqual(len(resilience), len(RESILIENCE_LESSONS))
        self.assertLess(max(dr), min(resilience))
        self.assertGreater(max(dora), max(resilience))
        resets = [path for method, path in seen if path.endswith("/api/reset")]
        self.assertEqual(
            resets,
            [
                "/tour/api/reset",
                "/chaos/api/reset",
                "/perf/api/reset",
                "/dr/api/reset",
                "/resilience/api/reset",
            ],
        )

    def test_it_runs_each_dr_lesson_in_order_with_the_right_prediction(self):
        result, _, _ = run_check()
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        right = right_choices("dr-lab/drlab/lessons.json")
        self.assertEqual(
            result.dr_posted,
            [(lesson, {"choice": right[lesson]}) for lesson in DR_LESSONS],
        )

    def test_it_runs_the_resilience_lessons_after_payday_failover_with_the_right_prediction(
        self,
    ):
        result, _, _ = run_check()
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        right = right_choices("resilience-lab/reslab/lessons.json")
        self.assertEqual(
            result.res_posted,
            [(lesson, {"choice": right[lesson]}) for lesson in RESILIENCE_LESSONS],
        )
        passed = lines(result, "PASS")
        for line in (
            "resilience: the lesson payday-failover completed, its checks passed, "
            "and it is saved in Krönika",
            "resilience: Krönika holds the run of payday-failover in the environment lab",
            "resilience: the lesson slow-third-party completed, its checks passed "
            "(Tumult said deviated, as the lesson expects), and it is saved in Krönika",
            "resilience: the lesson timeout-and-fallback completed, its checks passed, "
            "and it is saved in Krönika",
            "resilience: the lesson the-gameday completed, its checks passed, "
            "and it is saved in Krönika",
            "resilience: Krönika holds the run of the-gameday in the environment lab",
            "resilience: Reset answers: Reset of resilience done.",
        ):
            self.assertIn(line, passed)

    def test_a_lab_that_uses_other_labs_waits_for_their_services(self):
        result, _, seen = run_check(states={**READY, "shop": "unhealthy"})
        self.assertEqual(result.returncode, 1)
        self.assertIn(
            "the services of the resilience lab are not all up: shop unhealthy, "
            "dr-setup exited 0, lab-pg-primary healthy, lab-pg-standby healthy, "
            "dr-orders healthy, chaos-setup exited 0, chaos-target healthy",
            lines(result, "FAIL"),
        )
        self.assertEqual(seen, [])

    def test_a_lesson_that_misses_its_target_on_purpose_passes_and_says_so(self):
        # Tumult marks the run deviated; the checks of the lesson expect
        # that, so the lab says completed and the lesson is done.
        result, _, _ = run_check()
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        passed = lines(result, "PASS")
        self.assertIn(
            "dr: the lesson missed-target completed, its checks passed "
            "(Tumult said deviated, as the lesson expects), and it is saved in Krönika",
            passed,
        )
        self.assertIn(
            "dr: the lesson rto-rpo completed, its checks passed, and it is saved in Krönika",
            passed,
        )

    def test_a_dr_lesson_that_fails_stops_the_lessons_after_it(self):
        result, _, _ = run_check(faults={"dr-rto-rpo-fails"})
        self.assertEqual(result.returncode, 1)
        failed = lines(result, "FAIL")
        self.assertIn(
            "dr: the lesson rto-rpo did not complete "
            "(failed: 1 of 5 checks failed: load.error_rate.)",
            failed,
        )
        self.assertIn(
            'dr: the lesson missed-target did not start (409: Finish the lesson "rto-rpo" first.)',
            failed,
        )

    def test_a_dr_lesson_that_fails_fails_the_check_and_says_why(self):
        result, _, _ = run_check(faults={"dr-backup-restore-fails"})
        self.assertEqual(result.returncode, 1)
        self.assertIn(
            "dr: the lesson backup-restore did not complete "
            "(failed: 1 of 5 checks failed: load.error_rate.)",
            lines(result, "FAIL"),
        )

    def test_a_pair_that_is_not_up_fails_and_runs_no_lesson(self):
        result, _, seen = run_check(states={**READY, "lab-pg-standby": "unhealthy"})
        self.assertEqual(result.returncode, 1)
        self.assertIn(
            "the services of the dr lab are not all up: dr-setup exited 0, "
            "lab-pg-primary healthy, lab-pg-standby unhealthy, dr-orders healthy",
            lines(result, "FAIL"),
        )
        self.assertEqual(seen, [])

    def test_a_lab_run_that_moves_the_dora_view_of_demo_firm_fails(self):
        result, _, _ = run_check(faults={"dora-moves"})
        self.assertEqual(result.returncode, 1)
        self.assertIn(
            "the DORA view of Demo Firm changed with the runs of the environment lab: score",
            lines(result, "FAIL"),
        )

    def test_the_view_of_demo_firm_settles_by_its_evidence_not_by_its_clock(self):
        # Each look at the view has a later as_of_ns. The check waits until
        # the evidence stays the same, not until the clock stops.
        settle = {"LAB_CHECK_WAIT": "10", "LAB_CHECK_SETTLE": "0"}
        result, _, seen = run_check(env=settle)
        self.assertEqual(result.returncode, 0, result.stdout)
        looks = [path for _, path in seen if path.startswith("/api/dora")]
        self.assertEqual(len(looks), 4)

    def test_a_learner_that_sees_a_run_of_the_demo_fails(self):
        result, _, _ = run_check(faults={"learner-sees-demo"})
        self.assertEqual(result.returncode, 1)
        failed = lines(result, "FAIL")
        self.assertIn(
            "learner lists the runs of the environment lab only (demo, lab)", failed
        )
        self.assertIn(
            "learner does not see a run of the environment demo (200)", failed
        )

    def test_the_token_of_learner_for_the_checks_ends_soon_and_is_revoked(self):
        for faults in ((), {"learner-sees-demo"}):
            with self.subTest(faults=faults):
                result, _, seen = run_check(faults=faults)
                self.assertIn(
                    "admin gives learner a token for the checks",
                    lines(result, "PASS"),
                )
                paths = [path for _, path in seen]
                # Revoked once the checks of learner are done, also when one fails.
                revoke = paths.index("/api/tokens/t-lab-check/revoke")
                self.assertEqual(paths.count("/api/tokens/t-lab-check/revoke"), 1)
                self.assertGreater(revoke, paths.index("/api/experiments"))
                self.assertIn(
                    "the token of learner for the checks is revoked",
                    lines(result, "PASS"),
                )

    def test_a_lab_run_that_is_not_saved_in_krönika_fails_and_says_why(self):
        result, _, _ = run_check(faults={"lab-not-saved"})
        self.assertEqual(result.returncode, 1)
        self.assertIn(
            "chaos: the lesson latency is not saved in Krönika: Krönika did not answer.",
            lines(result, "FAIL"),
        )

    def test_it_runs_each_perf_lesson_in_order_with_the_right_prediction(self):
        result, _, seen = run_check()
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        right = right_choices()
        self.assertEqual(
            result.posted,
            [(lesson, {"choice": right[lesson]}) for lesson in PERF_LESSONS],
        )
        # Each run ends before the next lesson starts.
        perf = [
            (method, path)
            for method, path in seen
            if path.startswith(("/perf/api/lessons/", "/perf/api/runs/"))
        ]
        self.assertEqual(
            perf,
            [
                call
                for lesson in PERF_LESSONS
                for call in (
                    ("POST", f"/perf/api/lessons/{lesson}/runs"),
                    ("GET", f"/perf/api/runs/perf-{lesson}"),
                )
            ],
        )
        passed = lines(result, "PASS")
        for lesson in PERF_LESSONS:
            self.assertIn(
                f"perf: the lesson {lesson} completed, its checks passed, "
                "and it is saved in Krönika",
                passed,
            )
            self.assertIn(
                f"perf: Krönika holds the run of {lesson} in the environment lab",
                passed,
            )
        self.assertIn("perf: Reset answers: Reset of perf done.", passed)

    def test_a_perf_lesson_that_fails_fails_and_the_lab_refuses_the_next_ones(self):
        result, _, _ = run_check(faults={"perf-baseline-fails"})
        self.assertEqual(result.returncode, 1)
        failed = lines(result, "FAIL")
        self.assertIn(
            "perf: the lesson baseline did not complete "
            "(failed: 1 of 5 checks failed: load.error_rate.)",
            failed,
        )
        self.assertIn(
            'perf: the lesson tail did not start (409: Finish the lesson "baseline" first.)',
            failed,
        )
        refused = [line for line in failed if "did not start (409: " in line]
        self.assertEqual(len(refused), len(PERF_LESSONS) - 1)

    def test_a_perf_run_that_is_not_saved_in_krönika_fails_and_names_the_lesson(
        self,
    ):
        result, _, _ = run_check(faults={"perf-soak-not-saved"})
        self.assertEqual(result.returncode, 1)
        self.assertIn(
            "perf: the lesson soak is not saved in Krönika: Krönika did not answer.",
            lines(result, "FAIL"),
        )
        self.assertIn(
            "perf: the lesson fault completed, its checks passed, and it is saved in Krönika",
            lines(result, "PASS"),
        )

    def test_a_lab_run_that_does_not_end_in_time_fails_and_says_how_long_it_waited(
        self,
    ):
        result, _, _ = run_check(faults={"perf-saturation-never-ends"})
        self.assertEqual(result.returncode, 1)
        self.assertIn(
            "perf: the lesson saturation did not end within 0 s (running)",
            lines(result, "FAIL"),
        )

    def test_a_run_in_another_environment_than_the_table_says_fails(self):
        result, _, _ = run_check(faults={"wrong-environment"})
        self.assertEqual(result.returncode, 1)
        self.assertIn(
            "chaos: Krönika holds the run of latency in the environment lab (it is in demo)",
            lines(result, "FAIL"),
        )

    def test_a_tour_lesson_that_is_refused_held_or_left_waiting_says_why(self):
        name = "tour: the lesson first-run with postgres"
        for fault, said in (
            (
                "tour-refused",
                f"{name} did not ask for its run (The daemon refuses this run: the "
                "target x is not listed)",
            ),
            (
                "approval-refused",
                f"{name}: admin could not approve the run ask-first-run: HTTP 422: "
                "this run is held",
            ),
            (
                "tour-never-ends",
                f"{name} did not go as planned (The run waits for a person.)",
            ),
            (
                "tour-rollback",
                f"{name} did not go as planned (completed in 3.2 seconds)",
            ),
            (
                "no-approver",
                f"{name}: the run ask-first-run was approved by None, not by admin",
            ),
        ):
            with self.subTest(fault=fault):
                result, _, _ = run_check(faults={fault})
                self.assertEqual(result.returncode, 1)
                self.assertIn(said, lines(result, "FAIL"))

    def test_a_tour_lesson_that_does_not_go_as_planned_fails(self):
        result, _, _ = run_check(faults={"tour-fails"})
        self.assertEqual(result.returncode, 1)
        self.assertIn(
            "tour: the lesson first-run with postgres did not go as planned (failed in 3.2 seconds)",
            lines(result, "FAIL"),
        )

    def test_a_stack_that_does_not_start_fails_and_runs_no_lesson(self):
        result, _, seen = run_check(up_exit=3)
        self.assertEqual(result.returncode, 1)
        self.assertIn(
            "the stack did not start: scripts/demo-up.sh --check ended with 3",
            lines(result, "FAIL"),
        )
        self.assertEqual(seen, [])

    def test_a_service_that_is_not_up_fails_and_runs_no_lesson(self):
        result, _, seen = run_check(states={**READY, "labs": "unhealthy"})
        self.assertEqual(result.returncode, 1)
        self.assertIn("labs is healthy (it is unhealthy)", lines(result, "FAIL"))
        self.assertEqual(seen, [])

    def test_it_runs_the_first_time_journey_when_j1_has_written_it(self):
        journey = 'echo "$LAB_SHELL_URL $KRONIKA_URL $LAB_ENV_FILE" > "$JOURNEY_LOG"\n'
        result, _, _ = run_check(journey=journey)
        self.assertEqual(result.returncode, 0, result.stdout)
        self.assertIn(
            "the first-time journey (labs/journey/run.sh)", lines(result, "PASS")
        )
        shell, kronika, env_file = result.journey.split()
        self.assertRegex(shell, r"^http://127\.0\.0\.1:\d+$")
        self.assertRegex(kronika, r"^http://127\.0\.0\.1:\d+$")
        self.assertTrue(env_file.endswith("/repo/.env"))

    def test_a_journey_that_fails_fails_the_check(self):
        result, _, _ = run_check(journey="echo walked off the path\nexit 4\n")
        self.assertEqual(result.returncode, 1)
        self.assertIn(
            "the first-time journey (labs/journey/run.sh) ended with 4",
            lines(result, "FAIL"),
        )
        self.assertIn("walked off the path", result.stdout)

    def test_a_missing_journey_is_a_warning_until_j1_writes_it(self):
        result, _, _ = run_check()
        self.assertIn(
            "the first-time journey is not written yet: J1 adds labs/journey/run.sh",
            lines(result, "WARN"),
        )

    def test_the_makefile_runs_it(self):
        with tempfile.TemporaryDirectory() as directory:
            shutil.copy(ROOT / "Makefile", Path(directory) / "Makefile")
            shown = subprocess.run(
                ["make", "-n", "--no-print-directory", "-C", directory, "lab-check"],
                capture_output=True,
                text=True,
                timeout=30,
                check=True,
            ).stdout
        self.assertEqual(shown.strip(), "python3 scripts/lab-check.py")

    def test_an_argument_starts_nothing(self):
        # The check deletes the data of the stack: --help must not start it.
        with tempfile.TemporaryDirectory() as empty:
            done = subprocess.run(
                [sys.executable, "-B", str(ROOT / "scripts/lab-check.py"), "--help"],
                capture_output=True,
                text=True,
                env={"PATH": empty},
            )
        self.assertEqual(done.returncode, 1)
        self.assertEqual(done.stdout, "")
        self.assertIn("nothing was started", done.stderr)


if __name__ == "__main__":
    unittest.main()

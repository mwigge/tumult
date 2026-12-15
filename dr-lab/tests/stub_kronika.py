"""Krönika as the drill by hand and the plan of a fix of the DR lab see it: a
small HTTP server on a loopback port that keeps manual records and plans as
tumultd does, for the routes the lab calls.

It keeps the rules the lessons lean on: a token is a user with a role and
environments, a record or a plan is entered as the user of the token and
only in its environments, a record is submitted before it is signed off,
and the user who entered a record cannot sign it off. The tests sign off as
reviewer with `sign_off`, as the reviewer does in the page of Krönika. The
DR page lists the records, and names the plan that covers each target.
"""

import json
import re
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from typing import Any
from urllib.parse import parse_qs, urlsplit

LEARNER_TOKEN = "kro_learner_token_of_the_dr_drill_tests"
RUNNER_TOKEN = "kro_lab_runner_token_of_the_dr_drill_tests"
USERS = {
    LEARNER_TOKEN: ("learner", "operator", ["lab"]),
    RUNNER_TOKEN: ("lab-runner", "operator", []),
}
RECORD = re.compile(r"^/api/manual/experiments/([^/]+)(/submit|/audit/verify)?$")
PLAN = re.compile(r"^/api/manual/plans/([^/]+)$")
WRITERS = ("operator", "approver", "admin")
# What a plan must hold, as `POST /api/manual/plans` asks for it.
PLAN_FIELDS = ("name", "exercise_type", "owner", "due_at_ns")


class StubKronika:
    """The records, the calls the lab made, and the answers to refuse."""

    def __init__(self) -> None:
        self.records: dict[str, dict[str, Any]] = {}
        # The body of each record as the lab sent it, by the id of the record.
        self.sent: dict[str, dict[str, Any]] = {}
        self.calls: list[tuple[str, str, str]] = []
        self.refuse: dict[tuple[str, str], tuple[int, str]] = {}
        self.forgotten: set[str] = set()
        # The plans, by id, with the user who made each one.
        self.plans: dict[str, dict[str, Any]] = {}
        stub = self

        class Handler(BaseHTTPRequestHandler):
            def do_GET(self) -> None:
                stub.answer(self, "GET")

            def do_POST(self) -> None:
                stub.answer(self, "POST")

            def log_message(self, *args) -> None:
                return

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.url = f"http://127.0.0.1:{self.server.server_port}"
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()

    def close(self) -> None:
        if not self.thread.is_alive():
            return
        self.server.shutdown()
        self.server.server_close()
        self.thread.join()

    def answer(self, handler: BaseHTTPRequestHandler, method: str) -> None:
        size = int(handler.headers.get("Content-Length") or 0)
        body = json.loads(handler.rfile.read(size) or b"{}")
        bearer = (handler.headers.get("Authorization") or "").removeprefix("Bearer ")
        path = urlsplit(handler.path).path
        self.calls.append((method, path, bearer))
        status, answer = self.route(method, handler.path, body, bearer)
        data = json.dumps(answer).encode()
        handler.send_response(status)
        handler.send_header("Content-Type", "application/json")
        handler.send_header("Content-Length", str(len(data)))
        handler.end_headers()
        handler.wfile.write(data)

    def route(self, method: str, target: str, body: dict, bearer: str):
        path = urlsplit(target).path
        if (method, path) in self.refuse:
            status, reason = self.refuse.pop((method, path))
            return status, {"error": reason}
        user = USERS.get(bearer)
        if user is None:
            return 401, {"error": "unauthorized"}
        name, role, scopes = user
        if (method, path) == ("POST", "/api/manual/experiments"):
            return self.enter(body, name, role, scopes)
        if (method, path) == ("POST", "/api/manual/plans"):
            return self.plan(body, name, role, scopes)
        if (method, path) == ("GET", "/api/dr"):
            query = parse_qs(urlsplit(target).query)
            return 200, {
                "targets": self.dr_targets(query),
                "tests": self.dr_tests(query),
            }
        planned = PLAN.match(path)
        if planned:
            found = self.plans.get(planned[1])
            if method != "GET" or found is None or not visible(found, scopes):
                return 404, {"error": "plan not found"}
            return 200, {"plan": found, "audit": []}
        matched = RECORD.match(path)
        record = self.records.get(matched[1]) if matched else None
        if (
            record is None
            or not visible(record, scopes)
            or matched[1] in self.forgotten
        ):
            return 404, {"error": "manual experiment not found"}
        if method == "POST" and matched[2] == "/submit":
            return self.submit(record, name, role)
        if method == "GET" and matched[2] == "/audit/verify":
            return 200, {"experiment_id": record["id"], "ok": True, "chain_valid": True}
        if method == "GET" and matched[2] is None:
            return 200, self.detail(record)
        return 405, {"error": "method not allowed"}

    def enter(self, body: dict, name: str, role: str, scopes: list[str]):
        if role not in WRITERS:
            return 403, {"error": "forbidden"}
        if scopes and body.get("target_environment") not in scopes:
            return 403, {"error": "environment is outside the principal's scopes"}
        record_id = f"rec-{len(self.records) + 1:04d}"
        self.sent[record_id] = body
        self.records[record_id] = {
            **body,
            "id": record_id,
            "status": "draft",
            "entered_by": name,
            "reviewed_by": None,
            "signoffs": [],
        }
        return 201, {"id": record_id}

    def submit(self, record: dict, name: str, role: str):
        if role not in WRITERS:
            return 403, {"error": "forbidden"}
        if record["status"] != "draft":
            return 409, {"error": f"record is {record['status']}, not draft"}
        record["status"] = "submitted"
        record["submitted_by"] = name
        return 200, {"ok": True}

    def sign_off(self, record_id: str, by: str, note: str | None = None) -> None:
        """Approve the record as `by`, or reject it with a note, as the page
        of Krönika does. The one who entered the record cannot."""
        record = self.records[record_id]
        if by == record["entered_by"]:
            raise PermissionError("a reviewer must differ from the one who entered it")
        if record["status"] != "submitted":
            raise ValueError(f"record is {record['status']}, not submitted")
        decision = "rejected" if note else "approved"
        record["signoffs"].append({"signed_by": by, "decision": decision, "note": note})
        record["status"] = "rejected" if note else "verified"
        record["reviewed_by"] = by

    def detail(self, record: dict) -> dict:
        experiment = {key: value for key, value in record.items() if key != "signoffs"}
        needed = 1 if record["status"] in {"draft", "submitted"} else 0
        return {
            "experiment": experiment,
            "signoffs": record["signoffs"],
            "signoffs_required": 1,
            "signoffs_needed": needed,
        }

    def plan(self, body: dict, name: str, role: str, scopes: list[str]):
        """Make a plan as `POST /api/manual/plans` does: planned, made by the
        user of the token, in one of its environments."""
        if role not in WRITERS:
            return 403, {"error": "forbidden"}
        if scopes and body.get("target_environment") not in scopes:
            return 403, {"error": "environment is outside the principal's scopes"}
        missing = [field for field in PLAN_FIELDS if field not in body]
        if missing:
            return 422, {"error": f"missing field '{missing[0]}'"}
        plan_id = f"plan-{len(self.plans) + 1:04d}"
        self.plans[plan_id] = {
            **body,
            "id": plan_id,
            "status": "planned",
            "created_by": name,
        }
        return 201, {"id": plan_id}

    def dr_targets(self, query: dict[str, list[str]]) -> list[dict]:
        """The target of the query in the due register, with the planned
        plan that covers it, due first."""
        target = (query.get("target") or [None])[0]
        environment = (query.get("environment") or [None])[0]
        covering = sorted(
            (
                plan
                for plan in self.plans.values()
                if plan["status"] == "planned"
                and plan.get("target_system") == target
                and plan.get("target_environment") == environment
            ),
            key=lambda plan: plan["due_at_ns"],
        )
        plan = (
            {"id": covering[0]["id"], "due_at_ns": covering[0]["due_at_ns"]}
            if covering
            else None
        )
        return [{"system": target, "environment": environment, "plan": plan}]

    def dr_tests(self, query: dict[str, list[str]]) -> list[dict]:
        """The manual records the DR page lists: submitted or verified."""
        target = (query.get("target") or [None])[0]
        return [
            {
                "test_id": f"manual:{record['id']}",
                "origin": "manual",
                "evidence_id": record["id"],
                "reviewer": record["reviewed_by"],
            }
            for record in self.records.values()
            if record["status"] in {"submitted", "verified"}
            and record.get("target_system") == target
        ]

    def posts(self) -> list[tuple[str, str]]:
        """The writes the lab made, each with the user of its token."""
        return [
            (path, USERS.get(bearer, ("nobody",))[0])
            for method, path, bearer in self.calls
            if method == "POST"
        ]


def visible(record: dict, scopes: list[str]) -> bool:
    return not scopes or record.get("target_environment") in scopes

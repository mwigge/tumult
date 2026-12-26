"""Stand-ins for tumult-mcp and tumultd, as small HTTP servers on 127.0.0.1.

The Tour lab talks to them over real HTTP, as it talks to the stack.
`StubMcp` answers the Streamable HTTP of tumult-mcp: `initialize` opens a
session, the initialized notice is taken, and `tools/call` answers with the
result a test sets for each tool. `StubDaemon` answers
`GET /api/experiments/<id>` and `GET /api/slos/<id>` as tumultd does.
"""

import json
import threading
from collections.abc import Callable
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from typing import Any

import pytest

MCP_TOKEN = "kro_token_for_mcp_of_demo_tour_for_the_tests"
LAB_TOKEN = "kro_lab_runner_token_for_the_tour_tests"


def tool_result(text: str = "", structured: dict | None = None, error=False) -> dict:
    """A `tools/call` result as tumult-mcp gives it."""
    result: dict[str, Any] = {"content": [{"type": "text", "text": text}]}
    if structured is not None:
        result["structuredContent"] = structured
    if error:
        result["isError"] = True
    return result


RUN_ID = "5b1c7a52-0000-8000-8000-000000000001"
EVIDENCE_ID = "run-of-the-tour"


def fact_result(facts: dict) -> dict:
    """The result of a tool that asks the daemon: its facts."""
    return tool_result(json.dumps(facts), {"facts": facts})


def dry_run_result(**over: Any) -> dict:
    """The result of `tumult_dry_run` for a plan the daemon would take."""
    told = {
        "allowed": True,
        "refusals": [],
        "tier": "T3",
        "needs_approval": True,
        "approver_role": "admin",
        "execution_hash": "hash-of-the-plan",
        "cannot_approve": None,
    }
    return fact_result({**told, **over})


def state_result(state: str, **over: Any) -> dict:
    """The result of `tumult_submit_run` and of `tumult_run_status` for a run
    of the Tour in the state `state`."""
    # The daemon keeps the id from before the first step, also when the run
    # then leaves no evidence.
    ended = state in {"passed", "deviated", "failed", "aborted", "rollback_pending"}
    told = {
        "run_id": RUN_ID,
        "state": state,
        "requested_by": "demo-tour",
        "approved_by": None if state == "pending_approval" else "admin",
        "error": None,
        "experiment_id": EVIDENCE_ID if ended else None,
        "approval": {
            "tier": "T3",
            "approver_role": "admin",
            "expires_at_ns": 1800000000000000000,
            "cannot_approve": None,
        },
        "trail": [{"at_ns": 1, "event": "requested", "actor": "demo-tour"}],
    }
    return fact_result({**told, **over})


def found_result(status: str = "completed", costs: list | None = None) -> dict:
    """The result of `tumult_run_findings` for the evidence of the run."""
    run = {
        "id": EVIDENCE_ID,
        "name": "Demo — PostgreSQL connection kill",
        "status": status,
        "duration_ns": 3_200_000_000,
    }
    return fact_result({"run": run, "slo_costs": costs or []})


# What tumult-mcp says of evidence that Krönika does not hold, and of a run
# the daemon does not know.
NO_EVIDENCE = tool_result(
    "no run with this id that you may see; tumult_manual_get reads a manual record",
    error=True,
)
UNKNOWN_RUN = tool_result(f'unknown run id "{RUN_ID}"', error=True)


def serve(server: ThreadingHTTPServer) -> threading.Thread:
    """Serve on a thread that stops soon after a shutdown."""
    thread = threading.Thread(
        target=server.serve_forever, kwargs={"poll_interval": 0.05}, daemon=True
    )
    thread.start()
    return thread


DISCOVER = tool_result("Plugins: 12\nActions: 34\n")
VALIDATE = tool_result(
    "Valid: 'Demo — PostgreSQL connection kill' — 1 method steps, 0 rollbacks"
)
WHOAMI = tool_result("operator", {"role": "operator", "authenticated": True})


class StubMcp:
    """tumult-mcp on a loopback port: each request it saw, and the result of
    each tool. A result may be a function of the arguments of the call."""

    def __init__(self) -> None:
        self.results: dict[str, dict | Callable[[dict], dict]] = {
            "tumult_discover": DISCOVER,
            "tumult_validate": VALIDATE,
            "tumult_dry_run": dry_run_result(),
            "tumult_submit_run": state_result("pending_approval"),
            "tumult_run_status": state_result("pending_approval"),
            "tumult_run_findings": found_result(),
            "tumult_whoami": WHOAMI,
        }
        self.seen: list[dict] = []
        self.status = 200
        self.stream = True
        self.session = True
        self.rpc_error: str | None = None
        self.body: str | None = None
        self.sessions = 0
        # The sessions that are open now, as the server keeps them.
        self.open: set[str] = set()
        self.closes = 200
        stub = self

        class Handler(BaseHTTPRequestHandler):
            def do_POST(self) -> None:
                size = int(self.headers.get("Content-Length", "0"))
                message = json.loads(self.rfile.read(size))
                stub.seen.append(
                    {
                        "path": self.path,
                        "method": message.get("method"),
                        "params": message.get("params"),
                        "authorization": self.headers.get("Authorization"),
                        "session": self.headers.get("mcp-session-id"),
                        "accept": self.headers.get("Accept"),
                    }
                )
                stub.answer(self, message)

            def do_DELETE(self) -> None:
                if stub.closes == 200:
                    stub.open.discard(self.headers.get("mcp-session-id"))
                self.send_response(stub.closes)
                self.send_header("Content-Length", "0")
                self.end_headers()

            def log_message(self, *args) -> None:
                return

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.url = f"http://127.0.0.1:{self.server.server_port}"
        self.thread = serve(self.server)

    def calls(self) -> list[tuple[str, dict]]:
        """The tool calls it saw: the name and the arguments of each."""
        return [
            (seen["params"]["name"], seen["params"]["arguments"])
            for seen in self.seen
            if seen["method"] == "tools/call"
        ]

    def answer(self, handler: BaseHTTPRequestHandler, message: dict) -> None:
        if self.status != 200:
            self.send(handler, self.status, {"error": "no"})
            return
        if message.get("method") == "notifications/initialized":
            handler.send_response(202)
            handler.send_header("Content-Length", "0")
            handler.end_headers()
            return
        if self.rpc_error:
            reply = {"code": -32602, "message": self.rpc_error}
            self.send(
                handler, 200, {"jsonrpc": "2.0", "id": message["id"], "error": reply}
            )
            return
        result = self.result(message)
        headers = {}
        if message["method"] == "initialize" and self.session:
            self.sessions += 1
            headers["mcp-session-id"] = f"session-{self.sessions}"
            self.open.add(headers["mcp-session-id"])
        reply = {"jsonrpc": "2.0", "id": message["id"], "result": result}
        self.send(handler, 200, reply, headers)

    def result(self, message: dict) -> dict:
        if message["method"] == "initialize":
            return {"protocolVersion": "2025-11-25", "capabilities": {}}
        name = message["params"]["name"]
        found = self.results[name]
        return found(message["params"]["arguments"]) if callable(found) else found

    def send(
        self,
        handler: BaseHTTPRequestHandler,
        status: int,
        reply: dict,
        headers: dict | None = None,
    ) -> None:
        if self.body is not None:
            data, kind = self.body.encode(), "text/plain"
        elif self.stream:
            text = f"event: message\ndata: {json.dumps(reply)}\n\n"
            data, kind = text.encode(), "text/event-stream"
        else:
            data, kind = json.dumps(reply).encode(), "application/json"
        handler.send_response(status)
        handler.send_header("Content-Type", kind)
        for name, value in (headers or {}).items():
            handler.send_header(name, value)
        handler.send_header("Content-Length", str(len(data)))
        handler.end_headers()
        handler.wfile.write(data)

    def close(self) -> None:
        if not self.thread.is_alive():
            return
        self.server.shutdown()
        self.server.server_close()
        self.thread.join()


def slo_page(name: str, band: str | None, reason: str, left: float | None) -> dict:
    """The answer of `GET /api/slos/<id>`, with the test advice of the SLO."""
    advice = {"band": band, "reason": reason, "budget_left": left, "burn_rate": 0.8}
    return {"slo": {"name": name, "test_advice": advice}}


class StubDaemon:
    """tumultd on a loopback port: the runs and the pages of SLOs it holds,
    and each request seen."""

    def __init__(self) -> None:
        self.runs: set[str] = set()
        self.slos: dict[str, dict] = {}
        self.status: int | None = None
        self.text: str | None = None
        self.seen: list[tuple[str, str | None]] = []
        daemon = self

        class Handler(BaseHTTPRequestHandler):
            def do_GET(self) -> None:
                daemon.seen.append((self.path, self.headers.get("Authorization")))
                status, body = daemon.answer(self.path)
                data = (
                    json.dumps(body) if daemon.text is None else daemon.text
                ).encode()
                self.send_response(status)
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)

            def log_message(self, *args) -> None:
                return

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.url = f"http://127.0.0.1:{self.server.server_port}"
        self.thread = serve(self.server)

    def answer(self, path: str) -> tuple[int, dict]:
        """The status and the body of the answer for `path`."""
        if self.status is not None:
            return self.status, {}
        if path.startswith("/api/slos/"):
            page = self.slos.get(path.removeprefix("/api/slos/"))
            return (200, page) if page else (404, {})
        run_id = path.removeprefix("/api/experiments/")
        return (200 if run_id in self.runs else 404), {}

    def close(self) -> None:
        if not self.thread.is_alive():
            return
        self.server.shutdown()
        self.server.server_close()
        self.thread.join()


@pytest.fixture
def mcp():
    stub = StubMcp()
    yield stub
    stub.close()


@pytest.fixture
def mcp_token_file(tmp_path):
    """The token of the Tour where lab-setup writes it, for the labs."""
    path = tmp_path / "demo-tour.token"
    path.write_text(MCP_TOKEN + "\n")
    return path


@pytest.fixture
def daemon():
    stub = StubDaemon()
    yield stub
    stub.close()

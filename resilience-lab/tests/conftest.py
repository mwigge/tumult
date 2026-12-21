"""Stubs of the shop, the DR pair, the orders app and the payment provider,
and a fake Tumult, so the tests drive the real code of the resilience lab.

Each stub is a real HTTP server on a loopback port. The stub shop answers
`GET /health` as the shop does, and takes `POST /admin/build` with the
control token: with `"downstream": true` it calls the orders app from then
on, with `"downstream": "payment"` the payment provider, and without it, it
works alone again. The stub pair answers the control programs of the lab
Postgres image, and the stub orders app answers `/health` as the orders app
does. The stub payment provider answers as the teaching API of the chaos
lab: `/health` says its fault, and `/fault` and `/reset` take the token.

The fake Tumult is a real program. For a run it writes down its arguments
and its environment, then writes a journal: the file `journal.toon` next to
it when a test put one there, else the journal of the lesson the experiment
is from (tests/journals), unless the file `act` next to it says `hang`
(sleep until stopped) or `no-journal` (exit 2). For `gameday run` it writes
the journal of the GameDay next to the GameDay file, as Tumult does, and
exits 1 when `act` says `exit-1`. For `slo check` it writes down its
arguments and prints what the real `tumult slo check` printed on the
recorded journal the run copied (tests/journals/<lesson>.slo-check.txt),
with its exit code; on a journal a test gave, it prints that of Payday
failover.

The journal of each lesson is a run of the real Tumult of this tree on the
real experiment. Payday failover ran with the real shop in downstream mode
and a stand-in of the pair and of the orders app; the steps of the Postgres
plugin print what the plugin prints. A slow third party and A timeout and a
fallback ran with the real shop paying at the real teaching API of the
chaos lab, and oha. So did the small and the heavy test of From budget to
evidence, each with the SLO file of the shop (tumult run --slo). The GameDay ran with `tumult gameday run`, the real
shop, the real teaching API, oha as the shared load and the stand-in pair.
So each has the shape and the pace of a run in the stack. The live proof
records the real ones.
"""

import json
import sys
import threading
from collections.abc import Iterator
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

import pytest

TOKEN = "private-resilience-lab-control-token-0123456789"
PASSWORD = "superuser-password-of-the-resilience-tests"
JOURNALS = Path(__file__).resolve().parent / "journals"
PAYDAY = JOURNALS / "payday-failover.journal.toon"
SLOW = JOURNALS / "slow-third-party.journal.toon"
FALLBACK = JOURNALS / "timeout-and-fallback.journal.toon"
GAMEDAY = JOURNALS / "the-gameday.journal.toon"
BUDGET_SMALL = JOURNALS / "budget-small.journal.toon"
BUDGET_HEAVY = JOURNALS / "budget-heavy.journal.toon"
# The journal the fake Tumult writes for the first line of an experiment.
JOURNAL_OF_TITLE = {
    "title: lab resilience a slow third party on build 1.0.0": str(SLOW),
    "title: lab resilience a slow third party on build 1.5.0": str(FALLBACK),
    "title: lab resilience the small test of the checkout": str(BUDGET_SMALL),
    "title: lab resilience the heavy test of the checkout": str(BUDGET_HEAVY),
}

FAKE_TUMULT = """#!{python}
import json, os, pathlib, shutil, sys, time
if sys.argv[1:] == ["--version"]:
    print("tumult 3.1.1")
    raise SystemExit(0)
here = pathlib.Path(sys.argv[0]).resolve().parent
folder = pathlib.Path.cwd()
if sys.argv[1:3] == ["tools", "allow-host"]:
    with (folder / "allowed").open("a") as allowed:
        allowed.write(json.dumps(sys.argv[1:]) + "\\n")
    raise SystemExit(0)
if sys.argv[1:3] == ["slo", "check"]:
    (folder / "slo-args").write_text(json.dumps(sys.argv[1:]))
    recorded = pathlib.Path((folder / "recorded").read_text())
    output = recorded.with_name(recorded.name.replace(".journal.toon", ".slo-check.txt"))
    if not output.exists():
        output = pathlib.Path({journal!r}.replace(".journal.toon", ".slo-check.txt"))
    text = output.read_text()
    print(text, end="")
    raise SystemExit(0 if "Target met" in text else 1 if "Target missed" in text else 4)
(folder / "args").write_text(json.dumps(sys.argv[1:]))
(folder / "env").write_text(json.dumps(dict(os.environ)))
act_file = here / "act"
act = act_file.read_text().strip() if act_file.exists() else ""
if act == "hang":
    time.sleep(60)
if act == "no-journal":
    raise SystemExit(2)
given = here / "journal.toon"
if sys.argv[1:3] == ["gameday", "run"]:
    day = pathlib.Path(sys.argv[3])
    shutil.copy(given if given.exists() else {gameday!r}, day.with_suffix(".journal.toon"))
    raise SystemExit(1 if act == "exit-1" else 0)
title = pathlib.Path(sys.argv[2]).read_text().splitlines()[0]
journal = {journals!r}.get(title, {journal!r})
copied = given if given.exists() else pathlib.Path(journal)
(folder / "recorded").write_text(str(copied))
shutil.copy(copied, sys.argv[4])
"""


class Server:
    """A small JSON server on a loopback port that keeps each request with
    its JSON body."""

    def __init__(self, answer) -> None:
        self.seen: list[tuple[str, str, object]] = []
        server = self

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, format: str, *args: object) -> None:
                return

            def handle_any(self) -> None:
                size = int(self.headers.get("Content-Length", "0"))
                body = json.loads(self.rfile.read(size) or b"null")
                server.seen.append((self.command, self.path, body))
                status, answer_body = answer(self, body)
                data = json.dumps(answer_body).encode()
                self.send_response(status)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)

            do_GET = handle_any
            do_POST = handle_any

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.url = f"http://127.0.0.1:{self.server.server_port}"
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def close(self) -> None:
        self.server.shutdown()
        self.server.server_close()


def authorized(handler: BaseHTTPRequestHandler) -> bool:
    return handler.headers.get("Authorization") == "Bearer " + TOKEN


class StubShop:
    """The shop: its build, whether it calls the orders app or the payment
    provider, and whether a build call may change that (`obeys`)."""

    def __init__(self) -> None:
        self.build = "1.0.0"
        self.calls_orders = False
        self.calls_payment = False
        self.obeys = True
        self.down = False
        self.server = Server(self._answer)
        self.url = self.server.url

    def _answer(self, handler: BaseHTTPRequestHandler, body: object):
        if self.down:
            return 503, {"error": "down"}
        if handler.path == "/health":
            health: dict[str, object] = {"status": "ok", "build": self.build}
            if self.calls_orders:
                health["downstream"] = {"url": "http://dr-orders:8080/health"}
            if self.calls_payment:
                health["payment"] = {"url": "http://chaos-target:5000/work"}
            return 200, health
        if not authorized(handler):
            return 401, {"error": "Control token required"}
        if handler.path == "/admin/build" and isinstance(body, dict):
            self.build = body["build"]
            if self.obeys:
                self.calls_orders = body.get("downstream") is True
                self.calls_payment = body.get("downstream") == "payment"
            return 202, {"status": "restarting", "build": self.build}
        return 404, {"error": "Not found"}

    def builds(self) -> list[object]:
        """The body of each build call, in order."""
        return [
            body for method, path, body in self.server.seen if path == "/admin/build"
        ]

    def close(self) -> None:
        self.server.close()


class StubPair:
    """The control programs of the pair: the status each answers, and the
    calls to refuse with HTTP 500 as (server, path)."""

    def __init__(self) -> None:
        self.refuse: set[tuple[str, str]] = set()
        self.log: list[tuple[str, str, object]] = []
        self.status = {
            "lab-pg-primary": {
                "state": "running",
                "takes_writes": True,
                "replication": None,
                "busy": None,
                "last_error": None,
            },
            "lab-pg-standby": {
                "state": "running",
                "takes_writes": False,
                "replication": "streaming",
                "busy": None,
                "last_error": None,
            },
        }
        self.servers = {name: Server(self._answer(name)) for name in self.status}

    def _answer(self, name: str):
        def answer(handler: BaseHTTPRequestHandler, body: object):
            if not authorized(handler):
                return 401, {"error": "control authentication required"}
            if handler.path != "/status":
                self.log.append((name, handler.path, body))
            if (name, handler.path) in self.refuse:
                return 500, {"error": "refused by the test"}
            return 200, self.status[name]

        return answer

    def url(self, name: str) -> str:
        return self.servers[name].url

    def calls(self) -> list[tuple[str, str, object]]:
        """Each call to a control program other than /status, in order: the
        server, the path and the body."""
        return list(self.log)

    def close(self) -> None:
        for server in self.servers.values():
            server.close()


class StubOrders:
    """The orders app: /health answers `status`."""

    def __init__(self) -> None:
        self.status = 200
        self.server = Server(self._answer)
        self.url = self.server.url

    def _answer(self, handler: BaseHTTPRequestHandler, body: object):
        ok = self.status == 200
        return self.status, {
            "status": "ok" if ok else "down",
            "error": None if ok else "connection refused",
            "server": "lab-pg-primary:5432" if ok else None,
        }

    def close(self) -> None:
        self.server.close()


class StubPayment:
    """The payment provider, the teaching API of the chaos lab: /health says
    its fault, and /fault and /reset take the control token. `down` makes
    it answer 503 to everything, and `sticky` keeps its fault after a reset."""

    def __init__(self) -> None:
        self.fault: str | None = None
        self.down = False
        self.sticky = False
        self.server = Server(self._answer)
        self.url = self.server.url

    def _answer(self, handler: BaseHTTPRequestHandler, body: object):
        if self.down:
            return 503, {"error": "down"}
        if handler.path == "/health":
            return 200, {"status": "ok", "simulation": True, "fault": self.fault}
        if not authorized(handler):
            return 401, {"error": "Control authentication required"}
        if handler.path == "/reset":
            if not self.sticky:
                self.fault = None
            return 200, {"status": "reset"}
        if handler.path == "/fault" and isinstance(body, dict):
            self.fault = body["fault"]
            return 200, {"status": "injected", "fault": self.fault}
        return 404, {"error": "Not found"}

    def calls(self) -> list[tuple[str, object]]:
        """Each control call, in order: the path and the body."""
        return [
            (path, body) for method, path, body in self.server.seen if path != "/health"
        ]

    def close(self) -> None:
        self.server.close()


@pytest.fixture
def payment() -> Iterator[StubPayment]:
    stub = StubPayment()
    yield stub
    stub.close()


@pytest.fixture
def shop() -> Iterator[StubShop]:
    stub = StubShop()
    yield stub
    stub.close()


@pytest.fixture
def pair() -> Iterator[StubPair]:
    stub = StubPair()
    yield stub
    stub.close()


@pytest.fixture
def orders_app() -> Iterator[StubOrders]:
    stub = StubOrders()
    yield stub
    stub.close()


@pytest.fixture
def fake_tumult(tmp_path: Path) -> Path:
    binary = tmp_path / "bin" / "tumult"
    binary.parent.mkdir()
    binary.write_text(
        FAKE_TUMULT.format(
            python=sys.executable,
            journal=str(PAYDAY),
            journals=JOURNAL_OF_TITLE,
            gameday=str(GAMEDAY),
        )
    )
    binary.chmod(0o700)
    return binary


def act(fake: Path, what: str) -> None:
    """Make the fake Tumult act out `what` in its next runs."""
    (fake.parent / "act").write_text(what)


def journal_of(fake: Path, text: str) -> None:
    """Make the fake Tumult write this journal in its next runs."""
    (fake.parent / "journal.toon").write_text(text)

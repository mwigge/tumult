"""A stub shop and a fake Tumult, so the tests drive the real lab code.

The stub shop is a real HTTP server on a loopback port. It answers /health
with its build, /checkout with 200, and the control calls of the real shop
with its token, and it keeps each control call it got. With `restart_s` it
restarts after a build call as the real shop does: it answers 202, stops
listening, and listens again `restart_s` later, on the new build. Until it
listens again it answers on its old build, as the real shop does until its
new process starts. With no `restart_s` the new build is there at once.

The fake Tumult is a real program. For a run it writes down its arguments,
its environment and what the shop answered on /health when it started,
then writes a journal: the recorded journal of the lesson the experiment
names (tests/journals), unless the file `act` next to it says otherwise:
`hang` (sleep until stopped), `no-journal` (exit 2) or the name of the
journal of another lesson.

For `tumult perf` it writes down its arguments and its environment, prints
a recorded answer of Krönika (tests/journals/<name>.perf.json, `regressed`
unless the file `perf-act` names another) and exits as `tumult perf` does
for its verdict: 3 for regressed, 4 for inconclusive, else 0. `perf-act`
may also say `error` (a refusal on stderr, exit 1) or `hang`.

For `tumult slo check` it writes down its arguments and prints what the real
`tumult slo check` printed on the recorded journal the run copied
(tests/journals/<lesson>.slo-check.txt), with its exit code. The file
`slo-act` next to it may say `error` (a refusal on stderr, exit 1) instead.
"""

import json
import sys
import threading
import time
from collections.abc import Iterator
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any

import pytest

from labkit.slo import read_check
from perflab.engine import SLO_FILE

TOKEN = "private-perf-lab-control-token-0123456789"
JOURNALS = Path(__file__).resolve().parent / "journals"


def slo_check_output(name: str) -> tuple[int, str]:
    """What the real `tumult slo check` printed on the recorded journal of
    the lesson `name`, with the shop's SLO file, and its exit code."""
    text = (JOURNALS / f"{name}.slo-check.txt").read_text()
    if "Target met by this run" in text:
        return 0, text
    if "Target missed by this run" in text:
        return 1, text
    return 4, text


def slo_check_of(name: str) -> dict[str, Any]:
    """The SLO check of the recorded run of the lesson `name`."""
    code, text = slo_check_output(name)
    return read_check(SLO_FILE, code, text, "")


FAKE_TUMULT = """#!{python}
import json, os, pathlib, shutil, sys, time, urllib.request
if sys.argv[1:] == ["--version"]:
    print("tumult 3.1.1")
    raise SystemExit(0)
here = pathlib.Path(sys.argv[0]).resolve().parent
folder = pathlib.Path.cwd()
if sys.argv[1:3] == ["tools", "allow-host"]:
    (folder / "allowed").write_text(json.dumps(sys.argv[1:]))
    raise SystemExit(0)
if sys.argv[1:3] == ["slo", "check"]:
    (folder / "slo-args").write_text(json.dumps(sys.argv[1:]))
    slo_file = here / "slo-act"
    if slo_file.exists() and slo_file.read_text().strip() == "error":
        print("Error: cannot read the journal journal.toon", file=sys.stderr)
        raise SystemExit(1)
    text = pathlib.Path({journals!r} + "/" + (folder / "lesson").read_text() + ".slo-check.txt").read_text()
    print(text, end="")
    code = 0 if "Target met" in text else 1 if "Target missed" in text else 4
    raise SystemExit(code)
if sys.argv[1:2] == ["perf"]:
    (folder / "perf-args").write_text(json.dumps(sys.argv[1:]))
    (folder / "perf-env").write_text(json.dumps(dict(os.environ)))
    perf_file = here / "perf-act"
    answer = perf_file.read_text().strip() if perf_file.exists() else "regressed"
    if answer == "hang":
        time.sleep(60)
    if answer == "error":
        print("Error: perf answered HTTP 401 Unauthorized: invalid token", file=sys.stderr)
        raise SystemExit(1)
    text = pathlib.Path({journals!r} + "/" + answer + ".perf.json").read_text()
    print(text)
    verdict = json.loads(text)["verdict"]
    raise SystemExit({{"regressed": 3, "inconclusive": 4}}.get(verdict, 0))
(folder / "args").write_text(json.dumps(sys.argv[1:]))
(folder / "env").write_text(json.dumps(dict(os.environ)))
try:
    with urllib.request.urlopen(os.environ["LAB_SHOP_URL"] + "/health", timeout=1) as answer:
        shop = json.loads(answer.read())
except OSError as error:
    shop = {{"down": str(error)}}
(folder / "shop").write_text(json.dumps(shop))
act_file = here / "act"
act = act_file.read_text().strip() if act_file.exists() else ""
if act == "hang":
    time.sleep(60)
if act == "no-journal":
    raise SystemExit(2)
title = next(
    line.split(" ", 1)[1]
    for line in pathlib.Path(sys.argv[2]).read_text().splitlines()
    if line.startswith("title: ")
)
lesson = act or title.split()[2]
(folder / "lesson").write_text(lesson)
shutil.copy({journals!r} + "/" + lesson + ".journal.toon", sys.argv[4])
"""


class StubShop:
    """The shop of the lab as the control API sees it, on a loopback port."""

    def __init__(self) -> None:
        self.build = "1.0.0"
        self.calls: list[tuple[str, dict]] = []
        # Control calls to answer with 500: by path, or by body.
        self.refuse: set[str] = set()
        self.refuse_bodies: list[dict] = []
        # What /health answers in place of the health of the shop.
        self.health_answer: object = None
        # How long a build call keeps the shop from listening, as a restart.
        self.restart_s = 0.0
        # A shop that comes back on its old build after a build call.
        self.stuck = False
        # What a checkout gets: 200, or 503 when the queue is full.
        self.checkout_status = 200
        stub = self

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, format: str, *args: object) -> None:
                return

            def reply(self, status: int, body: object) -> None:
                data = json.dumps(body).encode()
                self.send_response(status)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)

            def do_GET(self) -> None:
                if self.path == "/health":
                    answer = stub.health_answer
                    self.reply(200, stub.health() if answer is None else answer)
                    return
                if self.path == "/checkout":
                    self.reply(stub.checkout_status, {})
                    return
                self.reply(404, {})

            def do_POST(self) -> None:
                length = int(self.headers.get("Content-Length", "0"))
                body = json.loads(self.rfile.read(length) or b"{}")
                if self.headers.get("Authorization") != "Bearer " + TOKEN:
                    self.reply(401, {"error": "Control token required"})
                    return
                stub.calls.append((self.path, body))
                if self.path in stub.refuse or body in stub.refuse_bodies:
                    self.reply(500, {"error": "refused by the test"})
                    return
                if self.path == "/admin/build":
                    build = body["build"]
                    if not stub.restart_s:
                        stub.switch(build)
                    self.reply(202, {"status": "restarting", "build": build})
                    if stub.restart_s:
                        threading.Thread(
                            target=stub.restart, args=(build,), daemon=True
                        ).start()
                    return
                self.reply(200, {"status": "done", "faults": []})

        self.handler = Handler
        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.port = self.server.server_port
        self.url = f"http://127.0.0.1:{self.port}"

    def serve(self) -> None:
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def switch(self, build: str) -> None:
        """Run `build` from now on, unless the shop is stuck on its old one."""
        if not self.stuck:
            self.build = build

    def restart(self, build: str) -> None:
        """Stop listening for `restart_s`, then listen again on the same port
        on `build`. The old server answers on the old build until it stops."""
        old = self.server
        old.shutdown()
        old.server_close()
        time.sleep(self.restart_s)
        self.switch(build)
        self.server = ThreadingHTTPServer(("127.0.0.1", self.port), self.handler)
        self.serve()

    def health(self) -> dict:
        return {
            "status": "ok",
            "simulation": True,
            "build": self.build,
            "workers": 8,
            "workers_available": 8,
            "faults": [],
        }

    def paths(self) -> list[str]:
        return [path for path, _ in self.calls]


@pytest.fixture
def shop() -> Iterator[StubShop]:
    stub = StubShop()
    stub.serve()
    yield stub
    stub.server.shutdown()
    stub.server.server_close()


@pytest.fixture
def fake_tumult(tmp_path: Path) -> Path:
    binary = tmp_path / "bin" / "tumult"
    binary.parent.mkdir()
    binary.write_text(FAKE_TUMULT.format(python=sys.executable, journals=str(JOURNALS)))
    binary.chmod(0o700)
    return binary


def act(fake: Path, what: str) -> None:
    """Make the fake Tumult act out `what` in its next runs."""
    (fake.parent / "act").write_text(what)


def perf_act(fake: Path, what: str) -> None:
    """Make the fake `tumult perf` act out `what`: an answer, error or hang."""
    (fake.parent / "perf-act").write_text(what)

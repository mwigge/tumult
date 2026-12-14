"""Stubs of the DR pair and the orders app, a fake Tumult and stand-in tools,
so the tests drive the real code of the DR lab.

The stub pair is two real HTTP servers on loopback ports that answer
`GET /status` as the control program of the lab Postgres image does, with
the control token. The stub orders app answers `/health` as the orders app
does: 200 while it takes orders, 503 while it does not.

The fake Tumult is a real program. For a run it writes down its arguments
and its environment, then writes a journal: the file `journal.toon` next to
it when a test put one there, else the recorded journal of the lesson the
experiment names (tests/journals), unless the file `act` next to it says
otherwise: `hang` (sleep until stopped) or `no-journal` (exit 2).

The stand-in psql answers as the file `psql-answer` next to it says: `t`
(the table orders is there), `fail` (the database is lost) or `slow` (it
answers after 5 seconds). The stand-in restore of the Postgres plugin
writes down that it ran. Both write to the file `tools.log` in the folder
of psql (the fixture `pg_tools`).
"""

import json
import os
import sys
import threading
from collections.abc import Iterator
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

import pytest

TOKEN = "private-dr-lab-control-token-0123456789"
PASSWORD = "superuser-password-of-the-dr-tests"
JOURNALS = Path(__file__).resolve().parent / "journals"

FAKE_TUMULT = """#!{python}
import json, os, pathlib, shutil, sys, time
if sys.argv[1:] == ["--version"]:
    print("tumult 3.1.1")
    raise SystemExit(0)
here = pathlib.Path(sys.argv[0]).resolve().parent
folder = pathlib.Path.cwd()
(folder / "args").write_text(json.dumps(sys.argv[1:]))
(folder / "env").write_text(json.dumps(dict(os.environ)))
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
given = here / "journal.toon"
recorded = pathlib.Path({journals!r}) / (title.split()[2] + ".journal.toon")
shutil.copy(given if given.exists() else recorded, sys.argv[4])
"""
FAKE_PSQL = """#!/bin/sh
here="$(dirname "$0")"
echo "psql $*" >> "$here/tools.log"
answer="$(cat "$here/psql-answer" 2>/dev/null || echo t)"
[ "$answer" = slow ] && { sleep 5; echo t; exit 0; }
[ "$answer" = fail ] && { echo 'psql: error: database "orders" does not exist' >&2; exit 2; }
echo "$answer"
"""
# The plugin folder is next to the folder of psql.
FAKE_RESTORE = """#!/bin/sh
log="$(dirname "$0")/../../../tools/tools.log"
echo "restore $TUMULT_PG_HOST $TUMULT_PG_DATABASE $TUMULT_BACKUP_PATH" >> "$log"
echo '{"database":"orders","finished_at":1}'
"""


class Server:
    """A small JSON server on a loopback port that keeps each request."""

    def __init__(self, answer) -> None:
        self.seen: list[tuple[str, str, str | None]] = []
        server = self

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, format: str, *args: object) -> None:
                return

            def handle_any(self) -> None:
                size = int(self.headers.get("Content-Length", "0"))
                self.rfile.read(size)
                server.seen.append(
                    (self.command, self.path, self.headers.get("Authorization"))
                )
                status, body = answer(self)
                data = json.dumps(body).encode()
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


class StubPair:
    """The control programs of the pair: the status each answers, the calls
    to refuse with HTTP 500 as (server, path), and the servers that answer
    with a JSON list in place of an object."""

    def __init__(self) -> None:
        self.refuse: set[tuple[str, str]] = set()
        self.lists: set[str] = set()
        self.status = {
            "lab-pg-primary": {
                "role": "primary",
                "state": "running",
                "takes_writes": True,
                "replication": None,
                "busy": None,
                "last_error": None,
            },
            "lab-pg-standby": {
                "role": "standby",
                "state": "running",
                "takes_writes": False,
                "replication": "streaming",
                "busy": None,
                "last_error": None,
            },
        }
        self.servers = {name: Server(self._answer(name)) for name in self.status}

    def _answer(self, name: str):
        def answer(handler: BaseHTTPRequestHandler) -> tuple[int, object]:
            if handler.headers.get("Authorization") != "Bearer " + TOKEN:
                return 401, {"error": "control authentication required"}
            if (name, handler.path) in self.refuse:
                return 500, {"error": "refused by the test"}
            if name in self.lists:
                return 200, [self.status[name]]
            if handler.path != "/status":
                return 200, self.status[name] | {"changed": True}
            return 200, self.status[name]

        return answer

    def url(self, name: str) -> str:
        return self.servers[name].url

    def close(self) -> None:
        for server in self.servers.values():
            server.close()


class StubOrders:
    """The orders app: /health answers `status` with its body."""

    def __init__(self) -> None:
        self.status = 200
        self.server = Server(self._answer)
        self.url = self.server.url

    def _answer(self, handler: BaseHTTPRequestHandler) -> tuple[int, dict]:
        if handler.path != "/health":
            return 404, {"error": "not found"}
        ok = self.status == 200
        return self.status, {
            "status": "ok" if ok else "down",
            "error": None if ok else 'database "orders" does not exist',
            "server": "lab-pg-primary:5432" if ok else None,
            "last_seq": 1234,
        }

    def close(self) -> None:
        self.server.close()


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
    binary.write_text(FAKE_TUMULT.format(python=sys.executable, journals=str(JOURNALS)))
    binary.chmod(0o700)
    return binary


@pytest.fixture
def pg_tools(tmp_path: Path, monkeypatch) -> Path:
    """The stand-in psql on the PATH and the plugin folder of the restore;
    the folder of the log they write."""
    folder = tmp_path / "tools"
    folder.mkdir()
    (folder / "psql").write_text(FAKE_PSQL)
    (folder / "psql").chmod(0o755)
    actions = tmp_path / "plugins" / "tumult-db-postgres" / "actions"
    actions.mkdir(parents=True)
    (actions / "restore.sh").write_text(FAKE_RESTORE)
    monkeypatch.setenv("PATH", f"{folder}:{os.environ.get('PATH', os.defpath)}")
    monkeypatch.setenv("TUMULT_PLUGIN_PATH", str(tmp_path / "plugins"))
    (folder / "tools.log").write_text("")
    return folder


def act(fake: Path, what: str) -> None:
    """Make the fake Tumult act out `what` in its next runs."""
    (fake.parent / "act").write_text(what)


def lose_the_database(tools: Path) -> None:
    """Make the stand-in psql answer as for a lost database."""
    (tools / "psql-answer").write_text("fail")

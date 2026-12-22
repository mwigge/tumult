"""Stubs of the DR pair and the orders app, a fake Tumult and stand-in tools,
so the tests drive the real code of the DR lab.

The stub pair is two real HTTP servers on loopback ports that answer
`GET /status` as the control program of the lab Postgres image does, with
the control token. The stub orders app answers `/health` as the orders app
does: 200 while it takes orders, 503 while it does not.

The fake Tumult is a real program. For a run it writes down its arguments
and its environment, then writes a journal: the file `journal.toon` next to
it when a test put one there, else the journal of the lesson the experiment
names (`lesson_journal`), unless the file `act` next to it says otherwise:
`hang` (sleep until stopped) or `no-journal` (exit 2). For `tumult slo
check` it writes down its arguments and prints what the real command
printed on the journal of the lesson (tests/journals/<lesson>.slo-check.txt),
with its exit code. The journals of lessons 1 to 3 name the probe of the
orders app app-orders, as the run recorded it, so the SLO of the orders app
has nothing to judge in them.

The journal of lesson 1 is a real restore run (tests/journals). Lessons 2
and 3 run the same restore with a wait before it, and lesson 3 with an
older backup too, so their journals are that journal with the times and
the numbers those changes give. Lessons 4 and 5 move the primary role to
the standby. Their journals (tests/journals) are made by hand, in the
shape and at the pace of the real failover run of the demo
(scripts/testdata/dr-check/postgres-failover.journal.toon), with the
steps, the probes and the RPO of each lesson. The live proof records the
real ones.

The stand-in psql answers as the file `psql-answer` next to it says: `t`
(the table orders is there), `fail` (the database is lost), `down` (the
primary does not answer) or `slow` (it answers after 5 seconds). The
stand-in restore of the Postgres plugin
writes down that it ran. Both write to the file `tools.log` in the folder
of psql (the fixture `pg_tools`).
"""

import json
import os
import re
import sys
import threading
from collections.abc import Iterator
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

import pytest

TOKEN = "private-dr-lab-control-token-0123456789"
PASSWORD = "superuser-password-of-the-dr-tests"
JOURNALS = Path(__file__).resolve().parent / "journals"
RESTORE = JOURNALS / "backup-restore.journal.toon"
# The lessons that move the primary role to the standby, in order.
SWITCH_LESSONS = ("switchover", "failover")
LESSON_IDS = ("backup-restore", "rto-rpo", "missed-target") + SWITCH_LESSONS
# When the restore and the loss of the database started in that run.
RESTORE_STARTED_NS = 1795557020193644139
LOSS_STARTED_NS = 1795557018008290572
# A time of the journal, in nanoseconds since 1970.
NANOS = re.compile(r"\b1\d{18}\b")


def changed(text: str, *swaps: tuple[str, str]) -> str:
    """The text with each `old` that occurs once in it made `new`."""
    for old, new in swaps:
        assert text.count(old) == 1, old
        text = text.replace(old, new)
    return text


def shifted(text: str, from_ns: int, by_s: float) -> str:
    """The journal with each time at `from_ns` or later made `by_s` later."""
    by_ns = round(by_s * 1_000_000_000)

    def later(found: re.Match[str]) -> str:
        at = int(found[0])
        return str(at + by_ns) if at >= from_ns else found[0]

    return NANOS.sub(later, text)


def waited_journal(text: str) -> str:
    """The restore with the wait of lesson 2: it starts 4 s later, 6 s
    after the orders app lost the database, not 2 s. The RTO target is
    20 s, so the RTO, 4 s longer, is met."""
    return changed(
        shifted(text, RESTORE_STARTED_NS, 4),
        ("duration_ms: 11520", "duration_ms: 15520"),
        ("  fault_active_s: 11.293660268", "  fault_active_s: 15.293660268"),
        ("  mttr_s: 3.758477512", "  mttr_s: 7.758477512"),
        ("  rto_target_s: 30", "  rto_target_s: 20"),
        ("  rto_measured_s: 3.758477512", "  rto_measured_s: 7.758477512"),
        (
            "      threshold: 30\n      observed: 3.758477512\n"
            "      state: met\n      margin: 26.241522488",
            "      threshold: 20\n      observed: 7.758477512\n"
            "      state: met\n      margin: 12.241522488",
        ),
    )


def older_backup_journal(text: str) -> str:
    """The restore of lesson 2 with the older backup of lesson 3: the
    orders go on for 15 s after the backup, not 4.4 s, so the loss comes
    10.6 s later and the restore loses 10.6 s more. The RPO, 17.0 s, is
    over its target of 10 s: a blocking objective is breached, so the run
    is deviated."""
    return changed(
        shifted(waited_journal(text), LOSS_STARTED_NS, 10.6),
        ("status: completed", "status: deviated"),
        ("duration_ms: 15520", "duration_ms: 26120"),
        ("    duration_ms: 4371", "    duration_ms: 14971"),
        ("  fault_active_s: 15.293660268", "  fault_active_s: 25.893660268"),
        (',"6.427896",', ',"17.027896",'),
        ("  rpo_measured_s: 6.427896", "  rpo_measured_s: 17.027896"),
        (
            "      observed: 6.427896\n      state: met\n"
            "      margin: 3.5721040000000004",
            "      observed: 17.027896\n      state: breached\n"
            "      margin: -7.027896",
        ),
        ("    reading: 6.427896", "    reading: 17.027896"),
    )


def lesson_journal(lesson_id: str) -> str:
    """The journal the fake Tumult writes for a run of the lesson."""
    if lesson_id in SWITCH_LESSONS:
        return (JOURNALS / f"{lesson_id}.journal.toon").read_text()
    text = RESTORE.read_text()
    if lesson_id == "rto-rpo":
        return waited_journal(text)
    if lesson_id == "missed-target":
        return older_backup_journal(text)
    return text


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
    lesson = (folder / "lesson").read_text()
    text = (pathlib.Path({journals!r}) / (lesson + ".slo-check.txt")).read_text()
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
title = next(
    line.split(" ", 1)[1]
    for line in pathlib.Path(sys.argv[2]).read_text().splitlines()
    if line.startswith("title: ")
)
given = here / "journal.toon"
recorded = pathlib.Path({journals!r}) / (title.split()[2] + ".journal.toon")
(folder / "lesson").write_text(title.split()[2])
shutil.copy(given if given.exists() else recorded, sys.argv[4])
"""
FAKE_PSQL = """#!/bin/sh
here="$(dirname "$0")"
echo "psql $*" >> "$here/tools.log"
answer="$(cat "$here/psql-answer" 2>/dev/null || echo t)"
[ "$answer" = slow ] && { sleep 5; echo t; exit 0; }
[ "$answer" = fail ] && { echo 'psql: error: database "orders" does not exist' >&2; exit 2; }
[ "$answer" = down ] && { echo 'psql: error: connection to server failed: Connection refused' >&2; exit 2; }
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
    journals = tmp_path / "journals"
    journals.mkdir()
    for lesson_id in LESSON_IDS:
        (journals / f"{lesson_id}.journal.toon").write_text(lesson_journal(lesson_id))
        # What the real tumult slo check printed on the journal of the lesson.
        name = f"{lesson_id}.slo-check.txt"
        (journals / name).write_text((JOURNALS / name).read_text())
    binary = tmp_path / "bin" / "tumult"
    binary.parent.mkdir()
    binary.write_text(FAKE_TUMULT.format(python=sys.executable, journals=str(journals)))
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
    monkeypatch.setenv("LAB_PLUGINS_DIR", str(tmp_path / "plugins"))
    (folder / "tools.log").write_text("")
    return folder


def act(fake: Path, what: str) -> None:
    """Make the fake Tumult act out `what` in its next runs."""
    (fake.parent / "act").write_text(what)


def lose_the_database(tools: Path) -> None:
    """Make the stand-in psql answer as for a lost database."""
    (tools / "psql-answer").write_text("fail")

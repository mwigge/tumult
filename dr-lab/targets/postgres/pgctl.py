"""Control program of a lab Postgres server: a supervisor of the postmaster.

The postmaster runs as a child of this program, so the container stays up
while the server is stopped. A small HTTP API on the sandbox network lets
the lab stop, crash and start the server, copy the standby again and pause
its replication, without the docker socket. Every call needs the control
token.

Calls, and the states they are legal in:

    GET  /status   any state
    POST /stop     {"mode": "fast" | "kill", "timeout_s": 1 to 60}
                   running; when stopped, nothing changes
    POST /start    stopped; when running, nothing changes.
                   A standby needs a copy of the primary first.
    POST /reset    the standby only; running or stopped: wipe, copy, start
    POST /pause    the standby only; running and not promoted
    POST /resume   the standby only; running and not promoted

One call runs at a time. A call while another runs is refused as busy.

Usage: pgctl.py serve | check | call [--url URL] METHOD PATH [BODY]
"""

from __future__ import annotations

import argparse
import contextlib
import dataclasses
import hmac
import json
import logging
import os
import re
import shutil
import signal
import subprocess
import sys
import threading
import time
from collections.abc import Callable, Iterator, Mapping
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any, NoReturn
from urllib.error import HTTPError
from urllib.request import Request, urlopen

LOGGER = logging.getLogger("pgctl")
DESCRIPTION = "Control program of a lab Postgres server"
ROLES = ("primary", "standby")
SERVER_COMMAND = (
    "docker-entrypoint.sh",
    "postgres",
    "-c",
    "hba_file=/etc/postgresql/lab-hba.conf",
    # The primary keeps WAL for a paused standby, so it can catch up again.
    "-c",
    "wal_keep_size=128MB",
)
PASSFILE = "lab-replication.pgpass"
REPLICATION_FILE = "lab-replication.conf"
INCLUDE_LINE = f"include_if_exists = '{REPLICATION_FILE}'"
PAUSED = "primary_conninfo = ''\n"
# The status line of postmaster.pid once the server is up: "ready" for a
# primary and for a hot standby, "standby" for a standby without hot_standby.
READY = ("ready", "standby")
STOP_MODES = ("fast", "kill")
MAX_STOP_TIMEOUT_S = 60
MAX_BODY = 1024
# A larger body is read and dropped up to here, so the answer is not lost.
DRAIN_LIMIT = 65536
DEFAULT_PORT = 8008
HOST = re.compile(r"[A-Za-z0-9](?:[A-Za-z0-9.-]{0,251}[A-Za-z0-9])?")
USER = re.compile(r"[a-z_][a-z0-9_]{0,62}")
DIRECTORY = re.compile(r"/[A-Za-z0-9/_.-]*")


class Refused(Exception):
    """The call does not fit the role or the state of the server."""


class Failed(Exception):
    """The call was legal, but it did not work."""


@dataclasses.dataclass(frozen=True)
class Settings:
    """What the control program runs and where. Only a standby copies."""

    role: str
    pgdata: Path
    runtime_dir: Path
    server_command: tuple[str, ...]
    copy_command: tuple[str, ...] = ()
    primary_host: str = ""
    primary_port: int = 5432
    replication_user: str = "replicator"
    replication_password: str = ""
    start_timeout_s: float = 120.0
    copy_timeout_s: float = 120.0
    copy_retry_s: float = 1.0
    stop_grace_s: float = 10.0
    poll_s: float = 0.1

    @property
    def passfile(self) -> Path:
        return self.runtime_dir / PASSFILE

    @property
    def conninfo(self) -> str:
        """How the standby reaches the primary. The password is in the passfile."""
        return (
            f"host={self.primary_host} port={self.primary_port} "
            f"user={self.replication_user} passfile={self.passfile}"
        )

    @classmethod
    def from_env(cls, env: Mapping[str, str]) -> Settings:
        role = env.get("LAB_PG_ROLE", "")
        if role not in ROLES:
            raise ValueError("LAB_PG_ROLE must be primary or standby")
        pgdata = _directory(env, "PGDATA", "/var/lib/postgresql/data/pgdata")
        settings = cls(
            role=role,
            pgdata=pgdata,
            runtime_dir=_directory(env, "LAB_PG_RUNTIME_DIR", "/var/run/postgresql"),
            server_command=SERVER_COMMAND,
            start_timeout_s=_seconds(env, "LAB_START_TIMEOUT_S", 120),
            copy_timeout_s=_seconds(env, "LAB_COPY_TIMEOUT_S", 120),
        )
        if role == "primary":
            return settings
        settings = dataclasses.replace(
            settings,
            primary_host=_matching(HOST, env, "LAB_PG_PRIMARY_HOST", ""),
            primary_port=_port(env.get("LAB_PG_PRIMARY_PORT", "5432")),
            replication_user=_matching(
                USER, env, "LAB_PG_REPLICATION_USER", "replicator"
            ),
            replication_password=read_secret(env, "LAB_PG_REPLICATION_PASSWORD"),
        )
        copy_command = (
            "pg_basebackup",
            f"--dbname={settings.conninfo}",
            f"--pgdata={pgdata}",
            "--wal-method=stream",
            "--checkpoint=fast",
            "--no-password",
        )
        return dataclasses.replace(settings, copy_command=copy_command)


def _matching(
    pattern: re.Pattern[str], env: Mapping[str, str], name: str, default: str
) -> str:
    value = env.get(name, default)
    if not pattern.fullmatch(value):
        raise ValueError(
            f"{name} holds a value the server settings cannot take: {value!r}"
        )
    return value


def _directory(env: Mapping[str, str], name: str, default: str) -> Path:
    value = _matching(DIRECTORY, env, name, default)
    if not value.strip("/"):
        raise ValueError(f"{name} must name a directory below /")
    return Path(value)


def _port(value: str) -> int:
    if not value.isdigit() or not 0 < int(value) < 65536:
        raise ValueError(f"a port is a number from 1 to 65535, not {value!r}")
    return int(value)


def _seconds(env: Mapping[str, str], name: str, default: int) -> float:
    value = env.get(name, str(default))
    if not value.isdigit() or not 1 <= int(value) <= 3600:
        raise ValueError(f"{name} must be whole seconds from 1 to 3600")
    return float(value)


def read_secret(env: Mapping[str, str], name: str) -> str:
    """A secret from NAME, or from the file that NAME_FILE names."""
    value = env.get(name)
    if value is None and env.get(f"{name}_FILE"):
        value = Path(env[f"{name}_FILE"]).read_text().strip()
    if not value:
        raise ValueError(f"{name} or {name}_FILE must give a value")
    return value


def read_token(env: Mapping[str, str]) -> str:
    token = read_secret(env, "LAB_CONTROL_TOKEN")
    if len(token) < 16:
        raise ValueError("LAB_CONTROL_TOKEN must contain at least 16 characters")
    return token


def _write_private(path: Path, text: str) -> None:
    """Write a file only its owner reads, in one step for its readers."""
    partial = path.with_name(path.name + ".partial")
    descriptor = os.open(partial, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
    with os.fdopen(descriptor, "w") as handle:
        handle.write(text)
    os.replace(partial, path)


def _read(path: Path) -> str:
    return path.read_text() if path.exists() else ""


def _error_line(text: str) -> str:
    """The line of a tool output that says what went wrong: the first that
    names an error, else the last. pg_basebackup ends with a hint."""
    lines = [line.strip() for line in text.splitlines() if line.strip()]
    for line in lines:
        if "error" in line.lower():
            return line
    return lines[-1] if lines else ""


def _signal(pid: int, signum: int) -> None:
    """Send a signal. A process that has ended already needs none."""
    with contextlib.suppress(ProcessLookupError):
        os.kill(pid, signum)


def _descendants(root: int) -> list[int]:
    """Every process below root, read from /proc."""
    children: dict[int, list[int]] = {}
    for entry in Path("/proc").iterdir():
        if not entry.name.isdigit():
            continue
        try:
            stat = (entry / "stat").read_text()
        except OSError:
            # The process ended while the list was read: it needs no signal.
            continue
        parent = int(stat.rsplit(")", 1)[1].split()[1])
        children.setdefault(parent, []).append(int(entry.name))
    found: list[int] = []
    queue = [root]
    while queue:
        for child in children.get(queue.pop(), []):
            found.append(child)
            queue.append(child)
    return found


def kill_tree(child: subprocess.Popen[bytes]) -> None:
    """End the server like a crash: freeze the postmaster so it starts no new
    process, kill every process below it, then kill it. A postmaster child
    leads its own session, so a process group signal would miss it."""
    if child.poll() is not None:
        return
    child.send_signal(signal.SIGSTOP)
    for pid in _descendants(child.pid):
        _signal(pid, signal.SIGKILL)
    child.send_signal(signal.SIGKILL)
    child.wait()


class Supervisor:
    """Runs the postmaster and moves it between states, one call at a time."""

    def __init__(self, settings: Settings, clock: Callable[[], float] = time.time):
        self.settings = settings
        self._clock = clock
        # Guards the fields below. A call holds _operation_lock for its whole run.
        self._lock = threading.Lock()
        self._operation_lock = threading.Lock()
        self._closing = threading.Event()
        self._child: subprocess.Popen[bytes] | None = None
        self._copier: subprocess.Popen[str] | None = None
        self._state = "stopped"
        self._since = clock()
        self._busy: str | None = None
        self._last_error: str | None = None
        if settings.role == "standby":
            self._write_passfile()

    def status(self) -> dict[str, Any]:
        with self._lock:
            self._notice_exit()
            child = self._child
            answer: dict[str, Any] = {
                "role": self.settings.role,
                "state": self._state,
                "pid": child.pid if child else None,
                "takes_writes": None,
                "replication": self._replication(),
                "since": round(self._since, 3),
                "busy": self._busy,
                "last_error": self._last_error,
            }
        if answer["state"] == "running" and child is not None:
            answer["takes_writes"] = self._takes_writes(child.pid)
        return answer

    def stop(self, mode: str, timeout_s: float = 10) -> dict[str, Any]:
        if mode not in STOP_MODES:
            raise ValueError("mode must be fast or kill")
        escalated = False
        with self._operation("stop"):
            child = self._current_child()
            changed = child is not None
            if child is not None:
                escalated = self._end(child, mode, timeout_s)
        return self._answer(changed, escalated=escalated)

    def start(self) -> dict[str, Any]:
        with self._operation("start"):
            changed = self._current_child() is None
            if changed:
                self._require_copy()
                self._launch()
        return self._answer(changed)

    def reset(self) -> dict[str, Any]:
        self._require_standby("reset")
        with self._operation("reset"):
            child = self._current_child()
            if child is not None:
                self._end(child, "fast", self.settings.stop_grace_s)
            self._copy()
            self._launch()
        return self._answer(True)

    def pause(self) -> dict[str, Any]:
        return self._replicate("pause", PAUSED)

    def resume(self) -> dict[str, Any]:
        return self._replicate("resume", self._streaming())

    def boot(self) -> None:
        """Start the server as the container starts. A standby with no data
        copies the primary first. A failure stays in the status."""
        empty = not (self.settings.pgdata / "PG_VERSION").exists()
        try:
            if self.settings.role == "standby" and empty:
                self.reset()
            else:
                self.start()
        except (Failed, Refused) as error:
            LOGGER.error(
                "server_boot_failed role=%s error=%s", self.settings.role, error
            )

    def shutdown(self) -> None:
        """Stop the server fast, as the container stops."""
        self._closing.set()
        with self._lock:
            copier, child = self._copier, self._child
        if copier is not None and copier.poll() is None:
            copier.kill()
        if child is None:
            return
        child.send_signal(signal.SIGINT)
        try:
            child.wait(timeout=self.settings.stop_grace_s)
        except subprocess.TimeoutExpired:
            kill_tree(child)
        with self._lock:
            if self._child is child:
                self._child = None
                self._set("stopped")

    @contextlib.contextmanager
    def _operation(self, name: str) -> Iterator[None]:
        if not self._operation_lock.acquire(blocking=False):
            with self._lock:
                running = self._busy or "another call"
            raise Refused(f"busy: {running} is running")
        try:
            with self._lock:
                self._notice_exit()
                self._busy = name
            yield
        finally:
            with self._lock:
                self._busy = None
            self._operation_lock.release()

    def _answer(self, changed: bool, **extra: Any) -> dict[str, Any]:
        return self.status() | {"changed": changed} | extra

    def _current_child(self) -> subprocess.Popen[bytes] | None:
        with self._lock:
            return self._child

    def _set(self, state: str, error: str | None = None) -> None:
        """Move to a state; the caller holds _lock."""
        self._state = state
        self._since = self._clock()
        if error is not None:
            self._last_error = error
            LOGGER.error("server_state state=%s error=%s", state, error)
            return
        if state == "running":
            self._last_error = None
        LOGGER.info("server_state role=%s state=%s", self.settings.role, state)

    def _notice_exit(self) -> None:
        """Mark a server that ended by itself; the caller holds _lock. A call
        that runs watches its own child."""
        if self._child is None or self._busy is not None:
            return
        code = self._child.poll()
        if code is None:
            return
        self._child = None
        self._set("stopped", f"the server exited on its own with code {code}")

    def _server_status(self, pid: int) -> str | None:
        """The status line of postmaster.pid, when the file is of this child.
        The temporary server of the image entrypoint has another pid."""
        pid_file = self.settings.pgdata / "postmaster.pid"
        try:
            lines = pid_file.read_text().splitlines()
        except FileNotFoundError:
            return None
        if len(lines) < 8 or lines[0].strip() != str(pid):
            return None
        return lines[7].strip()

    def _takes_writes(self, pid: int) -> bool | None:
        """A server in recovery keeps standby.signal; the server removes it
        when it is promoted. postmaster.pid cannot tell: it says ready either way."""
        if self._server_status(pid) not in READY:
            return None
        return not (self.settings.pgdata / "standby.signal").exists()

    def _replication(self) -> str | None:
        pgdata = self.settings.pgdata
        if self.settings.role != "standby" or not (pgdata / "standby.signal").exists():
            return None
        streaming = _read(pgdata / REPLICATION_FILE) == self._streaming()
        return "streaming" if streaming else "paused"

    def _streaming(self) -> str:
        return f"primary_conninfo = '{self.settings.conninfo}'\n"

    def _require_standby(self, call: str) -> None:
        if self.settings.role != "standby":
            raise Refused(f"only the standby can {call}: this server is the primary")

    def _require_copy(self) -> None:
        empty = not (self.settings.pgdata / "PG_VERSION").exists()
        if self.settings.role == "standby" and empty:
            raise Refused("the standby has no copy of the primary yet: reset it")

    def _end(self, child: subprocess.Popen[bytes], mode: str, timeout_s: float) -> bool:
        """Stop the server; True when a fast stop ran out of time and killed it."""
        escalated = False
        if mode == "kill":
            kill_tree(child)
        else:
            with self._lock:
                self._set("stopping")
            # A fast shutdown: the server sends the last WAL to the standby.
            child.send_signal(signal.SIGINT)
            try:
                child.wait(timeout=timeout_s)
            except subprocess.TimeoutExpired:
                LOGGER.warning("server_stop_escalated timeout_s=%s", timeout_s)
                kill_tree(child)
                escalated = True
        with self._lock:
            self._child = None
            self._set("stopped")
        return escalated

    def _launch(self) -> None:
        """Start the server and wait until it takes connections."""
        child = subprocess.Popen(self.settings.server_command, start_new_session=True)
        with self._lock:
            self._child = child
            self._set("starting")
        deadline = time.monotonic() + self.settings.start_timeout_s
        while True:
            code = child.poll()
            if code is not None:
                self._fail_start(
                    f"the server exited while it started, with code {code}"
                )
            if self._server_status(child.pid) in READY:
                with self._lock:
                    self._set("running")
                return
            if self._closing.is_set() or time.monotonic() >= deadline:
                kill_tree(child)
                self._fail_start(
                    f"the server was not ready within {self.settings.start_timeout_s:g} s"
                )
            self._closing.wait(self.settings.poll_s)

    def _fail_start(self, message: str) -> NoReturn:
        with self._lock:
            self._child = None
            self._set("stopped", message)
        raise Failed(message)

    def _copy(self) -> None:
        """Copy the primary into the empty data directory, again until the
        primary answers or the time is up, and make the copy a standby."""
        with self._lock:
            self._set("copying")
        deadline = time.monotonic() + self.settings.copy_timeout_s
        reason: str | None = None
        while True:
            self._wipe()
            error = self._run_copy(deadline)
            if error is None:
                break
            # A try that the deadline cut off says less than an error before it.
            if reason is None or error != self._copy_too_long():
                reason = error
            if self._closing.is_set() or time.monotonic() >= deadline:
                message = f"the copy of the primary failed: {reason}"
                with self._lock:
                    self._set("stopped", message)
                raise Failed(message)
            LOGGER.warning("standby_copy_retry error=%s", error)
            self._closing.wait(self.settings.copy_retry_s)
        self._write_standby_files()

    def _run_copy(self, deadline: float) -> str | None:
        """Run the copy once; the last line it printed when it failed."""
        copier = subprocess.Popen(
            self.settings.copy_command,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.PIPE,
            text=True,
            start_new_session=True,
        )
        with self._lock:
            self._copier = copier
        try:
            _, errors = copier.communicate(
                timeout=max(deadline - time.monotonic(), 0.1)
            )
        except subprocess.TimeoutExpired:
            copier.kill()
            copier.communicate()
            return self._copy_too_long()
        finally:
            with self._lock:
                self._copier = None
        if copier.returncode == 0:
            return None
        return _error_line(errors) or f"the copy exited with code {copier.returncode}"

    def _copy_too_long(self) -> str:
        return f"it took longer than {self.settings.copy_timeout_s:g} s"

    def _wipe(self) -> None:
        """Empty the data directory. It may be a mount point, so it stays."""
        pgdata = self.settings.pgdata
        pgdata.mkdir(mode=0o700, parents=True, exist_ok=True)
        for entry in pgdata.iterdir():
            if entry.is_dir() and not entry.is_symlink():
                shutil.rmtree(entry)
            else:
                entry.unlink()
        pgdata.chmod(0o700)

    def _write_standby_files(self) -> None:
        pgdata = self.settings.pgdata
        (pgdata / "standby.signal").touch()
        with (pgdata / "postgresql.conf").open("a") as conf:
            conf.write(
                f"\n# The lab control program sets primary_conninfo here.\n{INCLUDE_LINE}\n"
            )
        _write_private(pgdata / REPLICATION_FILE, self._streaming())

    def _write_passfile(self) -> None:
        escaped = re.sub(r"([\\:])", r"\\\1", self.settings.replication_password)
        _write_private(self.settings.passfile, f"*:*:*:*:{escaped}\n")

    def _replicate(self, call: str, text: str) -> dict[str, Any]:
        """Set primary_conninfo of the standby and have the server read it.
        An empty value ends the WAL receiver; the server keeps its data."""
        self._require_standby(call)
        pgdata = self.settings.pgdata
        with self._operation(call):
            with self._lock:
                child = self._child if self._state == "running" else None
            if child is None:
                raise Refused(
                    f"cannot {call} the replication: the server is not running"
                )
            if not (pgdata / "standby.signal").exists():
                raise Refused(
                    f"cannot {call} the replication: the standby was promoted; reset it first"
                )
            target = pgdata / REPLICATION_FILE
            changed = _read(target) != text
            if changed:
                _write_private(target, text)
                child.send_signal(signal.SIGHUP)
        return self._answer(changed)


def _no_fields(body: dict[str, Any]) -> dict[str, Any]:
    if body:
        raise ValueError(f"this call takes no fields: {sorted(body)}")
    return {}


def _stop_fields(body: dict[str, Any]) -> dict[str, Any]:
    unknown = set(body) - {"mode", "timeout_s"}
    if unknown:
        raise ValueError(f"unknown fields: {sorted(unknown)}")
    if body.get("mode") not in STOP_MODES:
        raise ValueError("mode must be fast or kill")
    timeout = body.get("timeout_s", 10)
    if (
        isinstance(timeout, bool)
        or not isinstance(timeout, int)
        or not 1 <= timeout <= MAX_STOP_TIMEOUT_S
    ):
        raise ValueError(
            f"timeout_s must be whole seconds from 1 to {MAX_STOP_TIMEOUT_S}"
        )
    return {"mode": body["mode"], "timeout_s": timeout}


Route = tuple[
    str, Callable[[dict[str, Any]], dict[str, Any]], Callable[..., dict[str, Any]]
]
ROUTES: dict[str, Route] = {
    "/status": ("GET", _no_fields, Supervisor.status),
    "/stop": ("POST", _stop_fields, Supervisor.stop),
    "/start": ("POST", _no_fields, Supervisor.start),
    "/reset": ("POST", _no_fields, Supervisor.reset),
    "/pause": ("POST", _no_fields, Supervisor.pause),
    "/resume": ("POST", _no_fields, Supervisor.resume),
}


def _parse_body(raw: bytes) -> dict[str, Any]:
    if not raw:
        return {}
    body = json.loads(raw)
    if not isinstance(body, dict):
        raise ValueError("the body must be a JSON object")
    return body


def make_server(
    host: str, port: int, token: str, supervisor: Supervisor
) -> ThreadingHTTPServer:
    """The control API. Every call needs `Authorization: Bearer <token>`."""
    expected = f"Bearer {token}".encode()

    class Handler(BaseHTTPRequestHandler):
        timeout = 10

        def log_message(self, format: str, *args: object) -> None:
            LOGGER.debug("control_request %s", format % args)

        def reply(self, status: int, payload: dict[str, Any]) -> None:
            body = json.dumps(payload).encode()
            self.send_response(status)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.send_header("Cache-Control", "no-store")
            self.end_headers()
            try:
                self.wfile.write(body)
            except (BrokenPipeError, ConnectionResetError):
                LOGGER.debug("control_client_gone")

        def take_body(self) -> tuple[bytes, str | None]:
            """The body, read before any answer so the answer is not lost."""
            text = self.headers.get("Content-Length", "0")
            if not text.isdigit():
                return b"", "Content-Length must be a number"
            length = int(text)
            if length > MAX_BODY:
                self.rfile.read(min(length, DRAIN_LIMIT))
                return b"", f"the body is larger than {MAX_BODY} bytes"
            return self.rfile.read(length), None

        def handle_call(self, method: str) -> None:
            raw, problem = self.take_body()
            given = self.headers.get("Authorization", "").encode()
            if not hmac.compare_digest(given, expected):
                self.reply(401, {"error": "control authentication required"})
                return
            route = ROUTES.get(self.path)
            if route is None:
                self.reply(404, {"error": f"no call {self.path}"})
                return
            wanted, fields, action = route
            if method != wanted:
                self.reply(405, {"error": f"{self.path} takes {wanted}"})
                return
            try:
                if problem:
                    raise ValueError(problem)
                arguments = fields(_parse_body(raw))
            except ValueError as error:
                self.reply(400, {"error": str(error)})
                return
            try:
                result = action(supervisor, **arguments)
            except Refused as error:
                self.reply(409, supervisor.status() | {"error": str(error)})
                return
            except Failed as error:
                self.reply(500, supervisor.status() | {"error": str(error)})
                return
            self.reply(200, result)

        def do_GET(self) -> None:
            self.handle_call("GET")

        def do_POST(self) -> None:
            self.handle_call("POST")

    server = ThreadingHTTPServer((host, port), Handler)
    server.daemon_threads = True
    return server


def _local_url(env: Mapping[str, str]) -> str:
    return f"http://127.0.0.1:{_port(env.get('LAB_CONTROL_PORT', str(DEFAULT_PORT)))}"


def _request(
    env: Mapping[str, str],
    url: str,
    method: str,
    path: str,
    body: str | None,
    timeout: float,
) -> tuple[int, str]:
    request = Request(
        url + path,
        data=body.encode() if body is not None else None,
        method=method,
        headers={
            "Authorization": f"Bearer {read_token(env)}",
            "Content-Type": "application/json",
        },
    )
    try:
        # The URL is a control program of the lab, over plain HTTP on purpose.
        with urlopen(request, timeout=timeout) as response:  # nosec B310
            return response.status, response.read().decode()
    except HTTPError as error:
        return error.code, error.read().decode()


def check(env: Mapping[str, str]) -> int:
    """Exit 0 while the server of this container runs: the health check."""
    try:
        status, text = _request(env, _local_url(env), "GET", "/status", None, 3)
    except (OSError, ValueError) as error:
        LOGGER.error("control_check_failed error=%s", error)
        return 1
    if status != 200:
        LOGGER.error("control_check_failed status=%s", status)
        return 1
    return 0 if json.loads(text).get("state") == "running" else 1


def call(
    env: Mapping[str, str], url: str | None, method: str, path: str, body: str | None
) -> int:
    """One call, for a person or a proof script; prints the answer."""
    try:
        status, text = _request(env, url or _local_url(env), method, path, body, 600)
    except (OSError, ValueError) as error:
        LOGGER.error("control_call_failed error=%s", error)
        return 1
    sys.stdout.write(text + "\n")
    return 0 if status < 400 else 1


def serve(env: Mapping[str, str]) -> int:
    try:
        settings = Settings.from_env(env)
        token = read_token(env)
        port = _port(env.get("LAB_CONTROL_PORT", str(DEFAULT_PORT)))
        supervisor = Supervisor(settings)
    except (OSError, ValueError) as error:
        LOGGER.error("control_settings_invalid error=%s", error)
        return 2
    # Only the sandbox network of the lab reaches this port; it is not published.
    server = make_server("0.0.0.0", port, token, supervisor)  # nosec B104
    stopping = threading.Event()
    for signum in (signal.SIGTERM, signal.SIGINT):
        signal.signal(signum, lambda *_: stopping.set())
    threading.Thread(target=server.serve_forever, daemon=True).start()
    threading.Thread(target=supervisor.boot, daemon=True).start()
    LOGGER.info("control_serving role=%s port=%s", settings.role, port)
    stopping.wait()
    LOGGER.info("control_stopping role=%s", settings.role)
    supervisor.shutdown()
    server.shutdown()
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="pgctl", description=DESCRIPTION)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("serve", help="run the server and the control API")
    commands.add_parser("check", help="exit 0 while the server runs")
    caller = commands.add_parser("call", help="make one call and print the answer")
    caller.add_argument("--url", help="the control program to call (default: this one)")
    caller.add_argument("method", choices=("GET", "POST"))
    caller.add_argument("path")
    caller.add_argument("body", nargs="?")
    args = parser.parse_args(argv)
    if args.command == "serve":
        return serve(os.environ)
    if args.command == "check":
        return check(os.environ)
    return call(os.environ, args.url, args.method, args.path, args.body)


if __name__ == "__main__":
    logging.basicConfig(
        level=logging.INFO, format="%(asctime)s %(levelname)s %(name)s %(message)s"
    )
    sys.exit(main())

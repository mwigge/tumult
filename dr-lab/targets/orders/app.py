"""Orders app of the DR lab: one order every interval, an honest /health.

The address names both servers of the pair with
target_session_attrs=read-write, so libpq connects to the one that takes
writes: the primary, or the standby once it is promoted. The app follows a
failover without a restart.

Each order has a sequence number. The app keeps the numbers the server
confirmed, so /check can count the confirmed orders that the server that
takes writes now does not have: the data a failover lost.

    GET /health              200 while writes work, else 503
    GET /check?from_seq=N    confirmed orders from N on that are missing
"""

from __future__ import annotations

import dataclasses
import json
import logging
import os
import re
import sys
import threading
import time
from collections import deque
from collections.abc import Callable, Mapping
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any, Protocol
from urllib.parse import parse_qs, urlsplit

LOGGER = logging.getLogger("orders")
HOST_PORT = re.compile(r"([A-Za-z0-9](?:[A-Za-z0-9.-]{0,251}[A-Za-z0-9])?):(\d{1,5})")
NAME = re.compile(r"[a-z_][a-z0-9_]{0,62}")
# One hour of confirmed orders at the default pace.
LEDGER_SIZE = 18000
MISSING_SHOWN = 20
INSERT_ORDER = "INSERT INTO orders (seq) VALUES (%s)"
HIGHEST_ORDER = "SELECT coalesce(max(seq), 0) FROM orders"
ORDERS_BETWEEN = "SELECT seq FROM orders WHERE seq BETWEEN %s AND %s"
STATEMENT_TIMEOUT = "-c statement_timeout=2000"


class DatabaseError(Exception):
    """A call to the database failed."""


class Connection(Protocol):
    server: str

    def max_seq(self) -> int: ...

    def insert(self, seq: int) -> None: ...

    def present(self, low: int, high: int) -> set[int]: ...

    def close(self) -> None: ...


class Database(Protocol):
    def connect(self) -> Connection: ...


@dataclasses.dataclass(frozen=True)
class Settings:
    hosts: tuple[tuple[str, int], ...]
    dbname: str
    user: str
    password: str
    interval_s: float
    port: int

    @property
    def conninfo(self) -> str:
        """The address of both servers. The password stays out of it."""
        names = ",".join(host for host, _ in self.hosts)
        ports = ",".join(str(port) for _, port in self.hosts)
        return (
            f"host={names} port={ports} dbname={self.dbname} user={self.user} "
            "target_session_attrs=read-write connect_timeout=2 "
            "application_name=lab-orders"
        )

    @classmethod
    def from_env(cls, env: Mapping[str, str]) -> Settings:
        hosts = env.get("ORDERS_DB_HOSTS", "pg-primary:5432,pg-standby:5432")
        interval_ms = env.get("ORDERS_INTERVAL_MS", "200")
        if not interval_ms.isdigit() or not 50 <= int(interval_ms) <= 5000:
            raise ValueError("ORDERS_INTERVAL_MS must be from 50 to 5000")
        return cls(
            hosts=tuple(_host_port(item) for item in hosts.split(",")),
            dbname=_name(env, "ORDERS_DB_NAME", "orders"),
            user=_name(env, "ORDERS_DB_USER", "orders_app"),
            password=read_secret(env, "ORDERS_DB_PASSWORD"),
            interval_s=int(interval_ms) / 1000,
            port=_port(env.get("PORT", "8080")),
        )


def _host_port(item: str) -> tuple[str, int]:
    match = HOST_PORT.fullmatch(item)
    if not match:
        raise ValueError(f"ORDERS_DB_HOSTS takes host:port items, not {item!r}")
    return match[1], _port(match[2])


def _port(value: str) -> int:
    if not value.isdigit() or not 0 < int(value) < 65536:
        raise ValueError(f"a port is a number from 1 to 65535, not {value!r}")
    return int(value)


def _name(env: Mapping[str, str], name: str, default: str) -> str:
    value = env.get(name, default)
    if not NAME.fullmatch(value):
        raise ValueError(f"{name} must be a plain lower case name, not {value!r}")
    return value


def read_secret(env: Mapping[str, str], name: str) -> str:
    """A secret from NAME, or from the file that NAME_FILE names."""
    value = env.get(name)
    if value is None and env.get(f"{name}_FILE"):
        value = Path(env[f"{name}_FILE"]).read_text().strip()
    if not value:
        raise ValueError(f"{name} or {name}_FILE must give a value")
    return value


def _first_line(error: Exception) -> str:
    lines = str(error).strip().splitlines()
    return lines[0] if lines else type(error).__name__


class PsycopgConnection:
    """One connection of psycopg 3; each failure becomes a DatabaseError."""

    def __init__(self, raw: Any, error_type: type[Exception]) -> None:
        self._raw = raw
        self._error_type = error_type
        self.server = f"{raw.info.host}:{raw.info.port}"

    def _rows(self, query: str, params: tuple[int, ...], fetch: bool) -> list[Any]:
        try:
            cursor = self._raw.execute(query, params)
            return cursor.fetchall() if fetch else []
        except self._error_type as error:
            raise DatabaseError(_first_line(error)) from error

    def max_seq(self) -> int:
        return int(self._rows(HIGHEST_ORDER, (), True)[0][0])

    def insert(self, seq: int) -> None:
        self._rows(INSERT_ORDER, (seq,), False)

    def present(self, low: int, high: int) -> set[int]:
        return {int(row[0]) for row in self._rows(ORDERS_BETWEEN, (low, high), True)}

    def close(self) -> None:
        self._raw.close()


class PsycopgDatabase:
    """The real database layer: libpq picks the server that takes writes."""

    def __init__(self, settings: Settings) -> None:
        self._conninfo = settings.conninfo
        self._password = settings.password

    def connect(self) -> Connection:
        # The image installs psycopg; the tests use a fake database layer.
        import psycopg

        try:
            raw = psycopg.connect(
                self._conninfo,
                password=self._password,
                autocommit=True,
                options=STATEMENT_TIMEOUT,
            )
        except psycopg.Error as error:
            raise DatabaseError(_first_line(error)) from error
        return PsycopgConnection(raw, psycopg.Error)


class Writer:
    """Writes the orders and keeps what the server confirmed."""

    def __init__(
        self,
        database: Database,
        interval_s: float,
        clock: Callable[[], float] = time.time,
        monotonic: Callable[[], float] = time.monotonic,
        ledger_size: int = LEDGER_SIZE,
    ) -> None:
        self.interval_s = interval_s
        # Writes run every interval; older than this, the app is down.
        self.stale_s = max(1.0, 5 * interval_s)
        self._database = database
        self._clock = clock
        self._monotonic = monotonic
        self._connection: Connection | None = None
        # 0 until the first connection reads the highest order of the server.
        self._next_seq = 0
        # Guards the fields below; health and check read them from other threads.
        self._lock = threading.Lock()
        self._ledger: deque[tuple[int, float]] = deque(maxlen=ledger_size)
        self._started_at = clock()
        self._acked = 0
        self._failed = 0
        self._reconnects = 0
        self._connected_before = False
        self._last_ok_at: float | None = None
        self._last_error: str | None = "no write yet"
        self._server: str | None = None

    def tick(self) -> None:
        """Write one order. A number is used once, even when its write fails."""
        try:
            connection = self._connect()
            seq = self._next_seq
            self._next_seq += 1
            connection.insert(seq)
        except DatabaseError as error:
            self._fail(_first_line(error))
            return
        acked_at = self._clock()
        with self._lock:
            if self._last_error is not None:
                LOGGER.info("order_writes_ok server=%s seq=%s", connection.server, seq)
            self._ledger.append((seq, acked_at))
            self._acked += 1
            self._last_ok_at = acked_at
            self._last_error = None
            self._server = connection.server

    def run(self, stop: threading.Event) -> None:
        """Write every interval until stop is set. A late tick moves the pace
        on, so the missed ticks do not run in a burst."""
        next_at = self._monotonic()
        while not stop.is_set():
            self.tick()
            next_at += self.interval_s
            delay = next_at - self._monotonic()
            if delay < 0:
                next_at = self._monotonic()
                delay = 0.0
            stop.wait(delay)

    def health(self) -> tuple[int, dict[str, Any]]:
        now = self._clock()
        with self._lock:
            age = None if self._last_ok_at is None else now - self._last_ok_at
            error = self._last_error
            if error is None and age is not None and age > self.stale_s:
                error = f"no write for {age:.1f} s"
            body = {
                "status": "ok" if error is None else "down",
                "error": error,
                "server": self._server,
                "last_seq": self._ledger[-1][0] if self._ledger else None,
                "last_write_age_s": None if age is None else round(age, 3),
                "acked": self._acked,
                "failed": self._failed,
                "reconnects": self._reconnects,
                "interval_ms": round(self.interval_s * 1000),
                "started_at": round(self._started_at, 3),
            }
        return (200 if error is None else 503), body

    def check(self, from_seq: int | None) -> dict[str, Any]:
        """Count the confirmed orders from from_seq on that the server that
        takes writes now does not have. lost_s is the time from the newest
        order it kept to the newest it lost, as markers-lost counts it."""
        with self._lock:
            entries = [
                (seq, at)
                for seq, at in self._ledger
                if from_seq is None or seq >= from_seq
            ]
        answer: dict[str, Any] = {
            "from_seq": entries[0][0] if from_seq is None and entries else from_seq,
            "to_seq": entries[-1][0] if entries else None,
            "acked": len(entries),
            "missing": 0,
            "missing_seqs": [],
            "lost_s": 0.0,
            "server": None,
        }
        if not entries:
            return answer
        connection = self._database.connect()
        try:
            present = connection.present(entries[0][0], entries[-1][0])
            answer["server"] = connection.server
        finally:
            connection.close()
        missing = [(seq, at) for seq, at in entries if seq not in present]
        answer["missing"] = len(missing)
        answer["missing_seqs"] = [seq for seq, _ in missing[:MISSING_SHOWN]]
        answer["lost_s"] = _lost_seconds(entries, present, missing)
        return answer

    def _connect(self) -> Connection:
        if self._connection is not None:
            return self._connection
        connection = self._database.connect()
        try:
            if self._next_seq == 0:
                self._next_seq = connection.max_seq() + 1
        except DatabaseError:
            connection.close()
            raise
        self._connection = connection
        with self._lock:
            if self._connected_before:
                self._reconnects += 1
            self._connected_before = True
        return connection

    def _fail(self, message: str) -> None:
        if self._connection is not None:
            self._connection.close()
            self._connection = None
        with self._lock:
            first = self._last_error is None
            self._failed += 1
            self._last_error = message
        if first:
            LOGGER.warning("order_write_failed error=%s", message)


def _lost_seconds(
    entries: list[tuple[int, float]],
    present: set[int],
    missing: list[tuple[int, float]],
) -> float:
    if not missing:
        return 0.0
    newest_seq, newest_at = missing[-1]
    kept = [at for seq, at in entries if seq in present and seq < newest_seq]
    since = kept[-1] if kept else entries[0][1]
    return round(newest_at - since, 3)


def _from_seq(query: str) -> int | None:
    values = parse_qs(query).get("from_seq")
    if values is None:
        return None
    if len(values) != 1 or not values[0].isdigit() or int(values[0]) < 1:
        raise ValueError("from_seq must be one whole number above 0")
    return int(values[0])


def make_server(host: str, port: int, writer: Writer) -> ThreadingHTTPServer:
    class Handler(BaseHTTPRequestHandler):
        timeout = 10

        def log_message(self, format: str, *args: object) -> None:
            LOGGER.debug("orders_request %s", format % args)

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
                LOGGER.debug("orders_client_gone")

        def do_GET(self) -> None:
            url = urlsplit(self.path)
            if url.path == "/health":
                self.reply(*writer.health())
                return
            if url.path != "/check":
                self.reply(404, {"error": "not found"})
                return
            try:
                from_seq = _from_seq(url.query)
            except ValueError as error:
                self.reply(400, {"error": str(error)})
                return
            try:
                self.reply(200, writer.check(from_seq))
            except DatabaseError as error:
                self.reply(503, {"error": str(error)})

    server = ThreadingHTTPServer((host, port), Handler)
    server.daemon_threads = True
    return server


def main() -> int:
    try:
        settings = Settings.from_env(os.environ)
    except (OSError, ValueError) as error:
        LOGGER.error("orders_settings_invalid error=%s", error)
        return 2
    writer = Writer(PsycopgDatabase(settings), settings.interval_s)
    threading.Thread(target=writer.run, args=(threading.Event(),), daemon=True).start()
    # Only the sandbox network of the lab reaches this port; it is not published.
    server = make_server("0.0.0.0", settings.port, writer)  # nosec B104
    LOGGER.info("orders_serving port=%s address=%s", settings.port, settings.conninfo)
    server.serve_forever()
    return 0


if __name__ == "__main__":
    logging.basicConfig(
        level=logging.INFO, format="%(asctime)s %(levelname)s %(name)s %(message)s"
    )
    sys.exit(main())

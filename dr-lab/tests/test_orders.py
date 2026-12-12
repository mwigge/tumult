"""The orders app of the DR lab, driven with a fake database layer."""

import dataclasses
import importlib.util
import json
import sys
import threading
from pathlib import Path
from types import SimpleNamespace
from urllib.error import HTTPError
from urllib.request import urlopen

import pytest

ROOT = Path(__file__).parents[1]

spec = importlib.util.spec_from_file_location(
    "lab_orders", ROOT / "targets/orders/app.py"
)
app = importlib.util.module_from_spec(spec)
# A dataclass looks its module up by name.
sys.modules[spec.name] = app
spec.loader.exec_module(app)


class FakeServer:
    """One Postgres server of the pair: its rows, and whether it is up and
    takes writes."""

    def __init__(self, name: str, writable: bool = True) -> None:
        self.name = name
        self.writable = writable
        self.up = True
        self.rows: set[int] = set()
        self.failing_inserts = 0
        # As in the window of a restore that drops and makes the database.
        self.missing_table = False


class FakeDatabase:
    """Connects to the first server that is up and takes writes, as libpq
    does with two hosts and target_session_attrs=read-write."""

    def __init__(self, *servers: FakeServer) -> None:
        self.servers = servers
        self.streaming_to: list[FakeServer] = []
        self.connects = 0
        self.on_insert = lambda: None

    def connect(self) -> "FakeConnection":
        self.connects += 1
        for server in self.servers:
            if server.up and server.writable:
                return FakeConnection(self, server)
        raise app.DatabaseError("no server takes writes")


class FakeConnection:
    def __init__(self, database: FakeDatabase, server: FakeServer) -> None:
        self._database = database
        self._server = server
        self.server = f"{server.name}:5432"
        self.closed = False

    def _check(self) -> None:
        if self.closed or not self._server.up:
            raise app.DatabaseError("server closed the connection unexpectedly")
        if self._server.missing_table:
            raise app.DatabaseError('relation "orders" does not exist')

    def max_seq(self) -> int:
        self._check()
        return max(self._server.rows, default=0)

    def insert(self, seq: int) -> None:
        self._check()
        self._database.on_insert()
        if self._server.failing_inserts:
            self._server.failing_inserts -= 1
            raise app.DatabaseError("canceling statement due to statement timeout")
        self._server.rows.add(seq)
        for standby in self._database.streaming_to:
            standby.rows.add(seq)

    def present(self, low: int, high: int) -> set[int]:
        self._check()
        return {seq for seq in self._server.rows if low <= seq <= high}

    def close(self) -> None:
        self.closed = True


class Clock:
    def __init__(self) -> None:
        self.now = 1000.0

    def __call__(self) -> float:
        return self.now


def writer_for(database: FakeDatabase, clock: Clock) -> object:
    return app.Writer(database, 0.2, clock=clock)


def ticks(writer: object, clock: Clock, count: int) -> None:
    for _ in range(count):
        clock.now += 0.2
        writer.tick()


def test_the_first_write_follows_the_highest_order_on_the_server():
    primary = FakeServer("pg-primary")
    primary.rows = {1, 2, 3, 41}
    clock = Clock()
    writer = writer_for(FakeDatabase(primary), clock)
    writer.tick()
    assert primary.rows == {1, 2, 3, 41, 42}
    code, body = writer.health()
    assert code == 200
    assert body["status"] == "ok"
    assert body["server"] == "pg-primary:5432"
    assert body["last_seq"] == 42
    assert body["acked"] == 1
    assert body["error"] is None


def test_an_app_that_has_not_written_yet_is_unhealthy():
    clock = Clock()
    writer = writer_for(FakeDatabase(), clock)
    code, body = writer.health()
    assert (code, body["status"], body["error"]) == (503, "down", "no write yet")
    writer.tick()
    code, body = writer.health()
    assert (code, body["error"], body["failed"]) == (503, "no server takes writes", 1)
    assert body["last_seq"] is None


def test_a_failed_write_fails_health_at_once_and_the_next_tick_connects_again():
    primary = FakeServer("pg-primary")
    database = FakeDatabase(primary)
    clock = Clock()
    writer = writer_for(database, clock)
    ticks(writer, clock, 1)
    primary.failing_inserts = 1
    ticks(writer, clock, 1)
    code, body = writer.health()
    assert code == 503
    assert "statement timeout" in body["error"]
    ticks(writer, clock, 1)
    code, body = writer.health()
    assert code == 200
    assert (body["failed"], body["reconnects"], database.connects) == (1, 1, 2)
    # The order of the failed write keeps its number: numbers are never reused.
    assert primary.rows == {1, 3}


def test_a_server_without_the_orders_table_is_unhealthy_and_takes_no_number():
    primary = FakeServer("pg-primary")
    primary.missing_table = True
    database = FakeDatabase(primary)
    clock = Clock()
    writer = writer_for(database, clock)
    ticks(writer, clock, 2)
    code, body = writer.health()
    assert (code, body["error"]) == (503, 'relation "orders" does not exist')
    primary.missing_table = False
    ticks(writer, clock, 1)
    assert primary.rows == {1}
    assert database.connects == 3


def test_health_fails_when_the_last_write_is_too_old():
    clock = Clock()
    writer = writer_for(FakeDatabase(FakeServer("pg-primary")), clock)
    writer.tick()
    clock.now += 0.9
    assert writer.health()[0] == 200
    clock.now += 0.2
    code, body = writer.health()
    assert code == 503
    assert body["error"] == "no write for 1.1 s"


def test_the_app_follows_the_promoted_standby_without_a_restart():
    primary = FakeServer("pg-primary")
    standby = FakeServer("pg-standby", writable=False)
    database = FakeDatabase(primary, standby)
    database.streaming_to = [standby]
    clock = Clock()
    writer = writer_for(database, clock)
    ticks(writer, clock, 5)
    started_at = writer.health()[1]["started_at"]
    primary.up = False
    ticks(writer, clock, 2)
    assert writer.health()[0] == 503
    standby.writable = True
    ticks(writer, clock, 1)
    code, body = writer.health()
    assert code == 200
    assert body["server"] == "pg-standby:5432"
    assert body["started_at"] == started_at
    assert standby.rows == {1, 2, 3, 4, 5, 7}


def failover_with_paused_replication() -> tuple[object, Clock]:
    """Orders 1 to 3 reach the standby; 4 to 6 do not; the primary crashes
    while it takes order 7; the promoted standby takes order 8."""
    primary = FakeServer("pg-primary")
    standby = FakeServer("pg-standby", writable=False)
    database = FakeDatabase(primary, standby)
    database.streaming_to = [standby]
    clock = Clock()
    writer = writer_for(database, clock)
    ticks(writer, clock, 3)
    database.streaming_to = []
    ticks(writer, clock, 3)
    primary.up = False
    standby.writable = True
    ticks(writer, clock, 2)
    return writer, clock


def test_check_counts_the_acknowledged_orders_the_new_server_lost():
    writer, _ = failover_with_paused_replication()
    result = writer.check(None)
    assert result == {
        "from_seq": 1,
        "to_seq": 8,
        "acked": 7,
        "missing": 3,
        "missing_seqs": [4, 5, 6],
        "lost_s": 0.6,
        "server": "pg-standby:5432",
    }


def test_check_from_a_sequence_leaves_older_orders_out():
    writer, _ = failover_with_paused_replication()
    assert writer.check(7)["missing"] == 0
    assert writer.check(7)["lost_s"] == 0
    result = writer.check(5)
    assert (result["acked"], result["missing_seqs"]) == (3, [5, 6])
    assert result["lost_s"] == 0.2


def test_check_asks_the_server_that_takes_writes_now():
    primary = FakeServer("pg-primary")
    database = FakeDatabase(primary)
    clock = Clock()
    writer = writer_for(database, clock)
    assert writer.check(None)["acked"] == 0
    assert database.connects == 0
    ticks(writer, clock, 2)
    primary.up = False
    with pytest.raises(app.DatabaseError, match="no server takes writes"):
        writer.check(None)


class FakeStop:
    """Stops the writer after four waits; each wait moves the clock on."""

    def __init__(self, monotonic: list[float]) -> None:
        self.monotonic = monotonic
        self.waits: list[float] = []

    def is_set(self) -> bool:
        return len(self.waits) >= 4

    def wait(self, delay: float) -> bool:
        self.waits.append(delay)
        self.monotonic[0] += delay
        return self.is_set()


def test_the_writer_keeps_its_pace_and_does_not_pile_up_late_ticks():
    database = FakeDatabase(FakeServer("pg-primary"))
    monotonic = [0.0]
    costs = iter([0.05, 0.05, 0.5, 0.05])

    def slow_insert() -> None:
        monotonic[0] += next(costs)

    database.on_insert = slow_insert
    writer = app.Writer(database, 0.2, monotonic=lambda: monotonic[0])
    stop = FakeStop(monotonic)
    writer.run(stop)
    assert stop.waits == pytest.approx([0.15, 0.15, 0.0, 0.15])
    assert writer.health()[1]["acked"] == 4


def test_settings_name_both_servers_and_ask_for_the_one_that_takes_writes(
    tmp_path,
):
    secret = tmp_path / "password"
    secret.write_text("app-secret\n")
    env = {
        "ORDERS_DB_HOSTS": "pg-primary:5432,pg-standby:5433",
        "ORDERS_DB_PASSWORD_FILE": str(secret),
    }
    settings = app.Settings.from_env(env)
    assert settings.conninfo == (
        "host=pg-primary,pg-standby port=5432,5433 dbname=orders user=orders_app "
        "target_session_attrs=read-write connect_timeout=2 "
        "application_name=lab-orders"
    )
    assert settings.password == "app-secret"
    assert "app-secret" not in settings.conninfo
    assert (settings.interval_s, settings.port) == (0.2, 8080)


@pytest.mark.parametrize(
    "change",
    [
        {"ORDERS_DB_HOSTS": "pg primary:5432"},
        {"ORDERS_DB_HOSTS": "pg-primary"},
        {"ORDERS_DB_HOSTS": "pg-primary:0"},
        {"ORDERS_DB_HOSTS": "pg-primary:5432,"},
        {"ORDERS_DB_NAME": "orders dbname=postgres"},
        {"ORDERS_DB_USER": "Orders"},
        {"ORDERS_INTERVAL_MS": "10"},
        {"ORDERS_INTERVAL_MS": "fast"},
        {"PORT": "99999"},
        {"ORDERS_DB_PASSWORD": ""},
    ],
)
def test_settings_refuse_values_that_could_change_the_address(change):
    env = {"ORDERS_DB_PASSWORD": "app-secret"}
    with pytest.raises(ValueError):
        app.Settings.from_env(env | change)


def get(base: str, path: str) -> tuple[int, dict]:
    try:
        with urlopen(base + path, timeout=5) as response:
            return response.status, json.loads(response.read())
    except HTTPError as error:
        return error.code, json.loads(error.read())


def test_http_health_and_check_answer_json():
    primary = FakeServer("pg-primary")
    clock = Clock()
    writer = writer_for(FakeDatabase(primary), clock)
    server = app.make_server("127.0.0.1", 0, writer)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    base = f"http://127.0.0.1:{server.server_port}"
    try:
        assert get(base, "/health")[0] == 503
        ticks(writer, clock, 3)
        status, body = get(base, "/health")
        assert (status, body["last_seq"]) == (200, 3)
        status, body = get(base, "/check?from_seq=2")
        assert (status, body["acked"], body["missing"]) == (200, 2, 0)
        for query in ("abc", "0", "-1", "1&from_seq=2"):
            assert get(base, f"/check?from_seq={query}")[0] == 400
        assert get(base, "/nowhere")[0] == 404
        primary.up = False
        status, body = get(base, "/check")
        assert (status, body["error"]) == (503, "no server takes writes")
    finally:
        server.shutdown()
        server.server_close()
        thread.join()


def test_the_psycopg_layer_binds_values_and_turns_driver_errors_into_ours(
    monkeypatch,
):
    calls: list[tuple] = []

    class Error(Exception):
        pass

    class Raw:
        info = SimpleNamespace(host="pg-standby", port=5432)
        closed = False

        def execute(self, query: str, params: tuple) -> SimpleNamespace:
            calls.append((query, params))
            if params == (13,):
                raise Error("duplicate key value violates unique constraint\nDETAIL: x")
            rows = [(41,)] if "max" in query else [(1,), (3,)]
            return SimpleNamespace(fetchall=lambda: rows)

        def close(self) -> None:
            self.closed = True

    raw = Raw()

    def connect(conninfo: str, **options: object) -> Raw:
        calls.append(("connect", conninfo, options))
        if options["password"] == "wrong":
            raise Error("password authentication failed for user\nmore")
        return raw

    fake = SimpleNamespace(connect=connect, Error=Error)
    monkeypatch.setitem(sys.modules, "psycopg", fake)
    settings = app.Settings.from_env({"ORDERS_DB_PASSWORD": "app-secret"})
    connection = app.PsycopgDatabase(settings).connect()
    assert calls[0] == (
        "connect",
        settings.conninfo,
        {
            "password": "app-secret",
            "autocommit": True,
            "options": "-c statement_timeout=2000",
        },
    )
    assert connection.server == "pg-standby:5432"
    assert connection.max_seq() == 41
    connection.insert(12)
    assert calls[-1] == ("INSERT INTO orders (seq) VALUES (%s)", (12,))
    with pytest.raises(app.DatabaseError, match="^duplicate key value [a-z ]+$"):
        connection.insert(13)
    assert connection.present(1, 3) == {1, 3}
    assert calls[-1] == ("SELECT seq FROM orders WHERE seq BETWEEN %s AND %s", (1, 3))
    connection.close()
    assert raw.closed
    wrong = dataclasses.replace(settings, password="wrong")
    with pytest.raises(app.DatabaseError, match="^password authentication [a-z ]+$"):
        app.PsycopgDatabase(wrong).connect()

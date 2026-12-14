"""The real control programs of the pair, with a fake postmaster in place of
Postgres (fake_pg.py, as in test_pgctl), for the tests that reset the pair
and the tests that switch it."""

import contextlib
import importlib.util
import sys
import threading
import time
from collections.abc import Iterator
from pathlib import Path

ROOT = Path(__file__).parents[1]
FAKE = Path(__file__).with_name("fake_pg.py")
TOKEN = "control-token-of-the-dr-reset-tests-0123456789"

spec = importlib.util.spec_from_file_location(
    "lab_pgctl_reset", ROOT / "targets/postgres/pgctl.py"
)
pgctl = importlib.util.module_from_spec(spec)
# A dataclass looks its module up by name.
sys.modules[spec.name] = pgctl
spec.loader.exec_module(pgctl)


def supervisor(base: Path, role: str):
    pgdata = base / role / "data"
    runtime = base / role / "run"
    pgdata.mkdir(parents=True)
    runtime.mkdir()
    settings = pgctl.Settings(
        role=role,
        pgdata=pgdata,
        runtime_dir=runtime,
        server_command=(sys.executable, str(FAKE), "serve", str(pgdata)),
        copy_command=(
            sys.executable,
            str(FAKE),
            "copy",
            str(pgdata),
            str(base / role / "copies"),
            "0",
        ),
        primary_host="lab-pg-primary",
        replication_password="replication-secret",
        start_timeout_s=5.0,
        copy_timeout_s=5.0,
        copy_retry_s=0.05,
        stop_grace_s=1.0,
        poll_s=0.02,
    )
    return pgctl.Supervisor(settings)


@contextlib.contextmanager
def serving(server_of) -> Iterator[str]:
    server = pgctl.make_server("127.0.0.1", 0, TOKEN, server_of)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        yield f"http://127.0.0.1:{server.server_port}"
    finally:
        server.shutdown()
        server.server_close()
        thread.join()


def wait_until(predicate, timeout: float = 5.0) -> None:
    deadline = time.monotonic() + timeout
    while not predicate():
        assert time.monotonic() < deadline, "the condition did not come true"
        time.sleep(0.02)


def a_primary_and_a_standby(primary, standby) -> None:
    first, second = primary.status(), standby.status()
    assert (first["state"], first["takes_writes"]) == ("running", True)
    assert (second["state"], second["takes_writes"]) == ("running", False)
    assert second["replication"] == "streaming"


def promote(standby) -> None:
    """What pg_promote does to the files of the standby: it ends recovery."""
    (standby.settings.pgdata / "standby.signal").unlink()
    wait_until(lambda: standby.status()["takes_writes"] is True)

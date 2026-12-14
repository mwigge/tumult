"""Reset on the DR page: the calls of the dr row of the lab table, through the
labs shell, to the real control programs of the pair (a fake postmaster
stands in for Postgres, as in test_pgctl)."""

import contextlib
import importlib.util
import sys
import threading
import time
from collections.abc import Iterator
from pathlib import Path

import pytest
from fastapi import FastAPI
from fastapi.testclient import TestClient

from labkit.reset import SoftReset
from labkit.shell import Lab, create_shell
from labkit.table import load_table

ROOT = Path(__file__).parents[1]
TABLE = ROOT.parent / "labs/labs.json"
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


@pytest.fixture
def pair(tmp_path, monkeypatch):
    """A running primary and a streaming standby under their control
    programs, and the labs shell with the reset of the dr row."""
    primary = supervisor(tmp_path, "primary")
    standby = supervisor(tmp_path, "standby")
    primary.start()
    standby.reset()
    with serving(primary) as primary_url, serving(standby) as standby_url:
        monkeypatch.setenv("LAB_PG_PRIMARY_URL", primary_url)
        monkeypatch.setenv("LAB_PG_STANDBY_URL", standby_url)
        monkeypatch.setenv("LAB_CONTROL_TOKEN", TOKEN)
        monkeypatch.delenv("LAB_CONTROL_TOKEN_FILE", raising=False)
        reset = SoftReset("dr", load_table(TABLE).lab("dr").reset)
        lab = Lab(
            "dr", "DR lab", "Back up and restore.", lambda _: FastAPI(), reset=reset
        )
        with TestClient(create_shell([lab]), base_url="http://localhost:8088") as shell:
            yield primary, standby, shell
    for server in (standby, primary):
        server.shutdown()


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


def test_reset_after_a_failover_makes_the_pair_a_primary_and_a_standby_again(pair):
    primary, standby, shell = pair
    # A failover lesson: the primary crashes and the standby is promoted.
    primary.stop("kill")
    (standby.settings.pgdata / "standby.signal").unlink()
    wait_until(lambda: standby.status()["takes_writes"] is True)
    written = standby.settings.pgdata / "written-after-the-promote"
    written.write_text("an order")

    done = shell.post("/dr/api/reset", json={})

    assert done.status_code == 200, done.text
    assert done.json() == {
        "lab": "dr",
        "reset": ["lab-pg-standby", "lab-pg-primary", "lab-pg-standby"],
        "message": "Reset done: lab-pg-standby, lab-pg-primary took the reset.",
    }
    a_primary_and_a_standby(primary, standby)
    # The standby is a new copy of the primary: what it took after the
    # promote is gone.
    assert not written.exists()


def test_reset_of_a_pair_that_is_fine_leaves_a_primary_and_a_standby(pair):
    primary, standby, shell = pair
    assert shell.post("/dr/api/reset", json={}).status_code == 200
    a_primary_and_a_standby(primary, standby)


def test_reset_with_the_wrong_token_changes_nothing_and_names_the_hard_reset(
    pair, monkeypatch
):
    primary, standby, shell = pair
    primary.stop("fast")
    monkeypatch.setenv("LAB_CONTROL_TOKEN", "another-control-token-0123456789")
    refused = shell.post("/dr/api/reset", json={})
    assert refused.status_code == 502
    assert refused.json()["detail"] == (
        "lab-pg-standby answered the reset with HTTP 401. To start the lab "
        "again, run make lab-reset LAB=dr in the clone of Tumult."
    )
    assert primary.status()["state"] == "stopped"
    assert standby.status()["state"] == "running"

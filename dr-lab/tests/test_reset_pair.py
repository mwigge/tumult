"""Reset on the DR page: the calls of the dr row of the lab table, through the
labs shell, to the real control programs of the pair (a fake postmaster
stands in for Postgres, as in test_pgctl)."""

from dataclasses import replace
from pathlib import Path

import pytest
from fastapi import FastAPI
from fastapi.testclient import TestClient
from real_pair import TOKEN, a_primary_and_a_standby, serving, supervisor, wait_until

from labkit.reset import SoftReset
from labkit.shell import Lab, create_shell
from labkit.table import load_table

ROOT = Path(__file__).parents[1]
TABLE = ROOT.parent / "labs/labs.json"


@pytest.fixture
def pair(tmp_path, monkeypatch, orders_app):
    """A running primary and a streaming standby under their control
    programs, the stub orders app, and the labs shell with the reset of the
    dr row. The check of the orders app waits 2 s here, not its minute."""
    primary = supervisor(tmp_path, "primary")
    standby = supervisor(tmp_path, "standby")
    primary.start()
    standby.reset()
    with serving(primary) as primary_url, serving(standby) as standby_url:
        monkeypatch.setenv("LAB_PG_PRIMARY_URL", primary_url)
        monkeypatch.setenv("LAB_PG_STANDBY_URL", standby_url)
        monkeypatch.setenv("LAB_DR_ORDERS_URL", orders_app.url)
        monkeypatch.setenv("LAB_CONTROL_TOKEN", TOKEN)
        monkeypatch.delenv("LAB_CONTROL_TOKEN_FILE", raising=False)
        *calls, check = load_table(TABLE).lab("dr").reset
        reset = SoftReset("dr", (*calls, replace(check, timeout_s=2)))
        lab = Lab(
            "dr", "DR lab", "Back up and restore.", lambda _: FastAPI(), reset=reset
        )
        with TestClient(create_shell([lab]), base_url="http://localhost:8088") as shell:
            yield primary, standby, shell
    for server in (standby, primary):
        server.shutdown()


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


def test_a_reset_after_which_the_orders_app_still_does_not_work_names_the_hard_reset(
    pair, orders_app
):
    # A crash in the middle of a restore lost the orders database: the
    # pair comes back, and the orders app still cannot write.
    primary, standby, shell = pair
    orders_app.status = 503
    refused = shell.post("/dr/api/reset", json={})
    assert refused.status_code == 502
    assert refused.json()["detail"] == (
        "dr-orders still does not work after the reset (/health answered HTTP "
        "503). To start the lab again, run make lab-reset LAB=dr in the clone "
        "of Tumult."
    )
    # The pair itself was reset first.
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

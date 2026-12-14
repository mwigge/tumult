"""The switch lessons of the DR lab on the real control programs of the pair
(a fake postmaster stands in for Postgres, as in test_pgctl): the steps that
stop and pause a server, run as Tumult runs them with the environment the
lab gives a run, and the hooks that put the pair back after the run."""

import json
import os
import subprocess
import sys
from pathlib import Path
from types import SimpleNamespace

import pytest
from real_pair import TOKEN, serving, supervisor

HELPER = Path(__file__).resolve().parents[1] / "drlab" / "dr_activity.py"


@pytest.fixture
def servers(tmp_path):
    """A running primary and a streaming standby under their control
    programs, and the environment the DR lab gives a run."""
    primary = supervisor(tmp_path, "primary")
    standby = supervisor(tmp_path, "standby")
    primary.start()
    standby.reset()
    with serving(primary) as primary_url, serving(standby) as standby_url:
        yield SimpleNamespace(
            primary=primary,
            standby=standby,
            env={
                "PATH": os.defpath,
                "LAB_PG_PRIMARY_URL": primary_url,
                "LAB_PG_STANDBY_URL": standby_url,
                "LAB_CONTROL_TOKEN": TOKEN,
            },
        )
    for server in (standby, primary):
        server.shutdown()


def helper(env: dict, *args: str) -> subprocess.CompletedProcess:
    return subprocess.run(
        [sys.executable, str(HELPER), *args],
        env=env,
        capture_output=True,
        text=True,
        timeout=60,
        check=False,
    )


def no_token_in(done: subprocess.CompletedProcess) -> None:
    """What the step prints lands in the journal: never the token."""
    assert TOKEN not in done.stdout + done.stderr


def test_a_fast_stop_ends_the_primary_as_planned_and_prints_its_state(servers):
    done = helper(servers.env, "stop", "lab-pg-primary", "fast")
    assert done.returncode == 0, done.stderr
    assert json.loads(done.stdout) == {
        "server": "lab-pg-primary",
        "state": "stopped",
        "replication": None,
        "changed": True,
        "escalated": False,
    }
    no_token_in(done)
    assert servers.primary.status()["state"] == "stopped"
    # A fast stop shuts the server down: it leaves no pid file behind.
    assert not (servers.primary.settings.pgdata / "postmaster.pid").exists()
    assert servers.standby.status()["state"] == "running"


def test_a_kill_crashes_the_primary(servers):
    done = helper(servers.env, "stop", "lab-pg-primary", "kill")
    assert done.returncode == 0, done.stderr
    assert json.loads(done.stdout)["state"] == "stopped"
    no_token_in(done)
    # A crash leaves the pid file, as a postmaster that was killed does.
    assert (servers.primary.settings.pgdata / "postmaster.pid").exists()


def test_a_pause_stops_the_copy_to_the_standby_and_keeps_it_running(servers):
    done = helper(servers.env, "pause", "lab-pg-standby")
    assert done.returncode == 0, done.stderr
    assert json.loads(done.stdout) == {
        "server": "lab-pg-standby",
        "state": "running",
        "replication": "paused",
        "changed": True,
    }
    no_token_in(done)
    status = servers.standby.status()
    assert (status["takes_writes"], status["replication"]) == (False, "paused")


def test_a_control_program_that_refuses_the_token_fails_the_step(servers):
    env = servers.env | {"LAB_CONTROL_TOKEN": "another-control-token-0123456789"}
    done = helper(env, "stop", "lab-pg-primary", "kill")
    assert done.returncode == 1
    assert done.stderr.strip() == (
        "lab-pg-primary answered /stop with HTTP 401: control authentication required"
    )
    assert "another-control-token" not in done.stdout + done.stderr
    assert servers.primary.status()["state"] == "running"


def test_a_call_the_server_does_not_take_fails_the_step_with_its_reason(servers):
    done = helper(servers.env, "pause", "lab-pg-primary")
    assert done.returncode == 1
    assert done.stderr.strip() == (
        "lab-pg-primary answered /pause with HTTP 409: only the standby can "
        "pause: this server is the primary"
    )
    no_token_in(done)


@pytest.mark.parametrize("missing", ["LAB_CONTROL_TOKEN", "LAB_PG_PRIMARY_URL"])
def test_a_run_without_the_settings_of_the_lab_stops_nothing_and_says_why(
    servers, missing
):
    env = {key: value for key, value in servers.env.items() if key != missing}
    done = helper(env, "stop", "lab-pg-primary", "kill")
    assert done.returncode == 2
    assert done.stderr.strip() == (
        "The run has no address of lab-pg-primary or no control token of the "
        "pair. The DR lab gives both to each run of a lesson."
    )
    assert servers.primary.status()["state"] == "running"


def test_a_control_program_that_does_not_answer_fails_the_step(servers):
    env = servers.env | {"LAB_PG_STANDBY_URL": "http://127.0.0.1:1"}
    done = helper(env, "pause", "lab-pg-standby")
    assert done.returncode == 1
    assert done.stderr.startswith("lab-pg-standby did not answer /pause: ")
    no_token_in(done)


@pytest.mark.parametrize(
    "args",
    [
        ("stop", "dr-orders", "fast"),
        ("stop", "lab-pg-primary", "gently"),
        ("pause",),
    ],
)
def test_a_server_or_a_mode_the_lab_does_not_have_stops_nothing(servers, args):
    done = helper(servers.env, *args)
    assert done.returncode == 2
    assert "stop SERVER fast|kill" in done.stderr
    assert servers.primary.status()["state"] == "running"
    assert servers.standby.status()["replication"] == "streaming"

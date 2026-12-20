"""The switch lessons of the DR lab on the real control programs of the pair
(a fake postmaster stands in for Postgres, as in test_pgctl): the steps that
stop and pause a server, run as Tumult runs them with the environment the
lab gives a run, and the hooks that put the pair back after the run.

The steps of the lessons send their request as tumult-http sends it. The
other cases call the step program of the lab in this process (the fixture
`step`), so the coverage of the lab counts them."""

import json
import os
import subprocess
import sys
import urllib.request
from pathlib import Path
from types import SimpleNamespace

import pytest
from real_pair import TOKEN, a_primary_and_a_standby, promote, serving, supervisor

from drlab import dr_activity
from drlab.engine import load_lessons
from labkit import journal_reader
from labkit.hooks import Target, call_hook

HELPER = Path(__file__).resolve().parents[1] / "drlab" / "dr_activity.py"
SETTINGS = ("LAB_CONTROL_TOKEN", "LAB_PG_PRIMARY_URL", "LAB_PG_STANDBY_URL")
# Requests to the stand-in pair go straight to it, never to a proxy.
OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}))


@pytest.fixture
def step(monkeypatch, capsys):
    """Run the step program in this process with the settings of `env`; its
    exit code and what it printed, as a finished process."""

    def run(env: dict, *args: str) -> subprocess.CompletedProcess:
        for name in SETTINGS:
            monkeypatch.delenv(name, raising=False)
            if name in env:
                monkeypatch.setenv(name, env[name])
        code = dr_activity.main(list(args))
        printed = capsys.readouterr()
        return subprocess.CompletedProcess(args, code, printed.out, printed.err)

    return run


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


def test_a_pause_stops_the_copy_to_the_standby_and_keeps_it_running(servers, step):
    done = step(servers.env, "pause", "lab-pg-standby")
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


def test_a_control_program_that_refuses_the_token_fails_the_step(servers, step):
    env = servers.env | {"LAB_CONTROL_TOKEN": "another-control-token-0123456789"}
    done = step(env, "stop", "lab-pg-primary", "kill")
    assert done.returncode == 1
    assert done.stderr.strip() == (
        "lab-pg-primary answered /stop with HTTP 401: control authentication required"
    )
    assert "another-control-token" not in done.stdout + done.stderr
    assert servers.primary.status()["state"] == "running"


def test_a_call_the_server_does_not_take_fails_the_step_with_its_reason(servers, step):
    done = step(servers.env, "pause", "lab-pg-primary")
    assert done.returncode == 1
    assert done.stderr.strip() == (
        "lab-pg-primary answered /pause with HTTP 409: only the standby can "
        "pause: this server is the primary"
    )
    no_token_in(done)


@pytest.mark.parametrize("missing", ["LAB_CONTROL_TOKEN", "LAB_PG_PRIMARY_URL"])
def test_a_run_without_the_settings_of_the_lab_stops_nothing_and_says_why(
    servers, step, missing
):
    env = {key: value for key, value in servers.env.items() if key != missing}
    done = step(env, "stop", "lab-pg-primary", "kill")
    assert done.returncode == 2
    assert done.stderr.strip() == (
        "The run has no address of lab-pg-primary or no control token of the "
        "pair. The DR lab gives both to each run of a lesson."
    )
    assert servers.primary.status()["state"] == "running"


def test_a_control_program_that_does_not_answer_fails_the_step(servers, step):
    env = servers.env | {"LAB_PG_STANDBY_URL": "http://127.0.0.1:1"}
    done = step(env, "pause", "lab-pg-standby")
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
def test_a_server_or_a_mode_the_lab_does_not_have_stops_nothing(servers, step, args):
    done = step(servers.env, *args)
    assert done.returncode == 2
    assert "stop SERVER fast|kill" in done.stderr
    assert servers.primary.status()["state"] == "running"
    assert servers.standby.status()["replication"] == "streaming"


def lesson_and_experiment(lesson_id: str):
    lesson = load_lessons().lesson(lesson_id)
    return lesson, journal_reader.read_toon(lesson.experiment_file.read_text())


def run_step(servers, experiment: dict, name: str) -> None:
    """Send the request of a tumult-http step of the method as Tumult sends
    it: the address of the server and the control token as the lab gives
    them to the run, the JSON body, and the status the step expects."""
    step = next(step for step in experiment["method"] if step["name"] == name)
    provider = step["provider"]
    assert (provider["plugin"], provider["function"]) == ("tumult-http", "send")
    arguments = provider["arguments"]
    url = (
        arguments["url"]
        .replace("${pg_primary}", servers.env["LAB_PG_PRIMARY_URL"])
        .replace("${pg_standby}", servers.env["LAB_PG_STANDBY_URL"])
    )
    authorization = arguments["headers"]["authorization"].replace(
        "${secrets.lab.control_token}", servers.env["LAB_CONTROL_TOKEN"]
    )
    request = urllib.request.Request(
        url,
        data=json.dumps(arguments["json"]).encode(),
        headers={"Authorization": authorization, "Content-Type": "application/json"},
        method="POST",
    )
    # The address is the stand-in control program of this test.
    with OPENER.open(request, timeout=arguments["timeout_s"]) as answer:  # nosec B310
        assert answer.status == arguments["expect_status"]


def call_hooks(servers, hooks) -> None:
    """Call the hooks in turn, as the lab does. After each call, at most one
    server of the pair takes writes."""
    targets = {
        "lab-pg-primary": Target(servers.env["LAB_PG_PRIMARY_URL"], TOKEN),
        "lab-pg-standby": Target(servers.env["LAB_PG_STANDBY_URL"], TOKEN),
    }
    for hook in hooks:
        assert call_hook(targets[hook.target], hook) == 200
        writers = [
            server
            for server in (servers.primary, servers.standby)
            if server.status()["takes_writes"] is True
        ]
        assert len(writers) <= 1, hook


def test_after_a_switchover_the_hooks_of_the_lesson_put_the_pair_back(servers):
    lesson, experiment = lesson_and_experiment("switchover")
    run_step(servers, experiment, "stop-the-primary")
    assert servers.primary.status()["state"] == "stopped"
    promote(servers.standby)
    # The run never starts the old primary again.
    assert servers.primary.status()["state"] == "stopped"

    call_hooks(servers, lesson.after)

    a_primary_and_a_standby(servers.primary, servers.standby)


def test_after_a_failover_the_hooks_of_the_lesson_put_the_pair_back_streaming(
    servers,
):
    lesson, experiment = lesson_and_experiment("failover")
    run_step(servers, experiment, "pause-the-copy-to-the-standby")
    assert servers.standby.status()["replication"] == "paused"
    run_step(servers, experiment, "crash-the-primary")
    assert servers.primary.status()["state"] == "stopped"
    promote(servers.standby)

    call_hooks(servers, lesson.after)

    # The standby is a new copy of the primary that streams again.
    a_primary_and_a_standby(servers.primary, servers.standby)


@pytest.mark.parametrize("lesson_id", ["switchover", "failover"])
def test_before_its_run_a_switch_lesson_gets_a_new_copy_on_the_standby(
    servers, tmp_path, lesson_id
):
    lesson, _ = lesson_and_experiment(lesson_id)
    copies = tmp_path / "standby" / "copies"
    before = int(copies.read_text())
    servers.standby.pause()

    call_hooks(servers, lesson.before)

    a_primary_and_a_standby(servers.primary, servers.standby)
    assert int(copies.read_text()) == before + 1

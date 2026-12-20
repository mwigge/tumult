"""The switch lessons of the DR lab on the real control programs of the pair
(a fake postmaster stands in for Postgres, as in test_pgctl): the steps that
stop and pause a server, sent as tumult-http sends them with the address
and the token the lab gives a run, and the hooks that put the pair back
after the run."""

import json
import os
import urllib.error
import urllib.request
from types import SimpleNamespace

import pytest
from real_pair import TOKEN, a_primary_and_a_standby, promote, serving, supervisor

from drlab.engine import load_lessons
from labkit import journal_reader
from labkit.hooks import Target, call_hook

# Requests to the stand-in pair go straight to it, never to a proxy.
OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}))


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


def lesson_and_experiment(lesson_id: str):
    lesson = load_lessons().lesson(lesson_id)
    return lesson, journal_reader.read_toon(lesson.experiment_file.read_text())


def run_step(servers, experiment: dict, name: str, token: str = TOKEN) -> int:
    """Send the request of a tumult-http step of the method as Tumult sends
    it: the address of the server and the control token as the lab gives
    them to the run, and the JSON body. The status of the answer."""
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
        "${secrets.lab.control_token}", token
    )
    request = urllib.request.Request(
        url,
        data=json.dumps(arguments["json"]).encode(),
        headers={"Authorization": authorization, "Content-Type": "application/json"},
        method="POST",
    )
    try:
        # The address is the stand-in control program of this test.
        with OPENER.open(
            request, timeout=arguments["timeout_s"]
        ) as answer:  # nosec B310
            return answer.status
    except urllib.error.HTTPError as error:
        return error.code


def test_the_fast_stop_of_a_switchover_ends_the_primary_as_planned(servers):
    _, experiment = lesson_and_experiment("switchover")
    assert run_step(servers, experiment, "stop-the-primary") == 200
    assert servers.primary.status()["state"] == "stopped"
    # A fast stop shuts the server down: it leaves no pid file behind.
    assert not (servers.primary.settings.pgdata / "postmaster.pid").exists()
    assert servers.standby.status()["state"] == "running"


def test_the_kill_of_a_failover_crashes_the_primary(servers):
    _, experiment = lesson_and_experiment("failover")
    assert run_step(servers, experiment, "crash-the-primary") == 200
    assert servers.primary.status()["state"] == "stopped"
    # A crash leaves the pid file, as a postmaster that was killed does.
    assert (servers.primary.settings.pgdata / "postmaster.pid").exists()


def test_the_pause_of_a_failover_stops_the_copy_and_keeps_the_standby_running(
    servers,
):
    _, experiment = lesson_and_experiment("failover")
    assert run_step(servers, experiment, "pause-the-copy-to-the-standby") == 200
    status = servers.standby.status()
    assert (status["state"], status["takes_writes"], status["replication"]) == (
        "running",
        False,
        "paused",
    )


def test_a_control_program_that_refuses_the_token_stops_nothing(servers):
    _, experiment = lesson_and_experiment("failover")
    refused = run_step(
        servers, experiment, "crash-the-primary", "another-control-token-0123456789"
    )
    assert refused == 401
    assert servers.primary.status()["state"] == "running"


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
    assert run_step(servers, experiment, "stop-the-primary") == 200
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
    assert run_step(servers, experiment, "pause-the-copy-to-the-standby") == 200
    assert servers.standby.status()["replication"] == "paused"
    assert run_step(servers, experiment, "crash-the-primary") == 200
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

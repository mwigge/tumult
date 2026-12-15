"""The Tour lab: lessons that drive Tumult through tumult-mcp, with each run
saved in Krönika and a link to it.

tumult-mcp and tumultd are stand-ins on loopback ports (conftest.py), so
the lab talks real HTTP to both.
"""

import json
import threading
from pathlib import Path

import pytest
from conftest import LAB_TOKEN, MCP_TOKEN, run_result, tool_result
from fastapi import FastAPI
from fastapi.testclient import TestClient

from labkit.runs import RunSlot
from labkit.shell import Lab, create_shell
from tour.app import create_app
from tour.lessons import EXPERIMENTS_DIR, LESSONS

REPO = Path(__file__).resolve().parents[3]
WEB = REPO / "labs/engine/tour/web"
KRONIKA = "http://localhost:14318"
POSTGRES = f"{EXPERIMENTS_DIR}/demo-postgres.toon"


@pytest.fixture
def settings(tmp_path, monkeypatch, mcp, daemon):
    """The settings the compose file gives the labs: tumult-mcp, and the
    Krönika the runs of the labs go to."""
    token = tmp_path / "lab-runner.token"
    token.write_text(LAB_TOKEN + "\n")
    monkeypatch.setenv("LAB_MCP_URL", mcp.url)
    monkeypatch.setenv("LAB_MCP_TOKEN", MCP_TOKEN)
    monkeypatch.setenv("LAB_DAEMON_URL", daemon.url)
    monkeypatch.setenv("LAB_DAEMON_TOKEN_FILE", str(token))
    monkeypatch.setenv("LAB_KRONIKA_URL", KRONIKA)


def tour_in_a_shell(slot_holder: list[RunSlot]) -> FastAPI:
    """The tour and a second lab in one shell; `slot_holder` gets the slot."""

    def tour(slot: RunSlot) -> FastAPI:
        slot_holder.append(slot)
        return create_app(slot=slot)

    return create_shell(
        [
            Lab("tour", "Tour", "Start here.", tour, start=True),
            Lab("chaos", "Chaos lab", "Break a small API.", lambda _slot: FastAPI()),
        ]
    )


@pytest.fixture
def shell(settings, mcp):
    slots: list[RunSlot] = []
    with TestClient(tour_in_a_shell(slots), base_url="http://localhost:8088") as client:
        # The page asks for the status first, which opens the session.
        client.get("/tour/api/status")
        mcp.seen.clear()
        yield client, slots[0]


def start(client, lesson="first-run", experiment="postgres", armed=True):
    return client.post(
        f"/tour/api/lessons/{lesson}/runs",
        json={"experiment": experiment, "armed": armed},
    )


def test_the_lessons_run_only_the_experiments_of_demo_experiments():
    expected = json.loads((REPO / "demo/experiments/expectations.json").read_text())
    for lesson in LESSONS:
        for experiment in lesson.experiments:
            assert experiment.path == f"/demo/experiments/{experiment.file}"
            assert (REPO / "demo/experiments" / experiment.file).is_file()
            expect = expected["experiments"][experiment.file]["expect"]
            assert experiment.expect == expect["status"], experiment.file


def test_the_tour_has_the_cards_of_the_control_panel_as_lessons(shell):
    client, _ = shell
    answer = client.get("/tour/api/lessons").json()
    lessons = {lesson["id"]: lesson for lesson in answer["lessons"]}
    assert list(lessons) == [
        "first-run",
        "analyze",
        "recommend",
        "domains",
        "guardrail",
    ]
    assert lessons["first-run"]["steps"] == [
        "tumult_discover",
        "tumult_validate",
        "tumult_run_experiment",
    ]
    assert [item["id"] for item in lessons["domains"]["experiments"]] == [
        "net",
        "postgres",
        "container",
        "stress",
        "process",
        "ssh",
        "agentic",
        "timewarp-clock",
        "timewarp-entropy",
    ]
    assert [item["id"] for item in lessons["guardrail"]["experiments"]] == [
        "guard-halt"
    ]
    # Analytics, compliance and the graph are pages of Krönika now.
    assert [link["url"] for link in lessons["analyze"]["links"]] == [
        f"{KRONIKA}/experiments",
        f"{KRONIKA}/scores?view=dora",
    ]
    assert [link["url"] for link in lessons["recommend"]["links"]] == [
        f"{KRONIKA}/starmap"
    ]
    assert lessons["analyze"]["steps"] == []
    assert answer["kronika"] == KRONIKA


def test_the_status_says_the_tour_is_ready_with_an_operator_token(shell, mcp):
    client, _ = shell
    assert client.get("/tour/api/status").json() == {
        "mcp": {"ready": True, "role": "operator", "reason": None},
        "kronika": KRONIKA,
        "running": None,
    }
    mcp.results["tumult_whoami"] = tool_result("", {"role": "viewer"})
    viewer = client.get("/tour/api/status").json()["mcp"]
    assert viewer["ready"] is False
    assert viewer["reason"] == (
        "The labs have a viewer token of tumult-mcp, and a run needs an operator "
        "token. Run make demo again: it gives the labs the operator token."
    )
    mcp.status = 401
    refused = client.get("/tour/api/status").json()["mcp"]
    assert refused == {
        "ready": False,
        "role": None,
        "reason": "tumult-mcp refused the token of the labs (HTTP 401). Run make "
        "demo again: it gives the labs and tumult-mcp the same token.",
    }


def test_the_first_lesson_runs_through_mcp_and_is_saved_in_krönika(shell, mcp, daemon):
    client, slot = shell
    daemon.runs.add("run-of-the-tour")

    answer = start(client)

    assert answer.status_code == 200, answer.text
    assert mcp.calls() == [
        ("tumult_discover", {}),
        ("tumult_validate", {"experiment_path": POSTGRES}),
        ("tumult_run_experiment", {"experiment_path": POSTGRES, "force": True}),
    ]
    result = answer.json()
    assert [(step["tool"], step["ok"]) for step in result["steps"]] == [
        ("tumult_discover", True),
        ("tumult_validate", True),
        ("tumult_run_experiment", True),
    ]
    assert result["steps"][0]["said"] == "12 plugins, 34 actions"
    assert result["steps"][1]["said"] == (
        "Valid: 'Demo — PostgreSQL connection kill' — 1 method steps, 0 rollbacks"
    )
    assert result["steps"][2]["said"] == "completed in 3.2 seconds"
    assert result["run"] == {
        "id": "run-of-the-tour",
        "title": "Demo — PostgreSQL connection kill",
        "status": "completed",
        "expected": "completed",
        "as_planned": True,
    }
    assert result["kronika"] == {
        "saved": True,
        "url": f"{KRONIKA}/experiments/run-of-the-tour",
        "message": "Saved in Krönika.",
    }
    # The tour asks Krönika with the token of the labs, never the one of MCP.
    assert daemon.seen == [("/api/experiments/run-of-the-tour", f"Bearer {LAB_TOKEN}")]
    assert slot.holder is None


def test_a_lesson_run_holds_the_one_run_of_the_shell(shell, mcp):
    client, slot = shell
    held: list[str | None] = []

    def run(arguments: dict) -> dict:
        held.append(slot.holder)
        return run_result()

    mcp.results["tumult_run_experiment"] = run
    assert start(client, "domains", "net").status_code == 200
    assert held == ["tour"]
    assert slot.holder is None

    slot.take("chaos lab")
    busy = start(client, "domains", "net")
    assert busy.status_code == 409
    assert busy.json() == {
        "detail": "The chaos lab is running an experiment. Wait until it ends, or stop it there."
    }
    assert client.get("/api/labs").json()["running"] == "chaos lab"
    assert len(mcp.calls()) == 1


def test_the_shell_names_the_tour_while_it_runs(shell, mcp):
    client, _ = shell
    running = threading.Event()
    go_on = threading.Event()
    seen: list[dict] = []

    def run(arguments: dict) -> dict:
        running.set()
        go_on.wait(10)
        return run_result()

    mcp.results["tumult_run_experiment"] = run
    worker = threading.Thread(target=lambda: seen.append(start(client).json()))
    worker.start()
    assert running.wait(10)
    try:
        assert client.get("/api/labs").json()["running"] == "tour"
        assert client.get("/tour/api/status").json()["running"] == "tour"
        # A second start, from a reloaded page, names the lesson that runs.
        # The tour has no Stop, so the answer does not offer one.
        again = start(client, "domains", "net")
        assert again.status_code == 409
        assert again.json() == {
            "detail": "The tour is running the lesson Run your first experiment. "
            "Wait until it ends."
        }
    finally:
        go_on.set()
        worker.join(10)
    assert seen[0]["run"]["status"] == "completed"


@pytest.mark.parametrize(
    "lesson,body,status,detail",
    [
        (
            "first-run",
            {"experiment": "postgres", "armed": False},
            403,
            "Arm the lesson to run its experiment.",
        ),
        (
            "first-run",
            {"experiment": "guard-halt", "armed": True},
            400,
            "Choose an experiment of this lesson.",
        ),
        (
            "analyze",
            {"experiment": "postgres", "armed": True},
            400,
            "This lesson runs nothing: open its links.",
        ),
        (
            "nothing",
            {"experiment": "postgres", "armed": True},
            404,
            "There is no such lesson.",
        ),
        (
            "first-run",
            {"experiment": "../../etc/passwd", "armed": True},
            422,
            "Invalid request. Check the fields and try again.",
        ),
        (
            "first-run",
            {
                "experiment": "postgres",
                "armed": True,
                "experiment_path": "/etc/passwd",
            },
            422,
            "Invalid request. Check the fields and try again.",
        ),
    ],
)
def test_a_lesson_runs_only_its_own_experiments_and_only_when_armed(
    shell, mcp, lesson, body, status, detail
):
    client, _ = shell
    answer = client.post(f"/tour/api/lessons/{lesson}/runs", json=body)
    assert answer.status_code == status
    assert answer.json() == {"detail": detail}
    assert mcp.calls() == []


def test_a_step_that_fails_stops_the_lesson_and_says_why(shell, mcp, daemon):
    client, slot = shell
    mcp.results["tumult_validate"] = tool_result("parse error: line 3", error=True)

    result = start(client).json()

    assert [(step["tool"], step["ok"]) for step in result["steps"]] == [
        ("tumult_discover", True),
        ("tumult_validate", False),
    ]
    assert result["steps"][1]["said"] == (
        "tumult_validate did not run: parse error: line 3"
    )
    assert result["run"] is None
    assert result["kronika"] is None
    assert [name for name, _ in mcp.calls()] == ["tumult_discover", "tumult_validate"]
    assert daemon.seen == []
    assert slot.holder is None


def test_tumult_mcp_that_does_not_answer_fails_the_first_step(shell, mcp):
    client, slot = shell
    url = mcp.url
    mcp.close()
    result = start(client).json()
    assert len(result["steps"]) == 1
    assert result["steps"][0]["ok"] is False
    assert result["steps"][0]["said"].startswith(f"tumult-mcp did not answer at {url}")
    assert slot.holder is None


def test_a_run_tumult_mcp_did_not_store_says_why_it_is_not_in_krönika(
    shell, mcp, daemon
):
    client, _ = shell
    stored = "failed: store error: the daemon at http://tumultd:4318 did not take it"
    mcp.results["tumult_run_experiment"] = run_result(ingestion=stored)
    result = start(client, "domains", "stress").json()
    assert result["kronika"] == {
        "saved": False,
        "reason": f"tumult-mcp did not store the run: {stored}",
    }
    assert daemon.seen == []


def test_a_run_krönika_has_no_record_of_says_so(shell, daemon):
    client, _ = shell
    result = start(client, "domains", "stress").json()
    assert result["kronika"] == {
        "saved": False,
        "reason": "Krönika has no record of this run. tumult-mcp stored it "
        "elsewhere: run make demo again, which sends the runs of tumult-mcp to "
        "Krönika.",
    }
    assert daemon.seen == [("/api/experiments/run-of-the-tour", f"Bearer {LAB_TOKEN}")]


@pytest.mark.parametrize(
    "lesson,experiment,status,as_planned",
    [
        ("guardrail", "guard-halt", "halted", True),
        ("guardrail", "guard-halt", "completed", False),
        ("domains", "postgres", "deviated", False),
    ],
)
def test_a_run_says_whether_it_went_as_its_experiment_plans(
    shell, mcp, daemon, lesson, experiment, status, as_planned
):
    client, _ = shell
    daemon.runs.add("run-of-the-tour")
    mcp.results["tumult_run_experiment"] = run_result(status=status)
    result = start(client, lesson, experiment).json()
    assert result["run"]["status"] == status
    assert result["run"]["as_planned"] is as_planned
    assert result["kronika"]["saved"] is True


def test_a_run_whose_result_has_no_journal_is_a_failed_step(shell, mcp):
    client, _ = shell
    mcp.results["tumult_run_experiment"] = tool_result("done", {"ingestion": "x"})
    result = start(client, "domains", "net").json()
    assert result["steps"][-1] == {
        "tool": "tumult_run_experiment",
        "title": "Run",
        "ok": False,
        "said": "tumult_run_experiment gave no journal of the run.",
    }
    assert result["run"] is None


def test_without_tumult_mcp_the_tour_says_how_to_start_it(monkeypatch, tmp_path):
    for name in ("LAB_MCP_URL", "LAB_MCP_TOKEN", "LAB_DAEMON_URL", "LAB_KRONIKA_URL"):
        monkeypatch.delenv(name, raising=False)
    with TestClient(create_app(), base_url="http://localhost:8088") as client:
        status = client.get("/api/status").json()
        assert status == {
            "mcp": {
                "ready": False,
                "role": None,
                "reason": "The Tour needs tumult-mcp of the demo stack. Start it "
                "with make demo.",
            },
            "kronika": None,
            "running": None,
        }
        refused = client.post(
            "/api/lessons/first-run/runs",
            json={"experiment": "postgres", "armed": True},
        )
        assert refused.status_code == 503
        assert refused.json() == {
            "detail": "The Tour needs tumult-mcp of the demo stack. Start it with "
            "make demo."
        }
        lessons = client.get("/api/lessons").json()
        analyze = next(item for item in lessons["lessons"] if item["id"] == "analyze")
        assert [link["url"] for link in analyze["links"]] == [None, None]


def test_the_tour_page_and_its_script_are_served_with_the_kit(shell):
    client, _ = shell
    assert client.get("/tour/").text == (WEB / "index.html").read_text()
    assert client.get("/tour/tour.js").text == (WEB / "tour.js").read_text()
    assert client.get("/tour/kit/shell.css").status_code == 200

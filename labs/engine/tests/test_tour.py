"""The Tour lab: lessons that ask the daemon for a run through tumult-mcp, a
person who approves it in Krönika, and the run followed to its evidence.

tumult-mcp and tumultd are stand-ins on loopback ports (conftest.py), so
the lab talks real HTTP to both.
"""

import json
import re
import threading
from pathlib import Path

import pytest
from conftest import (
    EVIDENCE_ID,
    LAB_TOKEN,
    MCP_TOKEN,
    NO_EVIDENCE,
    RUN_ID,
    UNKNOWN_RUN,
    dry_run_result,
    fact_result,
    found_result,
    slo_page,
    state_result,
    tool_result,
)
from fastapi import FastAPI
from fastapi.testclient import TestClient

import lab_setup
from labkit.runs import RunSlot
from labkit.shell import Lab, create_shell
from tour import follow
from tour.app import create_app
from tour.lessons import ENVIRONMENT, EXPERIMENTS_DIR, LESSONS, NEEDS, in_repo

REPO = Path(__file__).resolve().parents[3]
WEB = REPO / "labs/engine/tour/web"
KRONIKA = "http://localhost:14318"
POSTGRES = f"{EXPERIMENTS_DIR}/demo-postgres.toon"
JOBS = "api-worker-jobs-availability"
LATENCY = "api-worker-jobs-latency"
JOBS_SLO = "/demo/kronika/experiments/api-worker-jobs-slo.toon"
CARE = "24 % of the error budget is left, under 50 %: test with care."
PROTECT = "6 % of the error budget is left, under 20 %: run only safe tests."


@pytest.fixture
def settings(tmp_path, monkeypatch, mcp, mcp_token_file, daemon):
    """The settings the compose file gives the labs: tumult-mcp, and the
    Krönika the runs of the labs go to."""
    token = tmp_path / "lab-runner.token"
    token.write_text(LAB_TOKEN + "\n")
    monkeypatch.setenv("LAB_MCP_URL", mcp.url)
    monkeypatch.setenv("LAB_MCP_TOKEN_FILE", str(mcp_token_file))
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


def systems_in(text):
    """The systems of the demo that the steps of `text` name."""
    return set(
        re.findall(
            r"(?:^  system: |container(?:_id)?: |host: |//|upstream: )"
            r"((?:demo|api)-[a-z-]+)",
            text,
            re.M,
        )
    )


def test_the_lessons_run_only_the_experiments_of_the_demo_that_tumult_mcp_mounts():
    for lesson in LESSONS:
        for experiment in lesson.experiments:
            source = REPO / in_repo(experiment.path)
            assert source.is_file(), experiment.path
            assert source.parent.parent.name == "demo" or source.parts[-3:-1] == (
                "kronika",
                "experiments",
            ), experiment.path
            expected = json.loads((source.parent / "expectations.json").read_text())
            expect = expected["experiments"][experiment.file]["expect"]
            assert experiment.expect == expect["status"], experiment.file
            named = f"  environment: {ENVIRONMENT}\n"
            assert named in source.read_text(), experiment.file
            # A guard only watches: what it looks at is no target of the run.
            text = source.read_text()
            guards = "".join(re.findall(r"^guards\[.*?(?=^\w)", text, re.M | re.S))
            broken = systems_in(text.replace(guards, ""))
            assert set(experiment.targets) == broken, experiment.file
            for watched in systems_in(guards):
                alone = {watched, *NEEDS.get(watched, ())}
                assert alone & experiment.systems, f"{experiment.file}: {watched}"


def test_a_path_outside_the_folders_tumult_mcp_mounts_is_refused():
    assert (
        in_repo("/demo/experiments/demo-net.toon") == "demo/experiments/demo-net.toon"
    )
    assert in_repo("/demo/kronika/slos/a.json") == "demo/kronika/slos/a.json"
    with pytest.raises(ValueError, match="tumult-mcp does not mount /etc/passwd"):
        in_repo("/etc/passwd")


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
        "slo-to-dora",
    ]
    assert lessons["first-run"]["steps"] == [
        "tumult_discover",
        "tumult_validate",
        "tumult_dry_run",
        "tumult_submit_run",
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
        "The labs have a viewer token of tumult-mcp, and a request for a run needs "
        "an operator token. Run make demo again: it makes the user demo-tour an operator again."
    )
    mcp.status = 401
    refused = client.get("/tour/api/status").json()["mcp"]
    assert refused == {
        "ready": False,
        "role": None,
        "reason": "tumult-mcp refused the token of the labs (HTTP 401). Run make "
        "demo again: it gives the tour a new token.",
    }


def followed(client, lesson="first-run", experiment="postgres", run_id=RUN_ID):
    return client.get(
        f"/tour/api/lessons/{lesson}/runs/{run_id}", params={"experiment": experiment}
    )


def test_the_first_lesson_asks_for_its_run_and_says_who_approves_it(shell, mcp, daemon):
    client, slot = shell

    answer = start(client)

    assert answer.status_code == 200, answer.text
    calls = mcp.calls()
    key = calls[3][1]["request_key"]
    asked = {"experiment_path": POSTGRES, "environment": "demo"}
    assert calls == [
        ("tumult_discover", {}),
        ("tumult_validate", {"experiment_path": POSTGRES}),
        ("tumult_dry_run", asked),
        (
            "tumult_submit_run",
            {**asked, "execution_hash": "hash-of-the-plan", "request_key": key},
        ),
    ]
    result = answer.json()
    assert [(step["title"], step["ok"], step["said"]) for step in result["steps"]] == [
        ("Discover", True, "12 plugins, 34 actions"),
        (
            "Validate",
            True,
            "Valid: 'Demo — PostgreSQL connection kill' — 1 method steps, 0 rollbacks",
        ),
        ("Dry run", True, "Tier T3. One person with the role admin approves it"),
        ("Ask", True, "The daemon took the request. It waits for a person"),
    ]
    assert result["request"] == {
        "run_id": RUN_ID,
        "state": "pending_approval",
        "waits": True,
        "tier": "T3",
        "approver_role": "admin",
        "asked_by": "demo-tour",
        "expires_at_ns": 1800000000000000000,
        "url": f"{KRONIKA}/runs/{RUN_ID}",
    }
    # The one run of the shell is free again: a person may take hours.
    assert slot.holder is None
    # Nothing was asked of Krönika with the token of the labs.
    assert daemon.seen == []


def test_each_lesson_start_is_a_request_of_its_own(shell, mcp):
    client, _ = shell
    start(client, "domains", "net")
    start(client, "domains", "ssh")
    keys = [args["request_key"] for name, args in mcp.calls() if "submit" in name]
    assert len(set(keys)) == 2


def test_the_tour_calls_no_tool_that_approves_or_runs(shell, mcp):
    client, _ = shell
    for lesson in LESSONS:
        for experiment in lesson.experiments:
            mcp.results["tumult_run_status"] = state_result("passed")
            assert start(client, lesson.id, experiment.id).status_code == 200
            assert followed(client, lesson.id, experiment.id).status_code == 200
    assert {name for name, _ in mcp.calls()} == {
        "tumult_discover",
        "tumult_validate",
        "tumult_dry_run",
        "tumult_submit_run",
        "tumult_run_status",
        "tumult_run_findings",
    }
    assert {seen["authorization"] for seen in mcp.seen} == {f"Bearer {MCP_TOKEN}"}


def test_a_run_that_needs_no_approval_says_so(shell, mcp):
    client, _ = shell
    mcp.results["tumult_dry_run"] = dry_run_result(
        tier="T0", needs_approval=False, approver_role=None
    )
    mcp.results["tumult_submit_run"] = state_result(
        "queued", approved_by=None, approval=None
    )
    result = start(client, "domains", "net").json()
    assert [step["said"] for step in result["steps"]] == [
        "Tier T0. It needs no approval",
        "The daemon took the request",
    ]
    assert result["request"]["waits"] is False
    assert result["request"]["tier"] is None


@pytest.mark.parametrize(
    "over,said",
    [
        (
            {
                "allowed": False,
                "refusals": [{"reason": "the target x is not listed", "stops": "run"}],
            },
            "The daemon refuses this run: the target x is not listed",
        ),
        ({"allowed": False}, "The daemon refuses this run: no reason given"),
        (
            {"refusals": [{"reason": "an SLO is in freeze", "stops": "approval"}]},
            "The daemon holds this run now: an SLO is in freeze",
        ),
        (
            {"cannot_approve": {"reason": "approvers", "hint": "Give one more user."}},
            "No one can approve this run now. Give one more user.",
        ),
    ],
)
def test_a_run_the_daemon_would_not_take_is_not_asked_for(shell, mcp, over, said):
    client, slot = shell
    mcp.results["tumult_dry_run"] = dry_run_result(**over)

    result = start(client, "domains", "net").json()

    assert result == {
        "steps": [
            {"tool": "tumult_dry_run", "title": "Dry run", "ok": False, "said": said}
        ],
        "request": None,
    }
    assert [name for name, _ in mcp.calls()] == ["tumult_dry_run"]
    assert slot.holder is None


def test_a_request_with_no_clear_answer_is_made_again_under_the_same_name(shell, mcp):
    client, _ = shell
    keys: list[str] = []

    def submit(arguments: dict) -> dict:
        keys.append(arguments["request_key"])
        if len(keys) == 1:
            return tool_result("The run may be asked for already.", error=True)
        return state_result("pending_approval")

    mcp.results["tumult_submit_run"] = submit
    result = start(client, "domains", "net").json()
    assert result["request"]["run_id"] == RUN_ID
    assert len(keys) == 2 and len(set(keys)) == 1


@pytest.mark.parametrize("run_id", [None, "../../users", ""])
def test_a_request_that_names_no_run_is_a_failed_step(shell, mcp, run_id):
    client, _ = shell
    mcp.results["tumult_submit_run"] = state_result("queued", run_id=run_id)
    result = start(client, "domains", "net").json()
    assert result["steps"][-1]["ok"] is False
    assert result["steps"][-1]["said"] == "tumult_submit_run gave no run."
    assert result["request"] is None


def test_a_lesson_holds_the_one_run_of_the_shell_only_while_it_asks(shell, mcp):
    client, slot = shell
    held: list[str | None] = []

    def submit(arguments: dict) -> dict:
        held.append(slot.holder)
        return state_result("pending_approval")

    mcp.results["tumult_submit_run"] = submit
    assert start(client, "domains", "net").status_code == 200
    assert held == ["tour"]
    assert slot.holder is None
    # While the request waits, another lab may run.
    slot.take("chaos lab")
    assert followed(client, "domains", "net").status_code == 200
    before = len(mcp.calls())

    busy = start(client, "domains", "net")

    assert busy.status_code == 409
    assert busy.json() == {
        "detail": "The chaos lab is running an experiment. Wait until it ends, or stop it there."
    }
    assert client.get("/api/labs").json()["running"] == "chaos lab"
    assert len(mcp.calls()) == before


def test_the_shell_names_the_tour_while_it_asks(shell, mcp):
    client, _ = shell
    asking = threading.Event()
    go_on = threading.Event()
    seen: list[dict] = []

    def submit(arguments: dict) -> dict:
        asking.set()
        go_on.wait(10)
        return state_result("pending_approval")

    mcp.results["tumult_submit_run"] = submit
    worker = threading.Thread(target=lambda: seen.append(start(client).json()))
    worker.start()
    assert asking.wait(10)
    try:
        assert client.get("/api/labs").json()["running"] == "tour"
        assert client.get("/tour/api/status").json()["running"] == "tour"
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
    assert seen[0]["request"]["run_id"] == RUN_ID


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
    assert result["request"] is None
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


# ── Following a run ───────────────────────────────────────────


def test_a_run_that_waits_says_that_no_step_ran(shell, mcp):
    client, slot = shell

    answer = followed(client)

    assert answer.status_code == 200, answer.text
    assert answer.json() == {
        "run_id": RUN_ID,
        "state": "pending_approval",
        "waits": True,
        "done": False,
        "said": "The run waits for a person. No step ran yet.",
        "asked_by": "demo-tour",
        "approved_by": None,
        "run": None,
        "kronika": None,
    }
    assert mcp.calls() == [("tumult_run_status", {"run_id": RUN_ID})]
    assert slot.holder is None


@pytest.mark.parametrize(
    "state,over,waits,said",
    [
        ("queued", {}, False, "admin approved it. The run is about to start."),
        ("validating", {}, False, "admin approved it. The run is about to start."),
        ("running", {}, False, "admin approved it. The run goes on now."),
        ("running", {"approved_by": None}, False, "The run goes on now."),
        (
            "stopping",
            {},
            False,
            "A person stopped the run. Its rollbacks go on now.",
        ),
        (
            "orphaned",
            {},
            False,
            "The daemon restarted during the run. Its rollback comes first.",
        ),
        (
            "pending_approval",
            {"trail": [{"event": "approval_voided"}]},
            True,
            "The plan or a tool changed, so the run waits for a new approval.",
        ),
        (
            "pending_approval",
            {"approval": {"cannot_approve": {"hint": "Start the run again."}}},
            True,
            "No one can approve this run now. Start the run again.",
        ),
    ],
)
def test_a_run_on_its_way_says_where_it_stands(shell, mcp, state, over, waits, said):
    client, _ = shell
    mcp.results["tumult_run_status"] = state_result(state, **over)
    answer = followed(client).json()
    assert (answer["said"], answer["done"], answer["waits"]) == (said, False, waits)
    assert answer["run"] is None


@pytest.mark.parametrize(
    "state,over,said",
    [
        (
            "rejected",
            {"trail": [{"event": "rejected", "actor": "admin", "detail": "not today"}]},
            "admin said no: not today. No step ran. Run the lesson again to ask again.",
        ),
        (
            "rejected",
            {"trail": []},
            "A person said no. No step ran. Run the lesson again to ask again.",
        ),
        (
            "expired",
            {},
            "No one approved the run in time. No step ran. Run the lesson again to "
            "ask again.",
        ),
        (
            "aborted",
            {
                "experiment_id": None,
                "trail": [{"event": "stop_requested", "actor": "admin"}],
            },
            "admin stopped the run. No step ran. Run the lesson again to ask again.",
        ),
        (
            "aborted",
            {
                "experiment_id": None,
                "error": "orphaned before execution",
                "trail": [{"event": "orphan_detected"}],
            },
            "The daemon restarted, and that ended the run. No person stopped it. No "
            "step ran. Run the lesson again to ask again.",
        ),
        (
            "aborted",
            {"experiment_id": None, "error": "the queue closed"},
            "The run was ended: the queue closed. No step ran. Run the lesson again "
            "to ask again.",
        ),
        (
            "failed",
            {"experiment_id": None, "error": "the tool policy changed"},
            "The run did not start: the tool policy changed",
        ),
    ],
)
def test_a_run_that_never_started_says_why(shell, mcp, daemon, state, over, said):
    client, _ = shell
    mcp.results["tumult_run_status"] = state_result(state, **over)
    answer = followed(client).json()
    assert (answer["said"], answer["done"]) == (said, True)
    assert (answer["run"], answer["kronika"]) == (None, None)
    assert daemon.seen == []


@pytest.mark.parametrize(
    "lesson,experiment,state,status,as_planned",
    [
        ("first-run", "postgres", "passed", "completed", True),
        ("guardrail", "guard-halt", "aborted", "halted", True),
        ("guardrail", "guard-halt", "passed", "completed", False),
        ("domains", "postgres", "deviated", "deviated", False),
    ],
)
def test_a_run_that_ended_says_how_it_went_and_links_to_its_evidence(
    shell, mcp, daemon, lesson, experiment, state, status, as_planned
):
    client, _ = shell
    daemon.runs.add(EVIDENCE_ID)
    mcp.results["tumult_run_status"] = state_result(state)
    mcp.results["tumult_run_findings"] = found_result(status)

    answer = followed(client, lesson, experiment).json()

    assert answer["done"] is True
    assert answer["said"] == f"{status} in 3.2 seconds"
    assert answer["approved_by"] == "admin"
    assert answer["run"] == {
        "id": EVIDENCE_ID,
        "title": "Demo — PostgreSQL connection kill",
        "status": status,
        "seconds": 3.2,
        "expected": "halted" if experiment == "guard-halt" else "completed",
        "as_planned": as_planned,
        "rollback_failed": False,
        "slos": [],
    }
    assert answer["kronika"] == {
        "saved": True,
        "url": f"{KRONIKA}/experiments/{EVIDENCE_ID}",
        "message": "Saved in Krönika.",
    }
    # The evidence is asked for by its own id, and Krönika with the token
    # of the labs, never the one for MCP.
    assert mcp.calls()[-1] == ("tumult_run_findings", {"run_id": EVIDENCE_ID})
    assert daemon.seen == [(f"/api/experiments/{EVIDENCE_ID}", f"Bearer {LAB_TOKEN}")]


@pytest.mark.parametrize("status", ["halted", "completed"])
def test_a_run_whose_rollback_failed_never_went_as_planned(shell, mcp, status):
    client, _ = shell
    mcp.results["tumult_run_status"] = state_result(
        "rollback_pending", error="unpause failed"
    )
    mcp.results["tumult_run_findings"] = found_result(status)
    lesson = (
        ("guardrail", "guard-halt") if status == "halted" else ("domains", "container")
    )
    answer = followed(client, *lesson).json()
    assert answer["done"] is True
    assert answer["said"] == (
        "The rollback of the run failed, so the fault may still be active. The daemon "
        "says: unpause failed. An admin opens the run in Krönika and selects Retry the "
        "rollback."
    )
    assert answer["run"]["status"] == answer["run"]["expected"] == status
    assert answer["run"]["as_planned"] is False
    assert answer["run"]["rollback_failed"] is True
    assert answer["kronika"]["saved"] is False


@pytest.mark.parametrize(
    "state,status,steps",
    [
        # The state is not the one that the status settles in.
        ("failed", "completed", []),
        # The state is right, and a rollback step failed.
        ("passed", "completed", [{"phase": "rollback", "status": "failed"}]),
    ],
)
def test_a_run_goes_as_planned_only_when_it_settled_with_its_rollback(
    shell, mcp, state, status, steps
):
    client, _ = shell
    mcp.results["tumult_run_status"] = state_result(state)
    found = found_result(status)
    found["structuredContent"]["facts"]["steps_not_succeeded"] = steps
    mcp.results["tumult_run_findings"] = found
    run = followed(client).json()["run"]
    assert (run["status"], run["expected"]) == ("completed", "completed")
    assert run["as_planned"] is False


@pytest.mark.parametrize(
    "state,over,said",
    [
        (
            "aborted",
            {
                "error": "orphaned; rollback completed after restart",
                "trail": [{"event": "orphan_detected"}],
            },
            "The daemon restarted, and that ended the run. No person stopped it. It "
            "left no evidence. Run the lesson again to ask again.",
        ),
        (
            "aborted",
            {"trail": [{"event": "stop_requested", "actor": "admin"}]},
            "admin stopped the run. It left no evidence. Run the lesson again to ask "
            "again.",
        ),
        (
            "failed",
            {"error": "the lake is full"},
            "The run ended failed and left no evidence: the lake is full. Run the "
            "lesson again to ask again.",
        ),
        (
            "rollback_pending",
            {},
            "The rollback of the run failed, so the fault may still be active. An "
            "admin opens the run in Krönika and selects Retry the rollback.",
        ),
    ],
)
@pytest.mark.parametrize("found", [NO_EVIDENCE, fact_result({"run": {}})])
def test_a_run_that_ended_without_evidence_is_done(
    shell, mcp, daemon, state, over, said, found
):
    client, _ = shell
    told = state_result(state, **over)
    assert told["structuredContent"]["facts"]["experiment_id"] == EVIDENCE_ID
    mcp.results["tumult_run_status"] = told
    mcp.results["tumult_run_findings"] = found
    answer = followed(client)
    assert answer.status_code == 200, answer.text
    body = answer.json()
    assert (body["done"], body["state"], body["said"]) == (True, state, said)
    assert body["run"] is None
    assert body["kronika"] == {
        "saved": False,
        "reason": "Krönika has the request and no evidence of its run. Open the "
        "page of the run.",
    }
    assert daemon.seen == []


def test_a_run_the_daemon_does_not_know_is_not_found(shell, mcp):
    # As after make demo-reset, for a tab that followed a run.
    client, _ = shell
    mcp.results["tumult_run_status"] = UNKNOWN_RUN
    answer = followed(client)
    assert answer.status_code == 404
    assert answer.json() == {
        "detail": "Krönika does not know this run any more. Run the lesson again to "
        "ask again."
    }


@pytest.mark.parametrize("tool", ["tumult_run_status", "tumult_run_findings"])
def test_any_other_refusal_is_no_end_of_the_run(shell, mcp, tool):
    client, _ = shell
    mcp.results["tumult_run_status"] = state_result("passed")
    mcp.results[tool] = tool_result("no answer within 30 s", error=True)
    answer = followed(client)
    assert answer.status_code == 502
    assert answer.json() == {"detail": f"{tool} did not run: no answer within 30 s"}


def test_the_button_the_tour_names_is_on_the_page_of_the_run():
    panel = REPO / "web/src/lib/components/RollbackActions.svelte"
    assert f"'{follow.RETRY_BUTTON}'" in panel.read_text()


def test_the_words_the_tour_looks_for_are_those_of_the_server():
    for words, source in (
        (follow.UNKNOWN_RUN, "tumult-api/src/error.rs"),
        (follow.NO_EVIDENCE, "tumult-mcp/src/facts/runs.rs"),
    ):
        assert words in (REPO / source).read_text(), source


# ── One run on a target at a time ─────────────────────────────


@pytest.mark.parametrize(
    "state,how",
    [("pending_approval", "approve or reject it"), ("running", "wait until it ends")],
)
def test_a_second_run_on_a_target_is_refused_until_the_first_ended(
    shell, mcp, state, how
):
    client, slot = shell
    assert start(client, "domains", "container").status_code == 200
    mcp.results["tumult_run_status"] = state_result(state)
    before = [name for name, _ in mcp.calls()].count("tumult_submit_run")

    refused = start(client, "first-run", "postgres")

    assert refused.status_code == 409
    assert refused.json() == {
        "detail": "The tour already has a run that needs demo-postgres: Pause a "
        f"container. Two runs there would spoil each other, so {how} first: "
        f"{KRONIKA}/runs/{RUN_ID}"
    }
    assert [name for name, _ in mcp.calls()].count("tumult_submit_run") == before
    assert slot.holder is None
    # Another target is free, and so is this one once the run ended.
    assert start(client, "domains", "ssh").status_code == 200
    mcp.results["tumult_run_status"] = state_result("passed")
    assert start(client, "first-run", "postgres").status_code == 200


ON_THE_APP = [
    (lesson.id, experiment.id)
    for lesson in LESSONS
    for experiment in lesson.experiments
    if "demo-app" in experiment.targets
]


@pytest.mark.parametrize("on_the_app", ON_THE_APP)
@pytest.mark.parametrize("app_first", [True, False])
def test_a_run_on_the_app_needs_the_database_for_itself(
    shell, mcp, on_the_app, app_first
):
    """The health of demo-app asks demo-postgres, so a pause of the database
    ends a run on the app for a fault that is not its own."""
    client, _ = shell
    pair = [on_the_app, ("domains", "container")]
    first, second = pair if app_first else reversed(pair)
    assert start(client, *first).status_code == 200
    mcp.results["tumult_run_status"] = state_result("running")

    refused = start(client, *second)

    assert refused.status_code == 409
    assert " needs demo-postgres: " in refused.json()["detail"]


def test_the_app_of_the_demo_asks_the_database_for_its_health():
    """Why a run on demo-app also takes demo-postgres."""
    app = (REPO / "demo/app/src/app.rs").read_text()
    health = app.split("async fn health(")[1].split("\n}\n")[0]
    assert "store.ping()" in health
    assert NEEDS == {"demo-app": ("demo-postgres",)}


def test_a_failed_rollback_keeps_its_target_until_it_is_settled(shell, mcp):
    client, slot = shell
    assert start(client, "domains", "container").status_code == 200
    mcp.results["tumult_run_status"] = state_result("rollback_pending")

    for _ in range(2):
        refused = start(client, "first-run", "postgres")
        assert refused.status_code == 409
        assert refused.json() == {
            "detail": "The rollback of a run that needs demo-postgres failed: Pause a "
            "container. Its fault may still be active, so an admin must settle the "
            f"rollback first: {KRONIKA}/runs/{RUN_ID}"
        }
    assert slot.holder is None
    # Another target is free, and so is this one once an admin settled it.
    assert start(client, "domains", "ssh").status_code == 200
    mcp.results["tumult_run_status"] = state_result("aborted")
    assert start(client, "first-run", "postgres").status_code == 200


def test_a_run_the_daemon_forgot_holds_no_target(shell, mcp):
    client, _ = shell
    start(client, "domains", "container")
    mcp.results["tumult_run_status"] = UNKNOWN_RUN
    assert start(client, "first-run", "postgres").status_code == 200


def test_no_second_run_is_asked_for_when_the_first_can_not_be_looked_up(shell, mcp):
    client, slot = shell
    start(client, "domains", "container")
    mcp.results["tumult_run_status"] = tool_result("no answer", error=True)
    refused = start(client, "first-run", "postgres")
    assert refused.status_code == 502
    assert slot.holder is None


def test_the_tour_follows_only_the_runs_it_asked_for(shell, mcp):
    client, _ = shell
    mcp.results["tumult_run_status"] = state_result("passed", requested_by="olga")
    other = followed(client)
    assert other.status_code == 404
    assert other.json() == {"detail": "The Tour asked for no such run."}
    calls = len(mcp.calls())
    assert followed(client, run_id="a%20b").status_code == 404
    assert followed(client, "analyze").status_code == 400
    assert followed(client, "first-run", "guard-halt").status_code == 400
    assert len(mcp.calls()) == calls


def test_the_tour_asks_as_the_user_that_lab_setup_makes():
    # An operator can ask and not approve, and admin is another user.
    assert follow.USER == lab_setup.TOUR_USER.name
    assert lab_setup.TOUR_USER.role == "operator"


@pytest.mark.parametrize(
    "tool,result,said",
    [
        ("tumult_run_status", tool_result("x"), "tumult_run_status gave no facts."),
        ("tumult_run_findings", tool_result("x"), "tumult_run_findings gave no facts."),
    ],
)
def test_an_answer_of_another_shape_is_said_while_the_run_is_followed(
    shell, mcp, tool, result, said
):
    client, _ = shell
    mcp.results["tumult_run_status"] = state_result("passed")
    mcp.results[tool] = result
    answer = followed(client)
    assert answer.status_code == 502
    assert answer.json() == {"detail": said}


def test_without_tumult_mcp_the_tour_says_how_to_start_it(monkeypatch, tmp_path):
    for name in ("LAB_MCP_URL", "LAB_DAEMON_URL", "LAB_KRONIKA_URL"):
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
        path = f"/api/lessons/first-run/runs/{RUN_ID}?experiment=postgres"
        assert client.get(path).status_code == 503
        lessons = client.get("/api/lessons").json()
        analyze = next(item for item in lessons["lessons"] if item["id"] == "analyze")
        assert [link["url"] for link in analyze["links"]] == [None, None]


def test_the_tour_page_and_its_script_are_served_with_the_kit(shell):
    client, _ = shell
    assert client.get("/tour/").text == (WEB / "index.html").read_text()
    assert client.get("/tour/tour.js").text == (WEB / "tour.js").read_text()
    assert client.get("/tour/kit/shell.css").status_code == 200


# ── From SLO to DORA ──────────────────────────────────────────


def slo_lesson(client) -> dict:
    lessons = client.get("/tour/api/lessons").json()["lessons"]
    return next(item for item in lessons if item["id"] == "slo-to-dora")


def test_the_slo_lesson_names_both_slos_and_links_the_slo_and_the_dora_view(shell):
    client, _ = shell
    lesson = slo_lesson(client)
    assert lesson["title"] == "From SLO to DORA"
    assert lesson["steps"] == [
        "tumult_validate",
        "tumult_dry_run",
        "tumult_submit_run",
    ]
    assert [item["id"] for item in lesson["experiments"]] == ["jobs-slo"]
    assert lesson["advice"] == [JOBS, LATENCY]
    assert "availability" in lesson["why"] and "latency" in lesson["why"]
    assert [link["url"] for link in lesson["links"]] == [
        f"{KRONIKA}/slos/{JOBS}",
        f"{KRONIKA}/scores?view=dora&lei=529900T8BM49AURSDO55",
    ]


def test_the_slo_lesson_reads_the_test_advice_of_each_slo_from_krönika(shell, daemon):
    client, _ = shell
    daemon.slos[JOBS] = slo_page("Jobs are accepted", "care", CARE, 0.24)
    daemon.slos[LATENCY] = slo_page(
        "Jobs are accepted within 300 ms", "protect", PROTECT, 0.06
    )

    answer = client.get("/tour/api/lessons/slo-to-dora/advice")

    assert answer.status_code == 200, answer.text
    assert answer.json() == {
        "advice": [
            {
                "id": JOBS,
                "name": "Jobs are accepted",
                "band": "care",
                "reason": CARE,
                "decision": "Test it now, with care: a small fault, off peak.",
                "url": f"{KRONIKA}/slos/{JOBS}",
            },
            {
                "id": LATENCY,
                "name": "Jobs are accepted within 300 ms",
                "band": "protect",
                "reason": PROTECT,
                "decision": "Leave it alone now: run only safe tests until its "
                "budget recovers.",
                "url": f"{KRONIKA}/slos/{LATENCY}",
            },
        ],
        "reason": None,
    }
    assert daemon.seen == [
        (f"/api/slos/{JOBS}", f"Bearer {LAB_TOKEN}"),
        (f"/api/slos/{LATENCY}", f"Bearer {LAB_TOKEN}"),
    ]


@pytest.mark.parametrize(
    "band,decision",
    [
        ("room", "Test it now: chaos on this SLI is affordable."),
        ("freeze", "Do not test it: inject no fault until its budget recovers."),
        (None, "No advice yet."),
    ],
)
def test_each_band_of_the_advice_has_its_decision(shell, daemon, band, decision):
    client, _ = shell
    daemon.slos[JOBS] = slo_page("Jobs are accepted", band, "Why.", None)
    daemon.slos[LATENCY] = slo_page(
        "Jobs are accepted within 300 ms", band, "Why.", None
    )

    advice = client.get("/tour/api/lessons/slo-to-dora/advice").json()["advice"]

    assert [item["decision"] for item in advice] == [decision, decision]
    assert [item["band"] for item in advice] == [band, band]


def test_an_slo_krönika_does_not_keep_says_how_to_get_it(shell, daemon):
    client, _ = shell
    daemon.slos[LATENCY] = slo_page(
        "Jobs are accepted within 300 ms", "protect", PROTECT, 0.06
    )

    advice = client.get("/tour/api/lessons/slo-to-dora/advice").json()["advice"]

    assert advice[0] == {
        "id": JOBS,
        "name": JOBS,
        "band": None,
        "reason": f"Krönika has no SLO {JOBS}. The seed of make demo saves it: run "
        "make demo again.",
        "decision": "No advice yet.",
        "url": f"{KRONIKA}/slos/{JOBS}",
    }
    assert advice[1]["band"] == "protect"


@pytest.mark.parametrize(
    "status,reason",
    [
        (
            401,
            "Krönika refused the token of the labs (HTTP 401). Run make demo "
            "again: the service lab-setup makes a new token.",
        ),
        (500, "Krönika answered HTTP 500 when the Tour asked for the SLO."),
    ],
)
def test_krönika_that_refuses_gives_no_advice_and_says_why(
    shell, daemon, status, reason
):
    client, _ = shell
    daemon.status = status

    answer = client.get("/tour/api/lessons/slo-to-dora/advice").json()

    assert answer == {"advice": [], "reason": reason}


def test_krönika_that_answers_no_json_gives_no_advice_and_says_why(shell, daemon):
    client, _ = shell
    daemon.slos[JOBS] = slo_page("Jobs are accepted", "care", CARE, 0.24)
    daemon.text = "not json"

    answer = client.get("/tour/api/lessons/slo-to-dora/advice").json()

    assert answer == {
        "advice": [],
        "reason": "Krönika gave an answer that is not JSON when the Tour asked "
        "for the SLO.",
    }


def test_krönika_that_does_not_answer_gives_no_advice_and_says_why(shell, daemon):
    client, _ = shell
    url = daemon.url
    daemon.close()

    answer = client.get("/tour/api/lessons/slo-to-dora/advice").json()

    assert answer["advice"] == []
    assert answer["reason"].startswith(f"Krönika did not answer at {url} (")
    assert answer["reason"].endswith("Start the demo stack with make demo.")


def test_without_the_token_of_the_labs_the_tour_says_how_to_get_it(shell, tmp_path):
    client, _ = shell
    (tmp_path / "lab-runner.token").unlink()

    answer = client.get("/tour/api/lessons/slo-to-dora/advice").json()

    assert answer == {
        "advice": [],
        "reason": f"The Tour cannot ask Krönika: there is no token file "
        f"{tmp_path / 'lab-runner.token'}. Run make demo again: the service "
        "lab-setup makes a new token.",
    }


def test_a_lesson_with_no_advice_reads_none(shell, daemon):
    client, _ = shell

    assert client.get("/tour/api/lessons/first-run/advice").json() == {
        "advice": [],
        "reason": None,
    }
    assert client.get("/tour/api/lessons/nothing/advice").status_code == 404
    assert daemon.seen == []


def test_without_krönika_the_slo_lesson_says_how_to_start_it(monkeypatch):
    for name in ("LAB_MCP_URL", "LAB_DAEMON_URL", "LAB_KRONIKA_URL"):
        monkeypatch.delenv(name, raising=False)
    with TestClient(create_app(), base_url="http://localhost:8088") as client:
        answer = client.get("/api/lessons/slo-to-dora/advice").json()
    assert answer == {
        "advice": [],
        "reason": "This stack has no Krönika, so the Tour cannot read the test "
        "advice. Start the demo stack with make demo.",
    }


def test_the_slo_lesson_asks_for_its_experiment_and_says_what_the_run_cost(shell, mcp):
    client, _ = shell

    assert start(client, "slo-to-dora", "jobs-slo").status_code == 200

    # The daemon has the SLOs of the stack, so no file of an SLO is sent.
    assert mcp.calls()[:2] == [
        ("tumult_validate", {"experiment_path": JOBS_SLO}),
        ("tumult_dry_run", {"experiment_path": JOBS_SLO, "environment": "demo"}),
    ]
    cost = {
        "slo_id": JOBS,
        "bad_events": 2,
        "budget_burned": 0.0002,
        "band_at_start": "care",
    }
    mcp.results["tumult_run_status"] = state_result("passed")
    mcp.results["tumult_run_findings"] = found_result(costs=[cost, "not a cost"])
    answer = followed(client, "slo-to-dora", "jobs-slo").json()
    assert answer["run"]["slos"] == [
        {
            "id": JOBS,
            "band_at_start": "care",
            "budget_burned": 0.0002,
            "bad_events": 2,
        }
    ]


def test_a_run_that_kept_no_band_says_so_for_its_slo(shell, mcp):
    client, _ = shell
    mcp.results["tumult_run_status"] = state_result("passed")
    mcp.results["tumult_run_findings"] = found_result(costs=[{"slo_id": JOBS}])

    answer = followed(client, "slo-to-dora", "jobs-slo").json()

    assert answer["run"]["slos"] == [
        {
            "id": JOBS,
            "band_at_start": None,
            "budget_burned": None,
            "bad_events": None,
        }
    ]

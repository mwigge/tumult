"""One suite for both ways the chaos lab runs: alone, as chaos-lab/docker-compose.yml
starts it on 8089, and at /chaos/ in the labs shell of the demo stack.

Both take the one lesson package of chaos-lab/agent and chaos-lab/web. The
tests run the real lab app and engine against the real teaching API. Tumult
is a stand-in program that writes the evidence the lab reads and the journal
the chaos lab wrote with Tumult 3.0.10.
"""

import importlib.util
import os
import sys
import threading
import time
from pathlib import Path

import pytest
from fastapi.testclient import TestClient

ROOT = Path(__file__).parents[1]
ENGINE = ROOT.parent / "labs" / "engine"
# The shell of the stack also hosts the performance, DR and resilience labs.
PERF = ROOT.parent / "perf-lab"
DR = ROOT.parent / "dr-lab"
RESILIENCE = ROOT.parent / "resilience-lab"
# The journal of the latency lesson for a learner who predicted deviated:
# Tumult 3.0.10 judged it right, analysis.estimate_accuracy 1.
JOURNAL = Path(__file__).with_name("journals") / "latency-estimate.journal.toon"
# What the real tumult slo check printed on that journal: the run missed the
# SLO of the teaching API.
SAID = Path(__file__).with_name("journals") / "latency-estimate.slo-check.txt"
TOKEN = "private-integration-control-token"
STAND_IN = """#!{python}
import json, os, pathlib, sys
if sys.argv[1:] == ["--version"]:
    print("tumult 3.0.10")
    raise SystemExit(0)
if sys.argv[1:3] == ["tools", "allow-host"]:
    raise SystemExit(0)
if sys.argv[1:3] == ["slo", "check"]:
    print(pathlib.Path({said!r}).read_text(), end="")
    raise SystemExit(1)
folder = pathlib.Path(os.environ["LAB_RUN_DIR"])
for stage, healthy in (("baseline", True), ("during", False), ("recovery", True)):
    p95 = 2 if healthy else 402
    metrics = {{"healthy": healthy, "requests": 8, "errors": 0, "error_rate": 0,
               "p95_ms": p95, "mean_ms": p95}}
    (folder / (stage + ".json")).write_text(json.dumps(metrics))
pathlib.Path(sys.argv[4]).write_text(pathlib.Path({journal!r}).read_text())
raise SystemExit(1)
"""
LESSONS = ["latency", "http-errors", "cache-outage", "db-timeout"]


@pytest.fixture
def target():
    """The teaching API the chaos lab breaks, on a loopback port."""
    spec = importlib.util.spec_from_file_location(
        "chaos_target", ROOT / "targets" / "api" / "app.py"
    )
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    server = module.make_server("127.0.0.1", 0, TOKEN)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    yield f"http://127.0.0.1:{server.server_port}"
    server.shutdown()
    server.server_close()
    thread.join()


def standalone():
    from agent.app import create_app

    return create_app(), "http://localhost:8089", ""


def in_the_stack():
    sys.modules.pop("labs_app", None)
    from labs_app import app

    return app, "http://localhost:8088", "/chaos"


def open_lab(setup, binary, data, monkeypatch, target):
    """A client of the chaos lab in `setup`, and the path of the lab there.

    The settings are the ones the compose file of that setup gives the lab.
    """
    monkeypatch.syspath_prepend(str(ENGINE))
    monkeypatch.syspath_prepend(str(PERF))
    monkeypatch.syspath_prepend(str(DR))
    monkeypatch.syspath_prepend(str(RESILIENCE))
    monkeypatch.setenv("LAB_SHOP_URL", "http://127.0.0.1:1")
    monkeypatch.setenv("LAB_PERF_DATA_DIR", str(data.parent / "perf"))
    monkeypatch.setenv("LAB_DR_DATA_DIR", str(data.parent / "dr"))
    monkeypatch.setenv("LAB_RESILIENCE_DATA_DIR", str(data.parent / "res"))
    monkeypatch.setenv("LAB_CONTROL_TOKEN", TOKEN)
    monkeypatch.delenv("LAB_CONTROL_TOKEN_FILE", raising=False)
    monkeypatch.setenv("LAB_TARGET_URL", target)
    monkeypatch.setenv("LAB_DATA_DIR", str(data))
    monkeypatch.setenv("TUMULT_BIN", str(binary))
    for name in ("LAB_DAEMON_URL", "LAB_DAEMON_TOKEN_FILE", "LAB_KRONIKA_URL"):
        monkeypatch.delenv(name, raising=False)
    app, base_url, path = setup()
    with TestClient(app, base_url=base_url) as client:
        client.get(f"{path}/api/status")
        yield client, path
    sys.modules.pop("labs_app", None)


@pytest.fixture(params=[standalone, in_the_stack], ids=["alone", "in-the-stack"])
def lab(request, tmp_path, monkeypatch, target):
    """The chaos lab in one setup, with the stand-in Tumult."""
    binary = tmp_path / "tumult"
    binary.write_text(
        STAND_IN.format(python=sys.executable, journal=str(JOURNAL), said=str(SAID))
    )
    binary.chmod(0o700)
    yield from open_lab(request.param, binary, tmp_path / "data", monkeypatch, target)


@pytest.fixture(params=[standalone, in_the_stack], ids=["alone", "in-the-stack"])
def real_lab(request, tmp_path, monkeypatch, target):
    """The chaos lab in one setup, with the Tumult binary of TUMULT_TEST_BIN."""
    binary = os.environ.get("TUMULT_TEST_BIN")
    if not binary:
        pytest.skip("Set TUMULT_TEST_BIN to run the lesson with a real Tumult binary")
    yield from open_lab(request.param, binary, tmp_path / "data", monkeypatch, target)


def finished(client, path, run_id, seconds=10.0):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        run = client.get(f"{path}/api/runs/{run_id}").json()
        if run["finished_at"]:
            return run
        time.sleep(0.05)
    pytest.fail("The run never finished")


def lesson_list(client, path):
    answer = client.get(f"{path}/api/lessons")
    assert answer.status_code == 200, answer.text
    assert answer.json()["lab"] == "chaos"
    return answer.json()["lessons"]


def states(client, path):
    return {lesson["id"]: lesson["state"] for lesson in lesson_list(client, path)}


def test_the_lab_lists_its_lessons_with_progress_in_order(lab):
    client, path = lab
    lessons = lesson_list(client, path)
    assert [lesson["id"] for lesson in lessons] == LESSONS
    assert {lesson["state"] for lesson in lessons} == {"new"}
    assert all(lesson["locked"] is None for lesson in lessons)


def test_a_run_that_passes_its_checks_marks_its_lesson_done(lab):
    client, path = lab
    started = client.post(
        f"{path}/api/runs",
        json={
            "scenario_id": "latency",
            "armed": True,
            "estimate": {"expected_outcome": "deviated"},
        },
    )
    assert started.status_code == 202
    run = finished(client, path, started.json()["id"])
    assert run["status"] == "completed"
    assert run["verdict"] == "deviated"
    assert run["native_status"] == "deviated"
    # The fault misses the SLO of the teaching API; the checks decide.
    assert run["slo_check"]["result"] == "missed"
    assert run["slo_check"]["slo"] == "lab-teaching-api-availability"
    assert states(client, path) == {
        "latency": "done",
        "http-errors": "new",
        "cache-outage": "new",
        "db-timeout": "new",
    }


def test_the_prediction_is_the_estimate_of_the_run_and_the_journal_judges_it(lab):
    client, path = lab
    started = client.post(
        f"{path}/api/runs",
        json={
            "scenario_id": "latency",
            "armed": True,
            "estimate": {"expected_outcome": "deviated"},
        },
    ).json()
    assert started["estimate"] == {"expected_outcome": "deviated", "accuracy": None}
    run = finished(client, path, started["id"])
    experiment = client.get(f"{path}/api/runs/{run['id']}/experiment").text
    assert experiment.endswith("\nestimate:\n  expected_outcome: deviated\n")
    assert run["estimate"] == {"expected_outcome": "deviated", "accuracy": 1.0}
    exported = client.get(f"{path}/api/runs/{run['id']}/export").json()
    assert exported["run"]["estimate"] == run["estimate"]


def test_a_run_with_no_prediction_has_no_estimate(lab):
    client, path = lab
    started = client.post(
        f"{path}/api/runs", json={"scenario_id": "http-errors", "armed": True}
    ).json()
    run = finished(client, path, started["id"])
    assert run["status"] == "completed"
    assert run["estimate"] is None
    experiment = client.get(f"{path}/api/runs/{run['id']}/experiment").text
    assert "estimate:" not in experiment


def test_one_lesson_package_runs_a_real_tumult_in_both_setups(real_lab):
    """Tumult takes the same experiment alone and in the stack: the fault run
    deviates, every check passes, and the journal judges the prediction."""
    client, path = real_lab
    status = client.get(f"{path}/api/status").json()
    assert status["engine"]["available"] is True
    assert status["target"] == {"healthy": True}
    started = client.post(
        f"{path}/api/runs",
        json={
            "scenario_id": "latency",
            "armed": True,
            "estimate": {"expected_outcome": "deviated"},
        },
    )
    assert started.status_code == 202
    run = finished(client, path, started.json()["id"], seconds=90)
    assert run["status"] == "completed", run
    assert run["verdict"] == "deviated"
    assert run["native_status"] == "deviated"
    assert run["checks"] and all(check["passed"] for check in run["checks"])
    assert run["estimate"] == {"expected_outcome": "deviated", "accuracy": 1.0}
    # The real tumult slo check reads the samples of the probe steady: the
    # fault breaks them, so the run misses the SLO of the teaching API.
    assert run["slo_check"]["result"] == "missed", run["slo_check"]
    assert run["slo_check"]["words"].startswith("Missed by this run: ")
    assert states(client, path)["latency"] == "done"

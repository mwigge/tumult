"""The page and the API of the performance lab, as the labs shell serves them."""

import time
from pathlib import Path

import pytest
from conftest import TOKEN, act
from fastapi.testclient import TestClient

from labkit.shell import WEB_DIR as KIT_WEB
from perflab.app import WEB_DIR, create_app


@pytest.fixture
def client(tmp_path, monkeypatch, shop, fake_tumult):
    """The lab with the settings the compose file gives it."""
    monkeypatch.setenv("LAB_CONTROL_TOKEN", TOKEN)
    monkeypatch.delenv("LAB_CONTROL_TOKEN_FILE", raising=False)
    monkeypatch.setenv("LAB_SHOP_URL", shop.url)
    monkeypatch.setenv("LAB_PERF_DATA_DIR", str(tmp_path / "data" / "perf"))
    monkeypatch.setenv("TUMULT_BIN", str(fake_tumult))
    monkeypatch.delenv("LAB_DAEMON_URL", raising=False)
    with TestClient(create_app(), base_url="http://localhost:8088") as test_client:
        # The first page load opens the session a write needs.
        test_client.get("/api/status")
        yield test_client


def wait_for(client: TestClient, run_id: str) -> dict:
    for _ in range(400):
        run = client.get(f"/api/runs/{run_id}").json()
        if run["status"] not in {"running", "stopping", "finalizing"}:
            return run
        time.sleep(0.05)
    raise AssertionError("the run did not end")


def test_the_lab_serves_its_page_and_the_assets_of_the_kit(client):
    assert client.get("/").text == (WEB_DIR / "index.html").read_text()
    assert client.get("/perf.js").status_code == 200
    assert client.get("/kit/shell.js").text == (KIT_WEB / "shell.js").read_text()


def test_the_lessons_start_with_the_baseline_and_lock_the_others(client):
    lessons = client.get("/api/lessons").json()
    assert lessons["lab"] == "perf"
    assert [(item["id"], item["state"]) for item in lessons["lessons"]] == [
        ("baseline", "new"),
        ("tail", "locked"),
        ("soak", "locked"),
        ("saturation", "locked"),
        ("fault", "locked"),
    ]
    assert lessons["lessons"][1]["locked"] == (
        'Finish the lesson "Measure a baseline" first.'
    )


def test_the_status_reads_tumult_and_the_shop(client, shop):
    status = client.get("/api/status").json()
    assert status["engine"] == {"available": True, "version": "tumult 3.1.1"}
    assert status["target"] == {"healthy": True}
    shop.build = "1.1.1"
    assert client.get("/api/shop").json()["build"] == "1.1.1"


def test_a_learner_predicts_runs_the_first_lesson_and_unlocks_the_next(client):
    started = client.post("/api/runs", json={"scenario_id": "baseline", "armed": True})
    assert started.status_code == 202
    run_id = started.json()["id"]
    predicted = client.post(f"/api/runs/{run_id}/prediction", json={"choice": 1})
    assert predicted.status_code == 200
    assert predicted.json()["prediction"]["chosen"] == "About 200"
    run = wait_for(client, run_id)
    assert run["status"] == "completed", run["explanation"]
    assert run["prediction"]["right"] is True
    assert run["load"]["requests"] > 1000
    lessons = client.get("/api/lessons").json()["lessons"]
    assert [item["state"] for item in lessons[:2]] == ["done", "new"]
    assert client.get(f"/api/runs/{run_id}/journal").status_code == 200


def test_a_locked_lesson_answers_409_with_what_to_finish_first(client):
    answer = client.post("/api/runs", json={"scenario_id": "fault", "armed": True})
    assert answer.status_code == 409
    assert answer.json()["detail"] == (
        'Finish the lesson "Find the capacity of the shop" first.'
    )


def test_a_prediction_the_lab_does_not_take_says_why(client, fake_tumult):
    act(fake_tumult, "hang")
    run_id = client.post(
        "/api/runs", json={"scenario_id": "baseline", "armed": True}
    ).json()["id"]
    assert (
        client.post(
            "/api/runs/" + "0" * 32 + "/prediction", json={"choice": 0}
        ).status_code
        == 404
    )
    assert (
        client.post("/api/runs/not-a-run/prediction", json={"choice": 0}).status_code
        == 404
    )
    bad = client.post(f"/api/runs/{run_id}/prediction", json={"choice": 7})
    assert (bad.status_code, bad.json()["detail"]) == (
        400,
        "The question has no choice 7.",
    )
    assert (
        client.post(f"/api/runs/{run_id}/prediction", json={"choice": "1"}).status_code
        == 422
    )
    assert (
        client.post(f"/api/runs/{run_id}/prediction", json={"choice": 0}).status_code
        == 200
    )
    twice = client.post(f"/api/runs/{run_id}/prediction", json={"choice": 1})
    assert (twice.status_code, twice.json()["detail"]) == (
        409,
        "A run takes one prediction, once.",
    )
    client.post(f"/api/runs/{run_id}/stop", json={})


def test_the_lab_needs_the_control_token_of_the_stack(tmp_path, monkeypatch):
    monkeypatch.delenv("LAB_CONTROL_TOKEN", raising=False)
    monkeypatch.delenv("LAB_CONTROL_TOKEN_FILE", raising=False)
    monkeypatch.setenv("LAB_PERF_DATA_DIR", str(tmp_path / "perf"))
    with pytest.raises(RuntimeError, match="control credential"):
        with TestClient(create_app(), base_url="http://localhost:8088"):
            pass


def test_the_page_names_its_assets_relative_to_itself():
    page = (WEB_DIR / "index.html").read_text()
    assert 'href="kit/shell.css"' in page
    assert 'src="perf.js"' in page
    script = (WEB_DIR / "perf.js").read_text()
    assert 'from "./kit/shell.js"' in script
    for absolute in ('"/api', "'/api", '"/kit', "`/api"):
        assert absolute not in page + script


def test_alone_the_lab_has_no_krönika_to_link_to(client):
    scenarios = client.get("/api/scenarios").json()
    assert {item["performance_url"] for item in scenarios} == {None}


def test_in_the_stack_each_lesson_links_to_the_performance_page_of_krönika(
    client, tmp_path, monkeypatch, shop, fake_tumult
):
    token = tmp_path / "lab-runner.token"
    token.write_text("kro_lab_runner_token_of_the_perf_test\n")
    monkeypatch.setenv("LAB_DAEMON_URL", "http://127.0.0.1:1")
    monkeypatch.setenv("LAB_DAEMON_TOKEN_FILE", str(token))
    monkeypatch.setenv("LAB_KRONIKA_URL", "http://localhost:14318/")
    with TestClient(create_app(), base_url="http://localhost:8088") as stack:
        scenarios = stack.get("/api/scenarios").json()
    assert {item["performance_url"] for item in scenarios} == {
        "http://localhost:14318/performance?target=shop&env=lab"
    }


def test_the_lab_page_is_where_the_shell_serves_it():
    assert WEB_DIR == Path(__file__).resolve().parents[1] / "perflab" / "web"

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
        ("regression", "locked"),
        ("slo", "locked"),
        ("art9", "locked"),
    ]
    assert lessons["lessons"][1]["locked"] == (
        'Finish the lesson "Measure a baseline" first.'
    )
    assert lessons["lessons"][5]["locked"] == (
        'Finish the lesson "Load the shop during a fault" first.'
    )
    assert lessons["lessons"][6]["locked"] == (
        'Finish the lesson "Catch a regression between builds" first.'
    )
    assert lessons["lessons"][7]["locked"] == (
        'Finish the lesson "Set an SLO and spend its budget" first.'
    )


def test_the_last_lesson_runs_nothing_and_alone_has_no_krönika_to_link_to(client):
    [art9] = [
        item
        for item in client.get("/api/lessons").json()["lessons"]
        if item["id"] == "art9"
    ]
    assert art9["kind"] == "read"
    assert [(item["page"], item["url"]) for item in art9["reading"]] == [
        ("/scores?view=dora&lei=TMLT00LEARNLAB000165", None)
    ]
    assert "answer" not in str(art9["questions"])
    started = client.post("/api/lessons/art9/runs", json={"choice": 0})
    assert started.status_code == 400
    assert "runs nothing" in started.json()["detail"]


def test_in_the_stack_the_last_lesson_links_to_the_dora_view_of_the_lab(
    client, tmp_path, monkeypatch
):
    token = tmp_path / "lab-runner.token"
    token.write_text("kro_lab_runner_token_of_the_perf_test\n")
    monkeypatch.setenv("LAB_DAEMON_URL", "http://127.0.0.1:1")
    monkeypatch.setenv("LAB_DAEMON_TOKEN_FILE", str(token))
    monkeypatch.setenv("LAB_KRONIKA_URL", "http://localhost:14318/")
    with TestClient(create_app(), base_url="http://localhost:8088") as stack:
        lessons = stack.get("/api/lessons").json()["lessons"]
    [art9] = [item for item in lessons if item["id"] == "art9"]
    assert [item["url"] for item in art9["reading"]] == [
        "http://localhost:14318/scores?view=dora&lei=TMLT00LEARNLAB000165"
    ]


def test_the_page_draws_a_lesson_with_no_run_with_the_kit():
    page = (WEB_DIR / "index.html").read_text()
    for part in ('id="read-detail"', 'id="read-lesson"', 'id="read-next"'):
        assert part in page
    script = (WEB_DIR / "perf.js").read_text()
    assert "renderReadLesson" in script


def test_the_status_reads_tumult_and_the_shop(client, shop):
    status = client.get("/api/status").json()
    assert status["engine"] == {"available": True, "version": "tumult 3.1.1"}
    assert status["target"] == {"healthy": True}
    shop.build = "1.1.1"
    assert client.get("/api/shop").json()["build"] == "1.1.1"


def test_a_learner_starts_the_first_lesson_with_a_prediction_and_unlocks_the_next(
    client,
):
    started = client.post("/api/lessons/baseline/runs", json={"choice": 1})
    assert started.status_code == 202
    # The run holds the prediction from its start: one call, no race.
    assert started.json()["prediction"] == {"choice": 1, "chosen": "About 200"}
    run = wait_for(client, started.json()["id"])
    assert run["status"] == "completed", run["explanation"]
    assert run["prediction"]["right"] is True
    assert run["load"]["requests"] > 1000
    lessons = client.get("/api/lessons").json()["lessons"]
    assert [item["state"] for item in lessons[:2]] == ["done", "new"]
    assert client.get(f"/api/runs/{run['id']}/journal").status_code == 200


def test_a_locked_lesson_answers_409_with_what_to_finish_first(client):
    answer = client.post("/api/lessons/fault/runs", json={"choice": 0})
    assert answer.status_code == 409
    assert answer.json()["detail"] == (
        'Finish the lesson "Find the capacity of the shop" first.'
    )


def test_the_lab_judges_the_journey_the_learner_picks_for_the_slo(client):
    right = client.post("/api/lessons/slo/journey", json={"choice": 0})
    assert right.status_code == 200
    assert right.json()["right"] is True
    assert right.json()["explain"].startswith("Users buy.")
    wrong = client.post("/api/lessons/slo/journey", json={"choice": 1})
    assert wrong.json()["right"] is False
    assert "/checkout" not in wrong.json()["explain"]
    assert client.post(
        "/api/lessons/nothing/journey", json={"choice": 0}
    ).status_code == (404)
    for lesson, choice in (("baseline", 0), ("slo", 5)):
        refused = client.post(f"/api/lessons/{lesson}/journey", json={"choice": choice})
        assert refused.status_code == 400
    assert (
        client.post("/api/lessons/slo/journey", json={"choice": "0"}).status_code == 422
    )


def test_a_start_the_lab_does_not_take_says_why(client, fake_tumult):
    assert (
        client.post("/api/lessons/nothing/runs", json={"choice": 0}).status_code == 404
    )
    bad = client.post("/api/lessons/baseline/runs", json={"choice": 7})
    assert (bad.status_code, bad.json()["detail"]) == (
        400,
        "The question has no choice 7.",
    )
    for body in ({"choice": "1"}, {}, {"choice": 1, "armed": True}):
        assert client.post("/api/lessons/baseline/runs", json=body).status_code == 422
    act(fake_tumult, "hang")
    run_id = client.post("/api/lessons/baseline/runs", json={"choice": 0}).json()["id"]
    again = client.post("/api/lessons/baseline/runs", json={"choice": 0})
    assert (again.status_code, again.json()["detail"]) == (
        409,
        "The performance lab is running the lesson Measure a baseline. "
        "Wait until it ends, or stop it there.",
    )
    client.post(f"/api/runs/{run_id}/stop", json={})


@pytest.mark.parametrize("estimate", [None, {"expected_outcome": "deviated"}])
def test_a_lesson_starts_only_at_its_own_route_with_a_prediction(client, estimate):
    body = {"scenario_id": "baseline", "armed": True, "estimate": estimate}
    refused = client.post("/api/runs", json=body)
    assert (refused.status_code, refused.json()["detail"]) == (
        404,
        "Start a lesson of this lab at /api/lessons/<lesson>/runs, with your "
        "prediction.",
    )
    assert client.get("/api/runs").json() == []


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


def test_the_page_has_the_reset_part_of_the_kit():
    page = (WEB_DIR / "index.html").read_text()
    for part in (
        'id="reset-panel"',
        'id="reset-help"',
        'id="lab-reset"',
        'id="reset-status"',
    ):
        assert part in page
    script = (WEB_DIR / "perf.js").read_text()
    assert 'import { setUpReset } from "./kit/reset.js";' in script
    assert "\nsetUpReset();\n" in script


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


def test_a_tumult_that_is_not_ready_says_the_one_way_to_fix_it():
    # The same words in every lab and in docs/get-started/fix-a-lab.md.
    script = (WEB_DIR / "perf.js").read_text()
    assert (
        "Tumult is not ready. Reload this page in a minute. "
        "If it stays, run make lab-reset LAB=perf."
    ) in script

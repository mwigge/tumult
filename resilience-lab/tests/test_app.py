"""The page and the API of the resilience lab, as the labs shell serves it."""

import time

import pytest
from conftest import PASSWORD, TOKEN, act
from fastapi.testclient import TestClient

from labkit.shell import WEB_DIR as KIT_WEB
from reslab.app import WEB_DIR, create_app


def settings(
    monkeypatch, tmp_path, shop, pair, orders_app, fake_tumult, payment
) -> None:
    """The settings the compose file gives the resilience lab in the labs shell."""
    monkeypatch.setenv("LAB_CONTROL_TOKEN", TOKEN)
    monkeypatch.delenv("LAB_CONTROL_TOKEN_FILE", raising=False)
    monkeypatch.setenv("LAB_SHOP_URL", shop.url)
    monkeypatch.setenv("LAB_DR_ORDERS_URL", orders_app.url)
    monkeypatch.setenv("LAB_PG_PRIMARY_URL", pair.url("lab-pg-primary"))
    monkeypatch.setenv("LAB_PG_STANDBY_URL", pair.url("lab-pg-standby"))
    monkeypatch.setenv("LAB_TARGET_URL", payment.url)
    secret = tmp_path / "postgres-password"
    secret.write_text(PASSWORD + "\n")
    monkeypatch.setenv("LAB_DR_PG_PASSWORD_FILE", str(secret))
    monkeypatch.setenv("LAB_RESILIENCE_DATA_DIR", str(tmp_path / "data" / "res"))
    monkeypatch.setenv("TUMULT_BIN", str(fake_tumult))
    monkeypatch.delenv("LAB_DAEMON_URL", raising=False)


@pytest.fixture
def client(tmp_path, monkeypatch, shop, pair, orders_app, fake_tumult, payment):
    settings(monkeypatch, tmp_path, shop, pair, orders_app, fake_tumult, payment)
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
    assert client.get("/resilience.js").status_code == 200
    assert client.get("/resilience.css").status_code == 200
    assert client.get("/kit/shell.js").text == (KIT_WEB / "shell.js").read_text()


def test_the_lab_lists_its_lesson_and_its_plan(client, tmp_path):
    lessons = client.get("/api/lessons").json()
    assert lessons["lab"] == "resilience"
    assert [(item["id"], item["state"]) for item in lessons["lessons"]] == [
        ("payday-failover", "new"),
        ("slow-third-party", "locked"),
        ("timeout-and-fallback", "locked"),
        ("the-gameday", "locked"),
        ("read-the-evidence", "locked"),
        ("budget-to-evidence", "locked"),
    ]
    payday, slow, fallback, day, budget = client.get("/api/scenarios").json()
    assert payday["slo"]["id"] == "lab-checkout-availability"
    assert (slow["slo"], slow["build"], fallback["build"]) == (None, "1.0.0", "1.5.0")
    assert (day["kind"], [run["kind"] for run in day["runs"]]) == (
        "gameday",
        ["chaos", "dr"],
    )
    assert [test["kind"] for test in budget["tests"]] == ["chaos", "performance"]
    every = (payday, slow, fallback, day, budget)
    assert all("answer" not in item["predict"] for item in every)
    # The forecast of each choice is no part of the question either.
    assert all("forecast" not in item for item in every)
    assert (tmp_path / "data" / "res").is_dir()


def test_the_targets_say_what_the_shop_the_pair_and_the_orders_app_do(client):
    targets = client.get("/api/targets").json()
    assert targets["healthy"] is True
    assert targets["shop"]["calls_orders"] is False
    assert targets["shop"]["calls_payment"] is False
    assert targets["payment"] == {"answers": True, "fault": None}
    assert targets["primary"]["takes_writes"] is True
    assert client.get("/api/status").json()["target"] == {"healthy": True}


def test_a_learner_runs_the_payday_failover_and_reads_what_it_cost(client, shop):
    started = client.post("/api/lessons/payday-failover/runs", json={"choice": 1})
    assert started.status_code == 202, started.json()
    assert started.json()["prediction"]["chosen"] == "A small part, well under 1 %"
    run = wait_for(client, started.json()["id"])
    assert run["status"] == "completed", run["explanation"]
    assert run["prediction"]["right"] is True
    assert run["slo"]["budget_words"].startswith("The outage cost 0.08 %")
    assert len(run["windows"]) == 30
    assert client.get("/api/lessons").json()["lessons"][0]["state"] == "done"
    assert shop.calls_orders is False


def test_a_lesson_or_a_choice_the_lab_does_not_have_is_refused(client):
    unknown = client.post("/api/lessons/gameday/runs", json={"choice": 1})
    assert (unknown.status_code, unknown.json()["detail"]) == (404, "Lesson not found.")
    wrong = client.post("/api/lessons/payday-failover/runs", json={"choice": 7})
    assert (wrong.status_code, wrong.json()["detail"]) == (
        400,
        "The question has no choice 7.",
    )
    missing = client.post("/api/lessons/payday-failover/runs", json={})
    assert missing.status_code == 422


def test_the_last_lesson_reads_in_kronika_and_starts_no_run(client):
    lessons = client.get("/api/lessons").json()["lessons"]
    read = next(item for item in lessons if item["id"] == "read-the-evidence")
    assert (read["kind"], read["locked"]) == (
        "read",
        'Finish the lesson "The GameDay" first.',
    )
    # With no Krönika in the settings the pages have no link, only a path.
    assert [(item["page"], item["url"]) for item in read["reading"]][0] == (
        "/dr?target=shop&environment=lab",
        None,
    )
    assert all(set(item) == {"id", "prompt", "choices"} for item in read["questions"])
    started = client.post("/api/lessons/read-the-evidence/runs", json={"choice": 0})
    assert started.status_code == 400
    assert "runs nothing" in started.json()["detail"]
    answered = client.post(
        "/api/lessons/read-the-evidence/answers", json={"answers": {"slo-cost": 0}}
    )
    assert (answered.status_code, answered.json()["detail"]) == (
        409,
        'Finish the lesson "The GameDay" first.',
    )


def test_a_second_run_while_one_runs_is_refused(client, fake_tumult):
    act(fake_tumult, "hang")
    first = client.post("/api/lessons/payday-failover/runs", json={"choice": 1})
    assert first.status_code == 202
    busy = client.post("/api/lessons/payday-failover/runs", json={"choice": 1})
    assert busy.status_code == 409
    assert busy.json()["detail"] == (
        "The resilience lab is running the lesson Payday failover. Wait until it "
        "ends, or stop it there."
    )
    stopped = client.post(f"/api/runs/{first.json()['id']}/stop", json={})
    assert stopped.json()["status"] == "stopped"


@pytest.mark.parametrize("estimate", [None, {"expected_outcome": "deviated"}])
def test_a_lesson_starts_only_at_its_own_route_with_a_prediction(client, estimate):
    body = {"scenario_id": "payday-failover", "armed": True, "estimate": estimate}
    refused = client.post("/api/runs", json=body)
    assert (refused.status_code, refused.json()["detail"]) == (
        404,
        "Start a lesson of this lab at /api/lessons/<lesson>/runs, with your "
        "prediction.",
    )
    assert client.get("/api/runs").json() == []


def test_a_lab_with_no_password_of_the_pair_says_how_to_get_it(
    client, monkeypatch, tmp_path
):
    monkeypatch.setenv("LAB_DR_PG_PASSWORD_FILE", str(tmp_path / "none"))
    refused = client.post("/api/lessons/payday-failover/runs", json={"choice": 1})
    assert refused.status_code == 409
    assert "Run make demo again" in refused.json()["detail"]


def test_a_tumult_that_is_not_ready_says_the_one_way_to_fix_it():
    # The same words in every lab and in docs/get-started/fix-a-lab.md.
    script = (WEB_DIR / "resilience.js").read_text()
    assert (
        "Tumult is not ready. Reload this page in a minute. "
        "If it stays, run make lab-reset LAB=resilience."
    ) in script

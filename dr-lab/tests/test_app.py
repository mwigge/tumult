"""The page and the API of the DR lab, as the labs shell serves it."""

import re
import time
from pathlib import Path

import pytest
from conftest import PASSWORD, TOKEN, act
from fastapi.testclient import TestClient

from drlab.app import WEB_DIR, create_app
from labkit.shell import WEB_DIR as KIT_WEB


def settings(monkeypatch, tmp_path, pair, orders_app, fake_tumult) -> None:
    """The settings the compose file gives the DR lab in the labs shell."""
    monkeypatch.setenv("LAB_CONTROL_TOKEN", TOKEN)
    monkeypatch.delenv("LAB_CONTROL_TOKEN_FILE", raising=False)
    monkeypatch.setenv("LAB_DR_ORDERS_URL", orders_app.url)
    monkeypatch.setenv("LAB_PG_PRIMARY_URL", pair.url("lab-pg-primary"))
    monkeypatch.setenv("LAB_PG_STANDBY_URL", pair.url("lab-pg-standby"))
    secret = tmp_path / "postgres-password"
    secret.write_text(PASSWORD + "\n")
    monkeypatch.setenv("LAB_DR_PG_PASSWORD_FILE", str(secret))
    monkeypatch.setenv("LAB_DR_DATA_DIR", str(tmp_path / "data" / "dr"))
    monkeypatch.setenv("TUMULT_BIN", str(fake_tumult))
    monkeypatch.delenv("LAB_DAEMON_URL", raising=False)


@pytest.fixture
def client(tmp_path, monkeypatch, pair, orders_app, fake_tumult, pg_tools):
    settings(monkeypatch, tmp_path, pair, orders_app, fake_tumult)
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
    assert client.get("/dr.js").status_code == 200
    assert client.get("/dr.css").status_code == 200
    assert client.get("/kit/shell.js").text == (KIT_WEB / "shell.js").read_text()


def test_the_lab_lists_its_lessons_with_the_first_one_open(client):
    lessons = client.get("/api/lessons").json()
    assert lessons["lab"] == "dr"
    assert [(item["id"], item["state"]) for item in lessons["lessons"]] == [
        ("backup-restore", "new"),
        ("rto-rpo", "locked"),
        ("missed-target", "locked"),
        ("switchover", "locked"),
        ("failover", "locked"),
        ("manual-drill", "locked"),
        ("auditor", "locked"),
    ]
    assert lessons["lessons"][2]["locked"] == (
        'Finish the lesson "RTO and RPO in depth" first.'
    )
    assert lessons["lessons"][4]["locked"] == (
        'Finish the lesson "A planned switchover" first.'
    )
    assert lessons["lessons"][5]["locked"] == (
        'Finish the lesson "A failover after a crash" first.'
    )
    assert lessons["lessons"][6]["locked"] == (
        'Finish the lesson "A drill by hand" first.'
    )


def test_a_learner_runs_the_three_lessons_in_order_and_reads_the_miss(client):
    refused = client.post("/api/lessons/missed-target/runs", json={"choice": 1})
    assert (refused.status_code, refused.json()["detail"]) == (
        409,
        'Finish the lesson "RTO and RPO in depth" first.',
    )
    for lesson_id in ("backup-restore", "rto-rpo", "missed-target"):
        started = client.post(f"/api/lessons/{lesson_id}/runs", json={"choice": 1})
        assert started.status_code == 202, started.json()
        run = wait_for(client, started.json()["id"])
        assert run["status"] == "completed", run["explanation"]
    assert run["native_status"] == "deviated"
    assert run["misses"] == [
        "RPO: the run lost 17.0 s of orders, and the target is 10 s."
    ]
    assert run["auditor"].startswith("An auditor reads")
    assert [row.get("read") for row in run["timeline"] if "read" in row] == [
        "down",
        "up",
    ]
    states = [item["state"] for item in client.get("/api/lessons").json()["lessons"]]
    # The switchover opens next.
    assert states == ["done", "done", "done", "new", "locked", "locked", "locked"]


def test_a_learner_switches_over_then_fails_over_and_the_pair_is_reset_each_time(
    client, pair
):
    for lesson_id in ("backup-restore", "rto-rpo", "missed-target"):
        started = client.post(f"/api/lessons/{lesson_id}/runs", json={"choice": 1})
        assert wait_for(client, started.json()["id"])["status"] == "completed"
    runs = {}
    for lesson_id, choice in (("switchover", 0), ("failover", 2)):
        started = client.post(f"/api/lessons/{lesson_id}/runs", json={"choice": choice})
        assert started.status_code == 202, started.json()
        runs[lesson_id] = wait_for(client, started.json()["id"])
        assert runs[lesson_id]["status"] == "completed", runs[lesson_id]["explanation"]
        assert runs[lesson_id]["prediction"]["right"] is True
    # The checks name the server that takes the orders after the switch.
    for run in runs.values():
        [server] = [
            check
            for check in run["checks"]
            if check["fact"] == "step.orders-app-writes-to-the-standby.body.server"
        ]
        assert (server["seen"], server["passed"]) == ("lab-pg-standby:5432", True)
    assert runs["switchover"]["recovery"]["rpo_measured_s"] == 0
    assert runs["failover"]["recovery"]["rpo_measured_s"] == 4.401603
    # Each switch lesson resets the pair before its run and after it.
    resets = [
        call for call in pair.servers["lab-pg-standby"].seen if call[1] == "/reset"
    ]
    assert resets == [("POST", "/reset", f"Bearer {TOKEN}")] * 4
    states = [item["state"] for item in client.get("/api/lessons").json()["lessons"]]
    # The drill by hand opens next, and lesson 7 waits for it.
    assert states == ["done"] * 5 + ["new", "locked"]


def test_the_status_reads_tumult_and_the_pair(client, pair):
    status = client.get("/api/status").json()
    assert status["engine"] == {"available": True, "version": "tumult 3.1.1"}
    assert status["target"] == {"healthy": True}
    state = client.get("/api/pair").json()
    assert state["healthy"] is True
    assert state["primary"]["takes_writes"] is True
    pair.status["lab-pg-standby"]["replication"] = "paused"
    assert client.get("/api/pair").json()["standby"]["replication"] == "paused"


def test_each_lesson_shows_its_targets_steps_and_question_never_its_answer(client):
    scenarios = client.get("/api/scenarios").json()
    assert [
        (item["id"], item["rto_target_s"], item["rpo_target_s"]) for item in scenarios
    ] == [
        ("backup-restore", 30, 10),
        ("rto-rpo", 20, 10),
        ("missed-target", 20, 10),
        ("switchover", 30, 10),
        ("failover", 30, 10),
    ]
    scenario = scenarios[0]
    assert scenario["steps"][1] == "back-up-the-database"
    assert "notice-the-loss" in scenarios[1]["steps"]
    assert "stop-the-primary" in scenarios[3]["steps"]
    assert "crash-the-primary" in scenarios[4]["steps"]
    for item in scenarios:
        assert len(item["predict"]["choices"]) == 3
        assert "answer" not in item["predict"]
        assert "explain" not in item["predict"]
        assert "auditor" not in item
    # Alone, the lab has no Krönika to link to.
    assert scenario["dr_url"] is None


def test_a_learner_runs_the_lesson_with_a_prediction_and_finishes_it(client):
    started = client.post("/api/lessons/backup-restore/runs", json={"choice": 1})
    assert started.status_code == 202
    assert started.json()["prediction"] == {
        "choice": 1,
        "chosen": "The orders written after the backup",
    }
    run = wait_for(client, started.json()["id"])
    assert run["status"] == "completed", run["explanation"]
    assert run["prediction"]["right"] is True
    assert run["recovery"]["rto_measured_s"] == 3.758477512
    lessons = client.get("/api/lessons").json()["lessons"]
    assert lessons[0]["state"] == "done"
    assert client.get(f"/api/runs/{run['id']}/journal").status_code == 200
    export = client.get(f"/api/runs/{run['id']}/export").json()
    assert export["format"] == "tumult-dr-lab/v1"


def test_a_start_the_lab_does_not_take_says_why(client, fake_tumult):
    assert (
        client.post("/api/lessons/nothing/runs", json={"choice": 0}).status_code == 404
    )
    bad = client.post("/api/lessons/backup-restore/runs", json={"choice": 7})
    assert (bad.status_code, bad.json()["detail"]) == (
        400,
        "The question has no choice 7.",
    )
    for body in ({"choice": "1"}, {}, {"choice": 1, "armed": True}):
        answer = client.post("/api/lessons/backup-restore/runs", json=body)
        assert answer.status_code == 422
    act(fake_tumult, "hang")
    run_id = client.post("/api/lessons/backup-restore/runs", json={"choice": 0}).json()[
        "id"
    ]
    again = client.post("/api/lessons/backup-restore/runs", json={"choice": 0})
    assert (again.status_code, again.json()["detail"]) == (
        409,
        "The DR lab is running the lesson Back up and restore. "
        "Wait until it ends, or stop it there.",
    )
    client.post(f"/api/runs/{run_id}/stop", json={})


def test_a_lab_with_no_password_of_the_pair_says_how_to_get_it(
    client, monkeypatch, tmp_path
):
    monkeypatch.setenv("LAB_DR_PG_PASSWORD_FILE", str(tmp_path / "missing"))
    answer = client.post("/api/lessons/backup-restore/runs", json={"choice": 1})
    assert answer.status_code == 409
    assert answer.json()["detail"] == (
        f"The DR lab has no password of the pair at {tmp_path / 'missing'}. "
        "Run make demo again: dr-setup writes it."
    )


@pytest.mark.parametrize("estimate", [None, {"expected_outcome": "deviated"}])
def test_a_lesson_starts_only_at_its_own_route_with_a_prediction(client, estimate):
    body = {"scenario_id": "backup-restore", "armed": True, "estimate": estimate}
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
    monkeypatch.setenv("LAB_DR_DATA_DIR", str(tmp_path / "dr"))
    with pytest.raises(RuntimeError, match="control credential"):
        with TestClient(create_app(), base_url="http://localhost:8088"):
            pass


def test_the_page_names_its_assets_relative_to_itself():
    page = (WEB_DIR / "index.html").read_text()
    assert 'href="kit/shell.css"' in page
    assert 'href="dr.css"' in page
    assert 'src="dr.js"' in page
    script = (WEB_DIR / "dr.js").read_text()
    assert 'from "./kit/shell.js"' in script
    assert 'from "./kit/reset.js"' in script
    for absolute in ('"/api', "'/api", '"/kit', "`/api"):
        assert absolute not in page + script


def test_the_page_has_the_parts_that_explain_a_run():
    page = (WEB_DIR / "index.html").read_text()
    script = (WEB_DIR / "dr.js").read_text()
    for part in (
        "timeline-panel",
        "run-timeline",
        "misses-panel",
        "run-misses",
        "auditor-panel",
        "auditor-reading",
    ):
        assert f'id="{part}"' in page
        assert f'"{part}"' in script


def test_the_page_has_the_reset_part_of_the_kit():
    page = (WEB_DIR / "index.html").read_text()
    for part in (
        'id="reset-panel"',
        'id="reset-help"',
        'id="lab-reset"',
        'id="reset-status"',
    ):
        assert part in page


def test_in_the_stack_the_lesson_links_to_the_dr_page_of_krönika(
    tmp_path, monkeypatch, pair, orders_app, fake_tumult
):
    settings(monkeypatch, tmp_path, pair, orders_app, fake_tumult)
    token = tmp_path / "lab-runner.token"
    token.write_text("kro_lab_runner_token_of_the_dr_test\n")
    monkeypatch.setenv("LAB_DAEMON_URL", "http://127.0.0.1:1")
    monkeypatch.setenv("LAB_DAEMON_TOKEN_FILE", str(token))
    monkeypatch.setenv("LAB_KRONIKA_URL", "http://localhost:14318/")
    with TestClient(create_app(), base_url="http://localhost:8088") as stack:
        scenarios = stack.get("/api/scenarios").json()
    assert {scenario["dr_url"] for scenario in scenarios} == {
        "http://localhost:14318/dr?target=dr-orders&environment=lab"
    }


def test_the_lab_page_is_where_the_shell_serves_it():
    assert WEB_DIR == Path(__file__).resolve().parents[1] / "drlab" / "web"


def test_each_part_the_script_of_the_page_names_is_in_the_page():
    script = (WEB_DIR / "dr.js").read_text()
    page = (WEB_DIR / "index.html").read_text()
    named = set(re.findall(r'(?:\$|showLink)\(\s*"([a-z0-9-]+)"', script))
    assert {"drill-restore", "drill-form", "drill-review-link"} <= named
    assert {"plan-form", "plan-make", "plan-link", "plan-run-link"} <= named
    assert [name for name in sorted(named) if f'id="{name}"' not in page] == []


def test_the_plan_panel_says_how_the_learner_signs_in_to_read_krönika():
    page = (WEB_DIR / "index.html").read_text()
    panel = page[page.index('id="plan-panel"') : page.index('id="run-panel"')]
    # The learner reads Krönika as learner, with the password of .env: the
    # page says where it is, and holds no password itself.
    assert "Sign in as <code>learner</code>" in panel
    assert "<code>LAB_LEARNER_PASSWORD</code>" in panel
    assert "<strong>Log out</strong>" in panel
    for step in ("plan-step-plan", "plan-step-answer"):
        assert f'id="{step}"' in panel
    script = (WEB_DIR / "dr.js").read_text()
    assert '"Read in Krönika and plan a fix. Nothing runs."' in script


def test_the_drill_panel_says_how_the_reviewer_verifies_in_krönika():
    page = (WEB_DIR / "index.html").read_text()
    panel = page[page.index('id="drill-panel"') : page.index('id="run-panel"')]
    # The reviewer signs in to Krönika with a password of its own: the page
    # says where it is, and holds no password itself.
    assert "Sign in as <code>reviewer</code>" in panel
    assert "<code>LAB_REVIEWER_PASSWORD</code>" in panel
    assert "select Approve" in panel
    assert "Krönika refuses a sign-off by the user who entered the" in panel


def test_a_tumult_that_is_not_ready_says_the_one_way_to_fix_it():
    # The same words in every lab and in docs/get-started/fix-a-lab.md.
    script = (WEB_DIR / "dr.js").read_text()
    assert (
        "Tumult is not ready. Reload this page in a minute. "
        "If it stays, run make lab-reset LAB=dr."
    ) in script

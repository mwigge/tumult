"""Lesson 7 of the DR lab, Read it like an auditor: the learner reads the
evidence of the lessons before in Krönika, plans the fix of the target
that A missed target missed, and answers.

The tests drive the real app of the lab and a Krönika that keeps manual
plans as tumultd does (stub_kronika). The plan goes to Krönika as the user
learner, with the token of learner.
"""

import json
import shutil
import time
import uuid
from pathlib import Path

import pytest
from conftest import TOKEN
from fastapi.testclient import TestClient
from stub_kronika import StubKronika
from test_drill import PUBLIC, lab_settings, struct_fields

from drlab import engine
from drlab.app import create_app
from drlab.drill import DrillError
from drlab.engine import load_lessons
from drlab.plan import PlanForm

REPO = Path(__file__).resolve().parents[2]
AUDITOR = "auditor"
DAY_NS = 86_400 * 1_000_000_000
BEFORE = ("backup-restore", "rto-rpo", "missed-target", "switchover", "failover")
MISS = "RPO: the run lost 17.0 s of orders, and the target is 10 s."
RUN_URL = f"{PUBLIC}/experiments/run-of-the-missed-target"
PLAN_FIRST = "Plan the fix of the missed target first, then answer."


def right_answers() -> dict[str, int]:
    lesson = load_lessons().lesson(AUDITOR)
    return {
        question.id: question.choices.index(question.answer)
        for question in lesson.questions
    }


def done_before(data_dir: Path, *, drill_done: bool = True, misses=(MISS,)) -> None:
    """Run records of lessons 1 to 5, each completed, as the lab keeps them,
    and the drill by hand answered. The run of A missed target missed its
    RPO and is saved in Krönika."""
    for place, lesson_id in enumerate(BEFORE):
        run_id = uuid.uuid4().hex
        folder = data_dir / run_id
        folder.mkdir(parents=True)
        record = {
            "id": run_id,
            "scenario_id": lesson_id,
            "title": lesson_id,
            "status": "completed",
            "started_at": f"2026-12-14T09:0{place}:00Z",
            "finished_at": f"2026-12-14T09:0{place}:40Z",
            "events": [],
        }
        if lesson_id == "missed-target":
            record["misses"] = list(misses)
            record["kronika"] = {"saved": True, "url": RUN_URL}
        (folder / "run.json").write_text(json.dumps(record))
    if drill_done:
        answers = {"manual-drill": "2026-12-14T09:30:00Z"}
        (data_dir / "answers.json").write_text(json.dumps(answers))


@pytest.fixture
def kronika():
    stub = StubKronika()
    yield stub
    stub.close()


@pytest.fixture
def lab(tmp_path, monkeypatch, pair, orders_app, fake_tumult, kronika):
    """The lab in the stack, with lessons 1 to 6 done."""
    data = lab_settings(monkeypatch, tmp_path, pair, orders_app, fake_tumult, kronika)
    done_before(data)
    with TestClient(create_app(), base_url="http://localhost:8088") as client:
        client.get("/api/status")
        yield client


def lesson_state(client: TestClient) -> str:
    lessons = client.get("/api/lessons").json()["lessons"]
    return next(item["state"] for item in lessons if item["id"] == AUDITOR)


def planned(client: TestClient, days: int = 30) -> dict:
    answer = client.post("/api/plan", json={"due_in_days": days})
    assert answer.status_code == 200, answer.json()
    return answer.json()


def test_the_page_tells_the_drill_from_the_plan(lab):
    assert lab.get("/api/read-lessons").json() == {
        "manual-drill": "drill",
        AUDITOR: "plan",
    }


def test_lesson_7_opens_once_the_drill_by_hand_is_done(
    tmp_path, monkeypatch, pair, orders_app, fake_tumult, kronika
):
    data = lab_settings(monkeypatch, tmp_path, pair, orders_app, fake_tumult, kronika)
    done_before(data, drill_done=False)
    with TestClient(create_app(), base_url="http://localhost:8088") as client:
        client.get("/api/status")
        assert lesson_state(client) == "locked"
        refused = client.post("/api/plan", json={"due_in_days": 30})
        assert (refused.status_code, refused.json()["detail"]) == (
            409,
            'Finish the lesson "A drill by hand" first.',
        )
    assert kronika.plans == {}


def test_the_lesson_names_the_run_that_missed_and_links_to_it_in_krönika(lab):
    view = lab.get("/api/plan").json()
    assert view["lesson"] == AUDITOR
    assert view["kronika"] is True
    assert view["missed"] == {
        "lesson": "missed-target",
        "title": "A missed target",
        "finished_at": "2026-12-14T09:02:40Z",
        "misses": [MISS],
        "url": RUN_URL,
    }
    assert (view["plan"], view["step"], view["auditor"]) == (None, "plan", None)
    assert view["due_in_days"] == {"min": 1, "max": 90, "default": 30}
    assert view["plans_url"] == (
        f"{PUBLIC}/manual?tab=plans&target=dr-orders&environment=lab"
    )


def test_the_lab_plans_the_fix_in_krönika_as_learner_by_the_day_the_learner_picked(
    lab, kronika
):
    before = time.time_ns()
    view = planned(lab, days=14)
    after = time.time_ns()
    assert kronika.posts() == [("/api/manual/plans", "learner")]
    [sent] = kronika.plans.values()
    assert sent["created_by"] == "learner"
    assert before + 14 * DAY_NS <= sent["due_at_ns"] <= after + 14 * DAY_NS
    assert {key: sent[key] for key in sent if key not in ("due_at_ns", "scope")} == {
        "id": "plan-0001",
        "status": "planned",
        "created_by": "learner",
        "name": "lab dr fix: restore the orders database within its RPO",
        "exercise_type": "restore",
        "target_system": "dr-orders",
        "target_environment": "lab",
        "function_id": "lab-0002",
        "owner": "learner",
        "rto_target_s": 20,
        "rpo_target_s": 10,
    }
    assert sent["scope"] == (
        "Back up the orders database more often, then restore it again and "
        "check that the restore loses no more than 10 s of orders. The run of "
        f"A missed target on 2026-12-14 missed its target. {MISS}"
    )
    plan = view["plan"]
    assert plan == {
        "id": "plan-0001",
        "name": "lab dr fix: restore the orders database within its RPO",
        "owner": "learner",
        "due_at_ns": sent["due_at_ns"],
        "status": "planned",
        "overdue": False,
        "listed": True,
    }
    assert view["step"] == "answer"
    assert "Art. 24(5)" in view["auditor"]
    assert lesson_state(lab) == "tried"


def test_the_plan_names_only_fields_the_plan_api_of_krönika_takes(lab, kronika):
    # Krönika refuses a field it does not know (deny_unknown_fields).
    source = (REPO / "tumult-api/src/manual_plans.rs").read_text()
    planned(lab)
    [sent] = kronika.plans.values()
    made_by_krönika = {"id", "status", "created_by"}
    assert set(sent) - made_by_krönika <= struct_fields(source, "PlanRequest")


@pytest.mark.parametrize("days", [0, 91, -3])
def test_a_due_date_outside_the_days_the_lesson_allows_is_refused(lab, kronika, days):
    refused = lab.post("/api/plan", json={"due_in_days": days})
    assert (refused.status_code, refused.json()["detail"]) == (
        400,
        f"due_in_days must be between 1 and 90, not {days}",
    )
    assert kronika.plans == {}


@pytest.mark.parametrize("days", [1.5, "30", True, None])
def test_a_due_date_that_is_no_whole_number_of_days_is_refused(lab, kronika, days):
    assert lab.post("/api/plan", json={"due_in_days": days}).status_code == 422
    assert kronika.plans == {}


def test_the_questions_wait_for_the_plan_and_the_right_answers_finish_the_lesson(
    lab,
):
    answers = right_answers()
    refused = lab.post(f"/api/lessons/{AUDITOR}/answers", json={"answers": answers})
    assert refused.status_code == 409, refused.json()
    assert refused.json()["detail"] == PLAN_FIRST
    assert lesson_state(lab) == "new"
    planned(lab)
    answered = lab.post(f"/api/lessons/{AUDITOR}/answers", json={"answers": answers})
    assert answered.status_code == 200, answered.json()
    assert answered.json()["done"] is True
    assert lesson_state(lab) == "done"


def test_a_second_plan_waits_while_the_first_is_planned(lab, kronika):
    planned(lab)
    refused = lab.post("/api/plan", json={"due_in_days": 30})
    assert (refused.status_code, refused.json()["detail"]) == (
        409,
        "Krönika has your plan of the fix already: plan-0001. Open it in "
        "Krönika to read or change it.",
    )
    assert list(kronika.plans) == ["plan-0001"]


def test_a_plan_past_its_due_date_shows_overdue_as_krönika_marks_it(lab, kronika):
    planned(lab)
    # Someone moved the due date in Krönika, and it passed.
    kronika.plans["plan-0001"]["due_at_ns"] = time.time_ns() - DAY_NS
    plan = lab.get("/api/plan").json()["plan"]
    assert (plan["status"], plan["overdue"]) == ("planned", True)
    assert plan["due_at_ns"] == kronika.plans["plan-0001"]["due_at_ns"]


def test_a_plan_that_is_done_or_cancelled_is_overdue_no_more(lab, kronika):
    planned(lab)
    kronika.plans["plan-0001"]["due_at_ns"] = time.time_ns() - DAY_NS
    kronika.plans["plan-0001"]["status"] = "fulfilled"
    plan = lab.get("/api/plan").json()["plan"]
    assert (plan["status"], plan["overdue"], plan["listed"]) == (
        "fulfilled",
        False,
        False,
    )


def test_a_cancelled_plan_asks_for_a_new_plan(lab, kronika):
    planned(lab)
    kronika.plans["plan-0001"]["status"] = "cancelled"
    view = lab.get("/api/plan").json()
    assert (view["step"], view["plan"]["status"]) == ("plan", "cancelled")
    view = planned(lab)
    assert view["plan"]["id"] == "plan-0002"


def test_a_plan_krönika_no_longer_has_asks_for_a_new_plan(lab, kronika):
    planned(lab)
    del kronika.plans["plan-0001"]
    view = lab.get("/api/plan").json()
    assert (view["step"], view["plan"]["status"]) == ("plan", "lost")
    refused = lab.post(
        f"/api/lessons/{AUDITOR}/answers", json={"answers": right_answers()}
    )
    assert (refused.status_code, refused.json()["detail"]) == (409, PLAN_FIRST)
    assert planned(lab)["plan"]["status"] == "planned"


def test_a_plan_krönika_refuses_says_why_and_keeps_nothing(lab, kronika):
    kronika.refuse[("POST", "/api/manual/plans")] = (403, "forbidden")
    refused = lab.post("/api/plan", json={"due_in_days": 30})
    assert (refused.status_code, refused.json()["detail"]) == (
        502,
        "Krönika refused to enter the plan: HTTP 403: forbidden",
    )
    assert lab.get("/api/plan").json()["step"] == "plan"


def test_a_krönika_that_does_not_answer_keeps_the_plan_as_it_was(lab, kronika):
    planned(lab)
    kronika.close()
    view = lab.get("/api/plan").json()
    assert (view["step"], view["plan"]["status"]) == ("answer", "planned")
    assert view["problem"].startswith(f"Krönika did not answer at {kronika.url}")


def test_with_no_run_that_missed_a_target_the_lesson_says_to_run_lesson_3_again(
    tmp_path, monkeypatch, pair, orders_app, fake_tumult, kronika
):
    data = lab_settings(monkeypatch, tmp_path, pair, orders_app, fake_tumult, kronika)
    done_before(data, misses=())
    with TestClient(create_app(), base_url="http://localhost:8088") as client:
        client.get("/api/status")
        assert client.get("/api/plan").json()["missed"] is None
        refused = client.post("/api/plan", json={"due_in_days": 30})
        assert (refused.status_code, refused.json()["detail"]) == (
            409,
            'Run the lesson "A missed target" again: the plan fixes the target '
            "its run missed.",
        )
    assert kronika.plans == {}


def test_a_lab_alone_has_no_krönika_to_plan_in(
    tmp_path, monkeypatch, pair, orders_app, fake_tumult
):
    data = lab_settings(monkeypatch, tmp_path, pair, orders_app, fake_tumult)
    done_before(data)
    with TestClient(create_app(), base_url="http://localhost:8088") as client:
        client.get("/api/status")
        view = client.get("/api/plan").json()
        assert (view["kronika"], view["plans_url"]) == (False, None)
        assert view["missed"]["url"] == RUN_URL
        refused = client.post("/api/plan", json={"due_in_days": 30})
        assert (refused.status_code, refused.json()["detail"]) == (
            409,
            "The plan goes to Krönika. Start the demo stack with make demo, "
            "then plan the fix.",
        )


def test_a_plan_state_the_lab_cannot_read_starts_with_no_plan(
    tmp_path, monkeypatch, pair, orders_app, fake_tumult, kronika
):
    data = lab_settings(monkeypatch, tmp_path, pair, orders_app, fake_tumult, kronika)
    done_before(data)
    (data / "plan.json").write_text("{not json")
    with TestClient(create_app(), base_url="http://localhost:8088") as client:
        client.get("/api/status")
        assert client.get("/api/plan").json()["plan"] is None
    (data / "plan.json").write_text(json.dumps({"other": 1}))
    with TestClient(create_app(), base_url="http://localhost:8088") as client:
        client.get("/api/status")
        assert client.get("/api/plan").json()["plan"] is None


def test_the_plan_is_kept_when_the_lab_starts_again(
    tmp_path, monkeypatch, pair, orders_app, fake_tumult, kronika
):
    data = lab_settings(monkeypatch, tmp_path, pair, orders_app, fake_tumult, kronika)
    done_before(data)
    with TestClient(create_app(), base_url="http://localhost:8088") as client:
        client.get("/api/status")
        planned(client)
    with TestClient(create_app(), base_url="http://localhost:8088") as client:
        client.get("/api/status")
        assert client.get("/api/plan").json()["plan"]["id"] == "plan-0001"
        assert lesson_state(client) == "tried"


def test_the_plan_is_no_run_of_the_lab(lab):
    assert lab.post(f"/api/lessons/{AUDITOR}/runs", json={"choice": 0}).status_code == (
        404
    )
    assert AUDITOR not in [item["id"] for item in lab.get("/api/scenarios").json()]


def test_a_plan_krönika_will_not_show_says_why(lab, kronika):
    planned(lab)
    kronika.refuse[("GET", "/api/manual/plans/plan-0001")] = (500, "boom")
    view = lab.get("/api/plan").json()
    assert view["problem"] == "Krönika refused to read the plan: HTTP 500: boom"
    assert (view["step"], view["plan"]["status"]) == ("answer", "planned")


def test_a_lab_with_no_plan_answers_that_it_has_none(lab):
    lab.app.state.engine.fix = None
    refused = lab.get("/api/plan")
    assert (refused.status_code, refused.json()["detail"]) == (
        404,
        "This lab has no plan of a fix.",
    )
    refused = lab.post("/api/plan", json={"due_in_days": 30})
    assert (refused.status_code, refused.json()["detail"]) == (
        409,
        "This lab has no plan of a fix.",
    )


async def test_a_lab_with_no_lesson_with_a_plan_has_no_plan(
    tmp_path, pair, orders_app, fake_tumult
):
    folder = tmp_path / "lessons"
    shutil.copytree(engine.LESSONS.parent / "experiments", folder / "experiments")
    lessons = json.loads(engine.LESSONS.read_text())
    lessons["lessons"] = lessons["lessons"][:6]
    (folder / "lessons.json").write_text(json.dumps(lessons))
    lab = engine.DrLab(
        tmp_path / "data",
        orders_app.url,
        pair.url("lab-pg-primary"),
        pair.url("lab-pg-standby"),
        TOKEN,
        str(fake_tumult),
        password=lambda: "unused",
        lessons=folder / "lessons.json",
    )
    assert lab.fix is None
    assert lab.read_lessons() == {"manual-drill": "drill"}
    with pytest.raises(ValueError, match="no plan of a fix"):
        await lab.plan_view()
    with pytest.raises(DrillError, match="no plan of a fix"):
        await lab.plan_make(PlanForm(due_in_days=30))

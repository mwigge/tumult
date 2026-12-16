"""Lesson 6 of the DR lab, a drill by hand: the learner restores the last
backup into a check database with one button, records the drill in
Krönika as learner, and the reviewer verifies the record in Krönika.

The tests drive the real app of the lab, the real step program with a
stand-in psql and restore (conftest), and a Krönika that keeps manual
records as tumultd does (stub_kronika). The reviewer signs off in that
Krönika, as in its page: the lab has no part in it.
"""

import json
import re
import shutil
import uuid
from pathlib import Path

import pytest
from conftest import TOKEN
from fastapi.testclient import TestClient
from stub_kronika import LEARNER_TOKEN, RUNNER_TOKEN, StubKronika

from drlab import drill as drill_module
from drlab import engine
from drlab.app import create_app
from labkit.kronika import Kronika
from labkit.runs import RunSlot

REPO = Path(__file__).resolve().parents[2]
DRILL = "manual-drill"
BEFORE = ("backup-restore", "rto-rpo", "missed-target", "switchover", "failover")
COUNTED = "1234|2026-12-14T10:12:31Z"
PUBLIC = "http://localhost:14318"
FORM = {"rto_target_s": 30, "data_verified": True, "findings": "", "action": ""}
WAITS = (
    "Your record of the drill is not verified yet. Ask the reviewer to verify "
    "it in Krönika, then answer."
)


@pytest.fixture
def kronika():
    stub = StubKronika()
    yield stub
    stub.close()


def done_before(data_dir: Path, lessons=BEFORE) -> None:
    """Run records of the lessons before the drill, each completed, as the
    lab keeps them."""
    for place, lesson_id in enumerate(lessons):
        run_id = uuid.uuid4().hex
        folder = data_dir / run_id
        folder.mkdir(parents=True)
        (folder / "run.json").write_text(
            json.dumps(
                {
                    "id": run_id,
                    "scenario_id": lesson_id,
                    "status": "completed",
                    "started_at": f"2026-12-14T09:0{place}:00Z",
                    "events": [],
                }
            )
        )


def lab_settings(monkeypatch, tmp_path, pair, orders_app, fake_tumult, kronika=None):
    """The settings of the DR lab in the labs shell, with Krönika when given."""
    monkeypatch.setenv("LAB_CONTROL_TOKEN", TOKEN)
    monkeypatch.delenv("LAB_CONTROL_TOKEN_FILE", raising=False)
    monkeypatch.setenv("LAB_DR_ORDERS_URL", orders_app.url)
    monkeypatch.setenv("LAB_PG_PRIMARY_URL", pair.url("lab-pg-primary"))
    monkeypatch.setenv("LAB_PG_STANDBY_URL", pair.url("lab-pg-standby"))
    secret = tmp_path / "postgres-password"
    secret.write_text("superuser-password-of-the-dr-tests\n")
    monkeypatch.setenv("LAB_DR_PG_PASSWORD_FILE", str(secret))
    data = tmp_path / "data" / "dr"
    monkeypatch.setenv("LAB_DR_DATA_DIR", str(data))
    monkeypatch.setenv("TUMULT_BIN", str(fake_tumult))
    monkeypatch.delenv("LAB_DAEMON_URL", raising=False)
    monkeypatch.delenv("LAB_LEARNER_TOKEN_FILE", raising=False)
    if kronika is not None:
        tokens = tmp_path / "lab-daemon"
        tokens.mkdir()
        (tokens / "lab-runner.token").write_text(RUNNER_TOKEN + "\n")
        (tokens / "learner.token").write_text(LEARNER_TOKEN + "\n")
        monkeypatch.setenv("LAB_DAEMON_URL", kronika.url)
        monkeypatch.setenv("LAB_DAEMON_TOKEN_FILE", str(tokens / "lab-runner.token"))
        monkeypatch.setenv("LAB_LEARNER_TOKEN_FILE", str(tokens / "learner.token"))
        monkeypatch.setenv("LAB_KRONIKA_URL", PUBLIC)
    return data


def backup_there(data: Path) -> Path:
    backup = data / "backups" / "orders.dump"
    backup.parent.mkdir(parents=True, exist_ok=True)
    backup.write_text("PGDMP")
    return backup


@pytest.fixture
def lab(tmp_path, monkeypatch, pair, orders_app, fake_tumult, pg_tools, kronika):
    """The lab in the stack, the lessons before the drill done, the backup
    of lesson 1 there, and psql counting 1234 orders in the check database."""
    data = lab_settings(monkeypatch, tmp_path, pair, orders_app, fake_tumult, kronika)
    done_before(data)
    backup_there(data)
    (pg_tools / "psql-answer").write_text(COUNTED)
    with TestClient(create_app(), base_url="http://localhost:8088") as client:
        client.get("/api/status")
        yield client


def lesson_state(client: TestClient) -> str:
    lessons = client.get("/api/lessons").json()["lessons"]
    return next(item["state"] for item in lessons if item["id"] == DRILL)


def restored(client: TestClient) -> dict:
    answer = client.post("/api/drill/restore", json={})
    assert answer.status_code == 200, answer.json()
    return answer.json()


def recorded(client: TestClient, **form) -> dict:
    answer = client.post("/api/drill/record", json=FORM | form)
    assert answer.status_code == 200, answer.json()
    return answer.json()


def test_the_drill_opens_once_the_failover_is_done(
    tmp_path, monkeypatch, pair, orders_app, fake_tumult, pg_tools
):
    data = lab_settings(monkeypatch, tmp_path, pair, orders_app, fake_tumult)
    done_before(data, BEFORE[:4])
    backup_there(data)
    with TestClient(create_app(), base_url="http://localhost:8088") as client:
        client.get("/api/status")
        assert lesson_state(client) == "locked"
        refused = client.post("/api/drill/restore", json={})
        assert (refused.status_code, refused.json()["detail"]) == (
            409,
            'Finish the lesson "A failover after a crash" first.',
        )
    assert (pg_tools / "tools.log").read_text() == ""


def test_a_learner_restores_the_last_backup_by_hand_into_the_check_database(
    lab, pg_tools, tmp_path
):
    view = lab.get("/api/drill").json()
    assert (view["step"], view["database"], view["rto_target_s"]) == (
        "restore",
        "orders_check",
        30,
    )
    assert view["restore"] is None and view["record"] is None
    assert lesson_state(lab) == "new"
    view = restored(lab)
    backup = tmp_path / "data" / "dr" / "backups" / "orders.dump"
    restore = view["restore"]
    assert (restore["orders"], restore["newest_order_at"]) == (
        1234,
        "2026-12-14T10:12:31Z",
    )
    assert restore["backup"] == str(backup.resolve())
    # The lab clock: the restore, then the count, both inside the RTO.
    assert 0 < restore["restore_s"] <= restore["rto_s"]
    assert 0 <= restore["check_s"] <= restore["rto_s"]
    assert restore["met"] is True
    assert view["step"] == "record"
    assert lesson_state(lab) == "tried"
    # The one bounded step: the restore into orders_check, then the count.
    log = (pg_tools / "tools.log").read_text().splitlines()
    assert log[0] == f"restore lab-pg-primary orders_check {backup.resolve()}"
    assert log[1].startswith("psql -h lab-pg-primary -U postgres -w -d orders_check")
    assert len(log) == 2


def test_the_restore_of_the_drill_waits_for_the_one_run_of_the_shell(
    tmp_path, monkeypatch, pair, orders_app, fake_tumult, pg_tools
):
    data = lab_settings(monkeypatch, tmp_path, pair, orders_app, fake_tumult)
    done_before(data)
    backup_there(data)
    (pg_tools / "psql-answer").write_text(COUNTED)
    slot = RunSlot()
    with TestClient(create_app(slot=slot), base_url="http://localhost:8088") as client:
        client.get("/api/status")
        slot.take("chaos lab", "Slow responses")
        refused = client.post("/api/drill/restore", json={})
        assert (refused.status_code, refused.json()["detail"]) == (
            409,
            "The chaos lab is running the lesson Slow responses. Wait until it "
            "ends, or stop it there.",
        )
        slot.release()
        assert restored(client)["step"] == "record"
        # The restore let go of the slot once it ended.
        assert slot.holder is None


def test_with_no_backup_the_drill_says_which_lesson_makes_it(lab, tmp_path, pg_tools):
    backup = tmp_path / "data" / "dr" / "backups" / "orders.dump"
    backup.unlink()
    refused = lab.post("/api/drill/restore", json={})
    assert refused.status_code == 409
    assert refused.json()["detail"] == (
        f"There is no backup at {backup.resolve()}. The lesson Back up and "
        "restore makes it: run that lesson, then do the drill."
    )
    assert lab.get("/api/drill").json()["step"] == "restore"


def test_a_restore_that_fails_says_why_and_how_to_go_on(lab, pg_tools):
    (pg_tools / "psql-answer").write_text("down")
    refused = lab.post("/api/drill/restore", json={})
    assert refused.status_code == 409
    detail = refused.json()["detail"]
    assert detail.startswith(
        "The backup is restored into orders_check, but the lab cannot count its "
        "orders: psql: error: connection to server failed"
    )
    assert detail.endswith(
        "Press Reset the lab, or run make lab-reset LAB=dr, then restore again."
    )


def test_the_learner_records_the_drill_as_learner_and_submits_it(lab, kronika):
    restore = restored(lab)["restore"]
    view = recorded(lab, action="Back up the orders database every hour")
    [record] = kronika.records.values()
    # The lab entered the record and submitted it with the token of learner,
    # and signed nothing off.
    assert kronika.posts() == [
        ("/api/manual/experiments", "learner"),
        (f"/api/manual/experiments/{record['id']}/submit", "learner"),
    ]
    assert (record["status"], record["entered_by"]) == ("submitted", "learner")
    assert (record["exercise_type"], record["target_system"]) == (
        "restore",
        "dr-orders",
    )
    assert record["target_environment"] == "lab"
    assert record["experiment_name"].startswith("lab ")
    assert record["framework_refs"] == ["dora.art12.2"]
    assert record["scenarios"] == ["backup_restore"]
    assert (record["rto_target_s"], record["recovery_time_s"]) == (
        30,
        restore["rto_s"],
    )
    assert (record["outcome_status"], record["data_verified"]) == ("passed", True)
    assert [step["started_at_ns"] for step in record["steps"]] == [
        restore["restore_started_at_ns"],
        restore["check_started_at_ns"],
    ]
    assert record["steps"][1]["note"] == (
        "1234 orders. The newest was written at 2026-12-14T10:12:31Z."
    )
    assert [(person["name"]) for person in record["participants"]] == [
        "learner",
        "reviewer",
    ]
    assert record["actions"] == [
        {"title": "Back up the orders database every hour", "owner": "learner"}
    ]
    assert "rpo_measured_s" not in record and "rpo_target_s" not in record
    assert view["step"] == "review"
    assert view["record"]["status"] == "submitted"
    assert view["record"]["url"] == f"{PUBLIC}/manual?tab=records&record={record['id']}"
    assert view["record"]["review_url"] == (
        f"{PUBLIC}/manual?tab=queue&record={record['id']}"
    )


def test_a_drill_over_its_planned_rto_or_with_data_missing_is_recorded_as_failed(
    lab, kronika
):
    restored(lab)
    recorded(lab, data_verified=False, findings="Orders after 10:12 are missing.")
    [record] = kronika.records.values()
    assert (record["outcome_status"], record["hypothesis_met"]) == ("failed", False)
    assert record["findings"] == "Orders after 10:12 are missing."


def test_the_lab_verifies_nothing_and_the_reviewer_verifies_in_krönika(lab, kronika):
    restored(lab)
    record_id = recorded(lab)["record"]["id"]
    # Answers wait for the sign-off of another user.
    refused = lab.post(
        f"/api/lessons/{DRILL}/answers",
        json={"answers": {"who-verifies": 1, "what-counts": 2}},
    )
    assert (refused.status_code, refused.json().get("detail")) == (409, WAITS)
    # Krönika refuses the one who entered it; reviewer signs it off there.
    with pytest.raises(PermissionError):
        kronika.sign_off(record_id, "learner")
    kronika.sign_off(record_id, "reviewer")
    view = lab.get("/api/drill").json()
    assert view["step"] == "answer"
    record = view["record"]
    assert (record["status"], record["entered_by"], record["reviewed_by"]) == (
        "verified",
        "learner",
        "reviewer",
    )
    assert (record["sealed"], record["listed"]) == (True, True)
    assert view["auditor"].startswith("An auditor reads a drill by hand")
    assert not [path for path, _ in kronika.posts() if path.endswith("/verify")]
    answered = lab.post(
        f"/api/lessons/{DRILL}/answers",
        json={"answers": {"who-verifies": 1, "what-counts": 2}},
    )
    assert answered.status_code == 200 and answered.json()["done"] is True
    assert lesson_state(lab) == "done"


def test_a_verified_record_is_read_once_and_kept(lab, kronika):
    restored(lab)
    record_id = recorded(lab)["record"]["id"]
    kronika.sign_off(record_id, "reviewer")
    lab.get("/api/drill")
    kronika.calls.clear()
    assert lab.get("/api/drill").json()["record"]["status"] == "verified"
    assert kronika.calls == []


def test_a_rejected_record_shows_the_note_and_asks_for_the_drill_again(lab, kronika):
    restored(lab)
    record_id = recorded(lab)["record"]["id"]
    kronika.sign_off(record_id, "reviewer", note="The times are not filled in.")
    view = lab.get("/api/drill").json()
    assert view["step"] == "again"
    assert (view["record"]["status"], view["record"]["note"]) == (
        "rejected",
        "The times are not filled in.",
    )
    # A new restore starts a new drill, with no record yet.
    view = restored(lab)
    assert (view["step"], view["record"]) == ("record", None)


def test_a_record_krönika_no_longer_has_asks_for_the_drill_again(lab, kronika):
    restored(lab)
    record_id = recorded(lab)["record"]["id"]
    kronika.forgotten.add(record_id)
    view = lab.get("/api/drill").json()
    assert (view["step"], view["record"]["status"]) == ("again", "lost")


def test_a_record_krönika_refuses_says_why_and_keeps_nothing(lab, kronika):
    restored(lab)
    kronika.refuse[("POST", "/api/manual/experiments")] = (
        403,
        "environment is outside the principal's scopes",
    )
    refused = lab.post("/api/drill/record", json=FORM)
    assert (refused.status_code, refused.json()["detail"]) == (
        502,
        "Krönika refused to enter the record: HTTP 403: environment is outside "
        "the principal's scopes",
    )
    assert lab.get("/api/drill").json()["step"] == "record"
    assert kronika.records == {}


def test_a_submit_that_fails_keeps_the_draft_and_the_next_try_submits_it(lab, kronika):
    restored(lab)
    kronika.refuse[("POST", "/api/manual/experiments/rec-0001/submit")] = (
        500,
        "the writer is busy",
    )
    refused = lab.post("/api/drill/record", json=FORM)
    assert refused.status_code == 502
    assert refused.json()["detail"] == (
        "Krönika refused to submit the record: HTTP 500: the writer is busy. "
        "Krönika keeps the draft: select Record and submit again."
    )
    view = lab.get("/api/drill").json()
    assert (view["step"], view["record"]["status"]) == ("record", "draft")
    assert recorded(lab)["record"]["status"] == "submitted"
    assert len(kronika.records) == 1


def test_a_record_is_entered_once_for_each_restore(lab, kronika):
    restored(lab)
    recorded(lab)
    refused = lab.post("/api/drill/record", json=FORM)
    assert (refused.status_code, refused.json()["detail"]) == (
        409,
        "This restore has its record already. To record another drill, "
        "restore the backup again.",
    )
    assert len(kronika.records) == 1


def test_a_record_needs_a_restore_first(lab, kronika):
    refused = lab.post("/api/drill/record", json=FORM)
    assert (refused.status_code, refused.json()["detail"]) == (
        409,
        "Restore the last backup first: the record holds the times of the restore.",
    )
    assert kronika.records == {}


@pytest.mark.parametrize(
    "form",
    [
        FORM | {"rto_target_s": 0},
        FORM | {"data_verified": "yes"},
        FORM | {"findings": "x" * 1001},
        FORM | {"entered_by": "reviewer"},
    ],
)
def test_the_record_form_takes_only_what_the_learner_may_set(lab, form):
    restored(lab)
    assert lab.post("/api/drill/record", json=form).status_code == 422


def test_without_a_token_of_learner_the_drill_says_how_to_get_one(
    lab, kronika, tmp_path
):
    (tmp_path / "lab-daemon" / "learner.token").unlink()
    restored(lab)
    refused = lab.post("/api/drill/record", json=FORM)
    assert refused.status_code == 502
    assert refused.json()["detail"].endswith(
        "Run make demo again: the service lab-setup writes the token of learner."
    )
    assert kronika.records == {}


def test_a_krönika_that_does_not_answer_keeps_the_drill_as_it_was(lab, kronika):
    restored(lab)
    recorded(lab)
    kronika.close()
    view = lab.get("/api/drill").json()
    assert (view["step"], view["record"]["status"]) == ("review", "submitted")
    assert view["problem"].startswith(f"Krönika did not answer at {kronika.url}")


def test_a_lab_alone_restores_but_has_no_krönika_to_record_in(
    tmp_path, monkeypatch, pair, orders_app, fake_tumult, pg_tools
):
    data = lab_settings(monkeypatch, tmp_path, pair, orders_app, fake_tumult)
    done_before(data)
    backup_there(data)
    (pg_tools / "psql-answer").write_text(COUNTED)
    with TestClient(create_app(), base_url="http://localhost:8088") as client:
        client.get("/api/status")
        assert client.get("/api/drill").json()["kronika"] is False
        restored(client)
        refused = client.post("/api/drill/record", json=FORM)
        assert (refused.status_code, refused.json()["detail"]) == (
            409,
            "The record of a drill goes to Krönika. Start the demo stack with "
            "make demo, then record the drill.",
        )


def test_the_drill_is_no_run_of_the_lab(lab):
    assert lab.post(f"/api/lessons/{DRILL}/runs", json={"choice": 0}).status_code == (
        404
    )
    # The lab starts a lesson at its own route only.
    started = lab.post("/api/runs", json={"scenario_id": DRILL, "armed": True})
    assert started.status_code == 404
    assert DRILL not in [item["id"] for item in lab.get("/api/scenarios").json()]


def test_a_drill_state_the_lab_cannot_read_starts_a_new_drill(
    tmp_path, monkeypatch, pair, orders_app, fake_tumult, pg_tools, caplog
):
    data = lab_settings(monkeypatch, tmp_path, pair, orders_app, fake_tumult)
    done_before(data)
    (data / "drill.json").write_text("{not json")
    with TestClient(create_app(), base_url="http://localhost:8088") as client:
        client.get("/api/status")
        assert client.get("/api/drill").json()["step"] == "restore"
    assert "The state of the drill the lab cannot use" in caplog.text


def struct_fields(source: str, name: str) -> set[str]:
    """The field names of the Rust struct `name` in `source`."""
    body = re.search(rf"pub struct {name} \{{(.*?)\n\}}", source, re.S)
    assert body, name
    return set(re.findall(r"^\s+(\w+):", body[1], re.M))


def test_the_record_names_only_fields_the_manual_api_of_krönika_takes(lab, kronika):
    # Krönika refuses a field it does not know (deny_unknown_fields), so the
    # record of the lab names only the fields of its request types.
    source = (REPO / "tumult-api/src/manual.rs").read_text()
    restored(lab)
    recorded(lab, action="Back up every hour")
    [sent] = kronika.sent.values()
    assert set(sent) <= struct_fields(source, "ManualRecordRequest")
    for key, struct in (
        ("participants", "ParticipantRequest"),
        ("steps", "StepRequest"),
        ("actions", "ActionRequest"),
    ):
        assert sent[key]
        for item in sent[key]:
            assert set(item) <= struct_fields(source, struct), key


def test_without_the_setting_of_the_token_of_learner_the_drill_says_so(
    lab, kronika, monkeypatch
):
    monkeypatch.delenv("LAB_LEARNER_TOKEN_FILE")
    learner = drill_module.LearnerKronika.from_env(
        Kronika(kronika.url, Path("unused"), PUBLIC)
    )
    with pytest.raises(drill_module.KronikaError) as refused:
        learner.token()
    assert str(refused.value) == (
        "The lab has no token of learner. Run make demo again: the service "
        "lab-setup writes the token of learner."
    )


def test_a_token_file_that_holds_no_token_is_not_sent(lab, kronika, tmp_path):
    (tmp_path / "lab-daemon" / "learner.token").write_text("not a token\n")
    restored(lab)
    refused = lab.post("/api/drill/record", json=FORM)
    assert refused.status_code == 502
    assert refused.json()["detail"].startswith("The file ")
    assert kronika.calls == []


def test_a_drill_state_of_another_shape_starts_a_new_drill(
    tmp_path, monkeypatch, pair, orders_app, fake_tumult, pg_tools, caplog
):
    data = lab_settings(monkeypatch, tmp_path, pair, orders_app, fake_tumult)
    done_before(data)
    (data / "drill.json").write_text(json.dumps({"restore": None}))
    with TestClient(create_app(), base_url="http://localhost:8088") as client:
        client.get("/api/status")
        assert client.get("/api/drill").json()["step"] == "restore"
    assert "drill.json holds no drill" in caplog.text


def test_a_record_krönika_will_not_show_says_why(lab, kronika):
    restored(lab)
    record_id = recorded(lab)["record"]["id"]
    kronika.refuse[("GET", f"/api/manual/experiments/{record_id}")] = (
        500,
        "the reader is busy",
    )
    view = lab.get("/api/drill").json()
    assert view["problem"] == (
        "Krönika refused to read the record: HTTP 500: the reader is busy"
    )
    assert view["step"] == "review"


def test_a_restore_that_takes_too_long_is_stopped_and_says_what_to_do(
    lab, pg_tools, monkeypatch
):
    monkeypatch.setattr(engine, "DRILL_TIMEOUT_S", 1)
    (pg_tools / "psql-answer").write_text("slow")
    refused = lab.post("/api/drill/restore", json={})
    assert (refused.status_code, refused.json()["detail"]) == (
        409,
        "The restore took more than 1 s. Press Reset the lab, or run make "
        "lab-reset LAB=dr, then restore again.",
    )
    assert lab.get("/api/drill").json()["step"] == "restore"


async def test_a_lab_with_no_drill_lesson_has_no_drill(
    tmp_path, pair, orders_app, fake_tumult
):
    folder = tmp_path / "lessons"
    shutil.copytree(engine.LESSONS.parent / "experiments", folder / "experiments")
    lessons = json.loads(engine.LESSONS.read_text())
    lessons["lessons"] = lessons["lessons"][:5]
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
    assert lab.drill is None
    assert len(lab.book.progress([])) == 5
    with pytest.raises(ValueError, match="no drill by hand"):
        await lab.drill_view()
    with pytest.raises(drill_module.DrillError, match="no drill by hand"):
        await lab.drill_restore()

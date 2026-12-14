"""The run of a DR lesson: the orders app first, Tumult with the values of the
lab, the judgement of its journal, and a database a stopped run lost, with a
stub pair, a stub orders app, a fake Tumult and stand-in tools."""

import asyncio
import json
import shutil
from pathlib import Path

import pytest
from conftest import JOURNALS, PASSWORD, TOKEN, Server, act, lose_the_database

from drlab import engine
from drlab.engine import LESSONS, DrLab, fill_values
from labkit.journal_reader import read_toon
from labkit.manifest import ManifestError


def test_the_lab_fills_in_each_value_as_a_quoted_string_and_keeps_other_dollars():
    text = 'path: ${helper}\n  pattern: "^200$"\nargs[2]: ${orders}, "10"\n'
    filled = fill_values(
        text, {"helper": "/app/dr.py", "orders": "http://dr-orders:8080"}
    )
    assert filled == (
        'path: "/app/dr.py"\n  pattern: "^200$"\nargs[2]: "http://dr-orders:8080", "10"\n'
    )


def test_an_experiment_that_names_a_value_the_lab_does_not_fill_in_does_not_run():
    with pytest.raises(ValueError) as refused:
        fill_values("path: ${python}\nurl: ${shop}\n", {"python": "/usr/bin/python"})
    assert str(refused.value) == (
        "The experiment names ${shop}, a value the DR lab does not fill in."
    )


def make_lab(tmp_path: Path, pair, orders, tumult: Path, **options) -> DrLab:
    settings = {
        "data_dir": tmp_path / "data",
        "orders_url": orders.url,
        "primary_url": pair.url("lab-pg-primary"),
        "standby_url": pair.url("lab-pg-standby"),
        "control_token": TOKEN,
        "tumult_bin": str(tumult),
        "password": lambda: PASSWORD,
        **options,
    }
    return DrLab(**settings)


async def finished(lab: DrLab, run_id: str) -> dict:
    for _ in range(400):
        run = await lab.get(run_id)
        if run and run["status"] not in {"running", "stopping", "finalizing"}:
            return run
        await asyncio.sleep(0.05)
    raise AssertionError("the run did not end")


async def run_lesson(lab: DrLab, choice: int | None = None) -> dict:
    await lab.initialize()
    started = await lab.start("backup-restore", choice=choice)
    return await finished(lab, started["id"])


def test_a_lesson_runs_tumult_on_its_experiment_with_the_values_of_the_lab(
    tmp_path, pair, orders_app, fake_tumult, pg_tools
):
    lab = make_lab(tmp_path, pair, orders_app, fake_tumult)
    run = asyncio.run(run_lesson(lab))
    assert run["status"] == "completed", run["explanation"]
    folder = lab.data_dir / run["id"]
    assert json.loads((folder / "args").read_text()) == [
        "run",
        str((folder / "experiment.toon").resolve()),
        "--journal-path",
        str((folder / "journal.toon").resolve()),
        "--rollback-strategy",
        "always",
        "--no-ingest",
    ]
    env = json.loads((folder / "env").read_text())
    # The plugin and psql log in with the password of the environment.
    assert env["TUMULT_PG_PASSWORD"] == env["PGPASSWORD"] == PASSWORD
    assert env["HOME"] == str(folder)
    assert env["PATH"].split(":")[0] == str(pg_tools)
    assert env["TUMULT_PLUGIN_PATH"] == str(tmp_path / "plugins")
    text = (folder / "experiment.toon").read_text()
    assert "${" not in text
    assert PASSWORD not in text
    experiment = read_toon(text)
    probes = experiment["steady_state_hypothesis"]["probes"]
    assert probes[0]["provider"]["arguments"][0].endswith("drlab/dr_activity.py")
    assert probes[0]["provider"]["arguments"][1:] == ["health", orders_app.url]
    assert probes[1]["provider"]["arguments"]["ledger_path"] == str(
        (folder / "orders.ledger").resolve()
    )
    backup = experiment["method"][1]["provider"]["arguments"]["backup_path"]
    assert backup == str((lab.data_dir / "backups" / "orders.dump").resolve())
    assert (lab.data_dir / "backups").is_dir()


def test_a_run_keeps_the_rto_the_rpo_the_objectives_and_the_checks_of_its_journal(
    tmp_path, pair, orders_app, fake_tumult, pg_tools
):
    lab = make_lab(tmp_path, pair, orders_app, fake_tumult)
    run = asyncio.run(run_lesson(lab))
    assert run["native_status"] == "completed"
    assert run["recovery"] == {
        "rto_target_s": 30,
        "rto_measured_s": 3.758477512,
        "rpo_target_s": 10,
        "rpo_measured_s": 6.427896,
    }
    assert [(item["id"], item["state"]) for item in run["objectives"]] == [
        ("rpo", "met"),
        ("rto", "met"),
    ]
    assert [check["passed"] for check in run["checks"]] == [True] * 6
    assert run["phase"] == "complete"
    assert run["explanation"].startswith("Every check of the lesson passed.")
    # A run that completed left the database there: nothing to check after it.
    assert (pg_tools / "tools.log").read_text() == ""


@pytest.mark.parametrize("choice,right", [(1, True), (0, False)])
def test_the_prediction_comes_with_the_start_and_is_judged_when_the_run_ends(
    tmp_path, pair, orders_app, fake_tumult, pg_tools, choice, right
):
    lab = make_lab(tmp_path, pair, orders_app, fake_tumult)

    async def predicted() -> tuple[dict, dict]:
        await lab.initialize()
        started = await lab.start("backup-restore", choice=choice)
        return started, await finished(lab, started["id"])

    started, run = asyncio.run(predicted())
    assert "answer" not in started["prediction"]
    assert run["prediction"]["right"] is right
    assert run["prediction"]["answer"] == "The orders written after the backup"
    assert run["prediction"]["explain"].startswith("A backup is a copy of one moment.")
    with pytest.raises(ValueError, match="The question has no choice 3."):
        asyncio.run(lab.start("backup-restore", choice=3))


def test_a_run_waits_for_the_orders_app_and_fails_when_it_takes_no_orders(
    tmp_path, pair, orders_app, fake_tumult, pg_tools
):
    orders_app.status = 503
    lab = make_lab(tmp_path, pair, orders_app, fake_tumult, orders_wait_s=0.3)
    run = asyncio.run(run_lesson(lab))
    assert run["status"] == "failed"
    assert run["explanation"] == (
        "Before the run, the orders app took no orders within 0.3 s: "
        'database "orders" does not exist. Press Reset the lab, or run '
        "make lab-reset LAB=dr, then run the lesson again."
    )
    assert not (lab.data_dir / run["id"] / "args").exists()
    assert run["checks"] is None


def test_a_stopped_run_restores_the_database_it_lost(
    tmp_path, pair, orders_app, fake_tumult, pg_tools
):
    lab = make_lab(tmp_path, pair, orders_app, fake_tumult)
    act(fake_tumult, "hang")
    backup = lab.data_dir / "backups" / "orders.dump"

    async def stop_it() -> dict:
        await lab.initialize()
        run = await lab.start("backup-restore")
        for _ in range(200):
            if (lab.data_dir / run["id"] / "args").exists():
                break
            await asyncio.sleep(0.05)
        # The run was stopped after the loss and before the restore.
        backup.write_text("PGDMP")
        lose_the_database(pg_tools)
        return await lab.stop(run["id"])

    run = asyncio.run(stop_it())
    assert run["status"] == "stopped"
    log = (pg_tools / "tools.log").read_text().splitlines()
    assert log[-1:] == [f"restore lab-pg-primary orders {backup.resolve()}"]
    messages = [event["message"] for event in run["events"]]
    assert (
        "After the run: the orders database was lost, so the lab restored the last backup."
        in messages
    )


def test_a_failed_run_that_kept_the_database_restores_nothing(
    tmp_path, pair, orders_app, fake_tumult, pg_tools
):
    lab = make_lab(tmp_path, pair, orders_app, fake_tumult)
    act(fake_tumult, "no-journal")
    run = asyncio.run(run_lesson(lab))
    assert run["status"] == "failed"
    assert "no Tumult journal" in run["explanation"]
    log = (pg_tools / "tools.log").read_text()
    assert log.startswith("psql -h lab-pg-primary -U postgres -w -d orders ")
    assert "restore" not in log
    messages = [event["message"] for event in run["events"]]
    assert "After the run: the orders database is there." in messages


def test_a_lost_database_the_lab_cannot_restore_fails_the_run_and_says_what_to_do(
    tmp_path, pair, orders_app, fake_tumult, pg_tools
):
    lab = make_lab(tmp_path, pair, orders_app, fake_tumult)
    act(fake_tumult, "no-journal")
    lose_the_database(pg_tools)
    run = asyncio.run(run_lesson(lab))
    assert run["status"] == "failed"
    assert run["explanation"].startswith(
        "The orders database is lost and the lab could not restore it: The "
        "database orders is lost and there is no backup at "
    )
    assert run["explanation"].endswith("make lab-reset LAB=dr.")


def test_a_lab_with_no_password_of_the_pair_starts_no_run_and_says_why(
    tmp_path, pair, orders_app, fake_tumult
):
    def missing() -> str:
        raise RuntimeError("The DR lab has no password of the pair.")

    lab = make_lab(tmp_path, pair, orders_app, fake_tumult, password=missing)
    with pytest.raises(RuntimeError, match="no password of the pair"):
        asyncio.run(lab.start("backup-restore"))
    assert asyncio.run(lab.list_runs()) == []


def test_the_pair_shows_each_server_and_the_orders_app(
    tmp_path, pair, orders_app, fake_tumult
):
    lab = make_lab(tmp_path, pair, orders_app, fake_tumult)
    state = asyncio.run(lab.pair())
    assert state["healthy"] is True
    assert state["reason"] is None
    assert state["primary"] == {
        "state": "running",
        "takes_writes": True,
        "replication": None,
        "busy": None,
        "last_error": None,
    }
    assert state["standby"]["replication"] == "streaming"
    assert state["orders"] == {
        "takes_orders": True,
        "server": "lab-pg-primary:5432",
        "last_seq": 1234,
        "error": None,
    }
    # Each call to a control program carries the control token.
    seen = pair.servers["lab-pg-primary"].seen
    assert seen == [("GET", "/status", f"Bearer {TOKEN}")]


@pytest.mark.parametrize(
    "change,reason",
    [
        (
            lambda pair, orders: pair.status["lab-pg-primary"].update(
                state="stopped", takes_writes=None
            ),
            "The primary takes no writes: it is stopped.",
        ),
        (
            lambda pair, orders: setattr(orders, "status", 503),
            'The orders app takes no orders: database "orders" does not exist.',
        ),
    ],
)
def test_a_pair_that_cannot_run_a_lesson_says_why(
    tmp_path, pair, orders_app, fake_tumult, change, reason
):
    lab = make_lab(tmp_path, pair, orders_app, fake_tumult)
    change(pair, orders_app)
    state = asyncio.run(lab.pair())
    assert (state["healthy"], state["reason"]) == (False, reason)
    assert asyncio.run(lab.health())["target"] is False


def test_a_control_program_that_refuses_the_token_reads_as_not_known(
    tmp_path, pair, orders_app, fake_tumult
):
    lab = make_lab(
        tmp_path, pair, orders_app, fake_tumult, control_token="another-token-" * 3
    )
    state = asyncio.run(lab.pair())
    assert state["healthy"] is False
    assert state["primary"]["state"] == "unknown"
    assert state["primary"]["error"] == "the control program answered HTTP 401"
    assert state["reason"] == (
        "The primary takes no writes: the control program answered HTTP 401."
    )


def test_a_pair_that_does_not_answer_reads_as_not_known(
    tmp_path, pair, orders_app, fake_tumult
):
    lab = make_lab(
        tmp_path,
        pair,
        orders_app,
        fake_tumult,
        primary_url="http://127.0.0.1:1",
        orders_url="http://127.0.0.1:1",
    )
    state = asyncio.run(lab.pair())
    assert state["primary"]["state"] == "unknown"
    assert state["primary"]["error"].startswith("no answer (")
    assert state["orders"]["takes_orders"] is False
    assert state["orders"]["error"].startswith("no answer (")


@pytest.mark.parametrize(
    "setting,url",
    [
        ("orders_url", "http://shop:5000"),
        ("orders_url", "https://dr-orders:8080"),
        ("primary_url", "http://example.com:8008"),
        ("standby_url", "http://lab-pg-standby:8008/status"),
    ],
)
def test_the_lab_takes_only_the_addresses_of_its_targets(
    tmp_path, pair, orders_app, fake_tumult, setting, url
):
    with pytest.raises(ValueError, match="must be"):
        make_lab(tmp_path, pair, orders_app, fake_tumult, **{setting: url})


def test_the_stack_addresses_of_the_targets_are_taken(
    tmp_path, pair, orders_app, fake_tumult
):
    lab = make_lab(
        tmp_path,
        pair,
        orders_app,
        fake_tumult,
        orders_url="http://dr-orders:8080/",
        primary_url="http://lab-pg-primary:8008",
        standby_url="http://lab-pg-standby:8008",
    )
    assert lab.orders_url == "http://dr-orders:8080"
    assert sorted(lab.targets) == ["lab-pg-primary", "lab-pg-standby"]


def test_a_restart_marks_an_unfinished_run_interrupted(
    tmp_path, pair, orders_app, fake_tumult
):
    lab = make_lab(tmp_path, pair, orders_app, fake_tumult)
    folder = lab.data_dir / ("a" * 32)
    folder.mkdir()
    record = {
        "id": folder.name,
        "scenario_id": "backup-restore",
        "status": "running",
        "events": [],
        "started_at": "2026-12-14T00:00:00+00:00",
    }
    (folder / "run.json").write_text(json.dumps(record))
    again = make_lab(tmp_path, pair, orders_app, fake_tumult)
    asyncio.run(again.initialize())
    run = asyncio.run(again.get(folder.name))
    assert run["status"] == "interrupted"
    assert run["verdict"] == "inconclusive"


def lessons_with_hooks(tmp_path: Path, before: list, after: list) -> Path:
    """The lessons of the lab with these hooks on the first lesson."""
    folder = tmp_path / "lessons"
    shutil.copytree(LESSONS.parent / "experiments", folder / "experiments")
    lessons = json.loads(LESSONS.read_text())
    lessons["lessons"][0].update(before=before, after=after)
    path = folder / "lessons.json"
    path.write_text(json.dumps(lessons))
    return path


def test_the_hooks_of_a_lesson_call_the_control_program_of_the_pair(
    tmp_path, pair, orders_app, fake_tumult, pg_tools
):
    path = lessons_with_hooks(
        tmp_path,
        [{"target": "lab-pg-standby", "call": "/reset"}],
        [{"target": "lab-pg-primary", "call": "/start"}],
    )
    lab = make_lab(tmp_path, pair, orders_app, fake_tumult, lessons=path)
    run = asyncio.run(run_lesson(lab))
    assert run["status"] == "completed", run["explanation"]
    assert pair.servers["lab-pg-standby"].seen[0] == (
        "POST",
        "/reset",
        f"Bearer {TOKEN}",
    )
    assert ("POST", "/start", f"Bearer {TOKEN}") in pair.servers["lab-pg-primary"].seen
    messages = [event["message"] for event in run["events"]]
    assert "Before the run: lab-pg-standby answered /reset with HTTP 200." in messages
    assert "After the run: lab-pg-primary answered /start with HTTP 200." in messages


def test_an_after_hook_that_fails_fails_the_run_and_says_which(
    tmp_path, pair, orders_app, fake_tumult, pg_tools
):
    path = lessons_with_hooks(
        tmp_path, [], [{"target": "lab-pg-standby", "call": "/reset"}]
    )
    pair.refuse.add(("lab-pg-standby", "/reset"))
    lab = make_lab(tmp_path, pair, orders_app, fake_tumult, lessons=path)
    run = asyncio.run(run_lesson(lab))
    assert run["status"] == "failed"
    assert run["explanation"] == (
        "After the run, lab-pg-standby answered /reset with HTTP 500."
    )


def test_a_journal_that_fails_a_check_fails_the_lesson_and_says_which(
    tmp_path, pair, orders_app, fake_tumult, pg_tools
):
    recorded = (JOURNALS / "backup-restore.journal.toon").read_text()
    (fake_tumult.parent / "journal.toon").write_text(
        recorded.replace("  rpo_measured_s: 6.427896", "  rpo_measured_s: 1.5")
    )
    lab = make_lab(tmp_path, pair, orders_app, fake_tumult)
    run = asyncio.run(run_lesson(lab, choice=1))
    assert run["status"] == "failed"
    assert run["explanation"] == (
        "1 of 6 checks failed: rpo_measured_s. Read the RTO and the RPO, then "
        "run the lesson again."
    )
    # The run read its journal, so the answer comes with the numbers.
    assert run["prediction"]["right"] is True


def test_a_check_of_the_database_that_takes_too_long_says_so(
    tmp_path, pair, orders_app, fake_tumult, pg_tools, monkeypatch
):
    monkeypatch.setattr(engine, "REPAIR_TIMEOUT_S", 0.5)
    act(fake_tumult, "no-journal")
    (pg_tools / "psql-answer").write_text("slow")
    lab = make_lab(tmp_path, pair, orders_app, fake_tumult)
    run = asyncio.run(run_lesson(lab))
    assert run["status"] == "failed"
    assert run["explanation"] == (
        "The orders database is lost and the lab could not restore it: the "
        "restore took too long"
    )


@pytest.mark.parametrize(
    "program,said",
    [
        (
            "print('not json')",
            "After the run: the lab could not read the check of the database: not json",
        ),
        (
            "print('[1]')",
            "After the run: the lab could not read the check of the database: [1]",
        ),
    ],
)
def test_a_check_whose_answer_cannot_be_read_still_ends_the_run_and_says_so(
    tmp_path, pair, orders_app, fake_tumult, pg_tools, monkeypatch, program, said
):
    helper = tmp_path / "helper.py"
    helper.write_text(program + "\n")
    monkeypatch.setattr(engine, "HELPER", helper)
    act(fake_tumult, "no-journal")
    lab = make_lab(tmp_path, pair, orders_app, fake_tumult)
    run = asyncio.run(run_lesson(lab))
    assert run["status"] == "failed"
    assert said in [event["message"] for event in run["events"]]
    # The run let go of the one run of the shell.
    assert lab.slot.holder is None


def test_a_control_program_or_an_orders_app_that_answers_no_object_is_not_known(
    tmp_path, pair, fake_tumult
):
    pair.lists.add("lab-pg-standby")
    orders = Server(lambda handler: (200, ["an", "order"]))
    try:
        lab = make_lab(tmp_path, pair, orders, fake_tumult)
        state = asyncio.run(lab.pair())
    finally:
        orders.close()
    assert state["standby"] == {
        "state": "unknown",
        "error": "the answer is not a JSON object",
    }
    assert state["orders"] == {
        "takes_orders": False,
        "error": "the answer is not a JSON object",
    }


def test_a_read_lesson_is_no_lesson_of_the_dr_lab(tmp_path):
    folder = tmp_path / "lessons"
    folder.mkdir()
    lessons = json.loads(LESSONS.read_text())
    lesson = lessons["lessons"][0]
    for name in ("experiment", "phases", "checks", "timeout_s"):
        del lesson[name]
    lesson.update(
        kind="read",
        questions=[{**lesson["predict"], "id": "what-is-lost"}],
    )
    path = folder / "lessons.json"
    path.write_text(json.dumps(lessons))
    with pytest.raises(ManifestError) as refused:
        engine.load_lessons(path)
    assert refused.value.problems == (
        ("lessons[0].kind", "the DR lab has lessons that run only"),
    )


def test_a_journal_with_no_objectives_has_no_recovery_numbers():
    assert engine.recovery_numbers({"status": "completed"}) is None


def test_the_password_may_be_a_setting_and_is_read_from_the_file_of_dr_setup(
    tmp_path,
):
    assert engine.pair_password({"LAB_DR_PG_PASSWORD": " given "}) == "given"
    secret = tmp_path / "postgres-password"
    secret.write_text("from-the-file\n")
    assert (
        engine.pair_password({"LAB_DR_PG_PASSWORD_FILE": str(secret)})
        == "from-the-file"
    )
    secret.write_text("")
    with pytest.raises(RuntimeError, match="Run make demo again"):
        engine.pair_password({"LAB_DR_PG_PASSWORD_FILE": str(secret)})

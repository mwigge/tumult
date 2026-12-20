"""The run of a DR lesson: the orders app first, Tumult with the values of the
lab, the judgement of its journal, and a database a stopped run lost, with a
stub pair, a stub orders app, a fake Tumult and stand-in tools."""

import asyncio
import json
import os
import re
import shutil
from pathlib import Path

import pytest
import yaml
from conftest import JOURNALS, PASSWORD, TOKEN, Server, act, lose_the_database

from drlab import engine
from drlab.engine import LESSONS, PAIR, RESET_HINT, DrLab, fill_values
from labkit.journal_reader import read_toon
from labkit.manifest import ManifestError
from labkit.progress import LessonLocked
from labkit.runs import target_host

REPO = Path(__file__).resolve().parents[2]
LESSON_IDS = ["backup-restore", "rto-rpo", "missed-target"]
SWITCH_IDS = ["switchover", "failover"]


def test_the_lab_fills_in_each_value_as_a_quoted_string_and_keeps_other_dollars():
    text = 'path: ${helper}\n  pattern: "^200$"\nargs[2]: ${orders}, "10"\n'
    filled = fill_values(
        text, {"helper": "/app/dr.py", "orders": "http://dr-orders:8080"}
    )
    assert filled == (
        'path: "/app/dr.py"\n  pattern: "^200$"\nargs[2]: "http://dr-orders:8080", "10"\n'
    )


def test_a_value_that_opens_a_quoted_string_is_filled_into_it_escaped():
    text = 'url: "${orders}/health"\nname: "${odd}"\nsecret: "${secrets.lab.x}"\n'
    filled = fill_values(text, {"orders": "http://dr-orders:8080", "odd": 'a "b" \\ c'})
    assert filled == (
        'url: "http://dr-orders:8080/health"\nname: "a \\"b\\" \\\\ c"\n'
        'secret: "${secrets.lab.x}"\n'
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


async def run_lessons(lab: DrLab, lesson_ids: list[str], choice: int = 1) -> list[dict]:
    """Run each lesson in turn with the same choice; the finished runs."""
    runs = []
    for lesson_id in lesson_ids:
        started = await lab.start(lesson_id, choice=choice)
        runs.append(await finished(lab, started["id"]))
    return runs


def test_each_run_is_checked_against_the_slo_of_the_orders_app(
    tmp_path, pair, orders_app, fake_tumult, pg_tools
):
    lab = make_lab(tmp_path, pair, orders_app, fake_tumult)

    async def switchover() -> dict:
        await lab.initialize()
        await run_lessons(lab, LESSON_IDS)
        started = await lab.start("switchover", choice=0)
        return await finished(lab, started["id"])

    run = asyncio.run(switchover())
    folder = lab.data_dir / run["id"]
    assert json.loads((folder / "slo-args").read_text()) == [
        "slo",
        "check",
        str(engine.SLO_FILE),
        "--journal",
        str(folder / "journal.toon"),
    ]
    check = run["slo_check"]
    assert (check["slo"], check["result"]) == ("lab-orders-availability", "missed")
    assert check["words"].startswith(
        "Missed by this run: 4 of 6 samples of orders-app were good (66.67 %)"
    )
    # The switchover costs the SLO on purpose; the checks of the lesson decide.
    assert run["status"] == "completed", run["explanation"]


def test_a_run_whose_journal_names_the_probe_otherwise_has_nothing_to_judge(
    tmp_path, pair, orders_app, fake_tumult, pg_tools
):
    # The recorded restore run named the probe of the orders app app-orders.
    run = asyncio.run(run_lesson(make_lab(tmp_path, pair, orders_app, fake_tumult)))
    assert run["status"] == "completed", run["explanation"]
    assert run["slo_check"]["result"] == "nothing_to_judge"
    assert run["slo_check"]["words"] == (
        "Nothing to judge: the run has no sample of orders-app, the probe the "
        "SLO reads. Its probes: app-orders, orders-lost."
    )


def test_the_orders_app_has_one_slo_file_for_the_probe_of_each_lesson():
    slo = yaml.safe_load(engine.SLO_FILE.read_text())
    assert sorted(path.name for path in engine.SLO_FILE.parent.iterdir()) == [
        "orders.slo.yaml"
    ]
    assert slo["id"] == "lab-orders-availability"
    assert (slo["service"], slo["environment"]) == ("dr-orders", "lab")
    assert slo["sli"]["operations"] == ["orders-app"]
    # Each lesson that runs reads the orders app with the probe orders-app.
    for path in (LESSONS.parent / "experiments").glob("*.toon"):
        assert "    - name: orders-app\n" in path.read_text(), path.name
    org = yaml.safe_load((REPO / "demo/kronika/org.yaml").read_text())
    [function] = [item for item in org["functions"] if item["id"] == slo["function"]]
    assert "dr-orders" in function["services"]
    assert function["lei"] == "TMLT00LEARNLAB000165"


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
    # Tumult refuses a ledger or a backup outside this folder.
    assert env["TUMULT_FILES_DIR"] == str(lab.data_dir.resolve())
    assert env["PATH"].split(":")[0] == str(pg_tools)
    # Tumult reads no plugin folder; the restore of the lab reads the one
    # the lab names, else the plugins folder of the image.
    assert "TUMULT_PLUGIN_PATH" not in env
    assert env["LAB_PLUGINS_DIR"] == str(tmp_path / "plugins")
    text = (folder / "experiment.toon").read_text()
    assert "${" not in text
    assert PASSWORD not in text
    experiment = read_toon(text)
    probes = experiment["steady_state_hypothesis"]["probes"]
    health = probes[0]["provider"]
    assert (health["plugin"], health["function"]) == ("tumult-http", "check")
    assert health["arguments"]["url"] == orders_app.url + "/health"
    assert probes[1]["provider"]["arguments"]["ledger_path"] == str(
        (folder / "orders.ledger").resolve()
    )
    backup = experiment["method"][1]["provider"]["arguments"]["backup_path"]
    assert backup == str((lab.data_dir / "backups" / "orders.dump").resolve())
    assert (lab.data_dir / "backups").is_dir()


def test_a_failover_calls_the_control_programs_of_the_pair_with_the_token_of_the_run(
    tmp_path, pair, orders_app, fake_tumult, pg_tools
):
    lab = make_lab(tmp_path, pair, orders_app, fake_tumult)

    async def failover() -> dict:
        await lab.initialize()
        *_, last = await run_lessons(lab, LESSON_IDS + SWITCH_IDS)
        return last

    run = asyncio.run(failover())
    assert run["scenario_id"] == "failover"
    folder = lab.data_dir / run["id"]
    text = (folder / "experiment.toon").read_text()
    # Only the control token is left: Tumult fills it from the environment.
    assert set(re.findall(r"\$\{[^}]*\}", text)) == {"${secrets.lab.control_token}"}
    steps = {step["name"]: step["provider"] for step in read_toon(text)["method"]}
    crash, pause = steps["crash-the-primary"], steps["pause-the-copy-to-the-standby"]
    assert (crash["plugin"], crash["function"]) == ("tumult-http", "send")
    assert crash["arguments"]["url"] == pair.url("lab-pg-primary") + "/stop"
    assert crash["arguments"]["json"] == {"mode": "kill"}
    assert pause["arguments"]["url"] == pair.url("lab-pg-standby") + "/pause"
    env = json.loads((folder / "env").read_text())
    assert env["LAB_CONTROL_TOKEN"] == TOKEN
    # The run may send the token to the two servers of the pair alone.
    calls = [json.loads(line) for line in (folder / "allowed").read_text().splitlines()]
    policy = str(folder / ".tumult/tools.toon")
    assert calls == [
        ["tools", "allow-host", host, "--policy", policy]
        for host in sorted({target_host(pair.url(name)) for name in PAIR})
    ]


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


def test_a_lesson_opens_once_the_lesson_before_it_is_done(
    tmp_path, pair, orders_app, fake_tumult, pg_tools
):
    lab = make_lab(tmp_path, pair, orders_app, fake_tumult)

    async def in_order() -> list[dict]:
        await lab.initialize()
        with pytest.raises(
            LessonLocked, match='Finish the lesson "Back up and restore" first.'
        ):
            await lab.start("rto-rpo", choice=1)
        with pytest.raises(
            LessonLocked, match='Finish the lesson "RTO and RPO in depth" first.'
        ):
            await lab.start("missed-target", choice=1)
        return await run_lessons(lab, LESSON_IDS)

    runs = asyncio.run(in_order())
    assert [run["status"] for run in runs] == ["completed"] * 3
    progress = lab.book.progress(asyncio.run(lab.list_runs()))
    assert [progress[lesson_id]["state"] for lesson_id in LESSON_IDS] == ["done"] * 3


def test_a_run_that_meets_its_targets_has_no_miss_and_says_what_an_auditor_reads(
    tmp_path, pair, orders_app, fake_tumult, pg_tools
):
    lab = make_lab(tmp_path, pair, orders_app, fake_tumult)

    async def two_lessons() -> list[dict]:
        await lab.initialize()
        return await run_lessons(lab, LESSON_IDS[:2])

    first, second = asyncio.run(two_lessons())
    assert first["misses"] == second["misses"] == []
    assert first["auditor"] is None
    assert second["auditor"] == lab.book.manifest.lesson("rto-rpo").auditor
    assert second["recovery"]["rto_measured_s"] == 7.758477512
    assert second["explanation"] == (
        "Every check of the lesson passed. Read the RTO and the RPO, then open "
        "the run in Krönika."
    )
    reads = [row for row in second["timeline"] if "read" in row]
    # The RTO is the time between the two reads, as the journal measured it.
    assert reads == [{"at_s": 7.5, "read": "down"}, {"at_s": 15.3, "read": "up"}]


def test_a_run_that_misses_its_target_as_the_lesson_expects_finishes_the_lesson(
    tmp_path, pair, orders_app, fake_tumult, pg_tools
):
    lab = make_lab(tmp_path, pair, orders_app, fake_tumult)

    async def three_lessons() -> list[dict]:
        await lab.initialize()
        return await run_lessons(lab, LESSON_IDS)

    run = asyncio.run(three_lessons())[-1]
    assert run["status"] == "completed", run["explanation"]
    assert run["native_status"] == "deviated"
    assert [(item["id"], item["state"]) for item in run["objectives"]] == [
        ("rpo", "breached"),
        ("rto", "met"),
    ]
    assert [check["passed"] for check in run["checks"]] == [True] * 5
    assert run["misses"] == [
        "RPO: the run lost 17.0 s of orders, and the target is 10 s."
    ]
    assert run["explanation"] == (
        "Every check of the lesson passed. The run missed a target, as this "
        "lesson expects, so Tumult marked it deviated. Read what it missed and "
        "what an auditor reads, then open the run in Krönika."
    )
    assert run["auditor"] == lab.book.manifest.lesson("missed-target").auditor
    assert run["prediction"]["right"] is True
    # The run restored the database itself: nothing to check after it.
    assert (pg_tools / "tools.log").read_text() == ""


def test_the_timeline_shows_each_step_and_the_reads_that_start_and_stop_the_rto_clock():
    journal = read_toon((JOURNALS / "backup-restore.journal.toon").read_text())
    assert engine.timeline(journal) == [
        {"at_s": 0.0, "step": "start-a-new-ledger", "took_s": 0.0},
        {"at_s": 0.0, "step": "write-before-the-backup", "took_s": 0.5},
        {"at_s": 0.5, "step": "back-up-the-database", "took_s": 2.1},
        {"at_s": 2.6, "step": "write-after-the-backup", "took_s": 4.4},
        {"at_s": 7.0, "step": "lose-the-database", "took_s": 0.2},
        {"at_s": 7.1, "step": "clients-lost-the-database", "took_s": 0.0},
        {"at_s": 7.5, "read": "down"},
        {"at_s": 9.2, "step": "restore-the-backup", "took_s": 2.1},
        {"at_s": 11.3, "read": "up"},
    ]


def test_a_timeline_has_only_the_reads_the_run_saw():
    steps = [{"name": "lose", "started_at_ns": 10**18, "duration_ms": 1000}]
    not_back = {"outage_started_at_ns": 10**18 + 500_000_000, "recovered_at_ns": None}
    assert engine.timeline({"method_results": steps, "post_result": not_back}) == [
        {"at_s": 0.0, "step": "lose", "took_s": 1.0},
        {"at_s": 0.5, "read": "down"},
    ]
    assert engine.timeline({"method_results": steps, "post_result": None}) == [
        {"at_s": 0.0, "step": "lose", "took_s": 1.0},
    ]
    assert engine.timeline({"status": "failed"}) == []


@pytest.mark.parametrize(
    "objective,said",
    [
        (
            {"id": "rpo", "threshold": 10, "observed": 17.027896, "recovered": None},
            "RPO: the run lost 17.0 s of orders, and the target is 10 s.",
        ),
        (
            {"id": "rto", "threshold": 20, "observed": 24.51, "recovered": True},
            "RTO: the orders app took no orders for 24.5 s, and the target is 20 s.",
        ),
        (
            {"id": "rto", "threshold": 20, "observed": 31.2, "recovered": False},
            "RTO: the orders app did not take orders again while Tumult "
            "watched. It was down for at least 31.2 s, and the target is 20 s.",
        ),
        (
            {"id": "p95", "threshold": 0.5, "observed": 0.9, "recovered": None},
            "p95: Tumult measured 0.9, and the target is 0.5.",
        ),
    ],
)
def test_each_missed_target_is_said_in_plain_words(objective, said):
    breached = {**objective, "state": "breached"}
    met = {**objective, "state": "met"}
    assert engine.missed_targets([breached, met]) == [said]


def test_a_missed_target_with_no_numbers_is_still_said():
    breached = {"id": "rpo", "threshold": 10, "observed": None, "state": "breached"}
    assert engine.missed_targets([breached]) == ["RPO: the target is breached."]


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
        "After the run, lab-pg-standby answered /reset with HTTP 500. " + RESET_HINT
    )


def test_after_hooks_that_fail_keep_their_reason_when_the_database_cannot_be_checked(
    tmp_path, pair, orders_app, fake_tumult, pg_tools
):
    # The hooks of a switch lesson could not put the pair back, so the
    # primary may be down: the lab cannot tell a lost database, and says
    # to reset, not that the database is lost.
    path = lessons_with_hooks(
        tmp_path,
        [],
        [
            {"target": "lab-pg-standby", "call": "/stop", "body": {"mode": "fast"}},
            {"target": "lab-pg-primary", "call": "/start"},
        ],
    )
    pair.refuse.add(("lab-pg-primary", "/start"))
    act(fake_tumult, "no-journal")
    (pg_tools / "psql-answer").write_text("down")
    lab = make_lab(tmp_path, pair, orders_app, fake_tumult, lessons=path)
    run = asyncio.run(run_lesson(lab))
    assert run["status"] == "failed"
    assert run["explanation"] == (
        "After the run, lab-pg-primary answered /start with HTTP 500. " + RESET_HINT
    )
    log = (pg_tools / "tools.log").read_text()
    assert log.startswith("psql -h lab-pg-primary -U postgres -w -d orders ")
    assert "restore" not in log
    messages = [event["message"] for event in run["events"]]
    assert "After the run: lab-pg-standby answered /stop with HTTP 200." in messages
    assert not [m for m in messages if "orders database" in m]
    assert (
        "After the run: The lab cannot reach lab-pg-primary to check the database "
        "orders: psql: error: connection to server failed: Connection refused"
    ) in messages


def test_after_hooks_that_fail_still_restore_a_database_the_run_lost(
    tmp_path, pair, orders_app, fake_tumult, pg_tools
):
    # The gap the rollback of the experiment closed before: the run lost the
    # database and the pair could not be put back. The lab restores it.
    path = lessons_with_hooks(
        tmp_path, [], [{"target": "lab-pg-standby", "call": "/reset"}]
    )
    pair.refuse.add(("lab-pg-standby", "/reset"))
    act(fake_tumult, "no-journal")
    lab = make_lab(tmp_path, pair, orders_app, fake_tumult, lessons=path)
    backup = lab.data_dir / "backups" / "orders.dump"
    backup.parent.mkdir(parents=True, exist_ok=True)
    backup.write_text("PGDMP")
    lose_the_database(pg_tools)
    run = asyncio.run(run_lesson(lab))
    assert run["status"] == "failed"
    assert run["explanation"] == (
        "After the run, lab-pg-standby answered /reset with HTTP 500. " + RESET_HINT
    )
    log = (pg_tools / "tools.log").read_text().splitlines()
    assert log[-1:] == [f"restore lab-pg-primary orders {backup.resolve()}"]
    messages = [event["message"] for event in run["events"]]
    assert (
        "After the run: the orders database was lost, so the lab restored the last backup."
        in messages
    )


def test_a_switch_lesson_resets_the_pair_before_and_after_its_run(
    tmp_path, pair, orders_app, fake_tumult, pg_tools
):
    lab = make_lab(tmp_path, pair, orders_app, fake_tumult)

    async def all_lessons() -> list[dict]:
        await lab.initialize()
        return await run_lessons(lab, LESSON_IDS + SWITCH_IDS)

    runs = asyncio.run(all_lessons())
    for run in runs[3:]:
        assert run["status"] == "completed", run["explanation"]
        hooks = [
            event["message"]
            for event in run["events"]
            if event["message"].startswith(
                ("Before the run: lab", "After the run: lab")
            )
        ]
        assert hooks == [
            f"{moment} the run: {target} answered {call} with HTTP 200."
            for moment in ("Before", "After")
            for target, call in (
                ("lab-pg-standby", "/stop"),
                ("lab-pg-primary", "/start"),
                ("lab-pg-standby", "/reset"),
            )
        ]
    # The restore lessons leave the pair alone.
    for run in runs[:3]:
        assert not [
            event
            for event in run["events"]
            if event["message"].startswith(
                ("Before the run: lab", "After the run: lab")
            )
        ]


def test_a_run_gets_the_control_token_of_the_pair_in_its_environment_only(
    tmp_path, pair, orders_app, fake_tumult, pg_tools
):
    lab = make_lab(tmp_path, pair, orders_app, fake_tumult)

    async def all_lessons() -> list[dict]:
        await lab.initialize()
        return await run_lessons(lab, LESSON_IDS + SWITCH_IDS)

    runs = asyncio.run(all_lessons())
    for run in runs:
        folder = lab.data_dir / run["id"]
        env = json.loads((folder / "env").read_text())
        # The steps that stop and pause a server send the token of the
        # environment of the run; their addresses are in the experiment.
        assert env["LAB_CONTROL_TOKEN"] == TOKEN
        assert "LAB_PG_PRIMARY_URL" not in env
        assert "LAB_PG_STANDBY_URL" not in env
        # The fake Tumult writes its environment down: no other file of the
        # run, and not the record the page and the export show, holds it.
        files = [path for path in folder.iterdir() if path.name != "env"]
        assert {path.name for path in files} >= {"experiment.toon", "journal.toon"}
        for path in files:
            assert TOKEN not in path.read_text(errors="replace"), path.name
        assert TOKEN not in json.dumps(asyncio.run(lab.get(run["id"])))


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


def slow_check(tmp_path: Path, monkeypatch) -> Path:
    """A check of the database that writes its process id, waits a second,
    then says the database is there; the file of its process id."""
    pid = tmp_path / "check.pid"
    helper = tmp_path / "slow_helper.py"
    helper.write_text(
        "import os, pathlib, time\n"
        f"pathlib.Path({str(pid)!r}).write_text(str(os.getpid()))\n"
        "time.sleep(1)\n"
        "print('{\"restored\": false}')\n"
    )
    monkeypatch.setattr(engine, "HELPER", helper)
    return pid


async def in_the_check(lab: DrLab, pid: Path) -> dict:
    """Start a run that fails, and wait until the lab checks the database."""
    await lab.initialize()
    run = await lab.start("backup-restore")
    for _ in range(400):
        if pid.exists() and pid.read_text():
            return run
        await asyncio.sleep(0.02)
    raise AssertionError("the run did not reach the check of the database")


def test_a_stop_while_the_lab_checks_the_database_waits_for_the_check(
    tmp_path, pair, orders_app, fake_tumult, pg_tools, monkeypatch
):
    pid = slow_check(tmp_path, monkeypatch)
    act(fake_tumult, "no-journal")
    lab = make_lab(tmp_path, pair, orders_app, fake_tumult)

    async def stop_in_the_check() -> tuple[str, dict | None]:
        run = await in_the_check(lab, pid)
        status = (await lab.get(run["id"]))["status"]
        return status, await lab.stop(run["id"])

    status, run = asyncio.run(stop_in_the_check())
    # Tumult had ended, so the stop waits until the pair is put back.
    assert status == "finalizing"
    assert run["status"] == "failed"
    assert "no Tumult journal" in run["explanation"]
    messages = [event["message"] for event in run["events"]]
    assert "After the run: the orders database is there." in messages
    assert lab.slot.holder is None


def test_a_cancel_that_lands_while_the_lab_puts_the_pair_back_fails_the_run(
    tmp_path, pair, orders_app, fake_tumult, pg_tools, monkeypatch
):
    pid = slow_check(tmp_path, monkeypatch)
    act(fake_tumult, "no-journal")
    lab = make_lab(tmp_path, pair, orders_app, fake_tumult)

    async def cancel_in_the_check() -> dict | None:
        run = await in_the_check(lab, pid)
        task = lab._task
        task.cancel()
        with pytest.raises(asyncio.CancelledError):
            await task
        return await lab.get(run["id"])

    run = asyncio.run(cancel_in_the_check())
    assert run["status"] == "failed"
    assert run["explanation"] == (
        "The lab stopped before it put the pair back. " + RESET_HINT
    )
    # The check of the database does not run on after the run ended.
    with pytest.raises(ProcessLookupError):
        os.kill(int(pid.read_text()), 0)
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


def test_a_read_lesson_with_no_drill_or_plan_is_no_lesson_of_the_dr_lab(tmp_path):
    folder = tmp_path / "lessons"
    shutil.copytree(LESSONS.parent / "experiments", folder / "experiments")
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
        (
            "lessons[0].drill",
            "a lesson of this lab with no run is a drill by hand or the plan of "
            "a fix: it needs a drill or a plan",
        ),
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

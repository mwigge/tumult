"""The run of a resilience lesson: the pair reset and the shop in downstream
mode first, Tumult with the SLO and the values of the lab, the judgement of
its journal, and the shop and the pair put back after it, with a stub shop,
a stub pair, a stub orders app and a fake Tumult."""

import asyncio
import json
from pathlib import Path

import pytest
from conftest import PASSWORD, PAYDAY, TOKEN, Server, act, journal_of

from labkit.journal_reader import read_toon
from reslab.engine import LESSONS, RESET_HINT, ResilienceLab

LESSON = "payday-failover"
SLO_FILE = (Path(LESSONS).parent / "slos" / "checkout.slo.yaml").resolve()
# The calls that reset the pair, in order: the standby stops first, so two
# servers never take writes at once.
PAIR_RESET = [
    ("lab-pg-standby", "/stop", {"mode": "fast"}),
    ("lab-pg-primary", "/start", {}),
    ("lab-pg-standby", "/reset", {}),
]


def make_lab(tmp_path: Path, shop, pair, orders, tumult: Path, **options):
    settings = {
        "data_dir": tmp_path / "data",
        "shop_url": shop.url,
        "orders_url": orders.url,
        "primary_url": pair.url("lab-pg-primary"),
        "standby_url": pair.url("lab-pg-standby"),
        "control_token": TOKEN,
        "tumult_bin": str(tumult),
        "password": lambda: PASSWORD,
        "oha_bin": "/opt/oha",
        "wait_s": 0.5,
        **options,
    }
    return ResilienceLab(**settings)


async def finished(lab: ResilienceLab, run_id: str) -> dict:
    for _ in range(400):
        run = await lab.get(run_id)
        if run and run["status"] not in {"running", "stopping", "finalizing"}:
            return run
        await asyncio.sleep(0.05)
    raise AssertionError("the run did not end")


async def run_lesson(lab: ResilienceLab, choice: int | None = 1) -> dict:
    await lab.initialize()
    started = await lab.start(LESSON, choice=choice)
    return await finished(lab, started["id"])


@pytest.fixture
def lab(tmp_path, shop, pair, orders_app, fake_tumult):
    return make_lab(tmp_path, shop, pair, orders_app, fake_tumult)


def test_a_lesson_runs_tumult_with_its_slo_and_the_values_of_the_lab(
    lab, shop, orders_app
):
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
        "--slo",
        str(SLO_FILE),
        "--no-ingest",
    ]
    env = json.loads((folder / "env").read_text())
    assert env["TUMULT_PG_PASSWORD"] == env["PGPASSWORD"] == PASSWORD
    assert env["LAB_CONTROL_TOKEN"] == TOKEN
    assert env["TUMULT_OHA_BINARY"] == "/opt/oha"
    assert env["HOME"] == str(folder)
    text = (folder / "experiment.toon").read_text()
    assert "${" not in text
    assert PASSWORD not in text and TOKEN not in text
    experiment = read_toon(text)
    assert experiment["load"]["script"] == shop.url + "/checkout"
    checkout = experiment["steady_state_hypothesis"]["probes"][0]["provider"]
    assert checkout["arguments"][0].endswith("reslab/resilience_activity.py")
    assert checkout["arguments"][1:] == ["checkout", shop.url + "/checkout"]
    lost = experiment["steady_state_hypothesis"]["probes"][1]["provider"]
    assert lost["arguments"]["ledger_path"] == str((folder / "orders.ledger").resolve())
    steps = {step["name"]: step["provider"] for step in experiment["method"]}
    crash = steps["crash-the-primary"]["arguments"]
    assert crash[0].endswith("drlab/dr_activity.py")
    assert crash[1:] == ["stop", "lab-pg-primary", "kill"]
    assert steps["orders-app-writes-to-the-standby"]["arguments"][2] == orders_app.url
    hold = steps["hold-for-the-load"]["arguments"]
    assert hold[0].endswith("perflab/shop_activity.py")


def test_the_lab_resets_the_pair_and_connects_the_shop_before_the_run_and_puts_both_back_after(
    lab, shop, pair
):
    run = asyncio.run(run_lesson(lab))
    assert run["status"] == "completed", run["explanation"]
    # The pair is reset before and after the run.
    assert pair.calls() == PAIR_RESET * 2
    assert shop.builds() == [
        {"build": "1.0.0", "downstream": True},
        {"build": "1.0.0"},
    ]
    assert shop.calls_orders is False
    events = [event["message"] for event in run["events"]]
    assert (
        "Before the run: the orders app takes orders, and the shop calls it for "
        "each checkout."
    ) in events
    assert (
        "After the run: the shop works alone again, and the pair is a primary and "
        "a standby."
    ) in events


def test_a_run_keeps_the_rto_the_rpo_the_windows_and_what_the_outage_cost_the_slo(
    lab,
):
    run = asyncio.run(run_lesson(lab))
    assert run["native_status"] == "completed"
    assert run["recovery"] == {
        "rto_target_s": 30,
        "rto_measured_s": 10.86155308,
        "rpo_target_s": 5,
        "rpo_measured_s": 0.3,
    }
    assert [(item["id"], item["state"]) for item in run["objectives"]] == [
        ("rpo", "met"),
        ("back-to-normal", "met"),
        ("rto", "met"),
    ]
    assert run["misses"] == []
    assert len(run["windows"]) == 30
    assert sum(window["in_outage"] for window in run["windows"]) == 7
    assert run["load"]["error_rate"] == pytest.approx(0.168, abs=0.001)
    slo = run["slo"]
    assert slo["id"] == "lab-checkout-availability"
    assert slo["budget_words"] == (
        "The outage cost 0.08 % of the error budget of 30 days: 10.9 s of the 216 "
        "minutes of full outage that a target of 99.5 % allows."
    )
    assert slo["rts"]["met"] is False
    assert slo["rts_words"].endswith(
        "so it does not cross the duration threshold: the team would have 1 h 55 "
        "min left to act."
    )
    assert [check["passed"] for check in run["checks"]] == [True] * 12
    assert run["timeline"][0] == {
        "at_s": 0.0,
        "step": "write-under-load",
        "took_s": 15.1,
    }
    assert run["auditor"].startswith("An auditor reads a failover under load")
    assert run["explanation"].startswith("Every check of the lesson passed.")


@pytest.mark.parametrize("choice,right", [(1, True), (0, False)])
def test_the_prediction_comes_with_the_start_and_is_judged_when_the_run_ends(
    lab, choice, right
):
    async def started_then_finished():
        await lab.initialize()
        started = await lab.start(LESSON, choice=choice)
        assert set(started["prediction"]) == {"choice", "chosen"}
        return await finished(lab, started["id"])

    prediction = asyncio.run(started_then_finished())["prediction"]
    assert prediction["right"] is right
    assert prediction["answer"] == "A small part, well under 1 %"
    assert prediction["explain"].startswith("Every checkout that failed counts")


def test_a_choice_the_question_does_not_have_is_refused(lab):
    with pytest.raises(ValueError, match="The question has no choice 3."):
        asyncio.run(lab.start(LESSON, choice=3))


def test_a_lab_with_no_password_of_the_pair_starts_no_run(
    tmp_path, shop, pair, orders_app, fake_tumult
):
    def missing() -> str:
        raise RuntimeError("The DR lab has no password of the pair.")

    lab = make_lab(tmp_path, shop, pair, orders_app, fake_tumult, password=missing)
    with pytest.raises(RuntimeError, match="no password"):
        asyncio.run(lab.start(LESSON, choice=1))
    assert lab.slot.holder is None


def test_a_shop_that_does_not_call_the_orders_app_stops_the_run_before_tumult(
    lab, shop, pair
):
    shop.obeys = False
    run = asyncio.run(run_lesson(lab))
    assert run["status"] == "failed"
    assert run["explanation"].startswith(
        "Before the run, the shop did not call the orders app within 0.5 s: it "
        "does not call the orders app yet."
    )
    assert not (lab.data_dir / run["id"] / "args").exists()
    # The shop and the pair are put back all the same.
    assert shop.builds()[-1] == {"build": "1.0.0"}
    assert len(pair.calls()) == 6


def test_an_orders_app_that_takes_no_orders_stops_the_run_before_tumult(
    lab, orders_app
):
    orders_app.status = 503
    run = asyncio.run(run_lesson(lab))
    assert run["status"] == "failed"
    assert run["explanation"].startswith(
        "Before the run, the orders app took no orders within 0.5 s: connection "
        "refused."
    )
    assert not (lab.data_dir / run["id"] / "args").exists()


def test_a_reset_of_the_pair_that_fails_after_the_run_says_to_reset_the_lab(lab, pair):
    async def run_then_refuse():
        await lab.initialize()
        started = await lab.start(LESSON, choice=1)
        # The before hooks went through; the start after the run is refused.
        for _ in range(100):
            if len(pair.calls()) >= 3:
                break
            await asyncio.sleep(0.02)
        pair.refuse.add(("lab-pg-primary", "/start"))
        return await finished(lab, started["id"])

    run = asyncio.run(run_then_refuse())
    assert run["status"] == "failed"
    assert run["explanation"] == (
        "After the run, lab-pg-primary answered /start with HTTP 500. " + RESET_HINT
    )


def test_a_shop_that_does_not_work_alone_after_the_run_says_to_reset_the_lab(lab, shop):
    async def run_then_stick():
        await lab.initialize()
        started = await lab.start(LESSON, choice=1)
        for _ in range(100):
            if shop.calls_orders:
                break
            await asyncio.sleep(0.02)
        shop.obeys = False
        return await finished(lab, started["id"])

    run = asyncio.run(run_then_stick())
    assert run["status"] == "failed"
    assert run["explanation"] == (
        "After the run, the shop did not come back alone within 0.5 s: it still "
        "calls the orders app. " + RESET_HINT
    )


def test_a_check_that_fails_fails_the_lesson_and_names_its_fact(lab, fake_tumult):
    text = PAYDAY.read_text()
    assert text.count("criterion_met: false") == 1
    text = text.replace("criterion_met: false", "criterion_met: true")
    journal_of(fake_tumult, text)
    run = asyncio.run(run_lesson(lab))
    assert run["status"] == "failed"
    assert run["explanation"] == (
        "1 of 12 checks failed: slo.lab-checkout-availability.rts_met. Read the "
        "RTO, the windows and the SLO, then run the lesson again."
    )
    # The answer comes with the numbers, also of a run that failed a check.
    assert run["prediction"]["right"] is True


def test_a_run_that_leaves_no_journal_keeps_the_answer_back(lab, fake_tumult):
    act(fake_tumult, "no-journal")
    run = asyncio.run(run_lesson(lab))
    assert run["status"] == "failed"
    assert run["explanation"] == (
        "The run left no Tumult journal, so no check of the lesson can pass."
    )
    assert "right" not in run["prediction"]


def test_a_stopped_run_puts_the_shop_and_the_pair_back(lab, shop, pair, fake_tumult):
    act(fake_tumult, "hang")

    async def start_then_stop():
        await lab.initialize()
        started = await lab.start(LESSON, choice=1)
        for _ in range(200):
            if (lab.data_dir / started["id"] / "args").exists():
                break
            await asyncio.sleep(0.02)
        return await lab.stop(started["id"])

    run = asyncio.run(start_then_stop())
    assert run["status"] == "stopped"
    assert run["explanation"].startswith("Stopped by the learner.")
    assert shop.builds()[-1] == {"build": "1.0.0"}
    assert len(pair.calls()) == 6
    assert lab.slot.holder is None


def test_the_lab_lists_its_lesson_with_its_plan_and_never_its_answer(lab):
    [scenario] = lab.scenarios()
    assert scenario["id"] == LESSON
    assert (scenario["users"], scenario["seconds"], scenario["window_s"]) == (4, 60, 2)
    assert (scenario["rto_target_s"], scenario["rpo_target_s"]) == (30, 5)
    assert scenario["slo"] == {
        "id": "lab-checkout-availability",
        "target": 0.995,
        "window_days": 30,
    }
    assert scenario["steps"] == [
        "write-under-load",
        "crash-the-primary",
        "orders-app-lost-the-primary",
        "promote-the-standby",
        "orders-app-writes-to-the-standby",
        "hold-for-the-load",
    ]
    assert set(scenario["predict"]) == {"prompt", "choices"}
    assert scenario["dr_url"] is None
    assert "answer" not in json.dumps(scenario["predict"])


def test_the_targets_say_why_a_lesson_cannot_run(lab, shop, pair, orders_app):
    ready = asyncio.run(lab.targets_now())
    assert ready["healthy"] is True
    assert ready["shop"] == {
        "answers": True,
        "build": "1.0.0",
        "calls_orders": False,
        "downstream": None,
    }
    assert ready["orders"]["server"] == "lab-pg-primary:5432"
    orders_app.status = 503
    assert asyncio.run(lab.targets_now())["reason"] == (
        "The orders app takes no orders: connection refused."
    )
    pair.status["lab-pg-primary"]["takes_writes"] = False
    pair.status["lab-pg-primary"]["state"] = "stopped"
    assert asyncio.run(lab.targets_now())["reason"] == (
        "The primary takes no writes: it is stopped."
    )
    shop.down = True
    shop_now = asyncio.run(lab.targets_now())
    assert shop_now["reason"].startswith("The shop does not answer:")
    assert asyncio.run(lab.health())["target"] is False


def test_a_target_that_does_not_answer_reads_unknown(
    tmp_path, shop, pair, orders_app, fake_tumult
):
    lab = make_lab(
        tmp_path,
        shop,
        pair,
        orders_app,
        fake_tumult,
        orders_url="http://127.0.0.1:1",
        primary_url="http://127.0.0.1:1",
    )
    now = asyncio.run(lab.targets_now())
    assert now["primary"]["state"] == "unknown"
    assert now["primary"]["error"].startswith("no answer")
    assert now["orders"]["takes_orders"] is False
    pair.refuse.add(("lab-pg-standby", "/status"))
    assert asyncio.run(lab.targets_now())["standby"] == {
        "state": "unknown",
        "error": "the control program answered HTTP 500",
    }


def test_a_target_that_answers_no_json_object_reads_unknown(
    tmp_path, shop, pair, fake_tumult
):
    listing = Server(lambda handler, body: (200, ["not", "an", "object"]))
    try:
        lab = make_lab(tmp_path, shop, pair, listing, fake_tumult)
        orders = asyncio.run(lab.targets_now())["orders"]
    finally:
        listing.close()
    assert orders == {
        "takes_orders": False,
        "error": "the answer is not a JSON object",
    }


def test_a_run_finds_the_plugins_of_the_image(lab, monkeypatch, tmp_path):
    monkeypatch.setenv("TUMULT_PLUGIN_PATH", str(tmp_path / "plugins"))
    run = asyncio.run(run_lesson(lab))
    env = json.loads((lab.data_dir / run["id"] / "env").read_text())
    assert env["TUMULT_PLUGIN_PATH"] == str(tmp_path / "plugins")


def test_a_restart_marks_a_run_it_cut_short_and_says_to_reset(lab, fake_tumult):
    act(fake_tumult, "hang")

    async def start_then_restart():
        await lab.initialize()
        started = await lab.start(LESSON, choice=1)
        await asyncio.sleep(0.2)
        record = lab._records[started["id"]]
        record["status"] = "running"
        lab._task.cancel()
        again = ResilienceLab(
            data_dir=lab.data_dir,
            shop_url=lab.shop_url,
            orders_url=lab.orders_url,
            primary_url=lab.targets["lab-pg-primary"].url,
            standby_url=lab.targets["lab-pg-standby"].url,
            control_token=TOKEN,
            tumult_bin=lab.tumult_bin,
            password=lambda: PASSWORD,
        )
        return again, started["id"]

    again, run_id = asyncio.run(start_then_restart())
    asyncio.run(again.initialize())
    run = asyncio.run(again.get(run_id))
    assert run["status"] == "interrupted"
    assert run["events"][-1]["message"].endswith(
        "press Reset the lab or run make lab-reset LAB=resilience."
    )


@pytest.mark.parametrize(
    "setting,value",
    [
        ("shop_url", "https://shop:5000"),
        ("shop_url", "http://shop:5000/checkout"),
        ("orders_url", "http://elsewhere:8080"),
        ("primary_url", "http://lab-pg-standby:8008"),
        ("standby_url", "http://user@lab-pg-standby:8008"),
    ],
)
def test_an_address_outside_the_stack_is_refused(
    tmp_path, shop, pair, orders_app, fake_tumult, setting, value
):
    with pytest.raises(ValueError, match="must be the address in the stack"):
        make_lab(tmp_path, shop, pair, orders_app, fake_tumult, **{setting: value})

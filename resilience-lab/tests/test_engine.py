"""The run of a resilience lesson: the pair reset and the shop in downstream
mode first, or the fault of the payment provider ended and the shop paying
there, Tumult with the values of the lab, the judgement of its journal, and
the targets put back after it, with a stub shop, a stub pair, a stub orders
app, a stub payment provider and a fake Tumult."""

import asyncio
import json
import re
from pathlib import Path

import pytest
from conftest import PASSWORD, PAYDAY, TOKEN, Server, act, journal_of

from labkit.journal_reader import read_toon
from labkit.kronika import Kronika
from labkit.runs import target_host
from perflab.engine import SLO_FILE
from reslab.engine import RESET_HINT, ResilienceLab

LESSON = "payday-failover"
SLOW_LESSON = "slow-third-party"
FALLBACK_LESSON = "timeout-and-fallback"
GAMEDAY_LESSON = "the-gameday"
EVIDENCE_LESSON = "read-the-evidence"
BUDGET_LESSON = "budget-to-evidence"
# The calls that reset the pair, in order: the standby stops first, so two
# servers never take writes at once.
PAIR_RESET = [
    ("lab-pg-standby", "/stop", {"mode": "fast"}),
    ("lab-pg-primary", "/start", {}),
    ("lab-pg-standby", "/reset", {}),
]


def make_lab(tmp_path: Path, shop, pair, orders, tumult: Path, payment, **options):
    settings = {
        "data_dir": tmp_path / "data",
        "shop_url": shop.url,
        "orders_url": orders.url,
        "primary_url": pair.url("lab-pg-primary"),
        "standby_url": pair.url("lab-pg-standby"),
        "payment_url": payment.url,
        "control_token": TOKEN,
        "tumult_bin": str(tumult),
        "password": lambda: PASSWORD,
        "oha_bin": "/opt/oha",
        "wait_s": 0.5,
        **options,
    }
    return ResilienceLab(**settings)


def allowed_hosts(folder: Path) -> list[str]:
    """The hosts the lab let the run in `folder` send its token to, from the
    calls of `tumult tools allow-host` the stand-in kept."""
    calls = [json.loads(line) for line in (folder / "allowed").read_text().splitlines()]
    assert all(call[:2] == ["tools", "allow-host"] for call in calls)
    assert all(
        call[3:] == ["--policy", str(folder / ".tumult/tools.toon")] for call in calls
    )
    return [call[2] for call in calls]


async def finished(lab: ResilienceLab, run_id: str) -> dict:
    for _ in range(400):
        run = await lab.get(run_id)
        if run and run["status"] not in {"running", "stopping", "finalizing"}:
            return run
        await asyncio.sleep(0.05)
    raise AssertionError("the run did not end")


async def run_lesson(
    lab: ResilienceLab, choice: int | None = 1, lesson: str = LESSON
) -> dict:
    await lab.initialize()
    started = await lab.start(lesson, choice=choice)
    return await finished(lab, started["id"])


async def run_after_payday(lab: ResilienceLab, lesson: str, choice: int = 1) -> dict:
    """Run Payday failover first, as a learner does, then `lesson`."""
    payday = await run_lesson(lab)
    assert payday["status"] == "completed", payday["explanation"]
    started = await lab.start(lesson, choice=choice)
    return await finished(lab, started["id"])


@pytest.fixture
def lab(tmp_path, shop, pair, orders_app, fake_tumult, payment):
    return make_lab(tmp_path, shop, pair, orders_app, fake_tumult, payment)


def test_a_lesson_runs_tumult_with_its_slo_and_the_values_of_the_lab(
    lab, shop, orders_app, pair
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
    # Tumult refuses a ledger outside this folder.
    assert env["TUMULT_FILES_DIR"] == str(lab.data_dir.resolve())
    text = (folder / "experiment.toon").read_text()
    # Only the control token is left: Tumult fills it from the environment.
    assert set(re.findall(r"\$\{[^}]*\}", text)) == {"${secrets.lab.control_token}"}
    assert PASSWORD not in text and TOKEN not in text
    experiment = read_toon(text)
    assert experiment["load"]["script"] == shop.url + "/checkout"
    checkout = experiment["steady_state_hypothesis"]["probes"][0]["provider"]
    assert checkout["plugin"] == "tumult-http"
    assert checkout["arguments"]["url"] == shop.url + "/checkout"
    lost = experiment["steady_state_hypothesis"]["probes"][1]["provider"]
    assert lost["arguments"]["ledger_path"] == str((folder / "orders.ledger").resolve())
    steps = {step["name"]: step["provider"] for step in experiment["method"]}
    crash = steps["crash-the-primary"]
    assert (crash["plugin"], crash["function"]) == ("tumult-http", "send")
    assert crash["arguments"]["url"] == pair.url("lab-pg-primary") + "/stop"
    assert crash["arguments"]["json"] == {"mode": "kill"}
    writes = steps["orders-app-writes-to-the-standby"]["arguments"]
    assert writes["url"] == orders_app.url + "/health"
    # The run may send the token to the targets of the lab alone.
    targets = (
        shop.url,
        lab.payment_url,
        *(pair.url(name) for name in ("lab-pg-primary", "lab-pg-standby")),
    )
    assert allowed_hosts(folder) == sorted({target_host(url) for url in targets})
    hold = steps["hold-for-the-load"]
    assert (hold["plugin"], hold["arguments"]) == ("tumult-hold", {"seconds": 40})


def test_each_run_is_checked_against_the_slo_of_the_shop(lab):
    run = asyncio.run(run_lesson(lab))
    assert run["status"] == "completed", run["explanation"]
    folder = lab.data_dir / run["id"]
    assert json.loads((folder / "slo-args").read_text()) == [
        "slo",
        "check",
        str(SLO_FILE),
        "--journal",
        str(folder / "journal.toon"),
    ]
    check = run["slo_check"]
    assert (check["slo"], check["result"]) == ("lab-checkout-availability", "missed")
    assert (check["good"], check["valid"]) == (52, 62)


def test_a_slow_third_party_that_fails_no_checkout_keeps_the_slo_of_the_shop(lab):
    run = asyncio.run(run_after_payday(lab, SLOW_LESSON))
    assert run["status"] == "completed", run["explanation"]
    assert run["slo_check"]["result"] == "met"
    assert run["slo_check"]["words"] == (
        "Met by this run: 24 of 24 samples of checkout were good (100 %), at or "
        "above the target of 99.5 %."
    )


def test_the_gameday_says_where_to_read_what_each_run_cost_the_slo(lab, fake_tumult):
    async def day() -> dict:
        await run_lesson(lab)
        for lesson in (SLOW_LESSON, FALLBACK_LESSON):
            await finished(lab, (await lab.start(lesson, choice=1))["id"])
        started = await lab.start(GAMEDAY_LESSON, choice=0)
        return await finished(lab, started["id"])

    run = asyncio.run(day())
    assert run["status"] == "completed", run["explanation"]
    assert not (lab.data_dir / run["id"] / "slo-args").exists()
    assert run["slo_check"]["result"] is None
    assert run["slo_check"]["words"] == (
        "The check did not run: tumult slo check reads the journal of one run, "
        "and a GameDay journal holds many. Open each run of the day in Krönika: "
        "its panel SLO budget says what the run cost the SLO."
    )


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
    tmp_path, shop, pair, orders_app, fake_tumult, payment
):
    def missing() -> str:
        raise RuntimeError("The DR lab has no password of the pair.")

    lab = make_lab(
        tmp_path, shop, pair, orders_app, fake_tumult, payment, password=missing
    )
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


async def in_the_put_back(lab: ResilienceLab, shop) -> dict:
    """Start Payday failover with a shop that keeps calling the orders app,
    and wait until the lab asked it to work alone again."""
    await lab.initialize()
    started = await lab.start(LESSON, choice=1)
    for _ in range(200):
        if shop.calls_orders:
            break
        await asyncio.sleep(0.02)
    shop.obeys = False
    for _ in range(400):
        if shop.builds()[-1:] == [{"build": "1.0.0"}]:
            return started
        await asyncio.sleep(0.02)
    raise AssertionError("the run did not reach its after hooks")


def test_a_stop_while_the_lab_puts_the_targets_back_waits_for_it(
    tmp_path, shop, pair, orders_app, fake_tumult, payment
):
    lab = make_lab(tmp_path, shop, pair, orders_app, fake_tumult, payment, wait_s=1.0)

    async def stop_in_the_put_back() -> tuple[str, dict | None]:
        started = await in_the_put_back(lab, shop)
        status = (await lab.get(started["id"]))["status"]
        return status, await lab.stop(started["id"])

    status, run = asyncio.run(stop_in_the_put_back())
    # Tumult had ended, so the stop waits for the lab to check the shop.
    assert status == "finalizing"
    assert run["status"] == "failed"
    assert run["explanation"] == (
        "After the run, the shop did not come back alone within 1 s: it still "
        "calls the orders app. " + RESET_HINT
    )
    assert lab.slot.holder is None


def test_a_cancel_that_lands_while_the_lab_puts_the_targets_back_fails_the_run(
    tmp_path, shop, pair, orders_app, fake_tumult, payment
):
    lab = make_lab(tmp_path, shop, pair, orders_app, fake_tumult, payment, wait_s=5.0)

    async def cancel_in_the_put_back() -> dict | None:
        started = await in_the_put_back(lab, shop)
        task = lab._task
        task.cancel()
        with pytest.raises(asyncio.CancelledError):
            await task
        return await lab.get(started["id"])

    run = asyncio.run(cancel_in_the_put_back())
    assert run["status"] == "failed"
    assert run["explanation"] == (
        "The lab stopped before it put the targets back. " + RESET_HINT
    )
    assert lab.slot.holder is None


def test_the_lab_lists_its_lesson_with_its_plan_and_never_its_answer(lab):
    scenario, *others = lab.scenarios()
    assert [item["id"] for item in others] == [
        SLOW_LESSON,
        FALLBACK_LESSON,
        GAMEDAY_LESSON,
        BUDGET_LESSON,
    ]
    assert scenario["id"] == LESSON
    assert scenario["kind"] == "dr"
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
    # The last lesson runs nothing, so it has no plan.
    assert EVIDENCE_LESSON not in lab.plans


def test_a_lesson_that_reads_starts_no_run(lab, fake_tumult):
    asyncio.run(lab.initialize())
    with pytest.raises(ValueError) as refused:
        asyncio.run(lab.start(EVIDENCE_LESSON, choice=0))
    assert str(refused.value) == (
        'The lesson "Read the evidence" runs nothing: read the pages of Krönika '
        "it names, then answer its questions."
    )
    assert not (fake_tumult.parent / "args").exists()
    assert lab.slot.holder is None


def test_the_targets_say_why_a_lesson_cannot_run(lab, shop, pair, orders_app, payment):
    ready = asyncio.run(lab.targets_now())
    assert ready["healthy"] is True
    assert ready["shop"] == {
        "answers": True,
        "build": "1.0.0",
        "calls_orders": False,
        "calls_payment": False,
        "downstream": None,
    }
    assert ready["orders"]["server"] == "lab-pg-primary:5432"
    assert ready["payment"] == {"answers": True, "fault": None}
    payment.down = True
    assert asyncio.run(lab.targets_now())["reason"] == (
        "The payment provider does not answer: it answered HTTP 503."
    )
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
    tmp_path, shop, pair, orders_app, fake_tumult, payment
):
    lab = make_lab(
        tmp_path,
        shop,
        pair,
        orders_app,
        fake_tumult,
        payment,
        orders_url="http://127.0.0.1:1",
        primary_url="http://127.0.0.1:1",
        payment_url="http://127.0.0.1:1",
    )
    now = asyncio.run(lab.targets_now())
    assert now["primary"]["state"] == "unknown"
    assert now["primary"]["error"].startswith("no answer")
    assert now["orders"]["takes_orders"] is False
    assert now["payment"]["answers"] is False
    assert now["payment"]["error"].startswith("no answer")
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
        lab = make_lab(tmp_path, shop, pair, listing, fake_tumult, listing)
        now = asyncio.run(lab.targets_now())
    finally:
        listing.close()
    assert now["orders"] == {
        "takes_orders": False,
        "error": "the answer is not a JSON object",
    }
    assert now["payment"] == {
        "answers": False,
        "error": "the answer is not a JSON object",
    }


def test_a_run_gets_no_plugin_folder(lab, monkeypatch, tmp_path):
    # Tumult reads no plugin folder and warns when the variable is set.
    monkeypatch.setenv("TUMULT_PLUGIN_PATH", str(tmp_path / "plugins"))
    run = asyncio.run(run_lesson(lab))
    env = json.loads((lab.data_dir / run["id"] / "env").read_text())
    assert "TUMULT_PLUGIN_PATH" not in env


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
            payment_url=lab.payment_url,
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
        ("payment_url", "http://shop:5000"),
        ("payment_url", "http://chaos-target:5000/work"),
    ],
)
def test_an_address_outside_the_stack_is_refused(
    tmp_path, shop, pair, orders_app, fake_tumult, payment, setting, value
):
    with pytest.raises(ValueError, match="must be the address in the stack"):
        make_lab(
            tmp_path, shop, pair, orders_app, fake_tumult, payment, **{setting: value}
        )


def test_the_payment_provider_is_the_teaching_api_of_the_chaos_lab(
    tmp_path, shop, pair, orders_app, fake_tumult, payment
):
    lab = make_lab(
        tmp_path,
        shop,
        pair,
        orders_app,
        fake_tumult,
        payment,
        payment_url="http://chaos-target:5000/",
    )
    assert lab.payment_url == "http://chaos-target:5000"
    assert lab.targets["chaos-target"].url == "http://chaos-target:5000"


def test_a_slow_third_party_ends_the_fault_and_has_the_shop_pay_then_puts_both_back(
    lab, shop, pair, payment
):
    run = asyncio.run(run_after_payday(lab, SLOW_LESSON))
    assert run["status"] == "completed", run["explanation"]
    # Payday failover reset the pair; this lesson leaves the pair alone.
    assert len(pair.calls()) == 6
    assert shop.builds()[2:] == [
        {"build": "1.0.0", "downstream": "payment"},
        {"build": "1.0.0"},
    ]
    assert payment.calls() == [("/reset", {}), ("/reset", {})]
    assert (shop.calls_payment, payment.fault) == (False, None)
    events = [event["message"] for event in run["events"]]
    assert (
        "Before the run: the payment provider answers, and the shop pays there "
        "for each checkout."
    ) in events
    assert (
        "After the run: the shop works alone again, and the payment provider has "
        "no fault."
    ) in events


def test_a_slow_third_party_runs_tumult_with_the_values_of_the_lab_and_no_slo(
    lab, shop, payment
):
    run = asyncio.run(run_after_payday(lab, SLOW_LESSON))
    folder = lab.data_dir / run["id"]
    args = json.loads((folder / "args").read_text())
    assert "--slo" not in args
    assert args[-1] == "--no-ingest"
    text = (folder / "experiment.toon").read_text()
    assert "${secrets.lab.control_token}" in text and TOKEN not in text
    steps = {step["name"]: step["provider"] for step in read_toon(text)["method"]}
    slow = steps["slow-payments"]["arguments"]
    assert (slow["url"], slow["json"]) == (
        payment.url + "/fault",
        {"fault": "latency", "duration_s": 15},
    )
    assert steps["how-the-shop-paid"]["arguments"]["url"] == shop.url + "/health"
    env = json.loads((folder / "env").read_text())
    assert env["LAB_CONTROL_TOKEN"] == TOKEN


def test_a_slow_third_party_keeps_the_load_the_promises_and_no_rto(lab):
    run = asyncio.run(run_after_payday(lab, SLOW_LESSON))
    assert run["native_status"] == "deviated"
    assert run["rto_target_s"] is None
    assert run["slo"] is None
    assert run["load"]["p95_ms"] > 100
    assert run["load"]["error_rate"] == 0
    assert [(item["id"], item["state"]) for item in run["objectives"]] == [
        ("p95-at-most-50ms", "breached"),
        ("no-errors", "met"),
    ]
    [missed] = run["misses"]
    assert missed.startswith("p95 of the checkout: ")
    assert missed.endswith(" ms, and the promise is at most 50 ms.")
    assert not any(window["in_outage"] for window in run["windows"])
    assert [check["passed"] for check in run["checks"]] == [True] * 6
    assert run["explanation"].startswith("Every check of the lesson passed.")
    assert "p95 of each window" in run["explanation"]
    assert run["auditor"].startswith("An auditor reads a test of a slow ICT third")


def test_the_fallback_lesson_runs_build_1_5_0_and_keeps_the_p95_near_the_baseline(
    lab, shop
):
    async def three_lessons():
        await run_after_payday(lab, SLOW_LESSON)
        started = await lab.start(FALLBACK_LESSON, choice=2)
        return await finished(lab, started["id"])

    run = asyncio.run(three_lessons())
    assert run["status"] == "completed", run["explanation"]
    assert shop.builds()[-2:] == [
        {"build": "1.5.0", "downstream": "payment"},
        {"build": "1.0.0"},
    ]
    assert run["native_status"] == "completed"
    assert run["load"]["p95_ms"] <= 33
    assert run["misses"] == []
    assert run["prediction"]["right"] is True


def test_a_shop_that_does_not_pay_at_the_provider_stops_the_run_before_tumult(
    lab, shop, payment
):
    async def payday_then_disobey():
        await run_lesson(lab)
        shop.obeys = False
        started = await lab.start(SLOW_LESSON, choice=1)
        return await finished(lab, started["id"])

    run = asyncio.run(payday_then_disobey())
    assert run["status"] == "failed"
    assert run["explanation"].startswith(
        "Before the run, the shop did not call the payment provider within 0.5 s: "
        "it does not call the payment provider yet."
    )
    assert not (lab.data_dir / run["id"] / "args").exists()
    # The shop and the provider are put back all the same.
    assert shop.builds()[-1] == {"build": "1.0.0"}
    assert payment.calls()[-1] == ("/reset", {})


def test_a_payment_provider_that_does_not_answer_stops_the_run_before_tumult(
    lab, payment
):
    async def payday_then_down():
        await run_lesson(lab)
        payment.down = True
        started = await lab.start(SLOW_LESSON, choice=1)
        return await finished(lab, started["id"])

    run = asyncio.run(payday_then_down())
    assert run["status"] == "failed"
    assert not (lab.data_dir / run["id"] / "args").exists()
    # The reset after the run fails too, so the lab says to reset the lab.
    assert run["explanation"] == (
        "After the run, chaos-target answered /reset with HTTP 503. " + RESET_HINT
    )


def test_a_shop_that_still_pays_at_the_provider_after_the_run_says_to_reset(
    lab, shop, fake_tumult
):
    async def payday_then_stick():
        await run_lesson(lab)
        act(fake_tumult, "hang")
        started = await lab.start(SLOW_LESSON, choice=1)
        for _ in range(200):
            if (lab.data_dir / started["id"] / "args").exists():
                break
            await asyncio.sleep(0.02)
        shop.obeys = False
        return await lab.stop(started["id"])

    run = asyncio.run(payday_then_stick())
    assert run["status"] == "failed"
    assert run["explanation"] == (
        "After the run, the shop did not come back alone within 0.5 s: it still "
        "calls the payment provider. " + RESET_HINT
    )


def test_a_stopped_slow_third_party_ends_the_fault_and_puts_the_shop_back(
    lab, shop, payment, fake_tumult
):
    async def payday_then_stop():
        await run_lesson(lab)
        act(fake_tumult, "hang")
        started = await lab.start(SLOW_LESSON, choice=1)
        for _ in range(200):
            if (lab.data_dir / started["id"] / "args").exists():
                break
            await asyncio.sleep(0.02)
        payment.fault = "latency"
        return await lab.stop(started["id"])

    run = asyncio.run(payday_then_stop())
    assert run["status"] == "stopped"
    assert run["explanation"] == (
        "Stopped by the learner. The lab has the shop work alone again and ends "
        "the fault of the payment provider."
    )
    assert shop.builds()[-1] == {"build": "1.0.0"}
    assert payment.fault is None
    assert lab.slot.holder is None


def test_the_slow_third_party_lessons_list_their_plan_with_no_rto_and_no_slo(lab):
    plans = {item["id"]: item for item in lab.scenarios()}
    for lesson in (SLOW_LESSON, FALLBACK_LESSON):
        plan = plans[lesson]
        assert plan["kind"] == "chaos"
        assert (plan["users"], plan["seconds"], plan["window_s"]) == (4, 30, 2)
        assert (plan["rto_target_s"], plan["rpo_target_s"], plan["slo"]) == (
            None,
            None,
            None,
        )
        assert plan["objectives"] == [
            {
                "id": "p95-at-most-50ms",
                "metric": "load.latency_p95_ms",
                "operator": "lte",
                "threshold": 50,
            },
            {
                "id": "no-errors",
                "metric": "load.error_rate",
                "operator": "lte",
                "threshold": 0.01,
            },
        ]
        assert plan["dr_url"] is None
    assert plans[SLOW_LESSON]["build"] == "1.0.0"
    assert plans[FALLBACK_LESSON]["build"] == "1.5.0"
    assert plans[LESSON]["build"] == "1.0.0"


def test_a_slow_third_party_says_what_it_does_when_it_starts(lab):
    async def payday_then_start():
        await run_lesson(lab)
        started = await lab.start(SLOW_LESSON, choice=1)
        await finished(lab, started["id"])
        return started

    started = asyncio.run(payday_then_start())
    assert started["events"][0]["message"] == (
        "Starting the lesson A slow third party: 4 users on the checkout for 30 "
        "seconds on build 1.0.0, while the payment provider gets slow. You "
        "predicted: About 420 ms: each checkout waits for the provider."
    )


def test_in_the_stack_only_the_failover_links_to_the_dr_page(
    tmp_path, shop, pair, orders_app, fake_tumult, payment
):
    kronika = Kronika("http://tumultd:4318", tmp_path / "token", "http://localhost:1")
    lab = make_lab(
        tmp_path, shop, pair, orders_app, fake_tumult, payment, kronika=kronika
    )
    links = {
        item["id"]: (item["dr_url"], item["gamedays_url"]) for item in lab.scenarios()
    }
    assert links == {
        LESSON: ("http://localhost:1/dr?target=shop&environment=lab", None),
        SLOW_LESSON: (None, None),
        FALLBACK_LESSON: (None, None),
        GAMEDAY_LESSON: (None, "http://localhost:1/gamedays"),
        BUDGET_LESSON: (None, None),
    }
    alone = make_lab(tmp_path / "alone", shop, pair, orders_app, fake_tumult, payment)
    assert {item["gamedays_url"] for item in alone.scenarios()} == {None}


def test_a_payment_provider_that_keeps_its_fault_stops_the_run_before_tumult(
    lab, payment
):
    async def payday_then_stuck():
        await run_lesson(lab)
        payment.sticky = True
        payment.fault = "latency"
        started = await lab.start(SLOW_LESSON, choice=1)
        return await finished(lab, started["id"])

    run = asyncio.run(payday_then_stuck())
    assert run["status"] == "failed"
    assert run["explanation"] == (
        "Before the run, the payment provider was not ready within 0.5 s: it "
        "still runs the fault latency."
    )
    assert not (lab.data_dir / run["id"] / "args").exists()

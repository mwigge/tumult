"""The run of the lesson The GameDay: the targets reset and the shop set for
the first run, `tumult gameday run` on the files of the day with the values
of the lab and the forecast as the estimate block of the failover, the
judgement of the GameDay journal and the exit code, and the targets put
back after it, with the stubs and the fake Tumult of conftest."""

import asyncio
import json
import re

import pytest
from conftest import PASSWORD, TOKEN, act
from test_engine import finished, make_lab

from labkit.journal_reader import read_toon
from reslab.engine import ResilienceLab

GAMEDAY = "the-gameday"
# The lessons before it, each with its right answer.
BEFORE = (("payday-failover", 1), ("slow-third-party", 1), ("timeout-and-fallback", 2))
PAIR_RESET = [
    ("lab-pg-standby", "/stop", {"mode": "fast"}),
    ("lab-pg-primary", "/start", {}),
    ("lab-pg-standby", "/reset", {}),
]


@pytest.fixture
def lab(tmp_path, shop, pair, orders_app, fake_tumult, payment):
    return make_lab(tmp_path, shop, pair, orders_app, fake_tumult, payment)


async def done_before(lab: ResilienceLab) -> None:
    """Run the three lessons the GameDay needs, as a learner does."""
    await lab.initialize()
    for lesson, choice in BEFORE:
        started = await lab.start(lesson, choice=choice)
        run = await finished(lab, started["id"])
        assert run["status"] == "completed", run["explanation"]


async def run_day(lab: ResilienceLab, choice: int = 0) -> dict:
    started = await lab.start(GAMEDAY, choice=choice)
    return await finished(lab, started["id"])


def day_of(lab: ResilienceLab, choice: int = 0) -> dict:
    async def whole() -> dict:
        await done_before(lab)
        return await run_day(lab, choice)

    return asyncio.run(whole())


def test_the_gameday_runs_tumult_gameday_run_on_the_files_of_the_day(lab, shop):
    run = day_of(lab)
    assert run["status"] == "completed", run["explanation"]
    folder = lab.data_dir / run["id"]
    day = (folder / "gameday.toon").resolve()
    assert json.loads((folder / "args").read_text()) == [
        "gameday",
        "run",
        str(day),
        "--no-ingest",
    ]
    env = json.loads((folder / "env").read_text())
    assert env["TUMULT_PG_PASSWORD"] == env["PGPASSWORD"] == PASSWORD
    assert env["LAB_CONTROL_TOKEN"] == TOKEN
    assert env["TUMULT_OHA_BINARY"] == "/opt/oha"
    names = ("gameday.toon", "gameday-fallback.toon", "gameday-payday.toon")
    texts = {name: (folder / name).read_text() for name in names}
    for name, text in texts.items():
        # Only the control token is left: Tumult fills it from the environment.
        assert set(re.findall(r"\$\{[^}]*\}", text)) <= {
            "${secrets.lab.control_token}"
        }, name
        assert PASSWORD not in text and TOKEN not in text, name
        assert (folder / name).stat().st_mode & 0o777 == 0o600, name
    assert read_toon(texts["gameday.toon"])["load"]["script"] == shop.url + "/checkout"
    fallback = read_toon(texts["gameday-fallback.toon"])
    payday = read_toon(texts["gameday-payday.toon"])
    build = fallback["method"][0]["provider"]["arguments"]
    assert (build["url"], build["json"]) == (
        shop.url + "/admin/build",
        {"build": "1.5.0", "downstream": "payment"},
    )
    # The ledger of the markers is one file of the lab, so the files of the
    # GameDay read the same for each run with the same forecast.
    lost = payday["steady_state_hypothesis"]["probes"][1]["provider"]["arguments"]
    assert lost["ledger_path"] == str(
        (lab.data_dir / "gameday-orders.ledger").resolve()
    )
    assert lab.journal_path(run["id"]) == folder / "gameday.journal.toon"
    assert lab.experiment_path(run["id"]) == folder / "gameday.toon"


def test_the_forecast_is_the_estimate_block_of_the_failover_run(lab):
    run = day_of(lab, choice=1)
    folder = lab.data_dir / run["id"]
    payday = read_toon((folder / "gameday-payday.toon").read_text())
    assert payday["estimate"] == {
        "expected_outcome": "deviated",
        "expected_recovery_s": 45,
        "rationale": "Run sheet forecast: RTO over 30 s, as the load slows the "
        "promote",
    }
    assert "estimate" not in read_toon((folder / "gameday-fallback.toon").read_text())
    assert run["prediction"]["right"] is False


def test_the_same_forecast_writes_the_same_files_of_the_day(lab):
    async def twice() -> tuple[dict, dict, dict]:
        await done_before(lab)
        return (await run_day(lab), await run_day(lab), await run_day(lab, 2))

    first, again, other = asyncio.run(twice())
    names = ("gameday.toon", "gameday-fallback.toon", "gameday-payday.toon")

    def texts(run: dict) -> list[str]:
        return [(lab.data_dir / run["id"] / name).read_text() for name in names]

    assert texts(first) == texts(again)
    assert texts(first)[:2] == texts(other)[:2]
    assert texts(first)[2] != texts(other)[2]


def test_the_gameday_is_judged_on_its_journal_and_its_exit_code(lab):
    run = day_of(lab)
    assert run["native_status"] == "completed"
    assert run["exit_code"] == 0
    day = run["gameday"]
    assert day["passed"] is True and day["exit_follows_score"] is True
    assert day["score"] >= 0.9
    assert 0 < day["load_impact"] < 1
    assert day["words"].endswith("so tumult gameday run exited 0.")
    assert [item["kind"] for item in run["runs"]] == ["chaos", "dr"]
    assert run["runs"][1]["forecast"]["expected_recovery_s"] == 15
    assert run["recovery"]["rto_target_s"] == 30
    assert run["load"]["error_rate"] > 0
    assert {item["run"] for item in run["windows"]} >= {1, 2}
    assert [check["fact"] for check in run["checks"] if not check["passed"]] == []
    assert run["prediction"]["right"] is True
    assert run["explanation"].startswith("Every check of the lesson passed.")


def test_an_exit_code_that_does_not_follow_the_score_fails_the_lesson(lab, fake_tumult):
    async def whole() -> dict:
        await done_before(lab)
        act(fake_tumult, "exit-1")
        return await run_day(lab)

    run = asyncio.run(whole())
    assert run["status"] == "failed"
    assert run["exit_code"] == 1
    assert [check["fact"] for check in run["checks"] if not check["passed"]] == [
        "exit_code"
    ]
    assert run["gameday"]["exit_follows_score"] is False
    assert "and yet tumult gameday run exited 1" in run["gameday"]["words"]


def test_the_lab_resets_and_sets_the_shop_before_the_day_and_puts_back_after(
    lab, shop, pair, payment
):
    async def whole() -> dict:
        await done_before(lab)
        calls = (len(shop.builds()), len(pair.calls()), len(payment.calls()))
        run = await run_day(lab)
        run["before"] = calls
        return run

    run = asyncio.run(whole())
    builds, resets, provider = run["before"]
    assert shop.builds()[builds:] == [
        {"build": "1.5.0", "downstream": "payment"},
        {"build": "1.0.0"},
    ]
    assert pair.calls()[resets:] == PAIR_RESET * 2
    assert [path for path, _ in payment.calls()[provider:]] == ["/reset", "/reset"]
    events = [event["message"] for event in run["events"]]
    assert (
        "Before the run: the orders app takes orders, the payment provider has "
        "no fault, and the shop runs build 1.5.0 for the first run of the GameDay."
    ) in events
    assert (
        "After the run: the shop works alone again, the payment provider has no "
        "fault, and the pair is a primary and a standby."
    ) in events


def test_a_stopped_gameday_puts_the_targets_back(lab, shop, pair, fake_tumult):
    async def whole() -> dict:
        await done_before(lab)
        act(fake_tumult, "hang")
        started = await lab.start(GAMEDAY, choice=0)
        for _ in range(200):
            if (lab.data_dir / started["id"] / "args").exists():
                break
            await asyncio.sleep(0.02)
        return await lab.stop(started["id"])

    run = asyncio.run(whole())
    assert run["status"] == "stopped"
    assert run["explanation"] == (
        "Stopped by the learner. Tumult stops the GameDay, and the lab has the "
        "shop work alone again, ends the fault of the payment provider and "
        "resets the pair."
    )
    assert shop.builds()[-1] == {"build": "1.0.0"}
    assert pair.calls()[-3:] == PAIR_RESET
    assert lab.slot.holder is None


def test_the_gameday_lists_its_run_sheet_and_never_its_forecasts(lab):
    plan = {item["id"]: item for item in lab.scenarios()}[GAMEDAY]
    assert plan["kind"] == "gameday"
    assert [run["title"] for run in plan["runs"]] == [
        "lab resilience gameday a slow third party on build 1.5.0",
        "lab resilience gameday payday failover of the checkout",
    ]
    assert "forecast" not in plan
    assert "expected_outcome" not in json.dumps(plan)
    assert set(plan["predict"]) == {"prompt", "choices"}

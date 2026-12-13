"""The run of a lesson: hooks to the shop, Tumult with oha, and the judgement
of its journal, with a stub shop and a fake Tumult."""

import asyncio
import hashlib
import json
from pathlib import Path

import pytest
from conftest import TOKEN, act

from labkit.journal_reader import read_toon
from labkit.progress import LessonLocked
from labkit.runs import RunSlot
from perflab.engine import (
    PerfLab,
    PredictionRefused,
    load_numbers,
    objective_states,
)


def make_lab(tmp_path: Path, shop, tumult: Path, **options) -> PerfLab:
    return PerfLab(
        data_dir=tmp_path / "data",
        shop_url=shop.url,
        control_token=TOKEN,
        tumult_bin=str(tumult),
        oha_bin="/opt/oha/bin/oha",
        **options,
    )


async def finished(lab: PerfLab, run_id: str) -> dict:
    for _ in range(400):
        run = await lab.get(run_id)
        if run and run["status"] not in {"running", "stopping", "finalizing"}:
            return run
        await asyncio.sleep(0.05)
    raise AssertionError("the run did not end")


async def run_lesson(lab: PerfLab, lesson_id: str) -> dict:
    await lab.initialize()
    started = await lab.start(lesson_id)
    return await finished(lab, started["id"])


def done(lab: PerfLab, *lesson_ids: str) -> None:
    """Mark lessons done, as a completed run of each does."""
    for lesson_id in lesson_ids:
        folder = lab.data_dir / hashlib.sha256(lesson_id.encode()).hexdigest()[:32]
        folder.mkdir()
        record = {
            "id": folder.name,
            "scenario_id": lesson_id,
            "status": "completed",
            "events": [],
            "started_at": "2026-12-13T00:00:00+00:00",
        }
        (folder / "run.json").write_text(json.dumps(record))
    lab._load()


def test_a_lesson_sets_the_build_then_runs_tumult_with_oha_against_the_shop(
    tmp_path, shop, fake_tumult
):
    lab = make_lab(tmp_path, shop, fake_tumult)
    run = asyncio.run(run_lesson(lab, "baseline"))
    assert run["status"] == "completed", run["explanation"]
    # The start of the lab ends any fault; the lesson sets its build.
    assert shop.calls == [("/admin/reset", {}), ("/admin/build", {"build": "1.0.0"})]
    folder = lab.data_dir / run["id"]
    arguments = json.loads((folder / "args").read_text())
    assert arguments == [
        "run",
        str((folder / "experiment.toon").resolve()),
        "--journal-path",
        str((folder / "journal.toon").resolve()),
        "--rollback-strategy",
        "always",
        "--no-ingest",
    ]
    env = json.loads((folder / "env").read_text())
    assert env["TUMULT_OHA_BINARY"] == "/opt/oha/bin/oha"
    assert env["LAB_SHOP_URL"] == shop.url
    assert env["LAB_CONTROL_TOKEN"] == TOKEN
    assert env["HOME"] == str(folder)
    # The experiment the run used loads the shop of the lab.
    experiment = read_toon((folder / "experiment.toon").read_text())
    assert experiment["load"]["script"] == shop.url + "/checkout"
    assert experiment["steady_state_hypothesis"]["probes"][0]["provider"]["arguments"][
        0
    ].endswith("perflab/shop_activity.py")


def test_a_run_keeps_the_numbers_the_objectives_and_the_checks_of_its_journal(
    tmp_path, shop, fake_tumult
):
    lab = make_lab(tmp_path, shop, fake_tumult)
    run = asyncio.run(run_lesson(lab, "baseline"))
    journal = read_toon((lab.data_dir / run["id"] / "journal.toon").read_text())
    load = journal["load_result"]
    assert run["native_status"] == "completed"
    assert run["load"]["requests"] == load["total_requests"]
    assert run["load"]["p95_ms"] == load["latency_p95_ms"]
    assert run["load"]["rps"] == load["throughput_rps"]
    assert len(run["load"]["windows"]) == len(load["samples"])
    assert run["load"]["windows"][0] == {
        "p95_ms": load["samples"][0]["latency_p95_ms"],
        "rps": load["samples"][0]["throughput_rps"],
        "error_rate": load["samples"][0]["error_rate"],
        "users": load["samples"][0]["vus"],
    }
    assert [item["id"] for item in run["objectives"]] == [
        "p95-at-most-50ms",
        "no-errors",
        "at-least-100-rps",
    ]
    assert {item["state"] for item in run["objectives"]} == {"met"}
    assert [check["passed"] for check in run["checks"]] == [True] * 5
    assert run["phase"] == "complete"


def test_a_run_whose_journal_fails_a_check_fails_the_lesson_and_says_which(
    tmp_path, shop, fake_tumult
):
    lab = make_lab(tmp_path, shop, fake_tumult)
    act(fake_tumult, "tail")
    run = asyncio.run(run_lesson(lab, "baseline"))
    assert run["status"] == "failed"
    failed = [check["fact"] for check in run["checks"] if not check["passed"]]
    assert failed == ["status", "objectives.at-least-100-rps"]
    assert run["explanation"].startswith("2 of 5 checks failed")


def test_the_after_hooks_put_the_shop_back_when_tumult_leaves_no_journal(
    tmp_path, shop, fake_tumult
):
    lab = make_lab(tmp_path, shop, fake_tumult)
    done(lab, "baseline")
    act(fake_tumult, "no-journal")
    run = asyncio.run(run_lesson(lab, "tail"))
    assert run["status"] == "failed"
    assert "no Tumult journal" in run["explanation"]
    assert shop.calls == [
        ("/admin/reset", {}),
        ("/admin/build", {"build": "1.1.1"}),
        ("/admin/build", {"build": "1.0.0"}),
    ]


def test_a_failed_before_hook_stops_the_run_before_tumult_starts(
    tmp_path, shop, fake_tumult
):
    lab = make_lab(tmp_path, shop, fake_tumult)
    shop.refuse.add("/admin/build")
    run = asyncio.run(run_lesson(lab, "baseline"))
    assert run["status"] == "failed"
    assert run["explanation"] == (
        "Before the run, shop answered /admin/build with HTTP 500."
    )
    assert not (lab.data_dir / run["id"] / "args").exists()
    assert run["checks"] is None


def test_a_stopped_run_still_ends_the_fault_of_the_shop(tmp_path, shop, fake_tumult):
    lab = make_lab(tmp_path, shop, fake_tumult)
    done(lab, "baseline", "tail", "soak", "saturation")
    act(fake_tumult, "hang")

    async def stop_it() -> dict:
        await lab.initialize()
        run = await lab.start("fault")
        for _ in range(200):
            if (lab.data_dir / run["id"] / "args").exists():
                break
            await asyncio.sleep(0.05)
        return await lab.stop(run["id"])

    run = asyncio.run(stop_it())
    assert run["status"] == "stopped"
    assert shop.paths() == ["/admin/reset", "/admin/build", "/admin/reset"]


def test_a_locked_lesson_does_not_start_and_says_what_to_finish_first(
    tmp_path, shop, fake_tumult
):
    lab = make_lab(tmp_path, shop, fake_tumult)
    with pytest.raises(LessonLocked, match='Finish the lesson "Measure a baseline"'):
        asyncio.run(lab.start("tail"))
    assert shop.calls == []


def test_a_prediction_is_kept_with_the_run_and_judged_once_it_ends(
    tmp_path, shop, fake_tumult
):
    lab = make_lab(tmp_path, shop, fake_tumult)

    async def predict_then_finish() -> tuple[dict, dict]:
        await lab.initialize()
        run = await lab.start("baseline")
        predicted = await lab.predict(run["id"], 1)
        return predicted, await finished(lab, run["id"])

    predicted, run = asyncio.run(predict_then_finish())
    assert predicted["prediction"] == {"choice": 1, "chosen": "About 200"}
    assert run["prediction"] == {
        "choice": 1,
        "chosen": "About 200",
        "answer": "About 200",
        "right": True,
        "explain": lab.book.manifest.lesson("baseline").predict.explain,
    }


def test_a_wrong_prediction_gets_the_answer_and_why(tmp_path, shop, fake_tumult):
    lab = make_lab(tmp_path, shop, fake_tumult)

    async def predict_then_finish() -> dict:
        await lab.initialize()
        run = await lab.start("baseline")
        await lab.predict(run["id"], 2)
        return await finished(lab, run["id"])

    run = asyncio.run(predict_then_finish())
    assert run["prediction"]["right"] is False
    assert run["prediction"]["chosen"] == "About 2000"
    assert run["prediction"]["answer"] == "About 200"


def test_a_prediction_comes_before_the_result_and_only_once(
    tmp_path, shop, fake_tumult
):
    lab = make_lab(tmp_path, shop, fake_tumult)
    act(fake_tumult, "hang")

    async def predict_twice() -> None:
        await lab.initialize()
        run = await lab.start("baseline")
        await lab.predict(run["id"], 0)
        with pytest.raises(PredictionRefused, match="once"):
            await lab.predict(run["id"], 1)
        with pytest.raises(ValueError, match="no choice 3"):
            await lab.predict(run["id"], 3)
        stopped = await lab.stop(run["id"])
        with pytest.raises(PredictionRefused, match="before the result"):
            await lab.predict(stopped["id"], 1)
        with pytest.raises(KeyError):
            await lab.predict("0" * 32, 1)

    asyncio.run(predict_twice())


def test_each_run_lesson_shows_its_plan_and_its_question_without_the_answer(
    tmp_path, shop, fake_tumult
):
    lab = make_lab(tmp_path, shop, fake_tumult)
    scenarios = lab.scenarios()
    assert [item["id"] for item in scenarios] == [
        "baseline",
        "tail",
        "soak",
        "saturation",
        "fault",
    ]
    tail = scenarios[1]
    assert (tail["build"], tail["users"], tail["seconds"]) == ("1.1.1", 4, 30)
    assert tail["predict"] == {
        "prompt": "In build 1.1.1, 1 checkout in 50 takes 400 ms. Which number grows?",
        "choices": ["p50", "p95", "p99"],
    }
    assert tail["objectives"][2] == {
        "id": "p99-at-most-200ms",
        "metric": "load.latency_p99_ms",
        "operator": "lte",
        "threshold": 200,
        "criticality": "blocking",
    }
    assert "answer" not in json.dumps(scenarios)


def test_the_health_of_the_lab_reads_tumult_and_the_build_of_the_shop(
    tmp_path, shop, fake_tumult
):
    lab = make_lab(tmp_path, shop, fake_tumult)
    shop.build = "1.3.0"
    health = asyncio.run(lab.health())
    assert health["tumult"] is True
    assert health["version"] == "tumult 3.1.1"
    assert health["target"] is True
    shop_state = asyncio.run(lab.shop())
    assert shop_state == {
        "healthy": True,
        "build": "1.3.0",
        "workers": 8,
        "workers_available": 8,
        "faults": [],
    }


def test_a_shop_that_does_not_answer_reads_unhealthy(tmp_path, fake_tumult, caplog):
    lab = PerfLab(
        data_dir=tmp_path / "data",
        shop_url="http://127.0.0.1:1",
        control_token=TOKEN,
        tumult_bin=str(fake_tumult),
    )
    # The lab starts all the same, and says the shop took no reset.
    asyncio.run(lab.initialize())
    assert "The shop did not take its reset at start" in caplog.text
    assert asyncio.run(lab.health())["target"] is False
    shop_state = asyncio.run(lab.shop())
    assert shop_state["healthy"] is False
    assert shop_state["reason"].startswith("The shop did not answer")


def test_a_shop_that_answers_no_object_on_health_reads_unhealthy(
    tmp_path, shop, fake_tumult
):
    lab = make_lab(tmp_path, shop, fake_tumult)
    shop.health_answer = ["not", "an", "object"]
    shop_state = asyncio.run(lab.shop())
    assert shop_state["healthy"] is False
    assert shop_state["reason"].endswith("the answer is not a JSON object")


def test_a_failed_after_hook_fails_the_run_and_says_so(tmp_path, shop, fake_tumult):
    lab = make_lab(tmp_path, shop, fake_tumult)
    done(lab, "baseline")
    shop.refuse_bodies.append({"build": "1.0.0"})
    run = asyncio.run(run_lesson(lab, "tail"))
    # The checks of the journal passed; the shop did not get its build back.
    assert all(check["passed"] for check in run["checks"])
    assert run["status"] == "failed"
    assert run["explanation"] == (
        "After the run, shop answered /admin/build with HTTP 500."
    )


def test_a_journal_with_no_load_gives_no_numbers_and_no_objectives():
    assert load_numbers({"status": "aborted", "load_result": None}) is None
    assert objective_states({"status": "aborted"}) == []


@pytest.mark.parametrize(
    "url",
    [
        "http://example.com:5000",
        "https://shop:5000",
        "http://shop:5000/checkout",
        "http://user@shop:5000",
        "shop:5000",
    ],
)
def test_the_lab_loads_only_the_shop_of_the_stack_or_a_loopback_one(
    tmp_path, fake_tumult, url
):
    with pytest.raises(ValueError, match="the shop of the lab"):
        PerfLab(
            data_dir=tmp_path / "data",
            shop_url=url,
            control_token=TOKEN,
            tumult_bin=str(fake_tumult),
        )


def test_the_shell_slot_holds_a_perf_run_for_the_other_labs(
    tmp_path, shop, fake_tumult
):
    slot = RunSlot()
    lab = make_lab(tmp_path, shop, fake_tumult, slot=slot)
    act(fake_tumult, "hang")

    async def hold() -> str | None:
        await lab.initialize()
        run = await lab.start("baseline")
        holder = slot.holder
        await lab.stop(run["id"])
        return holder

    assert asyncio.run(hold()) == "performance lab"
    assert slot.holder is None


def test_a_restart_marks_an_unfinished_run_interrupted(tmp_path, shop, fake_tumult):
    lab = make_lab(tmp_path, shop, fake_tumult)
    folder = lab.data_dir / ("a" * 32)
    folder.mkdir()
    (folder / "run.json").write_text(
        json.dumps(
            {
                "id": folder.name,
                "scenario_id": "baseline",
                "status": "running",
                "events": [],
            }
        )
    )
    again = make_lab(tmp_path, shop, fake_tumult)
    asyncio.run(again.initialize())
    run = asyncio.run(again.get(folder.name))
    assert run["status"] == "interrupted"
    # A restart ends any fault the run left on the shop.
    assert shop.paths() == ["/admin/reset"]

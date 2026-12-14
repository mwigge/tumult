"""The run of a lesson: hooks to the shop, Tumult with oha, and the judgement
of its journal, with a stub shop and a fake Tumult."""

import asyncio
import hashlib
import json
import urllib.request
from pathlib import Path

import pytest
from conftest import TOKEN, act

from labkit.journal_reader import read_toon
from labkit.progress import LessonLocked
from labkit.runs import RunSlot
from perflab.engine import PerfLab, load_numbers, objective_states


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


async def predicted_run(lab: PerfLab, lesson_id: str, choice: int) -> tuple:
    await lab.initialize()
    started = await lab.start(lesson_id, choice=choice)
    return started, await finished(lab, started["id"])


def test_a_prediction_comes_with_the_start_and_is_judged_once_the_run_ends(
    tmp_path, shop, fake_tumult
):
    lab = make_lab(tmp_path, shop, fake_tumult)
    started, run = asyncio.run(predicted_run(lab, "baseline", 1))
    # The run holds the prediction from its first moment: no later call races it.
    assert started["prediction"] == {"choice": 1, "chosen": "About 200"}
    assert run["prediction"] == {
        "choice": 1,
        "chosen": "About 200",
        "answer": "About 200",
        "right": True,
        "explain": lab.book.manifest.lesson("baseline").predict.explain,
    }
    assert run["events"][0]["message"].endswith(" You predicted: About 200.")


def test_a_wrong_prediction_gets_the_answer_and_why(tmp_path, shop, fake_tumult):
    lab = make_lab(tmp_path, shop, fake_tumult)
    _, run = asyncio.run(predicted_run(lab, "baseline", 2))
    assert run["prediction"]["right"] is False
    assert run["prediction"]["chosen"] == "About 2000"
    assert run["prediction"]["answer"] == "About 200"


def test_a_run_that_ends_before_its_numbers_keeps_the_answer_back(
    tmp_path, shop, fake_tumult
):
    # The answer comes with the numbers, so a failed run gives it away not.
    lab = make_lab(tmp_path, shop, fake_tumult)
    shop.refuse.add("/admin/build")
    _, run = asyncio.run(predicted_run(lab, "baseline", 0))
    assert run["status"] == "failed"
    assert run["prediction"] == {"choice": 0, "chosen": "About 20"}


def test_a_choice_the_question_does_not_have_starts_no_run(tmp_path, shop, fake_tumult):
    lab = make_lab(tmp_path, shop, fake_tumult)
    with pytest.raises(ValueError, match="The question has no choice 3."):
        asyncio.run(lab.start("baseline", choice=3))
    assert asyncio.run(lab.list_runs()) == []


def test_a_run_ends_only_once_the_shop_is_back_on_the_build_it_put_back(
    tmp_path, shop, fake_tumult
):
    # A new build is a restart of the shop: it answers the call, then stops
    # listening for a moment. The run waits, so the next lesson finds it.
    lab = make_lab(tmp_path, shop, fake_tumult)
    done(lab, "baseline")
    shop.restart_s = 0.5
    run = asyncio.run(run_lesson(lab, "tail"))
    assert run["status"] == "completed", run["explanation"]
    with urllib.request.urlopen(shop.url + "/health", timeout=1) as answer:
        assert json.loads(answer.read())["build"] == "1.0.0"
    messages = [event["message"] for event in run["events"]]
    assert "After the run: the shop runs build 1.0.0." in messages


def test_tumult_starts_once_the_shop_runs_the_build_of_the_lesson(
    tmp_path, shop, fake_tumult
):
    # The shop answers on its old build until it is back from the restart,
    # so the build of the lesson says the restart is done. A build call for
    # the build the shop runs restarts it too, and then the build cannot
    # tell the shop before the restart from the shop after it.
    lab = make_lab(tmp_path, shop, fake_tumult)
    shop.build = "1.2.0"
    shop.restart_s = 0.5
    run = asyncio.run(run_lesson(lab, "baseline"))
    assert run["status"] == "completed", run["explanation"]
    seen = json.loads((lab.data_dir / run["id"] / "shop").read_text())
    assert seen.get("build") == "1.0.0", seen


def test_a_lesson_waits_for_a_shop_that_is_restarting(tmp_path, shop, fake_tumult):
    lab = make_lab(tmp_path, shop, fake_tumult)
    done(lab, "baseline", "tail")
    asyncio.run(lab.initialize())
    shop.restart_s = 0.5
    # Another lab switched the build just now; the shop is not listening.
    request = urllib.request.Request(
        shop.url + "/admin/build",
        data=json.dumps({"build": "1.1.0"}).encode(),
        headers={"Authorization": "Bearer " + TOKEN},
        method="POST",
    )
    urllib.request.urlopen(request, timeout=1).close()
    run = asyncio.run(run_lesson(lab, "soak"))
    assert run["status"] == "completed", run["explanation"]


def test_a_shop_that_does_not_answer_fails_the_run_before_tumult_starts(
    tmp_path, fake_tumult
):
    lab = PerfLab(
        data_dir=tmp_path / "data",
        shop_url="http://127.0.0.1:1",
        control_token=TOKEN,
        tumult_bin=str(fake_tumult),
        shop_wait_s=0.3,
    )
    run = asyncio.run(run_lesson(lab, "baseline"))
    assert run["status"] == "failed"
    assert run["explanation"].startswith(
        "Before the run, the shop did not answer within 0.3 s: it does not answer ("
    )
    assert not (lab.data_dir / run["id"] / "args").exists()


def test_a_shop_that_does_not_come_back_on_the_build_fails_the_run(
    tmp_path, shop, fake_tumult
):
    lab = make_lab(tmp_path, shop, fake_tumult, shop_wait_s=0.5)
    done(lab, "baseline")
    shop.stuck = True
    run = asyncio.run(run_lesson(lab, "tail"))
    assert run["status"] == "failed"
    assert run["explanation"] == (
        "Before the run, the shop did not come back on build 1.1.1 within 0.5 s: "
        "it runs build 1.0.0."
    )
    assert not (lab.data_dir / run["id"] / "args").exists()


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

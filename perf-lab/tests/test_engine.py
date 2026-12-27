"""The run of a lesson: hooks to the shop, Tumult with oha, and the judgement
of its journal, with a stub shop and a fake Tumult."""

import asyncio
import hashlib
import json
import urllib.request
from pathlib import Path

import pytest
from conftest import JOURNALS, TOKEN, act, perf_act

from labkit.journal_reader import read_toon
from labkit.kronika import Kronika
from labkit.progress import LessonLocked
from labkit.runs import RunSlot
from perflab.engine import (
    SLO_FILE,
    PerfLab,
    load_numbers,
    objective_states,
    perf_answer,
    read_comparison,
    verdict_words,
)

DAEMON_TOKEN = "kro_lab_runner_token_of_the_perf_lab_tests"
DAEMON_URL = "http://127.0.0.1:1"
# The lessons before the one that compares two builds.
EARLIER = ("baseline", "tail", "soak", "saturation", "fault")


def test_each_run_is_checked_against_the_slo_of_the_shop(tmp_path, shop, fake_tumult):
    lab = make_lab(tmp_path, shop, fake_tumult)
    run = asyncio.run(run_lesson(lab, "baseline"))
    folder = lab.data_dir / run["id"]
    assert json.loads((folder / "slo-args").read_text()) == [
        "slo",
        "check",
        str(SLO_FILE),
        "--journal",
        str(folder / "journal.toon"),
    ]
    check = run["slo_check"]
    assert check["slo"] == "lab-checkout-availability"
    # The baseline measures the load with oha, and has no probe that buys.
    assert check["result"] == "nothing_to_judge"
    assert check["words"] == (
        "Nothing to judge: the run has no sample of checkout, the probe the SLO "
        "reads. Its probes: shop-ready. This lesson measures the load with oha "
        "and has no probe that buys, so it says nothing of the SLO; the lesson "
        "Set an SLO and spend its budget has one."
    )
    assert any(
        event["message"].startswith("tumult slo check: Nothing to judge")
        for event in run["events"]
    )
    assert run["status"] == "completed", run["explanation"]
    # A lesson with no objective on the SLO runs without the SLO file.
    assert "--slo" not in json.loads((folder / "args").read_text())


def test_a_check_of_the_slo_that_does_not_run_does_not_fail_the_lesson(
    tmp_path, shop, fake_tumult
):
    lab = make_lab(tmp_path, shop, fake_tumult)
    (fake_tumult.parent / "slo-act").write_text("error")
    run = asyncio.run(run_lesson(lab, "baseline"))
    assert run["status"] == "completed", run["explanation"]
    assert run["slo_check"]["result"] is None
    assert run["slo_check"]["words"] == (
        "The check did not run: Error: cannot read the journal journal.toon"
    )


def test_the_slo_lesson_gives_the_run_the_slo_file_and_checks_the_budget_it_spent(
    tmp_path, shop, fake_tumult
):
    lab = make_lab(tmp_path, shop, fake_tumult)
    done(lab, *EARLIER, "regression")
    started, run = asyncio.run(predicted_run(lab, "slo", 1))
    assert started["slo_check"] is None
    assert run["status"] == "completed", run["explanation"]
    folder = lab.data_dir / run["id"]
    arguments = json.loads((folder / "args").read_text())
    assert arguments[-3:] == ["--no-ingest", "--slo", str(SLO_FILE)]
    assert run["slo_check"]["result"] == "missed"
    assert run["native_status"] == "deviated"
    passed = {check["fact"]: check["passed"] for check in run["checks"]}
    assert passed["slo_check.result"] is True
    assert run["prediction"]["right"] is True
    assert shop.paths() == ["/admin/reset", "/admin/build"]


def test_the_plan_of_the_slo_lesson_has_the_slo_file_and_the_journey(
    tmp_path, shop, fake_tumult
):
    lab = make_lab(tmp_path, shop, fake_tumult)
    plans = {item["id"]: item for item in lab.scenarios()}
    assert plans["slo"]["slo"]["id"] == "lab-checkout-availability"
    assert plans["slo"]["slo"]["text"] == SLO_FILE.read_text()
    # The page asks the question of the journey; the lab keeps its answer.
    assert plans["slo"]["journey"] == {
        "prompt": "Which journey of the shop do its users care about?",
        "choices": [
            "Buy in the shop: GET /checkout",
            "Ask if the shop is up: GET /health",
            "Set the build: POST /admin/build",
        ],
    }
    assert plans["baseline"]["slo"] is None
    assert plans["baseline"]["journey"] is None


def test_the_journey_of_the_slo_is_judged_by_the_lab(tmp_path, shop, fake_tumult):
    lab = make_lab(tmp_path, shop, fake_tumult)
    right = lab.journey("slo", 0)
    assert right == {
        "right": True,
        "explain": lab.book.manifest.lesson("slo").journey.explain,
    }
    assert lab.journey("slo", 1) == {
        "right": False,
        "explain": "Not this one: a user never takes that journey. Pick the one "
        "a user takes.",
    }
    with pytest.raises(ValueError, match="The question has no choice 3."):
        lab.journey("slo", 3)
    with pytest.raises(ValueError, match='"Measure a baseline" asks for no journey'):
        lab.journey("baseline", 0)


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
    ready = experiment["steady_state_hypothesis"]["probes"][0]["provider"]
    assert ready["arguments"]["url"] == shop.url + "/health"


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


async def in_the_after_phase(lab: PerfLab, shop) -> dict:
    """Start the lesson tail and wait until the shop got the call that puts
    its build back, so the run waits for the shop to restart."""
    await lab.initialize()
    run = await lab.start("tail")
    for _ in range(400):
        if shop.calls[-1:] == [("/admin/build", {"build": "1.0.0"})]:
            return run
        await asyncio.sleep(0.02)
    raise AssertionError("the run did not reach its after hooks")


def test_a_stop_while_the_shop_gets_its_build_back_ends_the_run_and_frees_the_slot(
    tmp_path, shop, fake_tumult
):
    slot = RunSlot()
    lab = make_lab(tmp_path, shop, fake_tumult, slot=slot)
    done(lab, "baseline")
    shop.restart_s = 1.0

    async def stop_in_the_after_phase() -> tuple[str, dict | None]:
        run = await in_the_after_phase(lab, shop)
        status = (await lab.get(run["id"]))["status"]
        return status, await lab.stop(run["id"])

    status, run = asyncio.run(stop_in_the_after_phase())
    # Tumult had ended, so the stop waits for the shop to get its build back.
    assert status == "finalizing"
    assert run["status"] == "completed", run["explanation"]
    assert "After the run: the shop runs build 1.0.0." in [
        event["message"] for event in run["events"]
    ]
    assert slot.holder is None
    assert lab.active_run_id is None


def test_a_cancel_that_lands_in_the_after_phase_still_ends_the_run_and_frees_the_slot(
    tmp_path, shop, fake_tumult
):
    slot = RunSlot()
    lab = make_lab(tmp_path, shop, fake_tumult, slot=slot)
    done(lab, "baseline")
    shop.restart_s = 1.0

    async def cancel_in_the_after_phase() -> dict | None:
        run = await in_the_after_phase(lab, shop)
        task = lab._task
        task.cancel()
        with pytest.raises(asyncio.CancelledError):
            await task
        return await lab.get(run["id"])

    run = asyncio.run(cancel_in_the_after_phase())
    assert run["status"] == "failed"
    assert run["explanation"] == (
        "The lab stopped while the shop got its build back. The next lesson "
        "sets the build it needs."
    )
    assert run["finished_at"] is not None
    assert slot.holder is None
    assert lab.active_run_id is None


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


def test_the_lesson_that_reads_the_art_9_row_runs_nothing(tmp_path, shop, fake_tumult):
    lab = make_lab(tmp_path, shop, fake_tumult)
    assert "art9" not in lab.plans
    assert "art9" not in [item["id"] for item in lab.scenarios()]
    done(lab, *EARLIER, "regression")
    with pytest.raises(ValueError) as refused:
        asyncio.run(lab.start("art9", choice=0))
    assert str(refused.value) == (
        'The lesson "Read your runs as DORA evidence" runs nothing: read the '
        "page of Krönika it names, then answer its questions."
    )
    runs = asyncio.run(lab.list_runs())
    assert sorted(run["scenario_id"] for run in runs) == sorted(
        [*EARLIER, "regression"]
    )
    assert shop.calls == []


# The place of the right answer of each question of the art9 lesson, as the
# DORA view of Tumult Learning Lab shows it (the tests of tumult-api in
# lab_evidence.rs check the same answers against the view).
ART9_ANSWERS = {
    "function": 0,
    "which-runs": 1,
    "failed": 1,
    "window": 1,
    "not-seen": 1,
}


def test_the_art_9_lesson_is_done_once_each_answer_is_right(
    tmp_path, shop, fake_tumult
):
    lab = make_lab(tmp_path, shop, fake_tumult)
    with pytest.raises(LessonLocked, match="Set an SLO and spend its budget"):
        lab.book.answer("art9", ART9_ANSWERS, [])
    done(lab, *EARLIER, "regression", "slo")
    runs = asyncio.run(lab.list_runs())
    wrong = lab.book.answer("art9", {**ART9_ANSWERS, "failed": 0}, runs)
    assert wrong["done"] is False
    assert [item["right"] for item in wrong["questions"]] == [
        True,
        True,
        False,
        True,
        True,
    ]
    right = lab.book.answer("art9", ART9_ANSWERS, runs)
    assert right["done"] is True
    assert lab.book.progress(runs)["art9"]["state"] == "done"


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
        "regression",
        "slo",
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
    assert tail["compare"] is None
    # The lesson that compares two builds names them, never the verdict it
    # expects: that is the answer to its question.
    regression = scenarios[5]
    assert (regression["build"], regression["users"], regression["seconds"]) == (
        "1.1.0",
        4,
        30,
    )
    assert regression["compare"] == {"baseline": "1.0.0", "candidate": "1.1.0"}
    assert [phase["id"] for phase in regression["phases"]] == [
        "prepare",
        "load",
        "judge",
        "compare",
    ]
    assert [phase["id"] for phase in tail["phases"]] == ["prepare", "load", "judge"]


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


def kronika_of(tmp_path: Path) -> Kronika:
    """Krönika as the demo stack gives it to the lab, with the token of
    lab-runner. Nothing answers at its address."""
    token = tmp_path / "lab-runner.token"
    token.write_text(DAEMON_TOKEN)
    return Kronika(DAEMON_URL, token, "http://localhost:14318")


def compare_run(tmp_path, shop, fake_tumult, **options) -> dict:
    """The finished run of the lesson that compares two builds, predicted right."""
    lab = make_lab(tmp_path, shop, fake_tumult, **options)
    done(lab, *EARLIER)
    _, run = asyncio.run(predicted_run(lab, "regression", 1))
    return run


def perf_call(tmp_path: Path, run: dict, name: str):
    """What the fake `tumult perf` wrote down in the folder of the run."""
    path = tmp_path / "data" / run["id"] / name
    return json.loads(path.read_text()) if path.exists() else None


def test_the_regression_lesson_asks_tumult_perf_to_compare_the_two_builds(
    tmp_path, shop, fake_tumult
):
    run = compare_run(tmp_path, shop, fake_tumult, kronika=kronika_of(tmp_path))
    assert run["status"] == "completed", run["explanation"]
    # The same load as the baseline, on the new build; then the shop is back.
    assert shop.calls == [
        ("/admin/reset", {}),
        ("/admin/build", {"build": "1.1.0"}),
        ("/admin/build", {"build": "1.0.0"}),
    ]
    assert perf_call(tmp_path, run, "perf-args") == [
        "perf",
        "shop",
        "--env",
        "lab",
        "--baseline",
        "1.0.0",
        "--candidate",
        "1.1.0",
        "--min-runs",
        "1",
        "--min-samples",
        "10",
        "--json",
    ]
    # tumult perf asks Krönika with the token of lab-runner, as the run did.
    env = perf_call(tmp_path, run, "perf-env")
    assert env["TUMULT_DAEMON_URL"] == DAEMON_URL
    assert env["TUMULT_DAEMON_TOKEN"] == DAEMON_TOKEN
    assert env["HOME"] == str(tmp_path / "data" / run["id"])
    assert "LAB_CONTROL_TOKEN" not in env


def test_a_run_keeps_the_two_builds_side_by_side_and_the_verdict_in_words(
    tmp_path, shop, fake_tumult
):
    answer = json.loads((JOURNALS / "regressed.perf.json").read_text())
    run = compare_run(tmp_path, shop, fake_tumult, kronika=kronika_of(tmp_path))
    comparison = run["comparison"]
    assert comparison["command"] == (
        "tumult perf shop --env lab --baseline 1.0.0 --candidate 1.1.0 "
        "--min-runs 1 --min-samples 10"
    )
    assert (comparison["verdict"], comparison["exit_code"]) == ("regressed", 3)
    for side in ("baseline", "candidate"):
        assert comparison[side] == {
            "version": answer[side]["version"],
            "p95_ms": answer[side]["p95"],
            "samples": answer[side]["samples"],
            # The answer lists the runs; the record counts them.
            "runs": len(answer[side]["runs"]),
        }
    assert (comparison["baseline"]["version"], comparison["candidate"]["version"]) == (
        "1.0.0",
        "1.1.0",
    )
    numbers = answer["comparison"]
    assert comparison["delta_ms"] == numbers["delta"]
    assert comparison["delta_pct"] == numbers["delta_pct"]
    assert comparison["margin_ms"] == numbers["margin"]
    assert comparison["ci_ms"] == [numbers["ci_low"], numbers["ci_high"]]
    assert comparison["reasons"] == answer["reasons"]
    assert comparison["words"] == verdict_words(comparison)
    assert comparison["words"].startswith(
        "Regressed. Build 1.1.0 is slower than build 1.0.0: its p95 is "
    )
    assert run["explanation"].startswith(
        "Every check of the lesson passed, and tumult perf says regressed."
    )
    assert run["phase"] == "complete"
    assert run["prediction"]["right"] is True
    messages = [event["message"] for event in run["events"]]
    assert "tumult perf compares build 1.1.0 with build 1.0.0." in messages
    assert "tumult perf says regressed (exit 3)." in messages


def test_a_verdict_the_lesson_does_not_expect_fails_it_and_says_what_to_run(
    tmp_path, shop, fake_tumult
):
    perf_act(fake_tumult, "inconclusive")
    answer = json.loads((JOURNALS / "inconclusive.perf.json").read_text())
    run = compare_run(tmp_path, shop, fake_tumult, kronika=kronika_of(tmp_path))
    assert run["status"] == "failed"
    assert (run["comparison"]["verdict"], run["comparison"]["exit_code"]) == (
        "inconclusive",
        4,
    )
    reason = answer["reasons"][0].rstrip(".")
    assert run["explanation"] == (
        f"tumult perf says inconclusive, not regressed: {reason}. "
        "It compares the runs Krönika holds of build 1.0.0, from the lesson "
        '"Measure a baseline", with those of build 1.1.0, from this lesson. '
        "Other work on this machine can hide the difference: let it end, run "
        '"Measure a baseline" again, then this lesson.'
    )
    # The run gave a verdict, so the answer comes with it.
    assert run["prediction"]["answer"] == "Regressed: its p95 is about 30 % higher"


def test_a_lab_with_no_kronika_cannot_compare_and_says_where_it_can(
    tmp_path, shop, fake_tumult
):
    run = compare_run(tmp_path, shop, fake_tumult)
    assert run["status"] == "failed"
    assert perf_call(tmp_path, run, "perf-args") is None
    assert run["explanation"] == (
        "tumult perf compares the runs that Krönika holds, and this lab sends "
        "its runs to no Krönika. Open the lab in the demo stack: make demo, "
        "then http://localhost:8088/perf/."
    )
    assert run["comparison"]["verdict"] is None
    # No verdict, so the answer waits for a run that has one.
    assert run["prediction"] == {
        "choice": 1,
        "chosen": "Regressed: its p95 is about 30 % higher",
    }


def test_tumult_perf_that_gives_no_answer_fails_the_lesson_with_its_reason(
    tmp_path, shop, fake_tumult
):
    perf_act(fake_tumult, "error")
    run = compare_run(tmp_path, shop, fake_tumult, kronika=kronika_of(tmp_path))
    assert run["status"] == "failed"
    assert run["comparison"]["exit_code"] == 1
    assert run["comparison"]["verdict"] is None
    assert run["explanation"] == (
        "tumult perf gave no verdict (exit 1): Error: perf answered HTTP 401 "
        "Unauthorized: invalid token"
    )
    assert "answer" not in run["prediction"]


def test_tumult_perf_that_does_not_answer_in_time_is_stopped(
    tmp_path, shop, fake_tumult
):
    perf_act(fake_tumult, "hang")
    run = compare_run(
        tmp_path,
        shop,
        fake_tumult,
        kronika=kronika_of(tmp_path),
        perf_timeout_s=0.5,
    )
    assert run["status"] == "failed"
    assert run["explanation"] == (
        "tumult perf did not answer within 0.5 s, so the lab stopped it."
    )
    # The shop still gets its build back.
    assert shop.calls[-1] == ("/admin/build", {"build": "1.0.0"})


def test_a_lesson_that_compares_nothing_does_not_call_tumult_perf(
    tmp_path, shop, fake_tumult
):
    lab = make_lab(tmp_path, shop, fake_tumult, kronika=kronika_of(tmp_path))
    run = asyncio.run(run_lesson(lab, "baseline"))
    assert run["status"] == "completed", run["explanation"]
    assert run["comparison"] is None
    assert perf_call(tmp_path, run, "perf-args") is None


def test_a_lab_with_no_token_for_kronika_says_how_to_get_one(
    tmp_path, shop, fake_tumult
):
    kronika = Kronika(DAEMON_URL, tmp_path / "no-token", "http://localhost:14318")
    run = compare_run(tmp_path, shop, fake_tumult, kronika=kronika)
    assert run["status"] == "failed"
    assert perf_call(tmp_path, run, "perf-args") is None
    assert run["explanation"] == (
        f"tumult perf cannot ask Krönika: there is no token file "
        f"{tmp_path / 'no-token'}. Run make demo again: the service lab-setup "
        "makes a new token."
    )


def test_a_regression_run_that_fails_a_check_asks_tumult_perf_nothing(
    tmp_path, shop, fake_tumult
):
    act(fake_tumult, "baseline")
    run = compare_run(tmp_path, shop, fake_tumult, kronika=kronika_of(tmp_path))
    assert run["status"] == "failed"
    failed = [check["fact"] for check in run["checks"] if not check["passed"]]
    assert failed == ["load.latency_p95_ms", "load.throughput_rps"]
    assert run["comparison"] is None
    assert perf_call(tmp_path, run, "perf-args") is None
    # No verdict, so the answer waits.
    assert "answer" not in run["prediction"]


def test_the_regression_lesson_waits_for_each_restart_of_the_shop(
    tmp_path, shop, fake_tumult
):
    # Each build call restarts the shop: Tumult starts on build 1.1.0, and
    # the run ends once the shop is back on build 1.0.0.
    shop.restart_s = 0.5
    run = compare_run(tmp_path, shop, fake_tumult, kronika=kronika_of(tmp_path))
    assert run["status"] == "completed", run["explanation"]
    seen = perf_call(tmp_path, run, "shop")
    assert seen.get("build") == "1.1.0", seen
    with urllib.request.urlopen(shop.url + "/health", timeout=1) as answer:
        assert json.loads(answer.read())["build"] == "1.0.0"
    messages = [event["message"] for event in run["events"]]
    assert "Before the run: the shop runs build 1.1.0." in messages
    assert "After the run: the shop runs build 1.0.0." in messages


SIDES = {
    "baseline": {"version": "1.0.0", "p95_ms": 20.4, "samples": 15, "runs": 1},
    "candidate": {"version": "1.1.0", "p95_ms": 26.5, "samples": 15, "runs": 1},
}


@pytest.mark.parametrize(
    "comparison,words",
    [
        (
            {
                **SIDES,
                "verdict": "regressed",
                "delta_ms": 6.1,
                "delta_pct": 29.9,
                "margin_ms": 1.02,
                "exit_code": 3,
                "reasons": [],
            },
            "Regressed. Build 1.1.0 is slower than build 1.0.0: its p95 is "
            "26.5 ms, where build 1.0.0 had 20.4 ms. That is 6.1 ms more "
            "(+29.9 %), past the noise margin of 1.0 ms. tumult perf exits 3: "
            "in a pipeline, this stops the release.",
        ),
        (
            {
                "baseline": SIDES["baseline"],
                "candidate": {**SIDES["candidate"], "version": "1.2.0", "p95_ms": 15.3},
                "verdict": "improved",
                "delta_ms": -5.1,
                "delta_pct": -25.0,
                "margin_ms": 1.02,
                "exit_code": 0,
                "reasons": [],
            },
            "Improved. Build 1.2.0 is faster than build 1.0.0: its p95 is "
            "15.3 ms, where build 1.0.0 had 20.4 ms. That is 5.1 ms less "
            "(-25.0 %), past the noise margin of 1.0 ms. tumult perf exits 0: "
            "the build passes.",
        ),
        (
            {
                "baseline": SIDES["baseline"],
                "candidate": {**SIDES["candidate"], "version": "1.0.1", "p95_ms": 20.6},
                "verdict": "unchanged",
                "delta_ms": 0.2,
                "delta_pct": 1.0,
                "margin_ms": 1.02,
                "exit_code": 0,
                "reasons": [],
            },
            "Unchanged. Build 1.0.1 is as fast as build 1.0.0: its p95 is "
            "20.6 ms, where build 1.0.0 had 20.4 ms. That is inside the noise "
            "margin of 1.0 ms. tumult perf exits 0: the build passes.",
        ),
        (
            {
                **SIDES,
                "verdict": "inconclusive",
                "delta_ms": None,
                "delta_pct": None,
                "margin_ms": None,
                "exit_code": 4,
                "reasons": ["baseline has 1 run(s) with samples; need at least 3."],
            },
            "Inconclusive. tumult perf cannot tell: baseline has 1 run(s) with "
            "samples; need at least 3. tumult perf exits 4: in a pipeline, "
            "this stops the release until it can tell.",
        ),
        (
            {
                "baseline": None,
                "candidate": SIDES["candidate"],
                "verdict": "inconclusive",
                "delta_ms": None,
                "delta_pct": None,
                "margin_ms": None,
                "exit_code": 4,
                "reasons": [],
            },
            "Inconclusive. tumult perf cannot tell: it found no run of the "
            "baseline. tumult perf exits 4: in a pipeline, this stops the "
            "release until it can tell.",
        ),
        (
            {
                **SIDES,
                "verdict": "regressed",
                "delta_ms": None,
                "delta_pct": None,
                "margin_ms": None,
                "exit_code": 3,
                "reasons": ["the candidate failed 12.0% of its requests"],
            },
            "Regressed. Build 1.1.0 is worse than build 1.0.0: the candidate "
            "failed 12.0% of its requests. tumult perf exits 3: in a pipeline, "
            "this stops the release.",
        ),
    ],
)
def test_the_verdict_is_said_in_plain_words(comparison, words):
    assert verdict_words(comparison) == words


@pytest.mark.parametrize(
    "output",
    [
        "",
        "Error: no daemon URL",
        "[]",
        '{"verdict": 3}',
        '{"verdict": "slower"}',
    ],
)
def test_output_with_no_verdict_is_no_answer(output):
    assert perf_answer(output) is None


def test_an_answer_with_one_version_only_has_no_baseline():
    answer = perf_answer(
        json.dumps(
            {
                "verdict": "inconclusive",
                "baseline": None,
                "candidate": {"version": "1.1.0", "p95": 26.4, "samples": 15},
            }
        )
    )
    assert answer is not None
    comparison = read_comparison(answer)
    assert comparison["baseline"] is None
    # An answer that lists no runs counts none.
    assert comparison["candidate"]["runs"] is None
    assert comparison["ci_ms"] is None


def test_the_fault_lesson_sends_its_fault_with_tumult_http_and_the_token_of_the_run(
    tmp_path, shop, fake_tumult
):
    lab = make_lab(tmp_path, shop, fake_tumult)
    done(lab, *EARLIER[:4])
    run = asyncio.run(run_lesson(lab, "fault"))
    assert run["status"] == "completed", run["explanation"]
    folder = lab.data_dir / run["id"]
    experiment = read_toon((folder / "experiment.toon").read_text())
    # The token comes from the environment of the run, never from the file.
    assert experiment["secrets"] == {
        "lab": {"control_token": {"type": "env", "key": "LAB_CONTROL_TOKEN"}}
    }
    header = {"authorization": "Bearer ${secrets.lab.control_token}"}
    steps = {step["name"]: step for step in experiment["method"]}
    steps |= {step["name"]: step for step in experiment["rollbacks"]}
    # The same calls as the helper of the lab made before (fault workers 6
    # 20, and reset), now steps of tumult-http.
    assert steps["lose-6-of-8-workers"]["provider"] == {
        "type": "native",
        "plugin": "tumult-http",
        "function": "send",
        "arguments": {
            "url": shop.url + "/admin/fault",
            "headers": header,
            "json": {"fault": "workers", "lose": 6, "duration_s": 20},
            "timeout_s": 3,
        },
    }
    assert steps["end-the-fault"]["provider"] == {
        "type": "native",
        "plugin": "tumult-http",
        "function": "send",
        "arguments": {
            "url": shop.url + "/admin/reset",
            "headers": header,
            "json": {},
            "timeout_s": 3,
        },
    }
    # The run may send the token to the shop, and to no other host.
    host = shop.url.removeprefix("http://").rstrip("/")
    assert json.loads((folder / "allowed").read_text()) == [
        "tools",
        "allow-host",
        host,
        "--policy",
        str(folder / ".tumult" / "tools.toon"),
    ]

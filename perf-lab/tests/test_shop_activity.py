"""The steps the experiments call: the program Tumult runs, against a stub shop."""

import json
import subprocess
import sys
import threading
from pathlib import Path

import pytest
from conftest import TOKEN, StubShop

from perflab import shop_activity

PROGRAM = Path(shop_activity.__file__)


def run_step(shop: StubShop, *arguments: str, token: str = TOKEN) -> tuple[int, dict]:
    """Run the program as Tumult does, and read its one line."""
    result = subprocess.run(
        [sys.executable, str(PROGRAM), *arguments],
        env={"LAB_SHOP_URL": shop.url, "LAB_CONTROL_TOKEN": token},
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )
    [line] = result.stdout.splitlines()
    return result.returncode, json.loads(line)


def take_step(shop: StubShop, capsys, *arguments: str, token: str = TOKEN):
    """Take a step in this process, as `main` does for Tumult, and read its line."""
    code = shop_activity.main(
        arguments, {"LAB_SHOP_URL": shop.url, "LAB_CONTROL_TOKEN": token}
    )
    [line] = capsys.readouterr().out.splitlines()
    return code, json.loads(line)


def test_ready_answers_at_once_when_the_shop_runs_the_build(shop, capsys):
    shop.build = "1.3.0"
    assert take_step(shop, capsys, "ready", "1.3.0") == (
        0,
        {"ready": True, "build": "1.3.0", "status": "ok"},
    )


def test_ready_does_not_take_an_answer_that_is_no_object(shop):
    shop.health_answer = ["1.0.0"]
    ticks = iter([0.0, 25.0])
    code, line = shop_activity.ready(
        shop.url, "1.0.0", clock=lambda: next(ticks), sleep=lambda _: None
    )
    assert code == 1
    assert line["reason"] == (
        "the shop did not answer: the shop gave no JSON object on /health"
    )


def test_ready_waits_until_the_shop_answers_on_the_build_of_the_lesson(shop):
    shop.build = "1.0.0"
    timer = threading.Timer(0.5, lambda: setattr(shop, "build", "1.1.1"))
    timer.start()
    code, line = run_step(shop, "ready", "1.1.1")
    timer.join()
    assert code == 0
    assert line == {"ready": True, "build": "1.1.1", "status": "ok"}


def test_ready_gives_up_and_names_the_build_the_shop_runs(shop):
    ticks = iter([0.0, 5.0, 25.0])
    code, line = shop_activity.ready(
        shop.url, "1.3.0", clock=lambda: next(ticks), sleep=lambda _: None
    )
    assert code == 1
    assert line == {
        "ready": False,
        "build": "1.0.0",
        "reason": "the shop runs build 1.0.0, not 1.3.0",
    }


def test_ready_says_when_the_shop_does_not_answer():
    ticks = iter([0.0, 25.0])
    code, line = shop_activity.ready(
        "http://127.0.0.1:1", "1.0.0", clock=lambda: next(ticks), sleep=lambda _: None
    )
    assert code == 1
    assert line["ready"] is False
    assert line["reason"].startswith("the shop did not answer")


def test_a_fault_is_a_control_call_with_the_token(shop):
    # The program as Tumult runs it, in a process of its own.
    code, line = run_step(shop, "fault", "workers", "6", "20")
    assert code == 0
    assert line["ok"] is True
    assert shop.calls == [
        ("/admin/fault", {"fault": "workers", "lose": 6, "duration_s": 20.0})
    ]


def test_workers_to_lose_go_to_the_shop_as_a_whole_number():
    assert shop_activity.fault_body("workers", "6", "20") == {
        "fault": "workers",
        "lose": 6,
        "duration_s": 20.0,
    }


def test_a_latency_fault_sends_its_milliseconds(shop, capsys):
    code, _ = take_step(shop, capsys, "fault", "latency", "200", "10")
    assert code == 0
    assert shop.calls == [
        ("/admin/fault", {"fault": "latency", "add_ms": 200.0, "duration_s": 10.0})
    ]


def test_reset_ends_the_faults_of_the_shop(shop, capsys):
    code, line = take_step(shop, capsys, "reset")
    assert code == 0
    assert line == {"ok": True, "answer": {"status": "done", "faults": []}}
    assert shop.paths() == ["/admin/reset"]


def test_a_refused_control_call_fails_the_step_and_names_the_answer(shop, capsys):
    code, line = take_step(shop, capsys, "reset", token="not-the-token-of-the-lab")
    assert code == 1
    assert line == {
        "ok": False,
        "reason": "the shop answered /admin/reset with HTTP 401",
    }
    assert shop.calls == []


def test_a_control_call_to_no_shop_fails_the_step():
    code, line = shop_activity.control("http://127.0.0.1:1", TOKEN, "/admin/reset", {})
    assert code == 1
    assert line["reason"].startswith("the shop did not answer /admin/reset")


def test_checkout_asks_for_one_checkout_and_prints_its_status(shop, capsys):
    # The program as Tumult runs it for the probe checkout of the SLO lesson.
    assert run_step(shop, "checkout") == (0, {"status": 200})
    assert take_step(shop, capsys, "checkout") == (0, {"status": 200})


def test_a_checkout_the_shop_refuses_prints_the_status_of_the_refusal(shop, capsys):
    shop.checkout_status = 503
    assert take_step(shop, capsys, "checkout") == (0, {"status": 503})


def test_a_checkout_no_shop_answers_prints_status_0(capsys):
    code = shop_activity.main(["checkout"], {"LAB_SHOP_URL": "http://127.0.0.1:1"})
    assert code == 0
    assert json.loads(capsys.readouterr().out) == {"status": 0}


def test_hold_waits_the_seconds_it_is_given():
    waited: list[float] = []
    assert shop_activity.step(["hold", "31"], {}, sleep=waited.append) == (
        0,
        {"held_s": 31.0},
    )
    assert waited == [31.0]


@pytest.mark.parametrize(
    "arguments,reason",
    [
        (["hold", "soon"], "SECONDS must be a number, not 'soon'"),
        (["hold", "0"], "SECONDS must be a number above 0"),
        (["hold", "inf"], "SECONDS must be a number above 0"),
        (["hold", "7200"], "SECONDS is at most 3600"),
        (["fault", "disk", "1", "5"], "the fault is one of workers, latency"),
        (["fault", "workers", "1.5", "5"], "lose must be a whole number"),
        (["fault", "workers", "6"], "usage:"),
        (["restart"], "usage:"),
        ([], "usage:"),
    ],
)
def test_a_step_the_program_does_not_know_exits_2_and_says_why(
    arguments, reason, capsys
):
    code = shop_activity.main(arguments, {"LAB_SHOP_URL": "http://127.0.0.1:1"})
    assert code == 2
    assert reason in json.loads(capsys.readouterr().out)["reason"]


@pytest.mark.parametrize(
    "arguments,env,reason",
    [
        (["ready", "1.0.0"], {}, "LAB_SHOP_URL is not set"),
        (
            ["reset"],
            {"LAB_SHOP_URL": "http://shop:5000"},
            "LAB_CONTROL_TOKEN is not set",
        ),
    ],
)
def test_a_run_without_the_settings_of_the_lab_says_which_is_missing(
    arguments, env, reason, capsys
):
    assert shop_activity.main(arguments, env) == 2
    line = json.loads(capsys.readouterr().out)
    assert line == {"ok": False, "reason": line["reason"]}
    assert reason in line["reason"]


def test_each_refused_step_prints_its_reason(capsys):
    assert shop_activity.main(["hold", "soon"], {}) == 2
    assert json.loads(capsys.readouterr().out) == {
        "ok": False,
        "reason": "SECONDS must be a number, not 'soon'",
    }

"""A lesson calls the control API of a lab target before and after its run,
and its run keeps to the time limit of the lesson.

The target here is a small HTTP server on 127.0.0.1 that answers as the
control API of a lab target does: a POST with the control token.
"""

import asyncio
import copy
import json
import socket
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

import pytest
from conftest import LAB_LESSONS, LessonLab, write_lessons

from labkit.hooks import HookError, Target, call_hook
from labkit.manifest import Hook

TOKEN = "control-token-for-the-tests-0001"
BUILD = {"target": "shop", "call": "/admin/build", "body": {"build": "1.1.0"}}
FAULT = {"target": "shop", "call": "/admin/fault", "body": {"fault": "workers"}}
RESET = {"target": "shop", "call": "/admin/reset"}


class ControlTarget:
    """A stand-in for a lab target: it keeps each call and answers 202.

    Each call keeps its path, body and token, and whether a run of the fake
    Tumult had started by then (it writes `args` in its run folder).
    """

    def __init__(self, data_dir: Path) -> None:
        self.answers: dict[str, int] = {}
        self.calls: list[dict] = []
        target = self

        class Handler(BaseHTTPRequestHandler):
            def do_POST(self) -> None:
                size = int(self.headers.get("Content-Length", "0"))
                target.calls.append(
                    {
                        "path": self.path,
                        "body": json.loads(self.rfile.read(size)),
                        "authorization": self.headers.get("Authorization"),
                        "tumult_ran": any(data_dir.glob("*/args")),
                    }
                )
                status = target.answers.get(self.path, 202)
                self.send_response(status)
                if status == 302:
                    self.send_header("Location", target.url + "/elsewhere")
                self.send_header("Content-Length", "2")
                self.end_headers()
                self.wfile.write(b"{}")

            def log_message(self, *args) -> None:
                return

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.url = f"http://127.0.0.1:{self.server.server_port}"
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()

    @property
    def paths(self) -> list[str]:
        return [call["path"] for call in self.calls]

    def close(self) -> None:
        self.server.shutdown()
        self.server.server_close()
        self.thread.join()


@pytest.fixture
def target(tmp_path):
    stand_in = ControlTarget(tmp_path / "data")
    yield stand_in
    stand_in.close()


def shop_hook(fields: dict) -> Hook:
    return Hook.model_validate(fields, context={"targets": {"shop"}})


def test_a_hook_posts_its_body_to_its_target_with_the_control_token(target):
    status = call_hook(Target(target.url, TOKEN), shop_hook(BUILD))
    assert status == 202
    assert target.calls == [
        {
            "path": "/admin/build",
            "body": {"build": "1.1.0"},
            "authorization": "Bearer " + TOKEN,
            "tumult_ran": False,
        }
    ]
    call_hook(Target(target.url + "/", TOKEN), shop_hook(RESET))
    assert target.calls[1]["path"] == "/admin/reset"
    assert target.calls[1]["body"] == {}


def free_port() -> int:
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        return probe.getsockname()[1]


def test_a_hook_fails_when_the_target_refuses_moves_or_does_not_answer(target):
    shop = Target(target.url, TOKEN)
    target.answers["/admin/build"] = 500
    with pytest.raises(HookError, match="^shop answered /admin/build with HTTP 500$"):
        call_hook(shop, shop_hook(BUILD))
    # The token goes to the target only, so the lab does not follow a move.
    target.answers["/admin/build"] = 302
    with pytest.raises(HookError, match="^shop answered /admin/build with HTTP 302$"):
        call_hook(shop, shop_hook(BUILD))
    assert target.paths == ["/admin/build", "/admin/build"]
    closed = Target(f"http://127.0.0.1:{free_port()}", TOKEN)
    with pytest.raises(HookError, match=r"^shop did not answer /admin/build \("):
        call_hook(closed, shop_hook(BUILD))


def test_a_target_has_an_http_address_and_keeps_its_token_out_of_logs():
    with pytest.raises(ValueError, match="must be http, such as http://shop:8080"):
        Target("shop:8080", TOKEN)
    assert TOKEN not in repr(Target("http://shop:8080", TOKEN))


def lab_with(tmp_path, fake_tumult, target, **fields) -> LessonLab:
    """A lab whose first lesson has these fields, with the shop as its target."""
    manifest = copy.deepcopy(LAB_LESSONS)
    manifest["lessons"][0].update(fields)
    return LessonLab(
        tmp_path / "data",
        fake_tumult,
        write_lessons(tmp_path, manifest),
        targets={"shop": Target(target.url, TOKEN)},
    )


async def finished(lab: LessonLab) -> dict:
    run = await lab.start("backup")
    await lab._task
    return await lab.get(run["id"])


def events(run: dict) -> list[str]:
    return [event["message"] for event in run["events"]]


async def test_the_hooks_of_a_lesson_run_before_and_after_tumult(
    tmp_path, fake_tumult, target
):
    lab = lab_with(tmp_path, fake_tumult, target, before=[BUILD, FAULT], after=[RESET])
    run = await finished(lab)
    assert run["status"] == "completed"
    assert [(call["path"], call["tumult_ran"]) for call in target.calls] == [
        ("/admin/build", False),
        ("/admin/fault", False),
        ("/admin/reset", True),
    ]
    assert target.calls[0]["body"] == {"build": "1.1.0"}
    assert events(run) == [
        "Starting a lesson run.",
        "Before the run: shop answered /admin/build with HTTP 202.",
        "Before the run: shop answered /admin/fault with HTTP 202.",
        "After the run: shop answered /admin/reset with HTTP 202.",
    ]


async def test_a_failed_before_hook_runs_no_tumult_and_the_after_hooks_still_run(
    tmp_path, fake_tumult, target
):
    target.answers["/admin/build"] = 500
    lab = lab_with(tmp_path, fake_tumult, target, before=[BUILD, FAULT], after=[RESET])
    run = await finished(lab)
    assert run["status"] == "failed"
    assert run["explanation"] == (
        "Before the run, shop answered /admin/build with HTTP 500."
    )
    # The hook after the failed one did not run; the reset after the run did.
    assert target.paths == ["/admin/build", "/admin/reset"]
    assert not list((tmp_path / "data").glob("*/args"))
    assert "Before the run: shop answered /admin/build with HTTP 500." in events(run)


async def test_a_failed_after_hook_fails_the_run(tmp_path, fake_tumult, target):
    target.answers["/admin/reset"] = 503
    lab = lab_with(tmp_path, fake_tumult, target, after=[RESET])
    run = await finished(lab)
    assert run["status"] == "failed"
    assert run["explanation"] == (
        "After the run, shop answered /admin/reset with HTTP 503."
    )
    assert lab.active_run_id is None


async def test_a_failed_after_hook_does_not_stop_the_after_hooks_behind_it(
    tmp_path, fake_tumult, target
):
    target.answers["/admin/reset"] = 503
    target.answers["/admin/fault"] = 500
    lab = lab_with(tmp_path, fake_tumult, target, after=[RESET, BUILD, FAULT])
    run = await finished(lab)
    # Each hook puts back a part of the targets, so each one runs.
    assert target.paths == ["/admin/reset", "/admin/build", "/admin/fault"]
    assert run["status"] == "failed"
    assert run["explanation"] == (
        "After the run, shop answered /admin/reset with HTTP 503, and shop "
        "answered /admin/fault with HTTP 500."
    )
    assert events(run)[-3:] == [
        "After the run: shop answered /admin/reset with HTTP 503.",
        "After the run: shop answered /admin/build with HTTP 202.",
        "After the run: shop answered /admin/fault with HTTP 500.",
    ]


@pytest.mark.parametrize("limit,status", [(1, "failed"), (5, "completed")])
async def test_a_run_keeps_to_the_time_limit_of_its_lesson_and_still_resets(
    tmp_path, fake_tumult, target, limit, status
):
    lab = lab_with(
        tmp_path,
        fake_tumult,
        target,
        experiment="experiments/slow.toon",
        timeout_s=limit,
        after=[RESET],
    )
    run = await finished(lab)
    assert run["status"] == status
    assert target.paths == ["/admin/reset"]
    if status == "failed":
        assert run["explanation"] == (
            "The run took longer than the 1 s its lesson allows, so the lab "
            "stopped Tumult."
        )


async def test_a_stopped_run_still_calls_its_after_hooks(tmp_path, fake_tumult, target):
    lab = lab_with(
        tmp_path,
        fake_tumult,
        target,
        experiment="experiments/hang.toon",
        after=[RESET],
    )
    run = await lab.start("backup")
    pid = tmp_path / "data" / run["id"] / "pid"
    for _ in range(500):
        if pid.is_file():
            break
        await asyncio.sleep(0.02)
    stopped = await lab.stop(run["id"])
    assert stopped["status"] == "stopped"
    assert target.paths == ["/admin/reset"]
    assert target.calls[0]["tumult_ran"] is True

"""The soft reset of a lab: the Reset button of its page calls the targets of
the lab that the lab table names, through the labs shell."""

import json
import re
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

import pytest
from conftest import DemoLab, make_app
from fastapi import FastAPI
from fastapi.testclient import TestClient

from labkit.reset import SoftReset
from labkit.shell import WEB_DIR, Lab, create_shell
from labkit.table import ResetCall

TOKEN = "control-token-of-the-reset-tests-0123456789"
RESET = ResetCall("chaos-target", "LAB_TARGET_URL", "/reset", "POST", "control")
CHAOS_HELP = (
    "Reset sets the target of the lab back to its start. To start the lab "
    "again from new, run make lab-reset LAB=chaos in the clone of Tumult."
)


class Target:
    """A target of a lab on a loopback port: each request it saw, the body of
    each, the status it answers with and how long it takes to answer."""

    def __init__(self, port: int = 0, start_after_s: float = 0.0) -> None:
        self.seen: list[tuple[str, str, str | None]] = []
        self.bodies: list[object] = []
        self.status = 200
        # What a GET answers, as the health of an app: the status when None.
        self.health: int | None = None
        self.location: str | None = None
        self.delay_s = 0.0
        target = self

        class Handler(BaseHTTPRequestHandler):
            def do_POST(self) -> None:
                target.seen.append(
                    (self.command, self.path, self.headers.get("Authorization"))
                )
                size = int(self.headers.get("Content-Length", "0"))
                target.bodies.append(json.loads(self.rfile.read(size) or b"null"))
                time.sleep(target.delay_s)
                health = target.health if self.command == "GET" else None
                self.send_response(target.status if health is None else health)
                if target.location:
                    self.send_header("Location", target.location)
                self.send_header("Content-Length", "2")
                self.end_headers()
                self.wfile.write(b"{}")

            do_GET = do_POST

            def log_message(self, *args) -> None:
                return

        self.handler = Handler
        self.ready = threading.Event()
        if start_after_s:
            # A target that is starting again: its port opens later.
            self.thread = threading.Thread(
                target=self._serve, args=(port, start_after_s), daemon=True
            )
            self.thread.start()
            return
        self._listen(port)

    def _listen(self, port: int) -> None:
        self.server = ThreadingHTTPServer(("127.0.0.1", port), self.handler)
        self.url = f"http://127.0.0.1:{self.server.server_port}"
        self.ready.set()
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()

    def _serve(self, port: int, start_after_s: float) -> None:
        time.sleep(start_after_s)
        self._listen(port)

    def close(self) -> None:
        self.ready.wait(10)
        self.server.shutdown()
        self.server.server_close()
        self.thread.join()


@pytest.fixture
def target(monkeypatch):
    found = Target()
    monkeypatch.setenv("LAB_TARGET_URL", found.url)
    monkeypatch.setenv("LAB_CONTROL_TOKEN", TOKEN)
    monkeypatch.delenv("LAB_CONTROL_TOKEN_FILE", raising=False)
    yield found
    found.close()


def shell(*calls: ResetCall, lab_id: str = "chaos") -> FastAPI:
    lab = Lab(
        "chaos",
        "Chaos lab",
        "Break a small API.",
        lambda _slot: FastAPI(),
        reset=SoftReset(lab_id, calls),
    )
    return create_shell([lab])


@pytest.fixture
def client(target):
    with TestClient(shell(RESET), base_url="http://localhost:8088") as client:
        yield client


def test_reset_says_what_it_does_and_how_to_start_the_lab_again(client):
    assert client.get("/chaos/api/reset").json() == {
        "lab": "chaos",
        "calls": 1,
        "hard": "make lab-reset LAB=chaos",
        "help": CHAOS_HELP,
    }


def test_reset_calls_the_target_of_the_lab_with_its_control_token(client, target):
    done = client.post("/chaos/api/reset", json={})
    assert done.status_code == 200
    assert done.json() == {
        "lab": "chaos",
        "reset": ["chaos-target"],
        "message": "Reset done: chaos-target took the reset.",
    }
    assert target.seen == [("POST", "/reset", f"Bearer {TOKEN}")]


def test_a_call_with_no_token_sends_no_token(target):
    call = ResetCall("chaos-target", "LAB_TARGET_URL", "/reset", "POST", "none")
    with TestClient(shell(call), base_url="http://localhost:8088") as client:
        assert client.post("/chaos/api/reset", json={}).status_code == 200
    assert target.seen == [("POST", "/reset", None)]


def test_each_call_sends_its_body_in_the_order_of_the_table(target):
    stop = ResetCall(
        "chaos-target", "LAB_TARGET_URL", "/stop", "POST", "control", {"mode": "fast"}
    )
    with TestClient(shell(stop, RESET), base_url="http://localhost:8088") as client:
        done = client.post("/chaos/api/reset", json={})
    assert done.json()["reset"] == ["chaos-target", "chaos-target"]
    # A target that takes two calls is named once.
    assert done.json()["message"] == "Reset done: chaos-target took the reset."
    assert [path for _, path, _ in target.seen] == ["/stop", "/reset"]
    assert target.bodies == [{"mode": "fast"}, {}]


def test_a_call_waits_for_its_target_as_long_as_its_timeout(target):
    # A standby that copies its primary answers after some seconds.
    target.delay_s = 1.5
    short = ResetCall("chaos-target", "LAB_TARGET_URL", "/reset", timeout_s=1)
    with TestClient(shell(short), base_url="http://localhost:8088") as client:
        refused = client.post("/chaos/api/reset", json={})
    assert refused.status_code == 502
    assert refused.json()["detail"].startswith("chaos-target did not answer at ")
    longer = ResetCall("chaos-target", "LAB_TARGET_URL", "/reset", timeout_s=3)
    with TestClient(shell(longer), base_url="http://localhost:8088") as client:
        assert client.post("/chaos/api/reset", json={}).status_code == 200


def test_a_call_waits_for_a_target_that_starts_again_within_its_timeout(
    target, monkeypatch
):
    # The shop starts again after each build call: for a few seconds its port
    # refuses the connection. A reset in that moment waits for it.
    port = target.server.server_port
    target.close()
    monkeypatch.setenv("LAB_TARGET_URL", f"http://127.0.0.1:{port}")
    late = Target(port, start_after_s=1.5)
    call = ResetCall("chaos-target", "LAB_TARGET_URL", "/reset", timeout_s=6)
    try:
        with TestClient(shell(call), base_url="http://localhost:8088") as client:
            done = client.post("/chaos/api/reset", json={})
    finally:
        late.close()
    assert done.status_code == 200
    assert [path for _, path, _ in late.seen] == ["/reset"]


# The last step of a reset: the app of the lab works again.
HEALTH = ResetCall("dr-orders", "LAB_TARGET_URL", "/health", "GET", "none", timeout_s=3)


def test_a_check_waits_until_the_app_of_the_lab_works_again(target):
    # The app answers 503 until it writes again after the reset.
    target.health = 503
    threading.Timer(1.0, lambda: setattr(target, "health", 200)).start()
    with TestClient(shell(RESET, HEALTH), base_url="http://localhost:8088") as client:
        done = client.post("/chaos/api/reset", json={})
    assert done.status_code == 200, done.text
    # The check takes no reset and sends no body: it is named in no message.
    assert done.json()["message"] == "Reset done: chaos-target took the reset."
    checks = [seen for seen in target.seen if seen[1] == "/health"]
    assert checks[0] == ("GET", "/health", None)
    assert len(checks) >= 2


def test_an_app_that_does_not_work_after_the_reset_names_the_hard_reset(target):
    target.health = 503
    with TestClient(shell(HEALTH), base_url="http://localhost:8088") as client:
        refused = client.post("/chaos/api/reset", json={})
    assert refused.status_code == 502
    assert refused.json()["detail"] == (
        "dr-orders still does not work after the reset (/health answered HTTP "
        "503). To start the lab again, run make lab-reset LAB=chaos in the clone "
        "of Tumult."
    )


def test_a_lab_with_nothing_to_reset_names_the_hard_reset(target):
    with TestClient(shell(lab_id="tour"), base_url="http://localhost:8088") as client:
        plan = client.get("/chaos/api/reset").json()
        done = client.post("/chaos/api/reset", json={})
    hint = (
        "Each lesson rolls its fault back, so there is nothing to reset here. "
        "To start the targets of the lab again, run make lab-reset LAB=tour in "
        "the clone of Tumult."
    )
    assert plan == {
        "lab": "tour",
        "calls": 0,
        "hard": "make lab-reset LAB=tour",
        "help": hint,
    }
    assert done.status_code == 200
    assert done.json() == {"lab": "tour", "reset": [], "message": hint}
    assert target.seen == []


@pytest.mark.parametrize(
    "status,location", [(401, None), (500, None), (302, "http://127.0.0.1:1/x")]
)
def test_a_target_that_refuses_the_reset_names_the_hard_reset(
    client, target, status, location
):
    # A redirect is not followed: the token goes to the target alone.
    target.status, target.location = status, location
    refused = client.post("/chaos/api/reset", json={})
    assert refused.status_code == 502
    assert refused.json() == {
        "detail": f"chaos-target answered the reset with HTTP {status}. To start "
        "the lab again, run make lab-reset LAB=chaos in the clone of Tumult."
    }
    assert len(target.seen) == 1


def test_a_target_that_does_not_answer_names_the_hard_reset(client, monkeypatch):
    monkeypatch.setenv("LAB_TARGET_URL", "http://127.0.0.1:1")
    refused = client.post("/chaos/api/reset", json={})
    assert refused.status_code == 502
    assert refused.json()["detail"].startswith(
        "chaos-target did not answer at http://127.0.0.1:1 ("
    )
    assert refused.json()["detail"].endswith(
        "). To start the lab again, run make lab-reset LAB=chaos in the clone of Tumult."
    )


def test_a_shell_without_the_address_or_the_token_of_a_call_says_so(
    client, monkeypatch
):
    monkeypatch.delenv("LAB_TARGET_URL")
    refused = client.post("/chaos/api/reset", json={})
    assert refused.status_code == 502
    assert refused.json()["detail"] == (
        "The labs shell has no setting LAB_TARGET_URL. To start the lab again, "
        "run make lab-reset LAB=chaos in the clone of Tumult."
    )
    monkeypatch.setenv("LAB_TARGET_URL", "http://127.0.0.1:1")
    monkeypatch.delenv("LAB_CONTROL_TOKEN")
    refused = client.post("/chaos/api/reset", json={})
    assert refused.status_code == 502
    assert refused.json()["detail"] == (
        "Lab control credential is missing. Start with Docker Compose. To start "
        "the lab again, run make lab-reset LAB=chaos in the clone of Tumult."
    )


def test_no_reset_runs_while_a_lab_of_the_shell_runs_an_experiment(
    tmp_path, fake_tumult, target
):
    web = tmp_path / "web"
    web.mkdir()

    def make(slot):
        return make_app(
            DemoLab(tmp_path / "dr", fake_tumult, slot=slot, name="DR lab"), web
        )

    labs = [
        Lab("dr", "DR lab", "Fail over.", make),
        Lab(
            "chaos",
            "Chaos lab",
            "Break a small API.",
            lambda _slot: FastAPI(),
            reset=SoftReset("chaos", (RESET,)),
        ),
    ]
    with TestClient(create_shell(labs), base_url="http://localhost:8088") as client:
        client.get("/dr/api/status")
        run = client.post("/dr/api/runs", json={"scenario_id": "hang", "armed": True})
        busy = client.post("/chaos/api/reset", json={})
        assert busy.status_code == 409
        assert busy.json() == {
            "detail": "The DR lab is running an experiment. Wait until it ends, "
            "then reset the lab."
        }
        client.post(f"/dr/api/runs/{run.json()['id']}/stop", json={})
        assert client.post("/chaos/api/reset", json={}).status_code == 200
    assert target.seen == [("POST", "/reset", f"Bearer {TOKEN}")]


def test_no_lesson_and_no_other_reset_starts_while_a_reset_runs(
    tmp_path, fake_tumult, target
):
    web = tmp_path / "web"
    web.mkdir()
    slots = []

    def make(slot):
        slots.append(slot)
        return make_app(
            DemoLab(tmp_path / "dr", fake_tumult, slot=slot, name="DR lab"), web
        )

    labs = [
        Lab("dr", "DR lab", "Fail over.", make),
        Lab(
            "chaos",
            "Chaos lab",
            "Break a small API.",
            lambda _slot: FastAPI(),
            reset=SoftReset("chaos", (RESET,)),
        ),
    ]
    target.delay_s = 1.0
    busy_words = "The Chaos lab is being reset. Wait until the reset ends."
    with TestClient(create_shell(labs), base_url="http://localhost:8088") as client:
        client.get("/dr/api/status")
        answers = []
        first = threading.Thread(
            target=lambda: answers.append(client.post("/chaos/api/reset", json={}))
        )
        first.start()
        for _ in range(200):
            if target.seen:
                break
            time.sleep(0.01)
        run = client.post("/dr/api/runs", json={"scenario_id": "steady", "armed": True})
        again = client.post("/chaos/api/reset", json={})
        first.join()
        assert run.status_code == 409
        assert run.json() == {"detail": busy_words}
        assert again.status_code == 409
        assert again.json() == {"detail": busy_words}
        assert answers[0].status_code == 200
        # The reset let go of the slot, so a lesson starts again.
        assert slots[0].holder is None
        started = client.post(
            "/dr/api/runs", json={"scenario_id": "steady", "armed": True}
        )
        assert started.status_code == 202
    assert len(target.seen) == 1


def test_a_reset_that_fails_lets_go_of_the_slot(tmp_path, fake_tumult, target):
    slots = []

    def make(slot):
        slots.append(slot)
        return FastAPI()

    labs = [
        Lab(
            "chaos",
            "Chaos lab",
            "Break a small API.",
            make,
            reset=SoftReset("chaos", (RESET,)),
        )
    ]
    target.status = 500
    with TestClient(create_shell(labs), base_url="http://localhost:8088") as client:
        assert client.post("/chaos/api/reset", json={}).status_code == 502
    assert slots[0].holder is None


def test_a_reset_from_another_site_or_host_is_refused(client, target):
    other = client.post(
        "/chaos/api/reset", json={}, headers={"Origin": "http://evil.example"}
    )
    assert other.status_code == 403
    with TestClient(client.app, base_url="http://lab.example") as remote:
        assert remote.post("/chaos/api/reset", json={}).status_code == 400
    assert target.seen == []


def test_a_lab_without_a_reset_has_no_reset_route():
    lab = Lab("chaos", "Chaos lab", "Break a small API.", lambda _slot: FastAPI())
    with TestClient(create_shell([lab]), base_url="http://localhost:8088") as client:
        assert client.get("/chaos/api/reset").status_code == 404


def test_the_reset_module_of_the_page_exports_what_a_lab_page_imports():
    source = (WEB_DIR / "reset.js").read_text()
    exported = set(re.findall(r"^export (?:async )?function ([\w$]+)", source, re.M))
    assert exported == {"setUpReset"}
    assert 'from "./shell.js";' in source
    assert "innerHTML" not in source

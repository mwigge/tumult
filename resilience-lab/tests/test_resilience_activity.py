"""The steps of the resilience lessons: a checkout of the shop, the fault of
the payment provider, and how the shop paid.

Each test runs the real program as Tumult runs it, against a stub shop or a
stub payment provider on a loopback port."""

import json
import subprocess
import sys
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

import pytest

from reslab import resilience_activity

HELPER = Path(__file__).resolve().parents[1] / "reslab" / "resilience_activity.py"


class Shop:
    """A shop whose checkout answers `status`, and counts what it was asked."""

    def __init__(self) -> None:
        self.status = 200
        self.paths: list[str] = []
        shop = self

        class Handler(BaseHTTPRequestHandler):
            def do_GET(self) -> None:
                shop.paths.append(self.path)
                body = b'{"status": "ok"}'
                self.send_response(shop.status)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def log_message(self, *args: object) -> None:
                return

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.url = f"http://127.0.0.1:{self.server.server_port}/checkout"

    def close(self) -> None:
        self.server.shutdown()
        self.server.server_close()


@pytest.fixture
def shop():
    stub = Shop()
    yield stub
    stub.close()


def run(*args: str) -> subprocess.CompletedProcess:
    return subprocess.run(
        [sys.executable, str(HELPER), *args],
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )


@pytest.mark.parametrize("status", [200, 503])
def test_a_checkout_prints_the_status_the_shop_answered(shop, status):
    shop.status = status
    ran = run("checkout", shop.url)
    assert (ran.returncode, ran.stdout) == (0, f"{status}\n")
    assert shop.paths == ["/checkout"]


def test_a_shop_that_does_not_answer_reads_0():
    assert resilience_activity.checkout("http://127.0.0.1:1/checkout") == 0


@pytest.mark.parametrize("status", [200, 503])
def test_the_step_in_process_prints_the_status_too(shop, capsys, status):
    shop.status = status
    assert resilience_activity.main(["checkout", shop.url]) == 0
    assert capsys.readouterr().out == f"{status}\n"
    assert resilience_activity.main(["checkout"]) == 2
    assert capsys.readouterr().err.startswith("usage: ")


def test_a_call_it_does_not_know_prints_the_usage_and_exits_2():
    ran = run("checkout")
    assert ran.returncode == 2
    assert ran.stderr.startswith("usage: resilience_activity.py checkout URL")
    assert run("pay", "http://shop:5000").returncode == 2


def test_the_program_needs_the_standard_library_alone():
    # Tumult runs it with the Python of the labs image and no PYTHONPATH.
    text = HELPER.read_text()
    assert "import labkit" not in text and "from labkit" not in text
    assert "import fastapi" not in text and "pydantic" not in text


TOKEN = "control-token-of-the-step-tests-0123456789"


class Target:
    """A target that answers each path with `answers[path]`, a status and a
    JSON body, and keeps each request: its method, path, token and body."""

    def __init__(self) -> None:
        self.answers: dict[str, tuple[int, object]] = {}
        self.seen: list[tuple[str, str, str, object]] = []
        target = self

        class Handler(BaseHTTPRequestHandler):
            def answer(self) -> None:
                size = int(self.headers.get("Content-Length", "0"))
                sent = json.loads(self.rfile.read(size) or b"null")
                token = self.headers.get("Authorization", "")
                target.seen.append((self.command, self.path, token, sent))
                status, value = target.answers.get(self.path, (404, {}))
                body = json.dumps(value).encode()
                self.send_response(status)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            do_GET = answer
            do_POST = answer

            def log_message(self, *args: object) -> None:
                return

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.url = f"http://127.0.0.1:{self.server.server_port}"

    def close(self) -> None:
        self.server.shutdown()
        self.server.server_close()


@pytest.fixture
def target():
    stub = Target()
    yield stub
    stub.close()


def run_with_token(*args: str) -> subprocess.CompletedProcess:
    return subprocess.run(
        [sys.executable, str(HELPER), *args],
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
        env={"LAB_CONTROL_TOKEN": TOKEN},
    )


def test_slow_payments_asks_the_payment_provider_for_its_latency_fault(target):
    target.answers["/fault"] = (200, {"status": "injected", "fault": "latency"})
    ran = run_with_token("slow-payments", target.url, "15")
    assert (ran.returncode, ran.stdout) == (0, "slow for 15 s\n")
    assert target.seen == [
        ("POST", "/fault", "Bearer " + TOKEN, {"fault": "latency", "duration_s": 15})
    ]


def test_payment_reset_ends_the_fault_of_the_payment_provider(target):
    target.answers["/reset"] = (200, {"status": "reset"})
    ran = run_with_token("payment-reset", target.url)
    assert (ran.returncode, ran.stdout) == (0, "reset\n")
    assert target.seen == [("POST", "/reset", "Bearer " + TOKEN, {})]


def test_a_payment_provider_that_refuses_the_call_fails_the_step(target):
    target.answers["/fault"] = (401, {"error": "Control authentication required"})
    ran = run_with_token("slow-payments", target.url, "15")
    assert ran.returncode == 1
    assert ran.stdout == "the payment provider answered /fault with HTTP 401\n"
    gone = run_with_token("payment-reset", "http://127.0.0.1:1")
    assert gone.returncode == 1
    assert gone.stdout.startswith("the payment provider did not answer /reset: ")


@pytest.mark.parametrize("seconds", ["0", "16", "fast", "1.5"])
def test_a_fault_longer_than_the_chaos_lab_allows_is_refused(target, seconds):
    ran = run_with_token("slow-payments", target.url, seconds)
    assert ran.returncode == 2
    assert ran.stdout == "SECONDS must be a whole number from 1 to 15\n"
    assert target.seen == []


def test_a_call_to_the_payment_provider_needs_the_control_token(target):
    ran = run("payment-reset", target.url)
    assert ran.returncode == 2
    assert ran.stdout == "LAB_CONTROL_TOKEN is not set: the lab sets it for each run\n"
    assert target.seen == []


@pytest.mark.parametrize("fallbacks,said", [(3, "fallback"), (0, "waited")])
def test_paid_says_whether_the_shop_answered_with_its_fallback(target, fallbacks, said):
    payment = {"url": "http://chaos-target:5000/work", "fallbacks": fallbacks}
    target.answers["/health"] = (200, {"build": "1.5.0", "payment": payment})
    ran = run("paid", target.url)
    assert (ran.returncode, ran.stdout) == (0, said + "\n")
    assert [path for _, path, _, _ in target.seen] == ["/health"]


def test_the_payment_steps_in_process_print_their_line_and_exit_the_same(
    target, capsys
):
    env = {"LAB_CONTROL_TOKEN": TOKEN}
    target.answers["/fault"] = (200, {"status": "injected"})
    target.answers["/reset"] = (401, {"error": "Control authentication required"})
    target.answers["/health"] = (200, {"payment": {"fallbacks": 1}})
    steps = [
        (["slow-payments", target.url, "5"], env, 0),
        (["payment-reset", target.url], env, 1),
        (["payment-reset", "http://127.0.0.1:1"], env, 1),
        (["payment-reset", target.url], {}, 2),
        (["slow-payments", target.url, "99"], env, 2),
        (["paid", target.url], env, 0),
        (["paid", "http://127.0.0.1:1"], env, 1),
    ]
    assert [resilience_activity.main(argv, given) for argv, given, _ in steps] == [
        code for _, _, code in steps
    ]
    lines = capsys.readouterr().out.splitlines()
    assert lines[0] == "slow for 5 s"
    assert lines[1] == "the payment provider answered /reset with HTTP 401"
    assert lines[2].startswith("the payment provider did not answer /reset: ")
    assert lines[3:6] == [
        "LAB_CONTROL_TOKEN is not set: the lab sets it for each run",
        "SECONDS must be a whole number from 1 to 15",
        "fallback",
    ]
    assert lines[6].startswith("the shop did not answer: ")


@pytest.mark.parametrize(
    "calls,downstream,health,said",
    [
        ("orders", True, {"downstream": {"url": "x"}}, "calls the orders app"),
        (
            "payment",
            "payment",
            {"payment": {"url": "x"}},
            "pays at the payment provider",
        ),
        ("none", False, {}, "works alone"),
    ],
)
def test_shop_build_asks_for_the_build_and_waits_until_the_shop_runs_it(
    target, calls, downstream, health, said
):
    target.answers["/admin/build"] = (202, {"status": "restarting"})
    target.answers["/health"] = (200, {"build": "1.5.0", **health})
    ran = run_with_token("shop-build", target.url, "1.5.0", calls)
    assert (ran.returncode, ran.stdout) == (0, f"1.5.0 {said}\n")
    assert target.seen[0] == (
        "POST",
        "/admin/build",
        "Bearer " + TOKEN,
        {"build": "1.5.0", "downstream": downstream},
    )
    assert [path for _, path, _, _ in target.seen[1:]] == ["/health"]


def test_shop_build_fails_when_the_shop_does_not_run_it_in_time(
    target, capsys, monkeypatch
):
    monkeypatch.setattr(resilience_activity, "BUILD_WAIT_S", 0.3)
    env = {"LAB_CONTROL_TOKEN": TOKEN}
    target.answers["/admin/build"] = (202, {"status": "restarting"})
    target.answers["/health"] = (200, {"build": "1.0.0", "payment": {"url": "x"}})
    argv = ["shop-build", target.url, "1.0.0", "orders"]
    assert resilience_activity.main(argv, env) == 1
    assert capsys.readouterr().out == (
        "the shop did not run build 1.0.0 calling the orders app within 0.3 s: "
        "it runs build 1.0.0 and pays at the payment provider\n"
    )
    assert len([path for _, path, _, _ in target.seen if path == "/health"]) > 1


def test_shop_build_fails_when_the_shop_refuses_the_call(target, capsys):
    env = {"LAB_CONTROL_TOKEN": TOKEN}
    target.answers["/admin/build"] = (401, {"error": "Control token required"})
    argv = ["shop-build", target.url, "1.0.0", "orders"]
    assert resilience_activity.main(argv, env) == 1
    assert capsys.readouterr().out == "the shop answered /admin/build with HTTP 401\n"
    assert resilience_activity.main(["shop-build", target.url, "1.0.0", "x"], env) == 2
    assert capsys.readouterr().out == "CALLS must be orders, payment or none\n"
    assert resilience_activity.main(argv, {}) == 2
    assert [path for _, path, _, _ in target.seen] == ["/admin/build"]


def test_shop_health_prints_the_status_of_the_health_of_the_shop(target):
    target.answers["/health"] = (200, {"build": "1.0.0"})
    ran = run("shop-health", target.url)
    assert (ran.returncode, ran.stdout) == (0, "200\n")
    gone = run("shop-health", "http://127.0.0.1:1")
    assert (gone.returncode, gone.stdout) == (0, "0\n")


def test_paid_fails_when_the_shop_does_not_pay_at_the_payment_provider(target):
    target.answers["/health"] = (200, {"build": "1.0.0", "downstream": {}})
    ran = run("paid", target.url)
    assert (ran.returncode, ran.stdout) == (
        1,
        "the shop does not call the payment provider\n",
    )
    gone = run("paid", "http://127.0.0.1:1")
    assert gone.returncode == 1
    assert gone.stdout.startswith("the shop did not answer: ")

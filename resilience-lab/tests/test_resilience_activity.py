"""The step of the resilience lessons that reads a checkout of the shop.

Each test runs the real program as Tumult runs it, against a stub shop on a
loopback port."""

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

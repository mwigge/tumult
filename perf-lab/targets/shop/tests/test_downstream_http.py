"""The downstream call over real HTTP, to a stub on the loopback interface.

Nothing leaves the machine. No test waits a fixed time: a slow stub waits for
an event that the test sets once the call has given up.
"""

import socket
import threading
from collections.abc import Iterator
from http.client import BadStatusLine, RemoteDisconnected
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

import pytest

from shop import BUILDS, Downstream, Settings, Shop, call_downstream

LOOPBACK = "127.0.0.1"


class Stub(ThreadingHTTPServer):
    """A downstream that answers `status`, or waits for `release` when slow."""

    daemon_threads = True

    def __init__(self) -> None:
        self.status = 200
        self.slow = False
        self.release = threading.Event()
        self.paths: list[str] = []
        super().__init__((LOOPBACK, 0), StubHandler)


class StubHandler(BaseHTTPRequestHandler):
    server: Stub

    def log_message(self, format: str, *args: object) -> None:
        """The stub logs nothing."""

    def do_GET(self) -> None:
        self.server.paths.append(self.path)
        if self.server.slow:
            self.server.release.wait(timeout=5)
        try:
            self.send_response(self.server.status)
            self.send_header("Content-Length", "2")
            self.end_headers()
            self.wfile.write(b"{}")
        except (BrokenPipeError, ConnectionResetError):
            return


@pytest.fixture
def stub() -> Iterator[Stub]:
    server = Stub()
    thread = threading.Thread(
        target=server.serve_forever, kwargs={"poll_interval": 0.01}, daemon=True
    )
    thread.start()
    yield server
    server.release.set()
    server.shutdown()
    server.server_close()
    thread.join(timeout=5)


def at(port: int, path: str = "/pay?from=shop", timeout_ms: int = 300) -> Downstream:
    return Downstream(
        f"http://{LOOPBACK}:{port}{path}", LOOPBACK, port, path, timeout_ms
    )


def port_of(server: ThreadingHTTPServer) -> int:
    return server.server_address[1]


def test_the_call_asks_for_the_path_and_returns_the_status_of_the_answer(stub):
    assert call_downstream(at(port_of(stub)), 5) == 200
    stub.status = 503
    assert call_downstream(at(port_of(stub), "/health"), 5) == 503
    assert stub.paths == ["/pay?from=shop", "/health"]


def test_a_downstream_slower_than_the_timeout_raises_a_timeout(stub):
    stub.slow = True
    with pytest.raises(TimeoutError):
        call_downstream(at(port_of(stub)), 0.05)
    assert stub.paths == ["/pay?from=shop"]


def test_a_downstream_that_does_not_listen_refuses_the_connection():
    with socket.socket() as closed:
        closed.bind((LOOPBACK, 0))
        with pytest.raises(ConnectionRefusedError):
            call_downstream(at(closed.getsockname()[1]), 5)


def serve_once(listener: socket.socket, answer: bytes) -> threading.Thread:
    """Read one request, send `answer` (it may be empty) and hang up."""

    def once() -> None:
        connection, _ = listener.accept()
        with connection:
            connection.recv(65536)
            connection.sendall(answer)

    thread = threading.Thread(target=once, daemon=True)
    thread.start()
    return thread


@pytest.mark.parametrize(
    "answer,error",
    [(b"", RemoteDisconnected), (b"not http\r\n\r\n", BadStatusLine)],
)
def test_a_downstream_that_gives_no_http_answer_raises(answer, error):
    with socket.create_server((LOOPBACK, 0)) as listener:
        thread = serve_once(listener, answer)
        with pytest.raises(error):
            call_downstream(at(listener.getsockname()[1]), 5)
        thread.join(timeout=5)


def shop_with(downstream: Downstream, build: str) -> Shop:
    """A shop on the real clock with the real call; its service time is skipped."""
    settings = Settings(BUILDS[build], downstream=downstream)
    return Shop(settings, sleep=lambda _seconds: None)


def test_by_default_the_shop_calls_its_downstream_over_http(stub):
    stub.status = 503
    status, body = shop_with(at(port_of(stub)), "1.0.0").checkout()
    assert status == 503
    assert body["downstream"]["status"] == 503
    assert stub.paths == ["/pay?from=shop"]


def test_the_fallback_build_answers_near_its_timeout_when_a_real_downstream_is_slow(
    stub,
):
    stub.slow = True
    shop = shop_with(at(port_of(stub), timeout_ms=50), "1.4.0")
    status, body = shop.checkout()
    assert (status, body["status"]) == (200, "fallback")
    assert body["downstream"]["outcome"] == "timeout"
    assert 40 <= body["downstream"]["ms"] < 1000

"""The HTTP front of the shop, driven over a socket pair: no network, no sleep."""

import json
import logging
import os
import socket
import sys
import threading
import time
from dataclasses import dataclass
from pathlib import Path
from typing import Any

import pytest

import server as server_module
from server import (
    Handler,
    ShopServer,
    hand_over,
    listening_server,
    read_token,
    restart_command,
)
from shop import BUILDS, Downstream, Settings, Shop

TOKEN = "a-secure-test-token"
AUTH = {"Authorization": "Bearer " + TOKEN}


@dataclass
class Response:
    status: int
    headers: dict[str, str]
    body: Any


@pytest.fixture
def shop_server(clock):
    shop = Shop(Settings.from_env({}), clock=clock, sleep=clock.sleep)
    server = ShopServer(("127.0.0.1", 0), shop, TOKEN, bind=False)
    server.shut_down = threading.Event()
    server.shutdown = server.shut_down.set
    yield server
    server.server_close()


def request(
    method: str,
    path: str,
    headers: dict[str, str] | None = None,
    body: bytes | None = None,
) -> bytes:
    lines = [f"{method} {path} HTTP/1.1", "Host: shop"]
    lines += [f"{name}: {value}" for name, value in (headers or {}).items()]
    if body is not None and "Content-Length" not in (headers or {}):
        lines.append(f"Content-Length: {len(body)}")
    return ("\r\n".join(lines) + "\r\n\r\n").encode("latin-1") + (body or b"")


def control(path: str, payload: object, headers: dict[str, str] | None = None):
    return request("POST", path, AUTH if headers is None else headers, _json(payload))


def _json(payload: object) -> bytes:
    return payload if isinstance(payload, bytes) else json.dumps(payload).encode()


def exchange(server: ShopServer, *requests: bytes) -> list[Response]:
    """Send the requests on one connection and read every answer."""
    client, peer = socket.socketpair()
    with client:
        client.sendall(b"".join(requests))
        client.shutdown(socket.SHUT_WR)
        with peer:
            Handler(peer, ("lab", 0), server)
        data = b""
        while chunk := client.recv(65536):
            data += chunk
    return parse(data)


def parse(data: bytes) -> list[Response]:
    out = []
    while data:
        head, _, rest = data.partition(b"\r\n\r\n")
        status_line, *header_lines = head.decode("latin-1").split("\r\n")
        assert status_line.startswith("HTTP/1.1 ")
        headers = {}
        for line in header_lines:
            name, _, value = line.partition(":")
            headers[name.lower()] = value.strip()
        assert headers["content-type"] == "application/json"
        length = int(headers["content-length"])
        status = int(status_line.split()[1])
        out.append(Response(status, headers, json.loads(rest[:length])))
        data = rest[length:]
    return out


def test_one_connection_serves_several_requests_with_keep_alive(shop_server):
    answers = exchange(
        shop_server,
        request("GET", "/health"),
        request("GET", "/checkout"),
        request("GET", "/checkout"),
    )
    assert [answer.status for answer in answers] == [200, 200, 200]
    assert all("connection" not in answer.headers for answer in answers)
    assert answers[1].body["service_ms"] == 20
    assert shop_server.shop.health()["served"] == 2


class CountingSocket(socket.socket):
    """A socket that counts the writes the handler makes on it."""

    writes = 0

    def send(self, data, *args):
        CountingSocket.writes += 1
        return super().send(data, *args)

    def sendall(self, data, *args):
        CountingSocket.writes += 1
        return super().sendall(data, *args)


def test_each_answer_leaves_in_one_write_so_no_tcp_delay_is_added(shop_server):
    # Headers and body in two writes meet Nagle and delayed acks: 40 ms more.
    client, peer = socket.socketpair()
    counted = CountingSocket(fileno=peer.detach())
    CountingSocket.writes = 0
    with client:
        client.sendall(request("GET", "/checkout") + request("GET", "/health"))
        client.shutdown(socket.SHUT_WR)
        with counted:
            Handler(counted, ("lab", 0), shop_server)
        data = b""
        while chunk := client.recv(65536):
            data += chunk
    assert [answer.status for answer in parse(data)] == [200, 200]
    assert CountingSocket.writes == 2


def test_health_is_open_answers_at_once_and_counts_no_request(shop_server):
    answers = exchange(shop_server, *[request("GET", "/health")] * 3)
    assert [answer.status for answer in answers] == [200, 200, 200]
    assert answers[-1].body == {
        "status": "ok",
        "simulation": True,
        "build": "1.0.0",
        "workers": 8,
        "workers_available": 8,
        "queue_size": 32,
        "busy": 0,
        "waiting": 0,
        "requests": 0,
        "served": 0,
        "shed": 0,
        "faults": [],
    }
    assert answers[-1].headers["cache-control"] == "no-store"


def test_health_tells_the_true_load_while_workers_are_busy(shop_server):
    for _ in range(10):
        shop_server.shop.admit()
    (answer,) = exchange(shop_server, request("GET", "/health"))
    assert (answer.body["busy"], answer.body["waiting"]) == (8, 2)
    assert answer.body["requests"] == 10


def test_checkout_answers_503_at_once_when_the_queue_is_full(shop_server):
    for _ in range(40):
        shop_server.shop.admit()
    shed, health = exchange(
        shop_server, request("GET", "/checkout"), request("GET", "/health")
    )
    assert shed.status == 503
    assert shed.body["status"] == "shed"
    assert "connection" not in shed.headers
    assert health.body["shed"] == 1


def test_a_query_string_does_not_change_the_route(shop_server):
    (answer,) = exchange(shop_server, request("GET", "/checkout?user=7"))
    assert answer.status == 200


@pytest.mark.parametrize(
    "build,status,word",
    [("1.0.0", 503, "downstream_failed"), ("1.4.0", 200, "fallback")],
)
def test_a_slow_downstream_shows_in_the_checkout_and_in_health(
    clock, build, status, word
):
    def slow(_downstream: Downstream, timeout_s: float) -> int:
        clock.sleep(timeout_s)
        raise TimeoutError("timed out")

    downstream = Downstream("http://payments:5000/pay", "payments", 5000, "/pay", 300)
    settings = Settings(BUILDS[build], downstream=downstream)
    shop = Shop(settings, clock=clock, sleep=clock.sleep, call=slow)
    server = ShopServer(("127.0.0.1", 0), shop, TOKEN, bind=False)
    with server:
        checkout, health = exchange(
            server, request("GET", "/checkout"), request("GET", "/health")
        )
    assert (checkout.status, checkout.body["status"]) == (status, word)
    assert "connection" not in checkout.headers
    assert checkout.body["downstream"]["outcome"] == "timeout"
    assert health.body["downstream"]["timed_out"] == 1
    assert health.body["downstream"]["url"] == "http://payments:5000/pay"


@pytest.mark.parametrize(
    "method,path",
    [
        ("POST", "/admin/build"),
        ("POST", "/admin/fault"),
        ("POST", "/admin/reset"),
        ("POST", "/admin/other"),
        ("GET", "/admin/build"),
    ],
)
@pytest.mark.parametrize(
    "headers",
    [
        {},
        {"Authorization": TOKEN},
        {"Authorization": "Bearer " + TOKEN[:-1]},
        {"Authorization": "Bearer " + TOKEN + "x"},
        {"Authorization": "Bearer " + TOKEN[:-1] + "é"},
    ],
)
def test_every_control_call_needs_the_token(shop_server, method, path, headers):
    body = _json({"fault": "workers", "lose": 4, "duration_s": 5})
    (answer,) = exchange(shop_server, request(method, path, headers, body))
    assert answer.status == 401
    assert answer.headers["connection"] == "close"
    assert shop_server.shop.health()["faults"] == []
    assert shop_server.restart_build is None


def test_a_fault_call_starts_a_lease_that_health_shows_and_reset_ends(shop_server):
    fault, during, reset, after = exchange(
        shop_server,
        control("/admin/fault", {"fault": "workers", "lose": 4, "duration_s": 20}),
        request("GET", "/health"),
        control("/admin/reset", b""),
        request("GET", "/health"),
    )
    assert fault.status == 200
    assert fault.body == {
        "status": "injected",
        "faults": [{"fault": "workers", "lose": 4, "remaining_s": 20}],
        "max_duration_s": 30,
    }
    assert (during.body["status"], during.body["workers_available"]) == (
        "degraded",
        4,
    )
    assert reset.status == 200
    assert reset.body == {"status": "reset", "faults": []}
    assert (after.body["status"], after.body["workers_available"]) == ("ok", 8)


def test_a_latency_fault_call_slows_the_next_checkout(shop_server):
    fault, checkout = exchange(
        shop_server,
        control("/admin/fault", {"fault": "latency", "add_ms": 80, "duration_s": 5}),
        request("GET", "/checkout"),
    )
    assert fault.status == 200
    assert checkout.body["service_ms"] == 100


def test_a_build_call_answers_202_then_asks_for_a_restart_with_that_build(
    shop_server,
):
    (answer,) = exchange(shop_server, control("/admin/build", {"build": "1.1.0"}))
    assert answer.status == 202
    assert answer.body == {"status": "restarting", "build": "1.1.0", "from": "1.0.0"}
    assert answer.headers["connection"] == "close"
    assert shop_server.restart_build == "1.1.0"
    assert shop_server.shut_down.wait(timeout=5)


@pytest.fixture
def shop_with_downstream(clock):
    """A shop of the stack: it has a downstream, with the mode off at start."""
    env = {"SHOP_DOWNSTREAM_URL": "http://dr-orders:8080/health"}
    settings = Settings.from_env({**env, "SHOP_DOWNSTREAM_MODE": "off"})
    shop = Shop(settings, clock=clock, sleep=clock.sleep)
    server = ShopServer(("127.0.0.1", 0), shop, TOKEN, bind=False)
    server.shut_down = threading.Event()
    server.shutdown = server.shut_down.set
    yield server
    server.server_close()


@pytest.mark.parametrize("downstream,word", [(True, "on"), (False, "off")])
def test_a_build_call_may_set_the_downstream_mode_of_the_new_build(
    shop_with_downstream, downstream, word
):
    (answer,) = exchange(
        shop_with_downstream,
        control("/admin/build", {"build": "1.0.0", "downstream": downstream}),
    )
    assert answer.status == 202
    assert answer.body == {
        "status": "restarting",
        "build": "1.0.0",
        "from": "1.0.0",
        "downstream": word,
    }
    assert shop_with_downstream.restart_build == "1.0.0"
    assert shop_with_downstream.restart_downstream is downstream
    assert shop_with_downstream.shut_down.wait(timeout=5)


def test_a_build_call_without_a_mode_keeps_the_mode_of_the_start(
    shop_with_downstream,
):
    (answer,) = exchange(
        shop_with_downstream, control("/admin/build", {"build": "1.1.0"})
    )
    assert answer.status == 202
    assert "downstream" not in answer.body
    assert shop_with_downstream.restart_downstream is None


def test_a_shop_with_no_downstream_refuses_to_turn_the_mode_on(shop_server):
    (answer,) = exchange(
        shop_server, control("/admin/build", {"build": "1.0.0", "downstream": True})
    )
    assert answer.status == 400
    assert answer.body["error"] == (
        "The shop has no downstream to call: start it with SHOP_DOWNSTREAM_URL"
    )
    assert shop_server.restart_build is None
    # Off is what it does already, so the call goes through.
    (answer,) = exchange(
        shop_server, control("/admin/build", {"build": "1.0.0", "downstream": False})
    )
    assert answer.status == 202


@pytest.mark.parametrize(
    "path,payload",
    [
        ("/admin/build", {"build": "1.1.0", "downstream": "on"}),
        ("/admin/build", {"build": "1.1.0", "downstream": None}),
        ("/admin/build", {"build": "1.1.0", "downstream": 1}),
        ("/admin/build", {"downstream": True}),
        ("/admin/build", b""),
        ("/admin/build", b"not json"),
        ("/admin/build", b"\xff\xfe"),
        ("/admin/build", []),
        ("/admin/build", 5),
        ("/admin/build", "build"),
        ("/admin/build", {"build": "9.9.9"}),
        ("/admin/build", {"build": ["1.1.0"]}),
        ("/admin/build", {"build": "1.1.0", "now": True}),
        ("/admin/fault", {}),
        ("/admin/fault", 5),
        ("/admin/fault", {"fault": ["workers"], "lose": 4, "duration_s": 5}),
        ("/admin/fault", {"fault": "disk", "lose": 4, "duration_s": 5}),
        ("/admin/fault", {"fault": "workers", "lose": 4}),
        ("/admin/fault", {"fault": "workers", "add_ms": 4, "duration_s": 5}),
        ("/admin/fault", {"fault": "workers", "lose": 8, "duration_s": 5}),
        ("/admin/fault", {"fault": "latency", "add_ms": 50, "duration_s": 31}),
    ],
)
def test_a_bad_control_body_is_refused_and_changes_nothing(shop_server, path, payload):
    (answer,) = exchange(shop_server, control(path, payload))
    assert answer.status == 400
    assert answer.body["error"]
    assert answer.headers["connection"] == "close"
    assert shop_server.shop.health()["faults"] == []
    assert shop_server.restart_build is None


@pytest.mark.parametrize(
    "headers,body",
    [
        ({**AUTH, "Content-Length": "1025"}, b"{" + b" " * 1023 + b"}"),
        ({**AUTH, "Content-Length": "-1"}, b""),
        ({**AUTH, "Content-Length": "many"}, b""),
        ({**AUTH, "Content-Length": "40"}, b'{"build": "1.1.0"}'),
        ({**AUTH, "Transfer-Encoding": "chunked"}, b"0\r\n\r\n"),
    ],
)
def test_a_body_of_a_bad_size_is_refused(shop_server, headers, body):
    (answer,) = exchange(shop_server, request("POST", "/admin/build", headers, body))
    assert answer.status == 400
    assert answer.headers["connection"] == "close"
    assert shop_server.restart_build is None


def test_a_control_path_answers_405_to_get_with_the_token(shop_server):
    (answer,) = exchange(shop_server, request("GET", "/admin/reset", AUTH))
    assert answer.status == 405


def test_an_unknown_control_path_answers_404_with_the_token(shop_server):
    (answer,) = exchange(shop_server, control("/admin/restart", {"build": "1.1.0"}))
    assert answer.status == 404
    assert answer.headers["connection"] == "close"
    assert shop_server.restart_build is None


def test_a_client_that_leaves_before_the_answer_does_not_stop_the_shop(
    shop_server,
):
    client, peer = socket.socketpair()
    client.sendall(request("GET", "/checkout"))
    client.close()
    with peer:
        Handler(peer, ("lab", 0), shop_server)
    (answer,) = exchange(shop_server, request("GET", "/health"))
    assert answer.body["served"] == 1
    assert answer.body["busy"] == 0


@pytest.mark.parametrize(
    "raw",
    [
        request("GET", "/"),
        request("GET", "/admin"),
        request("POST", "/checkout", {}, b"{}"),
        request("POST", "/health", {}, b"{}"),
    ],
)
def test_unknown_routes_answer_404(shop_server, raw):
    (answer,) = exchange(shop_server, raw)
    assert answer.status == 404


def failed_request(server: ShopServer, error: Exception) -> None:
    try:
        raise error
    except Exception:
        server.handle_error(None, ("lab", 0))


def test_a_client_that_resets_its_connection_is_logged_without_a_traceback(
    shop_server, caplog, capsys
):
    caplog.set_level(logging.DEBUG, logger="server")
    failed_request(shop_server, ConnectionResetError(104, "reset by peer"))
    assert [record.levelno for record in caplog.records] == [logging.DEBUG]
    assert "Traceback" not in capsys.readouterr().err


def test_any_other_failure_of_a_request_is_logged_as_an_error_with_its_cause(
    shop_server, caplog, capsys
):
    failed_request(shop_server, RuntimeError("the shop broke"))
    (record,) = caplog.records
    assert record.levelno == logging.ERROR
    assert record.exc_info and "the shop broke" in str(record.exc_info[1])
    assert "Traceback" not in capsys.readouterr().err


def test_the_server_refuses_a_short_token(clock):
    shop = Shop(Settings.from_env({}), clock=clock, sleep=clock.sleep)
    with pytest.raises(ValueError, match="16"):
        ShopServer(("127.0.0.1", 0), shop, "short", bind=False)


def test_a_burst_of_new_connections_is_taken_while_the_server_is_busy(clock):
    # oha opens all the connections of a window at once. A listen queue of
    # 5, the default of socketserver, drops the others, and each of them
    # waits a second for the retry of its connect: a slow window in a lab.
    shop = Shop(Settings.from_env({}), clock=clock, sleep=clock.sleep)
    server = ShopServer(("127.0.0.1", 0), shop, TOKEN)
    burst, connected = [], 0
    try:
        for _ in range(64):
            client = socket.socket()
            client.settimeout(0.5)
            burst.append(client)
            # The server accepts nothing here; the kernel holds each one.
            try:
                client.connect(server.server_address)
            except TimeoutError:
                break
            connected += 1
    finally:
        for client in burst:
            client.close()
        server.server_close()
    assert connected == 64


def test_the_token_comes_from_the_environment_or_from_a_file(tmp_path):
    token_file = tmp_path / "token"
    token_file.write_text(TOKEN + "\n", encoding="utf-8")
    assert read_token({"LAB_CONTROL_TOKEN": TOKEN}) == TOKEN
    assert read_token({"LAB_CONTROL_TOKEN_FILE": str(token_file)}) == TOKEN
    with pytest.raises(ValueError, match="LAB_CONTROL_TOKEN"):
        read_token({})


def test_a_restart_runs_the_same_program_with_only_another_build():
    env = {"LAB_CONTROL_TOKEN_FILE": "/control/token", "SHOP_BUILD": "1.0.0"}
    program, argv, new_env = restart_command(env, "1.3.0")
    assert program == sys.executable
    assert argv[0] == sys.executable
    assert Path(argv[1]) == Path(server_module.__file__).resolve()
    assert new_env == {
        "LAB_CONTROL_TOKEN_FILE": "/control/token",
        "SHOP_BUILD": "1.3.0",
    }
    assert env["SHOP_BUILD"] == "1.0.0"


@pytest.mark.parametrize("downstream,mode", [(True, "on"), (False, "off")])
def test_a_restart_runs_the_new_build_with_the_downstream_mode_it_asked_for(
    downstream, mode
):
    env = {"SHOP_DOWNSTREAM_URL": "http://dr-orders:8080/health"}
    _, _, new_env = restart_command(env, "1.0.0", downstream)
    assert new_env == {**env, "SHOP_BUILD": "1.0.0", "SHOP_BUILD_DOWNSTREAM": mode}


def test_a_restart_with_no_mode_goes_back_to_the_mode_of_the_start():
    env = {
        "SHOP_DOWNSTREAM_URL": "http://dr-orders:8080/health",
        "SHOP_DOWNSTREAM_MODE": "off",
        "SHOP_BUILD_DOWNSTREAM": "on",
    }
    _, _, new_env = restart_command(env, "1.1.0")
    assert "SHOP_BUILD_DOWNSTREAM" not in new_env
    assert Settings.from_env(new_env).downstream is None
    assert env["SHOP_BUILD_DOWNSTREAM"] == "on"


def test_a_restart_names_the_listening_socket_it_hands_to_the_new_build():
    env = {"SHOP_BUILD": "1.0.0", "SHOP_LISTEN_FD": "9"}
    _, _, new_env = restart_command(env, "1.5.0", listen_fd=7)
    assert new_env == {"SHOP_BUILD": "1.5.0", "SHOP_LISTEN_FD": "7"}
    _, _, without = restart_command(env, "1.5.0")
    assert "SHOP_LISTEN_FD" not in without
    assert env["SHOP_LISTEN_FD"] == "9"


def read_all(client: socket.socket) -> bytes:
    data = b""
    while chunk := client.recv(65536):
        data += chunk
    return data


def test_a_client_that_connects_while_the_shop_restarts_waits_and_is_served(clock):
    # A build call restarts the shop. The build before hands its listening
    # socket over, so a client that connects in between waits in the queue
    # of the kernel and the new build serves it. A socket closed for the
    # restart refuses it: under load, thousands of failed requests.
    before = ShopServer(
        ("127.0.0.1", 0), Shop(Settings.from_env({}), clock=clock), TOKEN
    )
    address = before.server_address
    handed = hand_over(before)
    before.server_close()
    assert os.get_inheritable(handed)
    env = {"SHOP_BUILD": "1.5.0", "SHOP_LISTEN_FD": str(handed)}
    with socket.create_connection(address, timeout=5) as client:
        client.sendall(request("GET", "/health"))
        client.shutdown(socket.SHUT_WR)
        after = listening_server(env, Shop(Settings.from_env(env), clock=clock), TOKEN)
        try:
            assert after.server_address == address
            after.timeout = 5
            after.handle_request()
            data = read_all(client)
        finally:
            after.server_close()
    (answer,) = parse(data)
    assert answer.status == 200
    assert answer.body["build"] == "1.5.0"


def test_a_shop_with_no_socket_handed_over_listens_on_its_port(clock):
    shop = Shop(Settings.from_env({}), clock=clock)
    server = listening_server({"PORT": "0"}, shop, TOKEN)
    try:
        assert server.server_address[1] > 0
        with socket.create_connection(server.server_address, timeout=5) as client:
            client.sendall(request("GET", "/health"))
            client.shutdown(socket.SHUT_WR)
            server.timeout = 5
            server.handle_request()
            (answer,) = parse(read_all(client))
    finally:
        server.server_close()
    assert answer.status == 200


def read_answer(client: socket.socket) -> bytes:
    """One answer from a connection that stays open: its head and its body."""
    data = b""
    while b"\r\n\r\n" not in data:
        data += client.recv(65536)
    head, _, body = data.partition(b"\r\n\r\n")
    length = int(
        next(
            line.split(b":", 1)[1]
            for line in head.split(b"\r\n")
            if line.lower().startswith(b"content-length:")
        )
    )
    while len(body) < length:
        body += client.recv(65536)
    return head + b"\r\n\r\n" + body


@pytest.fixture
def serving(clock):
    """A shop that serves on a loopback port until the test ends."""
    server = ShopServer(
        ("127.0.0.1", 0), Shop(Settings.from_env({}), clock=clock), TOKEN
    )
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    yield server
    server.shutdown()
    server.server_close()


def test_a_restart_answers_an_open_connection_once_more_and_closes_it(serving):
    # A client of the build before, such as oha, sends its next request on
    # its open connection. The shop answers it, says it closes, and closes,
    # so no request is lost when the new build takes over.
    with socket.create_connection(serving.server_address, timeout=5) as client:
        client.sendall(request("GET", "/health"))
        (first,) = parse(read_answer(client))
        assert "connection" not in first.headers
        left: list[int] = []
        draining = threading.Thread(target=lambda: left.append(serving.drain(5)))
        draining.start()
        while not serving.draining:
            time.sleep(0.01)
        client.sendall(request("GET", "/health"))
        (last,) = parse(read_all(client))
        draining.join(timeout=5)
    assert last.status == 200
    assert last.headers["connection"] == "close"
    assert left == [0]


def test_a_restart_waits_for_an_idle_connection_only_as_long_as_it_may(serving):
    with socket.create_connection(serving.server_address, timeout=5):
        while serving.open_connections == 0:
            time.sleep(0.01)
        started = time.monotonic()
        assert serving.drain(0.2) == 1
        assert time.monotonic() - started >= 0.2


class OneRound(ShopServer):
    """A server that does not bind and serves one round, as a test seam."""

    seen: list["OneRound"] = []
    next_build: str | None = None
    next_downstream: bool | None = None

    def __init__(self, address, shop, token, bind=True):
        super().__init__(address, shop, token, bind=False)
        OneRound.seen.append(self)

    def serve_forever(self, poll_interval: float = 0.5) -> None:
        self.restart_build = OneRound.next_build
        self.restart_downstream = OneRound.next_downstream


@pytest.fixture
def one_round(monkeypatch):
    calls: list[tuple[str, list[str], dict[str, str]]] = []
    OneRound.seen = []
    OneRound.next_downstream = None
    monkeypatch.setattr(server_module, "ShopServer", OneRound)
    monkeypatch.setattr(os, "execve", lambda *args: calls.append(args))
    return calls


def test_main_serves_the_settings_and_restarts_with_the_asked_build(one_round):
    OneRound.next_build = "1.2.0"
    env = {"LAB_CONTROL_TOKEN": TOKEN, "SHOP_BUILD": "1.1.1", "PORT": "5001"}
    server_module.main(env)
    (served,) = OneRound.seen
    assert served.server_address == (server_module.ALL_INTERFACES, 5001)
    assert served.shop.settings.build.id == "1.1.1"
    ((program, argv, new_env),) = one_round
    assert new_env["SHOP_BUILD"] == "1.2.0"
    assert new_env["LAB_CONTROL_TOKEN"] == TOKEN
    assert (program, argv) == restart_command(env, "1.2.0")[:2]
    assert "SHOP_BUILD_DOWNSTREAM" not in new_env
    # The new build serves on the socket of this one: open, and inherited.
    handed = int(new_env["SHOP_LISTEN_FD"])
    try:
        assert os.get_inheritable(handed)
        assert served.socket.fileno() == -1
    finally:
        os.close(handed)


def test_main_serves_on_the_socket_the_build_before_handed_over(one_round):
    OneRound.next_build = None
    listening = socket.socket()
    listening.bind(("127.0.0.1", 0))
    listening.listen()
    address = listening.getsockname()
    handed = listening.detach()
    server_module.main({"LAB_CONTROL_TOKEN": TOKEN, "SHOP_LISTEN_FD": str(handed)})
    (served,) = OneRound.seen
    assert served.server_address == address
    assert one_round == []


def test_main_restarts_with_the_downstream_mode_the_build_call_asked_for(
    one_round,
):
    OneRound.next_build, OneRound.next_downstream = "1.0.0", True
    env = {
        "LAB_CONTROL_TOKEN": TOKEN,
        "SHOP_DOWNSTREAM_URL": "http://dr-orders:8080/health",
        "SHOP_DOWNSTREAM_MODE": "off",
    }
    server_module.main(env)
    assert OneRound.seen[0].shop.settings.downstream is None
    ((_, _, new_env),) = one_round
    assert new_env["SHOP_BUILD_DOWNSTREAM"] == "on"
    assert Settings.from_env(new_env).downstream is not None


def test_main_ends_without_a_restart_when_none_was_asked(one_round):
    OneRound.next_build = None
    server_module.main({"LAB_CONTROL_TOKEN": TOKEN})
    assert OneRound.seen[0].server_address == (server_module.ALL_INTERFACES, 5000)
    assert one_round == []

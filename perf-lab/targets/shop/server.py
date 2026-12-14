"""The HTTP front of the shop (see shop.py). HTTP/1.1 keep-alive is on, as
oha uses it.

    GET  /health        the shop now: build, workers, queue, faults and the
                        downstream. It is open, answers at once and counts no
                        request
    GET  /checkout      one request through the pool: 200, or 503 at once
                        when the queue is full. In downstream mode the request
                        also calls the downstream (see shop.py)
    POST /admin/build   {"build": "1.1.0"}: 202, then a restart with that build.
                        {"build": "1.0.0", "downstream": true} also turns the
                        downstream mode on (false: off) for that build, and
                        "downstream": "payment" calls the payment provider
                        instead; a call that does not say goes back to the
                        mode of the start
    POST /admin/fault   {"fault": "workers", "lose": 4, "duration_s": 20}
                        {"fault": "latency", "add_ms": 200, "duration_s": 20}
    POST /admin/reset   end every fault now

Every call under /admin/ needs `Authorization: Bearer <token>`. The token is
LAB_CONTROL_TOKEN, or the text of the file named by LAB_CONTROL_TOKEN_FILE,
and has at least 16 characters. The port is PORT (default 5000).

A build call restarts the shop with the same program. The shop hands its
listening socket to the new build (SHOP_LISTEN_FD), so a client that
connects during the restart waits in the queue of the kernel and the new
build serves it. A socket closed for the restart would refuse it: under
load, thousands of failed requests in the second the restart takes. Before
the restart the shop answers the next request of each open connection and
closes it (`ShopServer.drain`), so no request is cut short.
"""

from __future__ import annotations

import hmac
import json
import logging
import os
import socket
import sys
import threading
from collections.abc import Callable, Mapping
from http import HTTPStatus
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any, Literal
from urllib.parse import urlsplit

from shop import BUILDS, FAULT_FIELDS, MAX_LEASE_S, PAYMENT, Settings, Shop

# The shop is only on the isolated lab network, with no published port.
ALL_INTERFACES = "0.0.0.0"  # nosec B104
MAX_BODY = 1024
MIN_TOKEN = 16
# A keep-alive connection that sends nothing for this long is closed.
IDLE_TIMEOUT_S = 60
# How long a restart waits for the open connections to send their next
# request, which the shop answers and closes; an idle one is left.
DRAIN_S = 1.0
# New connections the kernel holds for the server: more than the users of
# any lesson (socketserver keeps 5).
LISTEN_QUEUE = 128
# The setting that carries the downstream mode a build call asked for.
BUILD_DOWNSTREAM = "SHOP_BUILD_DOWNSTREAM"
# The setting that carries the listening socket a build hands to the next.
LISTEN_FD = "SHOP_LISTEN_FD"
NO_DOWNSTREAM = "The shop has no downstream to call: start it with SHOP_DOWNSTREAM_URL"
NO_PAYMENT = "The shop has no payment provider to call: start it with SHOP_PAYMENT_URL"
# The mode a build call asks for: the downstream on or off, or the payment
# provider; and the word of each, in the answer and in BUILD_DOWNSTREAM.
Mode = bool | Literal["payment"]
MODE_WORDS: dict[Mode, str] = {True: "on", False: "off", PAYMENT: PAYMENT}
LOGGER = logging.getLogger(__name__)


def read_token(env: Mapping[str, str]) -> str:
    """The control token from the environment, or from the file it names."""
    token = env.get("LAB_CONTROL_TOKEN")
    if token:
        return token
    path = env.get("LAB_CONTROL_TOKEN_FILE")
    if not path:
        raise ValueError("Set LAB_CONTROL_TOKEN or LAB_CONTROL_TOKEN_FILE")
    return Path(path).read_text(encoding="utf-8").strip()


def build_request(payload: object) -> tuple[str, Mode | None]:
    """The build a control call asks for, and the downstream mode it asks
    for that build: True (on), False (off), "payment" (the payment
    provider), or None to keep the mode of the start."""
    if isinstance(payload, dict) and set(payload) <= {"build", "downstream"}:
        build = payload.get("build")
        downstream = payload.get("downstream")
        if (
            isinstance(build, str)
            and build in BUILDS
            and (
                "downstream" not in payload
                or isinstance(downstream, bool)
                or downstream == PAYMENT
            )
        ):
            return build, downstream
    raise ValueError(
        f'Expected {{"build": one of {", ".join(BUILDS)}}}, and "downstream": '
        'true, false or "payment" if the mode changes'
    )


def fault_request(payload: object) -> tuple[str, object, object]:
    """The fault kind, amount and duration a control call asks for."""
    kind = payload.get("fault") if isinstance(payload, dict) else None
    if (
        not isinstance(payload, dict)
        or not isinstance(kind, str)
        or kind not in FAULT_FIELDS
    ):
        raise ValueError(f"fault must be one of {', '.join(FAULT_FIELDS)}")
    keys = {"fault", FAULT_FIELDS[kind], "duration_s"}
    if set(payload) != keys:
        raise ValueError(f"Expected exactly the keys {', '.join(sorted(keys))}")
    return kind, payload[FAULT_FIELDS[kind]], payload["duration_s"]


def restart_command(
    env: Mapping[str, str],
    build: str,
    downstream: Mode | None = None,
    listen_fd: int | None = None,
) -> tuple[str, list[str], dict[str, str]]:
    """The same program again, with the same environment and another build.

    `downstream` is the mode the build call asked for; None leaves it out,
    so the new build goes back to the mode of the start. `listen_fd` is the
    listening socket the new build serves on (see `hand_over`).
    """
    program = sys.executable
    argv = [program, str(Path(__file__).resolve())]
    new_env = {**env, "SHOP_BUILD": build}
    new_env.pop(BUILD_DOWNSTREAM, None)
    new_env.pop(LISTEN_FD, None)
    if downstream is not None:
        new_env[BUILD_DOWNSTREAM] = MODE_WORDS[downstream]
    if listen_fd is not None:
        new_env[LISTEN_FD] = str(listen_fd)
    return program, argv, new_env


class ShopServer(ThreadingHTTPServer):
    """One shop behind a threading HTTP server; a thread for each connection."""

    daemon_threads = True
    # oha opens the connections of a window at once. The kernel holds this
    # many until the server takes them; one more waits a second to connect.
    request_queue_size = LISTEN_QUEUE

    def __init__(
        self, address: tuple[str, int], shop: Shop, token: str, bind: bool = True
    ) -> None:
        if len(token) < MIN_TOKEN:
            raise ValueError(f"The control token needs at least {MIN_TOKEN} characters")
        self.shop = shop
        self.authorization = ("Bearer " + token).encode()
        self.restart_build: str | None = None
        self.restart_downstream: Mode | None = None
        # While the shop drains for a restart, each answer closes its
        # connection. The connections still open, and their condition.
        self.draining = False
        self.open_connections = 0
        self._connections = threading.Condition()
        super().__init__(address, Handler, bind_and_activate=bind)

    def connection_opened(self) -> None:
        with self._connections:
            self.open_connections += 1

    def connection_closed(self) -> None:
        with self._connections:
            self.open_connections -= 1
            self._connections.notify_all()

    def drain(self, timeout_s: float) -> int:
        """Answer the next request of each open connection and close it, and
        wait until no connection is open, at most `timeout_s`. The shop has
        stopped taking connections, so the next build takes the new ones.
        The connections still open: idle ones, which no client uses."""
        self.draining = True
        with self._connections:
            self._connections.wait_for(
                lambda: self.open_connections == 0, timeout=timeout_s
            )
            return self.open_connections

    def handle_error(self, request: object, client_address: object) -> None:
        """A client that drops its connection is normal under load. Any other
        failure of a request is an error, logged with its cause."""
        if isinstance(sys.exc_info()[1], ConnectionError):
            LOGGER.debug("shop_client_gone client=%s", client_address)
            return
        LOGGER.exception("shop_request_failed client=%s", client_address)

    def request_restart(self, build: str, downstream: Mode | None = None) -> None:
        """Stop serving, so that the program starts again with this build,
        and the downstream mode a build call asked for, if any."""
        self.restart_build = build
        self.restart_downstream = downstream
        threading.Thread(target=self.shutdown, daemon=True).start()


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    timeout = IDLE_TIMEOUT_S
    server: ShopServer

    def setup(self) -> None:
        super().setup()
        self.server.connection_opened()

    def finish(self) -> None:
        try:
            super().finish()
        finally:
            self.server.connection_closed()

    def log_message(self, format: str, *args: Any) -> None:
        LOGGER.debug("shop_request " + format, *args)

    def do_GET(self) -> None:
        path = urlsplit(self.path).path
        if path.startswith("/admin/"):
            self.control(path, post=False)
            return
        if path == "/health":
            self.reply(200, self.server.shop.health())
            return
        if path == "/checkout":
            self.reply(*self.server.shop.checkout())
            return
        self.reply(404, {"error": "Not found"})

    def do_POST(self) -> None:
        path = urlsplit(self.path).path
        if not path.startswith("/admin/"):
            self.reply(404, {"error": "Not found"}, close=True)
            return
        self.control(path, post=True)

    def control(self, path: str, post: bool) -> None:
        """A control call: the token first, then the route, then the body."""
        sent = self.headers.get("Authorization", "").encode("latin-1", "replace")
        if not hmac.compare_digest(sent, self.server.authorization):
            self.reply(401, {"error": "Control token required"}, close=True)
            return
        action = self.actions().get(path)
        if action is None:
            self.reply(404, {"error": "Not found"}, close=True)
            return
        if not post:
            self.reply(405, {"error": "Use POST"}, close=True)
            return
        try:
            action(self.read_body())
        except ValueError as exc:
            self.reply(400, {"error": str(exc)}, close=True)

    def actions(self) -> dict[str, Callable[[bytes], None]]:
        return {
            "/admin/build": self.build,
            "/admin/fault": self.fault,
            "/admin/reset": self.reset,
        }

    def read_body(self) -> bytes:
        if "Transfer-Encoding" in self.headers:
            raise ValueError("Send the body with a Content-Length")
        length = int(self.headers.get("Content-Length", "0"))
        if not 0 <= length <= MAX_BODY:
            raise ValueError(f"The body must be at most {MAX_BODY} bytes")
        body = self.rfile.read(length)
        if len(body) != length:
            raise ValueError("The body ended early")
        return body

    def build(self, body: bytes) -> None:
        build, downstream = build_request(json.loads(body))
        settings = self.server.shop.settings
        if downstream is True and not settings.has_downstream:
            raise ValueError(NO_DOWNSTREAM)
        if downstream == PAYMENT and not settings.has_payment:
            raise ValueError(NO_PAYMENT)
        current = settings.build.id
        answer = {"status": "restarting", "build": build, "from": current}
        if downstream is not None:
            answer["downstream"] = MODE_WORDS[downstream]
        self.reply(202, answer, close=True)
        LOGGER.info(
            "restart_requested from=%s to=%s downstream=%s",
            current,
            build,
            answer.get("downstream", "as at start"),
        )
        self.server.request_restart(build, downstream)

    def fault(self, body: bytes) -> None:
        kind, amount, duration_s = fault_request(json.loads(body))
        self.server.shop.apply_fault(kind, amount, duration_s)
        faults = self.server.shop.health()["faults"]
        self.reply(
            200, {"status": "injected", "faults": faults, "max_duration_s": MAX_LEASE_S}
        )

    def reset(self, _body: bytes) -> None:
        self.server.shop.reset()
        self.reply(200, {"status": "reset", "faults": []})

    def reply(self, status: int, payload: dict[str, Any], close: bool = False) -> None:
        """Send the answer in one write. Headers and body in two small writes
        meet Nagle and delayed acks on a keep-alive connection: 40 ms more.
        A shop that drains for a restart closes the connection after it."""
        body = json.dumps(payload).encode()
        head = [
            f"{self.protocol_version} {status} {HTTPStatus(status).phrase}",
            "Content-Type: application/json",
            f"Content-Length: {len(body)}",
            "Cache-Control: no-store",
        ]
        if close or self.server.draining:
            head.append("Connection: close")
            self.close_connection = True
        self.log_request(status)
        try:
            self.wfile.write(("\r\n".join(head) + "\r\n\r\n").encode() + body)
        except (BrokenPipeError, ConnectionResetError):
            LOGGER.debug("shop_client_gone status=%d", status)


def listening_server(env: Mapping[str, str], shop: Shop, token: str) -> ShopServer:
    """The server of `shop`: on the listening socket the build before
    handed over (SHOP_LISTEN_FD), or on a new one bound to PORT."""
    port = int(env.get("PORT", "5000"))
    handed = env.get(LISTEN_FD)
    if not handed:
        return ShopServer((ALL_INTERFACES, port), shop, token)
    server = ShopServer((ALL_INTERFACES, port), shop, token, bind=False)
    server.socket.close()
    server.socket = socket.socket(fileno=int(handed))
    server.server_address = server.socket.getsockname()
    return server


def hand_over(server: ShopServer) -> int:
    """Take the listening socket from `server` for the next build: it stays
    open when the server closes, and the next program inherits it."""
    handed = server.socket.detach()
    os.set_inheritable(handed, True)
    return handed


def main(env: Mapping[str, str]) -> None:
    """Serve until a build call asks for a restart, then start again with it."""
    settings = Settings.from_env(env)
    server = listening_server(env, Shop(settings), read_token(env))
    LOGGER.info(
        "shop_started build=%s workers=%d queue=%d port=%d",
        settings.build.id,
        settings.workers,
        settings.queue_size,
        server.server_address[1],
    )
    server.serve_forever()
    if server.restart_build is None:
        server.server_close()
        return
    # The requests on open connections end before the new build starts.
    idle = server.drain(DRAIN_S)
    handed = hand_over(server)
    server.server_close()
    LOGGER.info("shop_restarting build=%s idle=%d", server.restart_build, idle)
    # A new build is this program again, with the same settings and another
    # build, in the downstream mode the build call asked for, on the same
    # listening socket.
    os.execve(
        *restart_command(env, server.restart_build, server.restart_downstream, handed)
    )


if __name__ == "__main__":
    logging.basicConfig(level=logging.INFO)
    main(os.environ)

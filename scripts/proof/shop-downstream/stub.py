#!/usr/bin/env python3
"""A stub downstream for the live proof of the downstream mode of the shop.

    GET  /pay     what the shop calls: 200 at once when the mode is "fine",
                  200 after delay_ms when it is "slow", 503 at once when "fail"
    GET  /health  200, with the mode
    POST /mode    {"mode": "slow", "delay_ms": 1500}: set the mode

It is a proof tool, not a lab service: /mode has no token, and the proof
publishes the stub on 127.0.0.1 only. The port is PORT (default 5000).
"""

from __future__ import annotations

import json
import logging
import os
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from typing import Any

# The stub runs in a disposable proof stack and publishes on 127.0.0.1 only.
ALL_INTERFACES = "0.0.0.0"  # nosec B104
MODES = ("fine", "slow", "fail")
MAX_DELAY_MS = 10_000
MAX_BODY = 1024
LOGGER = logging.getLogger("stub")


class Mode:
    """How /pay answers now. One lock guards it."""

    def __init__(self) -> None:
        self._lock = threading.Lock()
        self._name = "fine"
        self._delay_ms = 0

    def set(self, payload: object) -> dict[str, Any]:
        """Set the mode from a control call, and return it."""
        if not isinstance(payload, dict) or payload.get("mode") not in MODES:
            raise ValueError(f"mode must be one of {', '.join(MODES)}")
        delay_ms = payload.get("delay_ms", 0)
        if (
            isinstance(delay_ms, bool)
            or not isinstance(delay_ms, int)
            or not 0 <= delay_ms <= MAX_DELAY_MS
        ):
            raise ValueError(
                f"delay_ms must be a whole number from 0 to {MAX_DELAY_MS}"
            )
        with self._lock:
            self._name, self._delay_ms = payload["mode"], delay_ms
        return self.view()

    def view(self) -> dict[str, Any]:
        with self._lock:
            return {"mode": self._name, "delay_ms": self._delay_ms}


class StubServer(ThreadingHTTPServer):
    daemon_threads = True

    def __init__(self, port: int) -> None:
        self.mode = Mode()
        super().__init__((ALL_INTERFACES, port), Handler)


class Handler(BaseHTTPRequestHandler):
    server: StubServer

    def log_message(self, format: str, *args: Any) -> None:
        LOGGER.debug("stub_request " + format, *args)

    def do_GET(self) -> None:
        mode = self.server.mode.view()
        if self.path == "/health":
            self.reply(200, {"status": "ok", **mode})
            return
        if self.path != "/pay":
            self.reply(404, {"error": "Not found"})
            return
        if mode["mode"] == "fail":
            self.reply(503, {"status": "failing"})
            return
        if mode["mode"] == "slow":
            time.sleep(mode["delay_ms"] / 1000)
        self.reply(200, {"status": "paid"})

    def do_POST(self) -> None:
        if self.path != "/mode":
            self.reply(404, {"error": "Not found"})
            return
        try:
            length = int(self.headers.get("Content-Length", "0"))
            if not 0 < length <= MAX_BODY:
                raise ValueError(f"The body must be 1 to {MAX_BODY} bytes")
            mode = self.server.mode.set(json.loads(self.rfile.read(length)))
        except ValueError as exc:
            self.reply(400, {"error": str(exc)})
            return
        LOGGER.info("mode_set mode=%s delay_ms=%s", mode["mode"], mode["delay_ms"])
        self.reply(200, mode)

    def reply(self, status: int, payload: dict[str, Any]) -> None:
        body = json.dumps(payload).encode()
        try:
            self.send_response(status)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
        except (BrokenPipeError, ConnectionResetError):
            # The shop gives up on a slow answer and closes its connection.
            LOGGER.debug("stub_client_gone status=%d", status)


if __name__ == "__main__":
    logging.basicConfig(level=logging.INFO)
    StubServer(int(os.environ.get("PORT", "5000"))).serve_forever()

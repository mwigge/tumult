#!/usr/bin/env python3
"""Checks of the live proof of the downstream mode of the shop.

The shop runs in downstream mode, with the stub of stub.py as its downstream.
The checks drive both over HTTP and read what the shop answers when the
downstream is fine, failing and slow: build 1.0.0 first, then build 1.4.0,
the timeout-and-fallback build. Last, a fault lease must still end on its
own. Each answer of the shop is written to OUT as one JSON line.

    python3 check.py --shop URL --stub URL --token TOKEN --out FILE
                     [--downstream-url URL]

Exit 0 when every check passes, 1 when one fails, 2 when the shop or the
stub does not answer. No proxy is used.
"""

from __future__ import annotations

import argparse
import http.client
import json
import sys
import threading
import time
from collections.abc import Callable
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from typing import Any, TextIO
from urllib.parse import urlsplit

# The downstream of the shop in compose.yml: the stub, on the internal network.
DOWNSTREAM_URL = "http://payments:5000/pay"
# SHOP_DOWNSTREAM_TIMEOUT_MS in compose.yml, and the patience of build 1.0.0.
TIMEOUT_MS = 300
PATIENT_MS = 10_000
SLOW_MS = 1500
SLOW_CHECKOUTS = 5
BURST = 16
READY_S = 60
LEASE_S = 2

Answer = tuple[int, dict[str, Any]]


class Failed(Exception):
    """A check failed."""


class Unreachable(Exception):
    """The shop or the stub did not answer in time."""


def call(method: str, url: str, payload: object = None, token: str = "") -> Answer:
    """One HTTP call, and the status and JSON body of its answer."""
    parts = urlsplit(url)
    connection = http.client.HTTPConnection(
        parts.hostname or "", parts.port, timeout=15
    )
    headers = {"Authorization": f"Bearer {token}"} if token else {}
    body = None if payload is None else json.dumps(payload).encode()
    try:
        connection.request(method, parts.path or "/", body=body, headers=headers)
        response = connection.getresponse()
        return response.status, json.loads(response.read() or b"{}")
    finally:
        connection.close()


def wait_for(url: str, ready: Callable[[dict[str, Any]], bool], seconds: float):
    """Poll a health URL until its answer is ready. A refused connection is
    expected while a service starts, and kept as the last error."""
    deadline = time.monotonic() + seconds
    last: object = None
    while time.monotonic() < deadline:
        try:
            status, body = call("GET", url)
        except (OSError, http.client.HTTPException, ValueError) as exc:
            last = exc
        else:
            if status == 200 and ready(body):
                return body
            last = body
        time.sleep(0.2)
    raise Unreachable(f"{url} not ready after {seconds} s; last answer {last!r}")


def expect(label: str, condition: bool, seen: object) -> None:
    if not condition:
        raise Failed(f"{label}: saw {seen!r}")
    print(f"ok    {label}")


class Proof:
    def __init__(self, shop: str, stub: str, token: str, out: TextIO) -> None:
        self.shop, self.stub, self.token, self.out = shop, stub, token, out
        self._out_lock = threading.Lock()

    def mode(self, name: str, delay_ms: int = 0) -> None:
        payload = {"mode": name, "delay_ms": delay_ms}
        status, body = call("POST", self.stub + "/mode", payload)
        expect(f"the stub is {name}", status == 200 and body == payload, body)

    def checkout(self, label: str) -> tuple[int, dict[str, Any], float]:
        started = time.monotonic()
        status, body = call("GET", self.shop + "/checkout")
        wall_ms = round((time.monotonic() - started) * 1000, 1)
        record = {"label": label, "status": status, "wall_ms": wall_ms, "body": body}
        with self._out_lock:
            self.out.write(json.dumps(record) + "\n")
        return status, body, wall_ms

    def control(self, path: str, payload: object) -> Answer:
        return call("POST", self.shop + path, payload, self.token)

    def health(self) -> dict[str, Any]:
        return call("GET", self.shop + "/health")[1]


def outcome(body: dict[str, Any]) -> tuple[str, str | None, int | None]:
    downstream = body.get("downstream", {})
    return body.get("status", ""), downstream.get("outcome"), downstream.get("status")


def build_1_0_0(proof: Proof, downstream_url: str) -> None:
    health = proof.health()
    expect(
        "the shop runs build 1.0.0 in downstream mode",
        health["build"] == "1.0.0"
        and health.get("downstream", {}).get("url") == downstream_url
        and health["downstream"]["timeout_ms"] == PATIENT_MS,
        health,
    )
    proof.mode("fine")
    status, body, _ = proof.checkout("1.0.0 fine")
    expect(
        "1.0.0, fine: 200 ok", (status, *outcome(body)) == (200, "ok", "ok", 200), body
    )
    proof.mode("fail")
    status, body, _ = proof.checkout("1.0.0 fail")
    expect(
        "1.0.0, failing: 503 downstream_failed",
        (status, *outcome(body)) == (503, "downstream_failed", "failed", 503),
        body,
    )
    proof.mode("slow", SLOW_MS)
    status, body, wall_ms = proof.checkout("1.0.0 slow")
    expect(
        f"1.0.0, slow: 200 ok after the whole {SLOW_MS} ms",
        (status, *outcome(body)) == (200, "ok", "ok", 200)
        and body["downstream"]["ms"] >= SLOW_MS
        and wall_ms >= SLOW_MS,
        (wall_ms, body),
    )


def switch_to_1_4_0(proof: Proof, downstream_url: str) -> None:
    status, body = proof.control("/admin/build", {"build": "1.4.0"})
    expect("the build call answers 202", status == 202, body)
    health = wait_for(
        proof.shop + "/health", lambda body: body.get("build") == "1.4.0", READY_S
    )
    expect(
        f"1.4.0 keeps the downstream, waits {TIMEOUT_MS} ms and counts from zero",
        health.get("downstream")
        == {
            "url": downstream_url,
            "timeout_ms": TIMEOUT_MS,
            "calls": 0,
            "failed": 0,
            "timed_out": 0,
            "fallbacks": 0,
        },
        health,
    )


def is_fallback_in_time(status: int, body: dict[str, Any], wall_ms: float) -> bool:
    return (
        (status, *outcome(body)) == (200, "fallback", "timeout", None)
        and TIMEOUT_MS <= body["downstream"]["ms"] < SLOW_MS
        and wall_ms < SLOW_MS
    )


def build_1_4_0(proof: Proof) -> None:
    proof.mode("slow", SLOW_MS)
    for number in range(1, SLOW_CHECKOUTS + 1):
        status, body, wall_ms = proof.checkout(f"1.4.0 slow {number}")
        expect(
            f"1.4.0, slow: 200 fallback after {TIMEOUT_MS} ms"
            f" ({number} of {SLOW_CHECKOUTS})",
            is_fallback_in_time(status, body, wall_ms),
            (wall_ms, body),
        )
    with ThreadPoolExecutor(max_workers=BURST) as pool:
        answers = list(
            pool.map(proof.checkout, [f"1.4.0 burst {n}" for n in range(BURST)])
        )
    expect(
        f"1.4.0, slow: {BURST} checkouts at once all get the fallback in time",
        all(is_fallback_in_time(*answer) for answer in answers),
        answers,
    )
    timeouts = SLOW_CHECKOUTS + BURST
    downstream = proof.health()["downstream"]
    expect(
        f"health counts {timeouts} timeouts and {timeouts} fallbacks",
        (downstream["timed_out"], downstream["fallbacks"]) == (timeouts, timeouts),
        downstream,
    )
    proof.mode("fail")
    status, body, _ = proof.checkout("1.4.0 fail")
    expect(
        "1.4.0, failing: 200 fallback",
        (status, *outcome(body)) == (200, "fallback", "failed", 503),
        body,
    )
    proof.mode("fine")
    status, body, _ = proof.checkout("1.4.0 fine")
    expect(
        "1.4.0, fine: 200 ok", (status, *outcome(body)) == (200, "ok", "ok", 200), body
    )


def lease_ends_on_its_own(proof: Proof) -> None:
    fault = {"fault": "workers", "lose": 4, "duration_s": LEASE_S}
    status, body = proof.control("/admin/fault", fault)
    expect("a workers fault is a lease", status == 200, body)
    health = proof.health()
    expect(
        "the lease takes 4 workers away",
        (health["status"], health["workers_available"]) == ("degraded", 4),
        health,
    )
    status, body, _ = proof.checkout("1.4.0 during the lease")
    expect("1.4.0 still answers 200 ok during the lease", status == 200, body)
    health = wait_for(
        proof.shop + "/health",
        lambda body: body.get("faults") == [] and body.get("workers_available") == 8,
        LEASE_S + 10,
    )
    expect("the lease ends on its own", health["status"] == "ok", health)


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--shop", required=True)
    parser.add_argument("--stub", required=True)
    parser.add_argument("--token", required=True)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--downstream-url", default=DOWNSTREAM_URL)
    args = parser.parse_args(argv)
    try:
        wait_for(args.stub + "/health", lambda body: True, READY_S)
        wait_for(args.shop + "/health", lambda body: True, READY_S)
        with args.out.open("w", encoding="utf-8") as out:
            proof = Proof(args.shop, args.stub, args.token, out)
            build_1_0_0(proof, args.downstream_url)
            switch_to_1_4_0(proof, args.downstream_url)
            build_1_4_0(proof)
            lease_ends_on_its_own(proof)
    except Unreachable as exc:
        print(f"unreachable: {exc}")
        return 2
    except (Failed, KeyError, TypeError, ValueError) as exc:
        print(f"FAIL  {exc!r}")
        return 1
    except (OSError, http.client.HTTPException) as exc:
        print(f"FAIL  the shop or the stub stopped answering: {exc!r}")
        return 1
    print("PASS  the fallback build answers in time under a slow downstream")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))

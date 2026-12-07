"""The shop of the performance lab: a small service that behaves like a real
one under load and fits a laptop. It is a teaching target, not a real shop.

A request takes a worker for its service time. When every worker is busy it
waits in the queue, oldest first. When the queue is full it gets 503 at once.
The service time is a sleep, so the numbers do not depend on the laptop CPU.
With 8 workers and 20 ms a request the shop serves at most 400 requests a
second, and the knee is at 8 users.

Settings are read once at start, from the environment:

    SHOP_BUILD    the build to run, one of BUILDS (default 1.0.0)
    SHOP_WORKERS  workers in the pool, 1 to 64 (default 8)
    SHOP_QUEUE    places in the queue, 0 to 256 (default 32)

A build is a set of service times. A new build is a restart of the shop with
other settings, so every count and every fault starts again.
"""

from __future__ import annotations

import threading
import time
from collections import deque
from collections.abc import Callable, Mapping
from dataclasses import dataclass
from typing import Any

DEFAULT_BUILD = "1.0.0"
DEFAULT_WORKERS = 8
DEFAULT_QUEUE = 32
MAX_WORKERS = 64
MAX_QUEUE = 256
# The slow down of a leaking build stops here, so a lab left running stays usable.
LEAK_CAP_MS = 1000


@dataclass(frozen=True)
class Build:
    """The service times of one build of the shop.

    `slow_every`: every n-th request takes `slow_ms` instead (0: never).
    `leak_every`: one millisecond more for every n requests (0: no leak).
    """

    id: str
    base_ms: float
    slow_every: int = 0
    slow_ms: float = 0
    leak_every: int = 0

    def service_ms(self, number: int) -> float:
        """The service time of the request with this number (the first is 1)."""
        if self.slow_every and number % self.slow_every == 0:
            return self.slow_ms
        if not self.leak_every:
            return self.base_ms
        return self.base_ms + min((number - 1) // self.leak_every, LEAK_CAP_MS)


BUILDS = {
    build.id: build
    for build in (
        Build("1.0.0", base_ms=20),
        Build("1.1.0", base_ms=26),
        Build("1.1.1", base_ms=20, slow_every=50, slow_ms=400),
        Build("1.2.0", base_ms=15),
        Build("1.3.0", base_ms=20, leak_every=2000),
    )
}


@dataclass(frozen=True)
class Settings:
    """What the shop runs with. It does not change while the shop runs."""

    build: Build
    workers: int = DEFAULT_WORKERS
    queue_size: int = DEFAULT_QUEUE

    @classmethod
    def from_env(cls, env: Mapping[str, str]) -> Settings:
        name = env.get("SHOP_BUILD", DEFAULT_BUILD)
        if name not in BUILDS:
            raise ValueError(
                f"SHOP_BUILD must be one of {', '.join(BUILDS)}, not {name!r}"
            )
        return cls(
            build=BUILDS[name],
            workers=_bounded(env, "SHOP_WORKERS", DEFAULT_WORKERS, 1, MAX_WORKERS),
            queue_size=_bounded(env, "SHOP_QUEUE", DEFAULT_QUEUE, 0, MAX_QUEUE),
        )


def _bounded(
    env: Mapping[str, str], name: str, default: int, low: int, high: int
) -> int:
    """A whole number from the environment, between low and high."""
    text = env.get(name, str(default))
    if not text.isdigit() or not low <= int(text) <= high:
        raise ValueError(f"{name} must be a whole number from {low} to {high}")
    return int(text)


@dataclass(eq=False)
class Ticket:
    """One admitted request: its number, when it came and when it got a worker."""

    number: int
    admitted_at: float
    started_at: float | None = None


class Shop:
    """The worker pool and the queue. One lock guards all of its state."""

    def __init__(
        self,
        settings: Settings,
        clock: Callable[[], float] = time.monotonic,
        sleep: Callable[[float], None] = time.sleep,
    ) -> None:
        self.settings = settings
        self._clock = clock
        self._sleep = sleep
        self._lock = threading.Condition()
        self._busy = 0
        self._waiting: deque[Ticket] = deque()
        self._requests = 0
        self._served = 0
        self._shed = 0

    def admit(self) -> Ticket | None:
        """Give the request a worker, or a place in the queue, or None: shed."""
        with self._lock:
            self._dispatch()
            if self._busy >= self._capacity() and (
                len(self._waiting) >= self.settings.queue_size
            ):
                self._shed += 1
                return None
            self._requests += 1
            ticket = Ticket(self._requests, self._clock())
            self._waiting.append(ticket)
            self._dispatch()
            return ticket

    def wait(self, ticket: Ticket) -> float:
        """Block until the ticket has a worker, and return when it got one."""
        with self._lock:
            self._dispatch()
            while ticket.started_at is None:
                self._lock.wait()
                self._dispatch()
            return ticket.started_at

    def release(self, ticket: Ticket) -> None:
        """Give the worker of a finished request to the oldest waiting one."""
        with self._lock:
            self._busy -= 1
            self._served += 1
            self._dispatch()

    def service_ms(self, ticket: Ticket) -> float:
        """How long the request holds its worker."""
        return self.settings.build.service_ms(ticket.number)

    def checkout(self) -> tuple[int, dict[str, Any]]:
        """One request through the pool, as the HTTP status and body."""
        ticket = self.admit()
        if ticket is None:
            return 503, {
                "status": "shed",
                "error": "The queue is full",
                "build": self.settings.build.id,
                "simulation": True,
            }
        started_at = self.wait(ticket)
        service_ms = self.service_ms(ticket)
        try:
            self._sleep(service_ms / 1000)
        finally:
            self.release(ticket)
        return 200, {
            "status": "ok",
            "build": self.settings.build.id,
            "service_ms": service_ms,
            "queued_ms": round((started_at - ticket.admitted_at) * 1000, 3),
            "latency_ms": round((self._clock() - ticket.admitted_at) * 1000, 3),
            "simulation": True,
        }

    def health(self) -> dict[str, Any]:
        """What the shop does now. It takes no worker and counts no request."""
        with self._lock:
            self._dispatch()
            return {
                "status": "ok",
                "simulation": True,
                "build": self.settings.build.id,
                "workers": self.settings.workers,
                "workers_available": self._capacity(),
                "queue_size": self.settings.queue_size,
                "busy": self._busy,
                "waiting": len(self._waiting),
                "requests": self._requests,
                "served": self._served,
                "shed": self._shed,
            }

    def _capacity(self) -> int:
        return self.settings.workers

    def _dispatch(self) -> None:
        """Start the oldest waiting tickets while there are free workers."""
        started = False
        while self._waiting and self._busy < self._capacity():
            self._waiting.popleft().started_at = self._clock()
            self._busy += 1
            started = True
        if started:
            self._lock.notify_all()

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

from collections.abc import Mapping
from dataclasses import dataclass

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

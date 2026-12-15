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
    SHOP_DOWNSTREAM_URL         http://host[:port][/path] to call once for
                                each checkout (default: none, mode off)
    SHOP_DOWNSTREAM_TIMEOUT_MS  the timeout of the fallback build, 1 to
                                10000 (default 300)
    SHOP_DOWNSTREAM_MODE        on or off: whether a shop with a downstream
                                calls it from the start (default on)
    SHOP_BUILD_DOWNSTREAM       on or off: the mode a build call asked for,
                                which wins over SHOP_DOWNSTREAM_MODE for
                                that build only (set by the restart)

A build is a set of service times. A new build is a restart of the shop with
other settings, so every count and every fault starts again. A build call
may also turn the downstream mode on or off for the new build. A build call
that does not say goes back to the mode of the start.

A fault is a lease that ends on its own after at most 30 seconds. One lease
of each kind can run at a time, and a new one replaces the old:

    workers  `lose` workers, 1 to workers - 1, until the lease ends
    latency  `add_ms` to the service time of each request, up to 1000 ms

In downstream mode each checkout calls the downstream once with GET, after
its service time and while it holds its worker. An answer from 200 to 299 is
a success. Builds 1.0.0 to 1.3.0 wait up to 10 seconds and answer 503 when
the call fails. Build 1.4.0 waits only for its timeout and then answers 200
with the status "fallback". With the mode off, 1.4.0 is 1.0.0.
"""

from __future__ import annotations

import logging
import math
import threading
import time
from collections import deque
from collections.abc import Callable, Mapping
from dataclasses import asdict, dataclass
from http.client import HTTPConnection, HTTPException
from typing import Any, Literal
from urllib.parse import urlsplit

DEFAULT_BUILD = "1.0.0"
DEFAULT_WORKERS = 8
DEFAULT_QUEUE = 32
MAX_WORKERS = 64
MAX_QUEUE = 256
# The slow down of a leaking build stops here, so a lab left running stays usable.
LEAK_CAP_MS = 1000
MAX_LEASE_S = 30
MAX_ADD_MS = 1000
# Each fault kind and the name of its amount in the API.
FAULT_FIELDS = {"workers": "lose", "latency": "add_ms"}
DEFAULT_DOWNSTREAM_TIMEOUT_MS = 300
# A build with no timeout of its own still gives up here, so no worker waits forever.
PATIENT_TIMEOUT_MS = 10_000
LOGGER = logging.getLogger(__name__)


@dataclass(frozen=True)
class Build:
    """The service times of one build of the shop.

    `slow_every`: every n-th request takes `slow_ms` instead (0: never).
    `leak_every`: one millisecond more for every n requests (0: no leak).
    `fallback`: the build waits for the downstream only for the timeout of
    the setting, and answers the fallback when the call fails.
    """

    id: str
    base_ms: float
    slow_every: int = 0
    slow_ms: float = 0
    leak_every: int = 0
    fallback: bool = False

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
        Build("1.4.0", base_ms=20, fallback=True),
    )
}


@dataclass(frozen=True)
class Downstream:
    """The service the shop calls once for each checkout, in downstream mode.

    `url` is plain http to a host; `host`, `port` and `path` are read from it
    once. `timeout_ms` is the timeout of the fallback build.
    """

    url: str
    host: str
    port: int
    path: str
    timeout_ms: int = DEFAULT_DOWNSTREAM_TIMEOUT_MS

    @classmethod
    def from_env(cls, env: Mapping[str, str]) -> Downstream | None:
        """The downstream the environment names, or None: downstream mode off."""
        url = env.get("SHOP_DOWNSTREAM_URL", "")
        if not url:
            return None
        parts = urlsplit(url)
        try:
            port = 80 if parts.port is None else parts.port
        except ValueError as exc:
            raise _bad_url(url) from exc
        if (
            parts.scheme != "http"
            or not parts.hostname
            or port == 0
            or parts.username is not None
            or parts.fragment
            or any(char.isspace() for char in url)
        ):
            raise _bad_url(url)
        query = f"?{parts.query}" if parts.query else ""
        timeout_ms = _bounded(
            env,
            "SHOP_DOWNSTREAM_TIMEOUT_MS",
            DEFAULT_DOWNSTREAM_TIMEOUT_MS,
            1,
            PATIENT_TIMEOUT_MS,
        )
        return cls(url, parts.hostname, port, (parts.path or "/") + query, timeout_ms)


def _bad_url(url: str) -> ValueError:
    return ValueError(
        f"SHOP_DOWNSTREAM_URL must be http://host[:port][/path], not {url!r}"
    )


Outcome = Literal["ok", "failed", "timeout"]


@dataclass(frozen=True)
class Call:
    """One call of the downstream: how it ended, the HTTP status of its answer
    (None when there was none) and how long it took in ms."""

    outcome: Outcome
    status: int | None
    ms: float


def call_downstream(downstream: Downstream, timeout_s: float) -> int:
    """GET the downstream once and return the HTTP status of its answer.

    The timeout bounds the connection and each wait for the answer, and then
    raises TimeoutError. No answer raises another OSError or HTTPException.
    """
    connection = HTTPConnection(downstream.host, downstream.port, timeout=timeout_s)
    try:
        connection.request("GET", downstream.path)
        return connection.getresponse().status
    finally:
        connection.close()


@dataclass(frozen=True)
class Settings:
    """What the shop runs with. It does not change while the shop runs.

    `downstream` is the downstream the shop calls now: None with the mode
    off. `has_downstream` says whether the shop has one at all, so a build
    call may turn the mode on.
    """

    build: Build
    workers: int = DEFAULT_WORKERS
    queue_size: int = DEFAULT_QUEUE
    downstream: Downstream | None = None
    has_downstream: bool = False

    @classmethod
    def from_env(cls, env: Mapping[str, str]) -> Settings:
        name = env.get("SHOP_BUILD", DEFAULT_BUILD)
        if name not in BUILDS:
            raise ValueError(
                f"SHOP_BUILD must be one of {', '.join(BUILDS)}, not {name!r}"
            )
        downstream = Downstream.from_env(env)
        return cls(
            build=BUILDS[name],
            workers=_bounded(env, "SHOP_WORKERS", DEFAULT_WORKERS, 1, MAX_WORKERS),
            queue_size=_bounded(env, "SHOP_QUEUE", DEFAULT_QUEUE, 0, MAX_QUEUE),
            downstream=downstream if _downstream_on(env) else None,
            has_downstream=downstream is not None,
        )


def _downstream_on(env: Mapping[str, str]) -> bool:
    """Whether the shop calls its downstream: the mode a build call asked
    for, else the mode of the start."""
    start = _mode(env, "SHOP_DOWNSTREAM_MODE", "on")
    return _mode(env, "SHOP_BUILD_DOWNSTREAM", start) == "on"


def _mode(env: Mapping[str, str], name: str, default: str) -> str:
    mode = env.get(name, default)
    if mode not in ("on", "off"):
        raise ValueError(f"{name} must be on or off, not {mode!r}")
    return mode


def _bounded(
    env: Mapping[str, str], name: str, default: int, low: int, high: int
) -> int:
    """A whole number from the environment, between low and high."""
    text = env.get(name, str(default))
    if not text.isdigit() or not low <= int(text) <= high:
        raise ValueError(f"{name} must be a whole number from {low} to {high}")
    return int(text)


@dataclass(frozen=True)
class Lease:
    """A fault that ends on its own at `ends_at` on the shop clock."""

    kind: str
    amount: float
    ends_at: float

    def view(self, now: float) -> dict[str, Any]:
        return {
            "fault": self.kind,
            FAULT_FIELDS[self.kind]: self.amount,
            "remaining_s": round(self.ends_at - now, 1),
        }


def _finite(value: object) -> float | None:
    """The value as a finite number, or None. A bool is not a number here."""
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        return None
    try:
        number = float(value)
    except OverflowError:
        return None
    return number if math.isfinite(number) else None


def _lease_seconds(duration_s: object) -> float:
    seconds = _finite(duration_s)
    if seconds is None or not 0 < seconds <= MAX_LEASE_S:
        raise ValueError(
            f"duration_s must be a number of seconds above 0 and at most {MAX_LEASE_S}"
        )
    return seconds


def _fault_amount(kind: str, amount: object, workers: int) -> float:
    if kind not in FAULT_FIELDS:
        raise ValueError(f"fault must be one of {', '.join(FAULT_FIELDS)}")
    if kind == "latency":
        add_ms = _finite(amount)
        if add_ms is None or not 0 < add_ms <= MAX_ADD_MS:
            raise ValueError(
                f"add_ms must be a number above 0 and at most {MAX_ADD_MS}"
            )
        return add_ms
    lose = amount if isinstance(amount, int) and not isinstance(amount, bool) else 0
    if not 1 <= lose < workers:
        raise ValueError(
            f"lose must be a whole number of workers from 1 to {workers - 1};"
            " the shop keeps at least one"
        )
    return lose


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
        call: Callable[[Downstream, float], int] = call_downstream,
    ) -> None:
        self.settings = settings
        self._clock = clock
        self._sleep = sleep
        self._call = call
        self._lock = threading.Condition()
        self._busy = 0
        self._waiting: deque[Ticket] = deque()
        self._requests = 0
        self._served = 0
        self._shed = 0
        self._leases: dict[str, Lease] = {}
        self._outcomes: dict[Outcome, int] = {"ok": 0, "failed": 0, "timeout": 0}
        self._fallbacks = 0

    def apply_fault(self, kind: str, amount: object, duration_s: object) -> Lease:
        """Start a lease of this kind. It replaces a running one of the same kind."""
        value = _fault_amount(kind, amount, self.settings.workers)
        seconds = _lease_seconds(duration_s)
        with self._lock:
            lease = Lease(kind, value, self._clock() + seconds)
            self._leases[kind] = lease
            self._dispatch()
        LOGGER.info(
            "fault_applied kind=%s %s=%s duration_s=%s",
            kind,
            FAULT_FIELDS[kind],
            value,
            seconds,
        )
        return lease

    def reset(self) -> None:
        """End every lease now."""
        with self._lock:
            self._leases.clear()
            self._dispatch()
        LOGGER.info("faults_reset")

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
                self._lock.wait(timeout=self._until_workers_return())
                self._dispatch()
            return ticket.started_at

    def release(self, ticket: Ticket) -> None:
        """Give the worker of a finished request to the oldest waiting one."""
        with self._lock:
            self._busy -= 1
            self._served += 1
            self._dispatch()

    def service_ms(self, ticket: Ticket) -> float:
        """How long the request holds its worker: the build plus a latency fault."""
        with self._lock:
            lease = self._lease("latency")
        added = lease.amount if lease else 0
        return self.settings.build.service_ms(ticket.number) + added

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
        downstream = self.settings.downstream
        try:
            self._sleep(service_ms / 1000)
            call = self._call_downstream(downstream) if downstream else None
        finally:
            self.release(ticket)
        answer = {
            "status": "ok",
            "build": self.settings.build.id,
            "service_ms": service_ms,
            "queued_ms": round((started_at - ticket.admitted_at) * 1000, 3),
            "latency_ms": round((self._clock() - ticket.admitted_at) * 1000, 3),
            "simulation": True,
        }
        if call is None:
            return 200, answer
        return self._answer(answer, call)

    def _call_downstream(self, downstream: Downstream) -> Call:
        """Call the downstream once, with the timeout of the running build. The
        request holds its worker while it waits."""
        started = self._clock()
        status: int | None = None
        outcome: Outcome
        try:
            status = self._call(downstream, self._timeout_ms(downstream) / 1000)
            outcome = "ok" if 200 <= status < 300 else "failed"
        except TimeoutError:
            outcome = "timeout"
        except (OSError, HTTPException) as exc:
            LOGGER.debug("downstream_failed error=%r", exc)
            outcome = "failed"
        return Call(outcome, status, round((self._clock() - started) * 1000, 3))

    def _timeout_ms(self, downstream: Downstream) -> int:
        """How long the running build waits for the downstream."""
        if self.settings.build.fallback:
            return downstream.timeout_ms
        return PATIENT_TIMEOUT_MS

    def _answer(self, answer: dict[str, Any], call: Call) -> tuple[int, dict[str, Any]]:
        """The answer of a checkout that called the downstream: as it was when
        the call went well, else the fallback of the build, else a 503."""
        fallback = call.outcome != "ok" and self.settings.build.fallback
        with self._lock:
            self._outcomes[call.outcome] += 1
            self._fallbacks += fallback
        answer["downstream"] = asdict(call)
        if call.outcome == "ok":
            return 200, answer
        if fallback:
            return 200, {**answer, "status": "fallback"}
        return 503, {
            **answer,
            "status": "downstream_failed",
            "error": "The downstream failed",
        }

    def _downstream_view(self, downstream: Downstream) -> dict[str, Any]:
        """The downstream and how its calls ended. The caller holds the lock."""
        return {
            "url": downstream.url,
            "timeout_ms": self._timeout_ms(downstream),
            "calls": sum(self._outcomes.values()),
            "failed": self._outcomes["failed"],
            "timed_out": self._outcomes["timeout"],
            "fallbacks": self._fallbacks,
        }

    def health(self) -> dict[str, Any]:
        """What the shop does now. It takes no worker and counts no request."""
        with self._lock:
            self._dispatch()
            now = self._clock()
            faults = [
                lease.view(now)
                for lease in map(self._lease, list(self._leases))
                if lease
            ]
            health: dict[str, Any] = {
                "status": "degraded" if faults else "ok",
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
                "faults": faults,
            }
            if self.settings.downstream:
                health["downstream"] = self._downstream_view(self.settings.downstream)
            return health

    def _lease(self, kind: str) -> Lease | None:
        """The running lease of this kind. An ended lease is dropped here."""
        lease = self._leases.get(kind)
        if lease and self._clock() >= lease.ends_at:
            del self._leases[kind]
            return None
        return lease

    def _capacity(self) -> int:
        lease = self._lease("workers")
        return self.settings.workers - (int(lease.amount) if lease else 0)

    def _until_workers_return(self) -> float | None:
        """Seconds until a workers lease ends, or None when none runs."""
        lease = self._lease("workers")
        return lease.ends_at - self._clock() if lease else None

    def _dispatch(self) -> None:
        """Start the oldest waiting tickets while there are free workers."""
        started = False
        while self._waiting and self._busy < self._capacity():
            self._waiting.popleft().started_at = self._clock()
            self._busy += 1
            started = True
        if started:
            self._lock.notify_all()

"""Downstream mode: the shop calls one service for each checkout.

The downstream here is a fake on the fake clock. It answers a status after a
delay, or gives up at the timeout the shop asks for, as a socket does.
"""

from collections.abc import Callable
from http.client import BadStatusLine

import pytest
from conftest import FakeClock

from shop import (
    BUILDS,
    DEFAULT_DOWNSTREAM_TIMEOUT_MS,
    PATIENT_TIMEOUT_MS,
    Downstream,
    Settings,
    Shop,
)

URL = "http://payments:5000/pay"


class FakeDownstream:
    """A downstream on the fake clock. It answers `status` after `delay_ms`,
    or raises TimeoutError at the timeout the shop asks for, as a socket does.
    With `error` set it raises that instead of an answer: no connection."""

    def __init__(self, clock: FakeClock, status: int = 200, delay_ms: float = 5):
        self.clock = clock
        self.status = status
        self.delay_ms = delay_ms
        self.error: Exception | None = None
        self.during: Callable[[], None] = lambda: None
        self.timeouts: list[float] = []
        self.asked: list[Downstream] = []

    def __call__(self, downstream: Downstream, timeout_s: float) -> int:
        self.asked.append(downstream)
        self.timeouts.append(timeout_s)
        self.during()
        if self.delay_ms / 1000 > timeout_s:
            self.clock.sleep(timeout_s)
            raise TimeoutError("timed out")
        self.clock.sleep(self.delay_ms / 1000)
        if self.error:
            raise self.error
        return self.status


@pytest.fixture
def fake(clock) -> FakeDownstream:
    return FakeDownstream(clock)


def make_shop(
    clock: FakeClock, fake: FakeDownstream, build: str = "1.0.0", timeout_ms=300
) -> Shop:
    downstream = Downstream(URL, "payments", 5000, "/pay", timeout_ms)
    settings = Settings(BUILDS[build], downstream=downstream)
    return Shop(settings, clock=clock, sleep=clock.sleep, call=fake)


def test_downstream_mode_is_off_when_no_url_is_set():
    assert Settings.from_env({}).downstream is None
    assert Settings.from_env({"SHOP_DOWNSTREAM_URL": ""}).downstream is None


def test_the_downstream_is_read_from_the_environment():
    settings = Settings.from_env(
        {
            "SHOP_DOWNSTREAM_URL": "http://chaos-target:5000/work?from=shop",
            "SHOP_DOWNSTREAM_TIMEOUT_MS": "150",
        }
    )
    assert settings.downstream == Downstream(
        url="http://chaos-target:5000/work?from=shop",
        host="chaos-target",
        port=5000,
        path="/work?from=shop",
        timeout_ms=150,
    )


def test_the_downstream_defaults_to_port_80_the_root_path_and_a_300_ms_timeout():
    downstream = Settings.from_env({"SHOP_DOWNSTREAM_URL": "http://dr-app"}).downstream
    assert downstream is not None
    assert (downstream.port, downstream.path) == (80, "/")
    assert downstream.timeout_ms == DEFAULT_DOWNSTREAM_TIMEOUT_MS == 300


def test_the_longest_downstream_timeout_is_the_patience_of_the_other_builds():
    env = {
        "SHOP_DOWNSTREAM_URL": "http://dr-app:8080/health",
        "SHOP_DOWNSTREAM_TIMEOUT_MS": str(PATIENT_TIMEOUT_MS),
    }
    downstream = Settings.from_env(env).downstream
    assert downstream is not None
    assert downstream.timeout_ms == PATIENT_TIMEOUT_MS == 10_000


@pytest.mark.parametrize(
    "url",
    [
        "https://dr-app:8080/health",
        "ftp://dr-app/health",
        "dr-app:8080/health",
        "http:///health",
        "http://user:secret@dr-app/health",
        "http://dr-app/health#part",
        "http://dr-app:0/health",
        "http://dr-app:65536/health",
        "http://dr-app:port/health",
        "http://dr app/health",
        " http://dr-app/health",
    ],
)
def test_a_downstream_url_that_is_not_plain_http_to_a_host_is_refused(url):
    with pytest.raises(ValueError, match="SHOP_DOWNSTREAM_URL"):
        Settings.from_env({"SHOP_DOWNSTREAM_URL": url})


@pytest.mark.parametrize("timeout", ["0", "10001", "fast", "1.5", "-1"])
def test_a_downstream_timeout_out_of_range_is_refused(timeout):
    env = {
        "SHOP_DOWNSTREAM_URL": "http://dr-app",
        "SHOP_DOWNSTREAM_TIMEOUT_MS": timeout,
    }
    with pytest.raises(ValueError, match="SHOP_DOWNSTREAM_TIMEOUT_MS"):
        Settings.from_env(env)


ORDERS = "http://dr-orders:8080/health"


def test_a_shop_with_a_downstream_calls_it_from_the_start_by_default():
    settings = Settings.from_env({"SHOP_DOWNSTREAM_URL": ORDERS})
    assert settings.downstream is not None
    assert settings.has_downstream is True


def test_a_shop_may_start_with_its_downstream_mode_off():
    # The shop of the stack: the resilience lab turns the mode on for a run.
    settings = Settings.from_env(
        {"SHOP_DOWNSTREAM_URL": ORDERS, "SHOP_DOWNSTREAM_MODE": "off"}
    )
    assert settings.downstream is None
    assert settings.has_downstream is True


@pytest.mark.parametrize(
    "start,build,calls",
    [("off", "on", True), ("on", "off", False), ("off", "off", False)],
)
def test_the_mode_a_build_call_asked_for_wins_over_the_mode_of_the_start(
    start, build, calls
):
    settings = Settings.from_env(
        {
            "SHOP_DOWNSTREAM_URL": ORDERS,
            "SHOP_DOWNSTREAM_MODE": start,
            "SHOP_BUILD_DOWNSTREAM": build,
        }
    )
    assert (settings.downstream is not None) is calls
    assert settings.has_downstream is True


def test_a_shop_with_no_downstream_has_none_to_turn_on():
    settings = Settings.from_env({"SHOP_BUILD_DOWNSTREAM": "on"})
    assert settings.downstream is None
    assert settings.has_downstream is False


@pytest.mark.parametrize("name", ["SHOP_DOWNSTREAM_MODE", "SHOP_BUILD_DOWNSTREAM"])
@pytest.mark.parametrize("mode", ["yes", "ON", "1", ""])
def test_a_downstream_mode_other_than_on_or_off_is_refused(name, mode):
    env = {"SHOP_DOWNSTREAM_URL": ORDERS, name: mode}
    with pytest.raises(ValueError, match=f"{name} must be on or off"):
        Settings.from_env(env)


def test_the_downstream_cannot_be_changed_after_start():
    downstream = Settings.from_env({"SHOP_DOWNSTREAM_URL": "http://dr-app"}).downstream
    with pytest.raises(AttributeError):
        downstream.timeout_ms = 1  # type: ignore[misc,union-attr]


def test_with_downstream_mode_off_the_shop_calls_nothing_and_answers_as_before(
    clock, fake
):
    shop = Shop(Settings(BUILDS["1.0.0"]), clock=clock, sleep=clock.sleep, call=fake)
    status, body = shop.checkout()
    assert status == 200
    assert body == {
        "status": "ok",
        "build": "1.0.0",
        "service_ms": 20,
        "queued_ms": 0,
        "latency_ms": pytest.approx(20),
        "simulation": True,
    }
    assert fake.asked == []
    assert "downstream" not in shop.health()


def test_an_existing_build_answers_200_when_the_downstream_answers_fine(clock, fake):
    shop = make_shop(clock, fake)
    status, body = shop.checkout()
    assert status == 200
    assert body["status"] == "ok"
    assert body["service_ms"] == 20
    assert body["downstream"] == {"outcome": "ok", "status": 200, "ms": 5}
    assert body["latency_ms"] == pytest.approx(25)
    assert fake.asked == [shop.settings.downstream]


def test_an_existing_build_waits_for_a_slow_downstream_and_holds_its_worker(
    clock, fake
):
    shop = make_shop(clock, fake)
    busy: list[int] = []
    fake.during = lambda: busy.append(shop.health()["busy"])
    fake.delay_ms = 2000
    status, body = shop.checkout()
    assert status == 200
    assert body["status"] == "ok"
    assert body["downstream"] == {"outcome": "ok", "status": 200, "ms": 2000}
    assert body["latency_ms"] == pytest.approx(2020)
    assert busy == [1]
    assert shop.health()["busy"] == 0


def test_an_existing_build_waits_ten_seconds_before_it_gives_up(clock, fake):
    shop = make_shop(clock, fake)
    fake.delay_ms = 12_000
    status, body = shop.checkout()
    assert fake.timeouts == [PATIENT_TIMEOUT_MS / 1000]
    assert status == 503
    assert body["status"] == "downstream_failed"
    assert body["downstream"] == {"outcome": "timeout", "status": None, "ms": 10_000}
    assert body["latency_ms"] == pytest.approx(10_020)


@pytest.mark.parametrize("answer", [503, 500, 404, 302, 199])
def test_an_existing_build_answers_503_when_the_downstream_answers_an_error(
    clock, fake, answer
):
    shop = make_shop(clock, fake)
    fake.status = answer
    status, body = shop.checkout()
    assert status == 503
    assert body["status"] == "downstream_failed"
    assert body["error"] == "The downstream failed"
    assert body["build"] == "1.0.0"
    assert body["downstream"] == {"outcome": "failed", "status": answer, "ms": 5}
    assert shop.health()["busy"] == 0


@pytest.mark.parametrize("answer", [200, 201, 204, 299])
def test_any_answer_from_200_to_299_is_a_success(clock, fake, answer):
    fake.status = answer
    status, body = make_shop(clock, fake).checkout()
    assert (status, body["downstream"]["outcome"]) == (200, "ok")


def test_an_existing_build_answers_503_when_the_downstream_cannot_be_reached(
    clock, fake
):
    shop = make_shop(clock, fake)
    fake.error = ConnectionRefusedError(111, "Connection refused")
    status, body = shop.checkout()
    assert status == 503
    assert body["status"] == "downstream_failed"
    assert body["downstream"] == {"outcome": "failed", "status": None, "ms": 5}


def test_an_answer_that_is_not_http_is_a_failure(clock, fake):
    fake.error = BadStatusLine("not http")
    status, body = make_shop(clock, fake).checkout()
    assert (status, body["downstream"]["outcome"]) == (503, "failed")


def test_health_shows_the_downstream_and_counts_how_each_call_ended(clock, fake):
    shop = make_shop(clock, fake)
    shop.checkout()
    fake.status = 503
    shop.checkout()
    fake.error = ConnectionResetError(104, "reset by peer")
    shop.checkout()
    fake.delay_ms = 12_000
    shop.checkout()
    assert shop.health()["downstream"] == {
        "url": URL,
        "timeout_ms": PATIENT_TIMEOUT_MS,
        "calls": 4,
        "failed": 2,
        "timed_out": 1,
        "fallbacks": 0,
    }


@pytest.mark.parametrize("build", ["1.0.0", "1.4.0"])
def test_a_workers_fault_still_holds_and_ends_on_its_own_in_downstream_mode(
    clock, fake, build
):
    shop = make_shop(clock, fake, build)
    shop.apply_fault("workers", 4, 10)
    tickets = [shop.admit() for _ in range(8)]
    started = [ticket.started_at is not None for ticket in tickets if ticket]
    assert started == [True] * 4 + [False] * 4
    health = shop.health()
    assert (health["status"], health["workers_available"]) == ("degraded", 4)
    clock.sleep(10)
    health = shop.health()
    assert (health["status"], health["workers_available"]) == ("ok", 8)
    assert health["faults"] == []


def test_a_latency_fault_adds_to_the_service_time_and_not_to_the_downstream(
    clock, fake
):
    shop = make_shop(clock, fake)
    shop.apply_fault("latency", 100, 1)
    status, body = shop.checkout()
    assert status == 200
    assert body["service_ms"] == 120
    assert body["downstream"]["ms"] == 5
    assert body["latency_ms"] == pytest.approx(125)
    clock.sleep(1)
    assert shop.checkout()[1]["service_ms"] == 20
    assert shop.health()["faults"] == []


def test_the_fallback_build_answers_ok_when_the_downstream_answers_fine(clock, fake):
    shop = make_shop(clock, fake, "1.4.0")
    status, body = shop.checkout()
    assert status == 200
    assert (body["status"], body["build"], body["service_ms"]) == ("ok", "1.4.0", 20)
    assert body["downstream"] == {"outcome": "ok", "status": 200, "ms": 5}
    assert fake.timeouts == [0.3]


def test_the_fallback_build_gives_up_at_its_timeout_and_answers_the_fallback(
    clock, fake
):
    shop = make_shop(clock, fake, "1.4.0")
    busy: list[int] = []
    fake.during = lambda: busy.append(shop.health()["busy"])
    fake.delay_ms = 2000
    status, body = shop.checkout()
    assert status == 200
    assert body["status"] == "fallback"
    assert body["downstream"] == {"outcome": "timeout", "status": None, "ms": 300}
    assert body["latency_ms"] == pytest.approx(320)
    assert "error" not in body
    assert busy == [1]
    assert shop.health()["busy"] == 0


@pytest.mark.parametrize(
    "answer,error",
    [
        (503, None),
        (500, None),
        (200, ConnectionRefusedError(111, "Connection refused")),
        (200, BadStatusLine("not http")),
    ],
)
def test_the_fallback_build_answers_the_fallback_when_the_downstream_fails(
    clock, fake, answer, error
):
    shop = make_shop(clock, fake, "1.4.0")
    fake.status, fake.error = answer, error
    status, body = shop.checkout()
    assert status == 200
    assert body["status"] == "fallback"
    assert body["downstream"] == {
        "outcome": "failed",
        "status": None if error else answer,
        "ms": 5,
    }
    assert "error" not in body


def test_the_fallback_build_waits_as_long_as_its_timeout_setting_says(clock, fake):
    shop = make_shop(clock, fake, "1.4.0", timeout_ms=150)
    fake.delay_ms = 150
    assert shop.checkout()[1]["status"] == "ok"
    fake.delay_ms = 151
    status, body = shop.checkout()
    assert (status, body["status"]) == (200, "fallback")
    assert body["downstream"]["ms"] == 150
    assert fake.timeouts == [0.15, 0.15]


def test_health_shows_the_timeout_of_the_fallback_build_and_counts_its_fallbacks(
    clock, fake
):
    shop = make_shop(clock, fake, "1.4.0")
    shop.checkout()
    fake.status = 503
    shop.checkout()
    fake.delay_ms = 2000
    shop.checkout()
    assert shop.health()["downstream"] == {
        "url": URL,
        "timeout_ms": 300,
        "calls": 3,
        "failed": 1,
        "timed_out": 1,
        "fallbacks": 2,
    }


def test_a_latency_fault_does_not_shorten_the_timeout_of_the_fallback_build(
    clock, fake
):
    shop = make_shop(clock, fake, "1.4.0")
    shop.apply_fault("latency", 100, 1)
    fake.delay_ms = 2000
    status, body = shop.checkout()
    assert (status, body["status"]) == (200, "fallback")
    assert (body["service_ms"], body["downstream"]["ms"]) == (120, 300)
    assert body["latency_ms"] == pytest.approx(420)
    clock.sleep(1)
    status, body = shop.checkout()
    assert (body["service_ms"], body["downstream"]["ms"]) == (20, 300)
    assert shop.health()["faults"] == []


def test_the_fallback_build_without_a_downstream_answers_as_build_1_0_0(clock, fake):
    shop = Shop(Settings(BUILDS["1.4.0"]), clock=clock, sleep=clock.sleep, call=fake)
    status, body = shop.checkout()
    assert (status, body["status"], body["service_ms"]) == (200, "ok", 20)
    assert "downstream" not in body
    assert "downstream" not in shop.health()
    assert fake.asked == []

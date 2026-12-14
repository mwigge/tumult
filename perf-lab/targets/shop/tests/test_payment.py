"""The payment provider: a second downstream a build call may pick, and build
1.5.0, which stops calling a slow provider for a while.

The provider here is the fake downstream of test_downstream on the fake
clock, so no test waits on real time.
"""

import threading

import pytest
from conftest import FakeClock
from test_downstream import FakeDownstream
from test_server import TOKEN, control, exchange

from server import ShopServer, restart_command
from shop import (
    BREAKER_FAILURES,
    BREAKER_OPEN_S,
    BUILDS,
    DEFAULT_DOWNSTREAM_TIMEOUT_MS,
    Downstream,
    Settings,
    Shop,
)

ORDERS = "http://dr-orders:8080/health"
PAYMENTS = "http://chaos-target:5000/work"


@pytest.fixture
def fake(clock) -> FakeDownstream:
    return FakeDownstream(clock)


def paying_shop(clock: FakeClock, fake: FakeDownstream, build: str) -> Shop:
    """A shop that calls the payment provider for each checkout."""
    payment = Downstream(PAYMENTS, "chaos-target", 5000, "/work", 300, "payment")
    settings = Settings(BUILDS[build], downstream=payment)
    return Shop(settings, clock=clock, sleep=clock.sleep, call=fake)


def test_the_payment_provider_is_read_from_the_environment():
    settings = Settings.from_env({"SHOP_PAYMENT_URL": PAYMENTS})
    assert settings.has_payment is True
    assert settings.has_downstream is False
    # A shop calls its payment provider only when a build call asks.
    assert settings.downstream is None


def test_a_build_call_may_pick_the_payment_provider_for_the_new_build():
    env = {
        "SHOP_DOWNSTREAM_URL": ORDERS,
        "SHOP_DOWNSTREAM_MODE": "off",
        "SHOP_PAYMENT_URL": PAYMENTS,
        "SHOP_DOWNSTREAM_TIMEOUT_MS": "250",
        "SHOP_BUILD_DOWNSTREAM": "payment",
    }
    settings = Settings.from_env(env)
    assert settings.downstream == Downstream(
        url=PAYMENTS,
        host="chaos-target",
        port=5000,
        path="/work",
        timeout_ms=250,
        name="payment",
    )
    assert (settings.has_downstream, settings.has_payment) == (True, True)


def test_the_payment_provider_waits_for_the_timeout_of_the_downstream_by_default():
    env = {"SHOP_PAYMENT_URL": PAYMENTS, "SHOP_BUILD_DOWNSTREAM": "payment"}
    payment = Settings.from_env(env).downstream
    assert payment is not None
    assert payment.timeout_ms == DEFAULT_DOWNSTREAM_TIMEOUT_MS


def test_a_shop_with_no_payment_provider_has_none_to_call():
    settings = Settings.from_env(
        {"SHOP_DOWNSTREAM_URL": ORDERS, "SHOP_BUILD_DOWNSTREAM": "payment"}
    )
    assert settings.downstream is None
    assert settings.has_payment is False


@pytest.mark.parametrize(
    "url", ["https://chaos-target/work", "chaos-target:5000", "http://a b/work"]
)
def test_a_payment_url_that_is_not_plain_http_to_a_host_is_refused(url):
    with pytest.raises(ValueError, match="SHOP_PAYMENT_URL must be http://"):
        Settings.from_env({"SHOP_PAYMENT_URL": url})


def test_the_payment_provider_is_no_mode_of_the_start():
    # The start mode says whether the downstream is called; the payment
    # provider is only ever picked by a build call.
    env = {"SHOP_PAYMENT_URL": PAYMENTS, "SHOP_DOWNSTREAM_MODE": "payment"}
    with pytest.raises(ValueError, match="SHOP_DOWNSTREAM_MODE must be on or off"):
        Settings.from_env(env)


def test_a_checkout_and_health_name_the_payment_provider_they_call(clock, fake):
    shop = paying_shop(clock, fake, "1.0.0")
    status, body = shop.checkout()
    assert status == 200
    assert body["payment"] == {"outcome": "ok", "status": 200, "ms": 5}
    assert "downstream" not in body
    health = shop.health()
    assert health["payment"] == {
        "url": PAYMENTS,
        "timeout_ms": 10_000,
        "calls": 1,
        "failed": 0,
        "timed_out": 0,
        "fallbacks": 0,
    }
    assert "downstream" not in health


def test_a_build_without_a_timeout_waits_for_each_slow_payment(clock, fake):
    shop = paying_shop(clock, fake, "1.0.0")
    fake.delay_ms = 400
    answers = [shop.checkout() for _ in range(5)]
    assert [status for status, _ in answers] == [200] * 5
    assert [body["latency_ms"] for _, body in answers] == [pytest.approx(420)] * 5
    assert len(fake.asked) == 5


def test_the_fallback_build_without_a_breaker_waits_for_the_timeout_each_time(
    clock, fake
):
    shop = paying_shop(clock, fake, "1.4.0")
    fake.delay_ms = 400
    answers = [shop.checkout()[1] for _ in range(5)]
    assert [body["status"] for body in answers] == ["fallback"] * 5
    assert [body["latency_ms"] for body in answers] == [pytest.approx(320)] * 5
    assert len(fake.asked) == 5
    assert "breaker" not in shop.health()["payment"]


def test_the_breaker_build_answers_as_the_fallback_build_while_payments_work(
    clock, fake
):
    shop = paying_shop(clock, fake, "1.5.0")
    status, body = shop.checkout()
    assert (status, body["status"], body["build"]) == (200, "ok", "1.5.0")
    assert body["payment"] == {"outcome": "ok", "status": 200, "ms": 5}
    assert fake.timeouts == [0.3]
    assert shop.health()["payment"]["breaker"] == "closed"


def test_slow_payments_in_a_row_open_the_breaker_and_the_shop_stops_asking(clock, fake):
    shop = paying_shop(clock, fake, "1.5.0")
    fake.delay_ms = 400
    slow = [shop.checkout()[1] for _ in range(BREAKER_FAILURES)]
    assert [body["payment"]["outcome"] for body in slow] == ["timeout"] * 3
    assert shop.health()["payment"]["breaker"] == "open"
    status, body = shop.checkout()
    assert (status, body["status"]) == (200, "fallback")
    assert body["payment"] == {"outcome": "skipped", "status": None, "ms": 0}
    assert body["latency_ms"] == pytest.approx(20)
    assert len(fake.asked) == BREAKER_FAILURES
    view = shop.health()["payment"]
    assert (view["calls"], view["timed_out"], view["skipped"]) == (3, 3, 1)
    assert view["fallbacks"] == 4


def test_a_payment_that_works_between_failures_keeps_the_breaker_closed(clock, fake):
    shop = paying_shop(clock, fake, "1.5.0")
    for delay in (400, 400, 5, 400, 400, 5):
        fake.delay_ms = delay
        shop.checkout()
    assert shop.health()["payment"]["breaker"] == "closed"
    assert len(fake.asked) == 6


def test_failed_payments_open_the_breaker_as_slow_ones_do(clock, fake):
    shop = paying_shop(clock, fake, "1.5.0")
    fake.status = 503
    for _ in range(BREAKER_FAILURES):
        shop.checkout()
    assert shop.health()["payment"]["breaker"] == "open"


def open_breaker(shop: Shop, fake: FakeDownstream) -> None:
    fake.delay_ms = 400
    for _ in range(BREAKER_FAILURES):
        shop.checkout()


def test_after_its_open_time_the_breaker_tries_one_payment_and_closes_when_it_works(
    clock, fake
):
    shop = paying_shop(clock, fake, "1.5.0")
    open_breaker(shop, fake)
    clock.sleep(BREAKER_OPEN_S - 1)
    assert shop.checkout()[1]["payment"]["outcome"] == "skipped"
    clock.sleep(1)
    fake.delay_ms = 5
    status, body = shop.checkout()
    assert (status, body["status"], body["payment"]["outcome"]) == (200, "ok", "ok")
    assert shop.health()["payment"]["breaker"] == "closed"
    assert shop.checkout()[1]["payment"]["outcome"] == "ok"


def test_a_trial_that_fails_keeps_the_breaker_open_for_its_open_time_again(clock, fake):
    shop = paying_shop(clock, fake, "1.5.0")
    open_breaker(shop, fake)
    clock.sleep(BREAKER_OPEN_S)
    assert shop.checkout()[1]["payment"]["outcome"] == "timeout"
    assert shop.health()["payment"]["breaker"] == "open"
    clock.sleep(BREAKER_OPEN_S - 1)
    assert shop.checkout()[1]["payment"]["outcome"] == "skipped"
    assert len(fake.asked) == BREAKER_FAILURES + 1


def test_while_the_trial_waits_the_other_checkouts_do_not_ask(clock, fake):
    shop = paying_shop(clock, fake, "1.5.0")
    open_breaker(shop, fake)
    clock.sleep(BREAKER_OPEN_S)
    during: list[dict] = []
    fake.during = lambda: during.append(shop.checkout()[1])
    fake.delay_ms = 5
    shop.checkout()
    # The other checkout came while the trial waited for its answer.
    assert [body["payment"]["outcome"] for body in during] == ["skipped"]
    assert len(fake.asked) == BREAKER_FAILURES + 1


def test_the_breaker_build_with_the_mode_off_answers_as_build_1_0_0(clock, fake):
    shop = Shop(Settings(BUILDS["1.5.0"]), clock=clock, sleep=clock.sleep, call=fake)
    status, body = shop.checkout()
    assert (status, body["status"], body["service_ms"]) == (200, "ok", 20)
    assert "payment" not in body and "downstream" not in body
    assert fake.asked == []


@pytest.fixture
def shop_of_the_stack(clock):
    """The shop of the stack: the orders app as its downstream, mode off, and
    the payment provider."""
    env = {
        "SHOP_DOWNSTREAM_URL": ORDERS,
        "SHOP_DOWNSTREAM_MODE": "off",
        "SHOP_PAYMENT_URL": PAYMENTS,
    }
    shop = Shop(Settings.from_env(env), clock=clock, sleep=clock.sleep)
    server = ShopServer(("127.0.0.1", 0), shop, TOKEN, bind=False)
    server.shut_down = threading.Event()
    server.shutdown = server.shut_down.set
    yield server
    server.server_close()


def test_a_build_call_may_ask_the_new_build_to_call_the_payment_provider(
    shop_of_the_stack,
):
    (answer,) = exchange(
        shop_of_the_stack,
        control("/admin/build", {"build": "1.5.0", "downstream": "payment"}),
    )
    assert answer.status == 202
    assert answer.body == {
        "status": "restarting",
        "build": "1.5.0",
        "from": "1.0.0",
        "downstream": "payment",
    }
    assert shop_of_the_stack.restart_build == "1.5.0"
    assert shop_of_the_stack.restart_downstream == "payment"
    assert shop_of_the_stack.shut_down.wait(timeout=5)


def test_a_shop_with_no_payment_provider_refuses_to_call_one(clock):
    shop = Shop(
        Settings.from_env({"SHOP_DOWNSTREAM_URL": ORDERS}),
        clock=clock,
        sleep=clock.sleep,
    )
    server = ShopServer(("127.0.0.1", 0), shop, TOKEN, bind=False)
    try:
        (answer,) = exchange(
            server,
            control("/admin/build", {"build": "1.0.0", "downstream": "payment"}),
        )
    finally:
        server.server_close()
    assert answer.status == 400
    assert answer.body["error"] == (
        "The shop has no payment provider to call: start it with SHOP_PAYMENT_URL"
    )
    assert server.restart_build is None


def test_a_restart_runs_the_new_build_with_the_payment_provider_it_asked_for():
    env = {
        "SHOP_DOWNSTREAM_URL": ORDERS,
        "SHOP_DOWNSTREAM_MODE": "off",
        "SHOP_PAYMENT_URL": PAYMENTS,
    }
    _, _, new_env = restart_command(env, "1.5.0", "payment")
    assert new_env == {**env, "SHOP_BUILD": "1.5.0", "SHOP_BUILD_DOWNSTREAM": "payment"}
    settings = Settings.from_env(new_env)
    assert settings.downstream is not None
    assert settings.downstream.url == PAYMENTS
    # A plain build call after it goes back to the shop alone.
    _, _, alone = restart_command(new_env, "1.0.0")
    assert Settings.from_env(alone).downstream is None

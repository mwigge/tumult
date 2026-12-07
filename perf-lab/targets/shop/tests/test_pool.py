"""Queueing in the shop: the worker pool, the queue and 503 shedding.

Time is a fake clock. A closed loop of users on that clock shows the knee at
8 users, Little's law past it, and shedding past the queue.
"""

import heapq
import itertools
import threading
import time

import pytest
from conftest import FakeClock

from shop import BUILDS, Settings, Shop, Ticket


def make_shop(clock: FakeClock, workers: int = 8, queue_size: int = 32) -> Shop:
    settings = Settings(BUILDS["1.0.0"], workers=workers, queue_size=queue_size)
    return Shop(settings, clock=clock, sleep=clock.sleep)


def test_eight_requests_start_at_once_and_the_next_32_wait_in_the_queue(clock):
    shop = make_shop(clock)
    tickets = [shop.admit() for _ in range(40)]
    assert all(ticket is not None for ticket in tickets)
    started = [ticket.started_at is not None for ticket in tickets if ticket]
    assert started == [True] * 8 + [False] * 32
    health = shop.health()
    assert (health["busy"], health["waiting"], health["shed"]) == (8, 32, 0)


def test_the_request_after_a_full_queue_is_shed_at_once(clock):
    shop = make_shop(clock)
    for _ in range(40):
        shop.admit()
    assert shop.admit() is None
    status, body = shop.checkout()
    assert status == 503
    assert body["status"] == "shed"
    health = shop.health()
    assert (health["busy"], health["waiting"], health["shed"]) == (8, 32, 2)


def test_a_shed_request_does_not_count_as_a_request_of_the_build(clock):
    shop = make_shop(clock, workers=1, queue_size=0)
    first = shop.admit()
    assert shop.admit() is None
    assert first is not None
    shop.release(first)
    second = shop.admit()
    assert second is not None
    assert (first.number, second.number) == (1, 2)
    assert shop.health()["requests"] == 2


def test_a_queue_of_zero_sheds_as_soon_as_every_worker_is_busy(clock):
    shop = make_shop(clock, workers=2, queue_size=0)
    assert shop.admit() is not None
    assert shop.admit() is not None
    assert shop.admit() is None


def test_a_released_worker_takes_the_oldest_waiting_request(clock):
    shop = make_shop(clock, workers=2, queue_size=3)
    first, second, third, fourth, fifth = (shop.admit() for _ in range(5))
    assert first and second and third and fourth and fifth
    clock.sleep(0.005)
    shop.release(first)
    assert third.started_at == clock.now
    assert fourth.started_at is None and fifth.started_at is None
    clock.sleep(0.005)
    shop.release(second)
    assert fourth.started_at == clock.now
    assert fifth.started_at is None
    assert shop.health()["served"] == 2


def test_a_queued_request_measures_its_wait_from_admission_to_start(clock):
    shop = make_shop(clock, workers=1)
    first, second = shop.admit(), shop.admit()
    assert first and second
    clock.sleep(0.03)
    shop.release(first)
    shop.wait(second)
    assert second.started_at is not None
    assert second.started_at - second.admitted_at == pytest.approx(0.03)


def test_checkout_holds_a_worker_for_the_service_time_of_the_build(clock):
    shop = make_shop(clock)
    status, body = shop.checkout()
    assert status == 200
    assert body["status"] == "ok"
    assert body["build"] == "1.0.0"
    assert body["service_ms"] == 20
    assert body["queued_ms"] == 0
    assert body["latency_ms"] == pytest.approx(20)
    health = shop.health()
    assert (health["busy"], health["served"], health["requests"]) == (0, 1, 1)


def test_checkout_follows_the_service_times_of_the_running_build(clock):
    settings = Settings(BUILDS["1.1.1"])
    shop = Shop(settings, clock=clock, sleep=clock.sleep)
    times = [shop.checkout()[1]["service_ms"] for _ in range(100)]
    assert times.count(400) == 2
    assert times[49] == 400 and times[99] == 400
    assert set(times) == {20, 400}


def test_a_waiting_checkout_starts_when_another_thread_frees_a_worker(clock):
    shop = make_shop(clock, workers=1)
    holder = shop.admit()
    assert holder is not None
    results: list[tuple[int, dict]] = []
    worker = threading.Thread(
        target=lambda: results.append(shop.checkout()), daemon=True
    )
    worker.start()
    deadline = time.monotonic() + 5
    while shop.health()["waiting"] == 0:
        assert time.monotonic() < deadline, "the checkout never joined the queue"
    clock.now += 0.04
    shop.release(holder)
    worker.join(timeout=5)
    assert not worker.is_alive()
    status, body = results[0]
    assert status == 200
    assert body["queued_ms"] == pytest.approx(40)


def closed_loop(users: int, seconds: float = 2.0) -> tuple[float, float, int]:
    """Users that send their next request as soon as the last one ends.

    Returns requests served a second, their mean latency in ms, and the
    count of shed requests. A shed user tries again after 1 ms.
    """
    clock = FakeClock(0.0)
    shop = make_shop(clock)
    order = itertools.count()
    events: list[tuple[float, int, Ticket | None]] = [
        (0.0, next(order), None) for _ in range(users)
    ]
    queued: list[Ticket] = []
    served, shed, latency_s = 0, 0, 0.0

    def begin(ticket: Ticket) -> None:
        done = clock.now + shop.service_ms(ticket) / 1000
        heapq.heappush(events, (done, next(order), ticket))

    while events and events[0][0] <= seconds:
        clock.now, _, ticket = heapq.heappop(events)
        if ticket is None:
            ticket = shop.admit()
            if ticket is None:
                shed += 1
                heapq.heappush(events, (clock.now + 0.001, next(order), None))
            elif ticket.started_at is None:
                queued.append(ticket)
            else:
                begin(ticket)
            continue
        shop.release(ticket)
        served += 1
        latency_s += clock.now - ticket.admitted_at
        heapq.heappush(events, (clock.now, next(order), None))
        for waiting in [t for t in queued if t.started_at is not None]:
            queued.remove(waiting)
            begin(waiting)
    return served / seconds, latency_s / served * 1000, shed


@pytest.mark.parametrize("users", [1, 2, 4, 8])
def test_below_the_knee_each_user_adds_fifty_requests_a_second(users):
    rate, latency_ms, shed = closed_loop(users)
    assert rate == pytest.approx(50 * users, rel=0.02)
    assert latency_ms == pytest.approx(20, rel=0.02)
    assert shed == 0


@pytest.mark.parametrize("users", [16, 32, 40])
def test_past_the_knee_the_rate_stays_at_400_and_the_wait_follows_littles_law(
    users,
):
    rate, latency_ms, shed = closed_loop(users)
    assert rate == pytest.approx(400, rel=0.02)
    assert latency_ms == pytest.approx(users / 400 * 1000, rel=0.05)
    assert shed == 0


def test_past_the_queue_the_shop_sheds_and_still_serves_400_a_second():
    rate, latency_ms, shed = closed_loop(64)
    assert rate == pytest.approx(400, rel=0.02)
    assert latency_ms == pytest.approx(40 / 400 * 1000, rel=0.05)
    assert shed > 0

"""Faults in the shop are leases that end on their own. Time is a fake clock."""

import math
import threading
import time

import pytest
from conftest import FakeClock

from shop import BUILDS, MAX_LEASE_S, Settings, Shop


def make_shop(clock: FakeClock, workers: int = 8) -> Shop:
    settings = Settings(BUILDS["1.0.0"], workers=workers)
    return Shop(settings, clock=clock, sleep=clock.sleep)


def test_a_workers_fault_takes_workers_away_until_its_lease_ends(clock):
    shop = make_shop(clock)
    shop.apply_fault("workers", 4, 10)
    tickets = [shop.admit() for _ in range(8)]
    started = [ticket.started_at is not None for ticket in tickets if ticket]
    assert started == [True] * 4 + [False] * 4
    health = shop.health()
    assert health["status"] == "degraded"
    assert health["workers_available"] == 4
    assert health["faults"] == [{"fault": "workers", "lose": 4, "remaining_s": 10}]
    clock.sleep(9)
    assert shop.health()["workers_available"] == 4
    clock.sleep(1)
    health = shop.health()
    assert health["status"] == "ok"
    assert health["faults"] == []
    assert (health["workers_available"], health["busy"], health["waiting"]) == (
        8,
        8,
        0,
    )


def test_a_request_waiting_on_a_lost_worker_starts_once_the_lease_has_ended(clock):
    shop = make_shop(clock)
    shop.apply_fault("workers", 7, 5)
    first, second = shop.admit(), shop.admit()
    assert first and second and second.started_at is None
    clock.sleep(5)
    assert shop.wait(second) == clock.now


def test_a_new_request_after_the_lease_frees_the_workers_first(clock):
    shop = make_shop(clock)
    shop.apply_fault("workers", 4, 1)
    waiting = [shop.admit() for _ in range(8)][4:]
    clock.sleep(1)
    late = shop.admit()
    assert all(ticket and ticket.started_at == clock.now for ticket in waiting)
    assert late is not None and late.started_at is None


def test_a_waiting_request_wakes_on_its_own_when_the_lease_ends(clock):
    shop = make_shop(clock)
    shop.apply_fault("workers", 7, 0.05)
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
    clock.now += 0.05
    worker.join(timeout=5)
    assert not worker.is_alive()
    assert results[0][0] == 200
    assert results[0][1]["queued_ms"] == pytest.approx(50)


def test_a_latency_fault_adds_time_to_each_request_until_its_lease_ends(clock):
    shop = make_shop(clock)
    shop.apply_fault("latency", 100, 1)
    status, body = shop.checkout()
    assert status == 200
    assert body["service_ms"] == 120
    assert body["latency_ms"] == pytest.approx(120)
    assert shop.health()["faults"] == [
        {"fault": "latency", "add_ms": 100, "remaining_s": 0.9}
    ]
    clock.sleep(0.9)
    assert shop.checkout()[1]["service_ms"] == 20
    assert shop.health()["status"] == "ok"


def test_reset_ends_every_lease_and_starts_the_waiting_requests(clock):
    shop = make_shop(clock)
    shop.apply_fault("workers", 6, 30)
    shop.apply_fault("latency", 200, 30)
    tickets = [shop.admit() for _ in range(4)]
    assert shop.health()["waiting"] == 2
    shop.reset()
    health = shop.health()
    assert (health["status"], health["faults"]) == ("ok", [])
    assert (health["busy"], health["waiting"]) == (4, 0)
    assert all(ticket and ticket.started_at == clock.now for ticket in tickets)
    assert shop.checkout()[1]["service_ms"] == 20


def test_a_new_lease_of_one_kind_replaces_the_old_and_kinds_run_together(clock):
    shop = make_shop(clock)
    shop.apply_fault("workers", 4, 30)
    shop.apply_fault("latency", 50, 20)
    shop.apply_fault("workers", 2, 5)
    health = shop.health()
    assert health["workers_available"] == 6
    assert health["faults"] == [
        {"fault": "workers", "lose": 2, "remaining_s": 5},
        {"fault": "latency", "add_ms": 50, "remaining_s": 20},
    ]


def test_apply_fault_returns_the_lease_it_started(clock):
    shop = make_shop(clock)
    lease = shop.apply_fault("latency", 250, 12)
    assert lease.view(clock.now) == {
        "fault": "latency",
        "add_ms": 250,
        "remaining_s": 12,
    }
    assert lease.ends_at == clock.now + 12


@pytest.mark.parametrize(
    "kind,amount,duration_s",
    [
        ("disk", 1, 5),
        ("workers", 4, 0),
        ("workers", 4, -1),
        ("workers", 4, MAX_LEASE_S + 0.1),
        ("workers", 4, True),
        ("workers", 4, math.nan),
        ("workers", 4, math.inf),
        ("workers", 4, "5"),
        ("workers", 4, 10**400),
        ("workers", 0, 5),
        ("workers", 8, 5),
        ("workers", True, 5),
        ("workers", 2.5, 5),
        ("workers", "4", 5),
        ("latency", 0, 5),
        ("latency", -5, 5),
        ("latency", 1000.5, 5),
        ("latency", True, 5),
        ("latency", math.nan, 5),
        ("latency", "50", 5),
        ("latency", 10**400, 5),
        ("latency", None, 5),
    ],
)
def test_a_fault_out_of_bounds_is_refused_and_changes_nothing(
    clock, kind, amount, duration_s
):
    shop = make_shop(clock)
    with pytest.raises(ValueError):
        shop.apply_fault(kind, amount, duration_s)
    assert shop.health()["faults"] == []


def test_the_longest_lease_and_the_largest_faults_are_allowed(clock):
    shop = make_shop(clock)
    shop.apply_fault("workers", 7, MAX_LEASE_S)
    shop.apply_fault("latency", 1000, MAX_LEASE_S)
    assert shop.health()["workers_available"] == 1
    assert shop.checkout()[1]["service_ms"] == 1020


def test_a_shop_with_one_worker_cannot_lose_it(clock):
    shop = make_shop(clock, workers=1)
    with pytest.raises(ValueError, match="worker"):
        shop.apply_fault("workers", 1, 5)

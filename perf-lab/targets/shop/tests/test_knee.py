"""The arithmetic of the live knee check, on a recorded oha report."""

import pytest
from knee_live import Step, knee, step_from_oha, within

# Trimmed from oha 1.16.0 at 4 users for 3 s against build 1.0.0.
RECORDED = {
    "summary": {"total": 3.00117959, "requestsPerSec": 196.9225707016087},
    "latencyPercentiles": {
        "p50": 0.020374681,
        "p95": 0.020535411,
        "p99": 0.020803624,
    },
    "statusCodeDistribution": {"200": 587},
}


def step(users: int, ok_per_s: float) -> Step:
    return Step(users, ok_per_s, 20, 20, 20, 0)


def test_a_step_reads_200_answers_a_second_and_latency_in_ms():
    read = step_from_oha(4, RECORDED)
    assert read.users == 4
    assert read.ok_per_s == pytest.approx(587 / 3.00117959)
    assert read.p95_ms == pytest.approx(20.535411)
    assert read.p99_ms == pytest.approx(20.803624)
    assert read.shed == 0


def test_a_step_counts_503_answers_and_leaves_them_out_of_the_rate():
    report = {**RECORDED, "statusCodeDistribution": {"200": 300, "503": 900}}
    read = step_from_oha(64, report)
    assert read.ok_per_s == pytest.approx(300 / 3.00117959)
    assert read.shed == 900


def test_the_knee_is_the_top_rate_over_the_rate_of_one_user():
    steps = [step(1, 49), step(4, 196), step(8, 380), step(16, 392), step(32, 390)]
    assert knee(steps) == pytest.approx(392 / 49)


def test_the_knee_uses_the_smallest_step_whatever_the_order():
    steps = [step(16, 400), step(2, 100), step(4, 200)]
    assert knee(steps) == pytest.approx(8)


def test_a_smallest_step_that_served_nothing_has_no_knee():
    with pytest.raises(ValueError):
        knee([step(1, 0), step(8, 400)])


@pytest.mark.parametrize(
    "users,ok", [(6.4, True), (8, True), (9.6, True), (6.3, False), (9.7, False)]
)
def test_the_knee_must_be_within_20_percent_of_the_workers(users, ok):
    assert within(users, 8) is ok

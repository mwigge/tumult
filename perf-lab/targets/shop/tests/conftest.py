"""Shared helpers: a fake clock, so no test waits on real time."""

import pytest


class FakeClock:
    """A clock that moves only when a test or a fake sleep moves it."""

    def __init__(self, now: float = 100.0) -> None:
        self.now = now

    def __call__(self) -> float:
        return self.now

    def sleep(self, seconds: float) -> None:
        assert seconds >= 0
        self.now += seconds


@pytest.fixture
def clock() -> FakeClock:
    return FakeClock()

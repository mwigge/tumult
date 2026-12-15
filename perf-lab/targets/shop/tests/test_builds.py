"""The data shape of the shop: its settings and its seven builds."""

import pytest

from shop import BUILDS, LEAK_CAP_MS, Settings


def test_the_shop_has_exactly_the_seven_builds_of_the_lab():
    assert sorted(BUILDS) == [
        "1.0.0",
        "1.1.0",
        "1.1.1",
        "1.2.0",
        "1.3.0",
        "1.4.0",
        "1.5.0",
    ]


def test_only_builds_1_4_0_and_1_5_0_have_a_fallback():
    fallback = [build.id for build in BUILDS.values() if build.fallback]
    assert fallback == ["1.4.0", "1.5.0"]


def test_only_build_1_5_0_has_a_breaker():
    assert [build.id for build in BUILDS.values() if build.breaker] == ["1.5.0"]


@pytest.mark.parametrize(
    "build,service_ms",
    [
        ("1.0.0", 20),
        ("1.1.0", 26),
        ("1.1.1", 20),
        ("1.2.0", 15),
        ("1.3.0", 20),
        ("1.4.0", 20),
        ("1.5.0", 20),
    ],
)
def test_each_build_starts_at_its_own_service_time(build, service_ms):
    assert BUILDS[build].service_ms(1) == service_ms


def test_flat_builds_keep_their_service_time_for_every_request():
    for build in ("1.0.0", "1.1.0", "1.2.0", "1.4.0", "1.5.0"):
        times = {BUILDS[build].service_ms(number) for number in range(1, 10_001)}
        assert times == {BUILDS[build].base_ms}


def test_build_1_1_1_makes_every_fiftieth_request_slow():
    build = BUILDS["1.1.1"]
    assert build.service_ms(49) == 20
    assert build.service_ms(50) == 400
    assert build.service_ms(51) == 20
    assert build.service_ms(100) == 400
    slow = [n for n in range(1, 1001) if build.service_ms(n) == 400]
    assert len(slow) == 20


def test_build_1_3_0_slows_one_millisecond_for_every_two_thousand_requests():
    build = BUILDS["1.3.0"]
    assert build.service_ms(2000) == 20
    assert build.service_ms(2001) == 21
    assert build.service_ms(4000) == 21
    assert build.service_ms(4001) == 22
    assert build.service_ms(36_001) == 38


def test_the_slow_down_of_build_1_3_0_stops_at_its_cap():
    build = BUILDS["1.3.0"]
    far = 2000 * (LEAK_CAP_MS + 50)
    assert build.service_ms(far) == 20 + LEAK_CAP_MS


def test_settings_default_to_eight_workers_a_queue_of_32_and_build_1_0_0():
    settings = Settings.from_env({})
    assert settings.build is BUILDS["1.0.0"]
    assert settings.workers == 8
    assert settings.queue_size == 32


def test_settings_are_read_from_the_environment():
    settings = Settings.from_env(
        {"SHOP_BUILD": "1.3.0", "SHOP_WORKERS": "4", "SHOP_QUEUE": "0"}
    )
    assert settings.build is BUILDS["1.3.0"]
    assert settings.workers == 4
    assert settings.queue_size == 0


@pytest.mark.parametrize(
    "env,word",
    [
        ({"SHOP_BUILD": "9.9.9"}, "SHOP_BUILD"),
        ({"SHOP_BUILD": ""}, "SHOP_BUILD"),
        ({"SHOP_WORKERS": "0"}, "SHOP_WORKERS"),
        ({"SHOP_WORKERS": "65"}, "SHOP_WORKERS"),
        ({"SHOP_WORKERS": "eight"}, "SHOP_WORKERS"),
        ({"SHOP_QUEUE": "-1"}, "SHOP_QUEUE"),
        ({"SHOP_QUEUE": "257"}, "SHOP_QUEUE"),
        ({"SHOP_QUEUE": "1.5"}, "SHOP_QUEUE"),
    ],
)
def test_settings_refuse_an_unknown_build_or_a_size_out_of_range(env, word):
    with pytest.raises(ValueError, match=word):
        Settings.from_env(env)


def test_the_settings_and_builds_cannot_be_changed_after_start():
    settings = Settings.from_env({})
    with pytest.raises(AttributeError):
        settings.workers = 9  # type: ignore[misc]
    with pytest.raises(AttributeError):
        settings.build.base_ms = 1  # type: ignore[misc]

"""Downstream mode: the shop calls one service for each checkout.

The downstream here is a fake on the fake clock. It answers a status after a
delay, or gives up at the timeout the shop asks for, as a socket does.
"""

import pytest

from shop import DEFAULT_DOWNSTREAM_TIMEOUT_MS, PATIENT_TIMEOUT_MS, Downstream, Settings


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
    env = {"SHOP_DOWNSTREAM_URL": "http://dr-app", "SHOP_DOWNSTREAM_TIMEOUT_MS": timeout}
    with pytest.raises(ValueError, match="SHOP_DOWNSTREAM_TIMEOUT_MS"):
        Settings.from_env(env)


def test_the_downstream_cannot_be_changed_after_start():
    downstream = Settings.from_env({"SHOP_DOWNSTREAM_URL": "http://dr-app"}).downstream
    with pytest.raises(AttributeError):
        downstream.timeout_ms = 1  # type: ignore[misc,union-attr]

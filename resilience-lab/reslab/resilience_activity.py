"""The steps of the resilience lessons that Tumult runs with Python.

The experiments of the resilience lab name this program as `${helper}`; the
lab fills in its path for each run. It needs the standard library alone.
The other steps come from the step programs of the DR lab (`${dr_helper}`:
stop a server of the pair, wait for the orders app) and of the performance
lab (`${shop_helper}`: hold while the load runs).

    checkout URL
        Ask for one checkout at URL, the checkout of the shop, and print
        the HTTP status of the answer: 200 when it worked, 503 when the
        shop or what it calls failed, 0 when nothing answers.
    slow-payments URL SECONDS
        Turn on the fault latency of the payment provider at URL, the
        teaching API of the chaos lab, for SECONDS (1 to 15): each payment
        takes 400 ms more. Prints "slow for SECONDS s".
    payment-reset URL
        End the fault of the payment provider at URL now. Prints "reset".
    paid URL
        Say how the shop at URL paid: "fallback" when it answered a
        checkout with its fallback, "waited" when it waited for each
        payment. Fails when the shop does not call the payment provider.
    shop-build URL BUILD CALLS
        Have the shop at URL run BUILD and, for each checkout, call CALLS:
        orders (the orders app), payment (the payment provider) or none.
        The build call restarts the shop. The step waits until the shop
        says it runs BUILD and calls CALLS, at most BUILD_WAIT_S, then
        prints "BUILD calls the orders app", "BUILD pays at the payment
        provider" or "BUILD works alone". A run of a GameDay takes it first,
        so each run has the shop it needs.
    shop-health URL
        Print the HTTP status of URL/health, the shop: 200 while it
        answers, 0 when nothing answers. A guard of a GameDay reads it.

A call to the payment provider or to the shop sends LAB_CONTROL_TOKEN. A
step that fails exits 1 and prints why; a step that cannot start exits 2.
"""

import json
import os
import sys
import time
import urllib.request
from collections.abc import Mapping
from typing import Any
from urllib.error import HTTPError

TIMEOUT_S = 3
# The longest fault the teaching API of the chaos lab takes.
MAX_FAULT_S = 15
# How long shop-build waits for the shop to run the build it asked for, and
# how often it asks.
BUILD_WAIT_S = 20.0
POLL_S = 0.2
# Calls to the targets of the lab go straight to them, never to a proxy.
OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}))
USAGE = (
    "usage: resilience_activity.py checkout URL | slow-payments URL SECONDS | "
    "payment-reset URL | paid URL | shop-build URL BUILD CALLS | shop-health URL"
)
NO_TOKEN = "LAB_CONTROL_TOKEN is not set: the lab sets it for each run"
# What a build call asks the shop to call for each checkout, by the word of
# shop-build, and the words of each.
CALLS: dict[str, bool | str] = {"orders": True, "payment": "payment", "none": False}
CALLS_WORDS = {
    "orders": "calls the orders app",
    "payment": "pays at the payment provider",
    "none": "works alone",
}


class StepError(ValueError):
    """A step that cannot start. The message says why."""


def checkout(url: str) -> int:
    """The HTTP status of one checkout at `url`; 0 when it does not answer."""
    try:
        # The address is the shop of the lab, from the experiment.
        with OPENER.open(url, timeout=TIMEOUT_S) as answer:  # nosec B310
            answer.read()
            return int(answer.status)
    except HTTPError as error:
        return error.code
    except OSError:
        return 0


def _token(env: Mapping[str, str]) -> str:
    token = env.get("LAB_CONTROL_TOKEN", "")
    if not token:
        raise StepError(NO_TOKEN)
    return token


def _seconds(text: str) -> int:
    if not text.isdigit() or not 1 <= int(text) <= MAX_FAULT_S:
        raise StepError(f"SECONDS must be a whole number from 1 to {MAX_FAULT_S}")
    return int(text)


def control(
    url: str, path: str, body: dict, token: str, who: str = "the payment provider"
) -> tuple[int, str]:
    """POST `body` to the control API of `who`, the payment provider or the
    shop; the exit code and why it failed, if it did."""
    request = urllib.request.Request(
        url + path,
        data=json.dumps(body).encode(),
        headers={"Content-Type": "application/json"},
        method="POST",
    )
    request.add_unredirected_header("Authorization", "Bearer " + token)
    try:
        # The address is a target of the lab, from the experiment.
        with OPENER.open(request, timeout=TIMEOUT_S) as answer:  # nosec B310
            answer.read()
    except HTTPError as error:
        return 1, f"{who} answered {path} with HTTP {error.code}"
    except OSError as error:
        return 1, f"{who} did not answer {path}: {error}"
    return 0, ""


def slow_payments(url: str, seconds: str, env: Mapping[str, str]) -> tuple[int, str]:
    """Turn on the fault latency of the payment provider for `seconds`."""
    lasting = _seconds(seconds)
    body = {"fault": "latency", "duration_s": lasting}
    code, why = control(url, "/fault", body, _token(env))
    return code, why or f"slow for {lasting} s"


def payment_reset(url: str, env: Mapping[str, str]) -> tuple[int, str]:
    """End the fault of the payment provider now."""
    code, why = control(url, "/reset", {}, _token(env))
    return code, why or "reset"


def paid(url: str) -> tuple[int, str]:
    """How the shop at `url` paid, from the payment block of its /health."""
    try:
        # The address is the shop of the lab, from the experiment.
        with OPENER.open(url + "/health", timeout=TIMEOUT_S) as answer:  # nosec B310
            health = json.loads(answer.read())
    except (OSError, ValueError) as error:
        return 1, f"the shop did not answer: {error}"
    payment = health.get("payment") if isinstance(health, dict) else None
    if not isinstance(payment, dict):
        return 1, "the shop does not call the payment provider"
    return 0, "fallback" if payment.get("fallbacks") else "waited"


def _health(url: str) -> dict[str, Any]:
    """The /health of the shop at `url`; {} when it does not answer."""
    try:
        # The address is the shop of the lab, from the experiment.
        with OPENER.open(url + "/health", timeout=TIMEOUT_S) as answer:  # nosec B310
            health = json.loads(answer.read())
    except (OSError, ValueError):
        return {}
    return health if isinstance(health, dict) else {}


def _calls_now(health: dict[str, Any]) -> str:
    """What the shop calls for each checkout, by the word of shop-build."""
    if isinstance(health.get("downstream"), dict):
        return "orders"
    if isinstance(health.get("payment"), dict):
        return "payment"
    return "none"


def _runs(health: dict[str, Any]) -> str:
    if not health:
        return "it does not answer"
    return f"it runs build {health.get('build')} and {CALLS_WORDS[_calls_now(health)]}"


def shop_build(
    url: str, build: str, calls: str, env: Mapping[str, str]
) -> tuple[int, str]:
    """Have the shop run `build` and call what `calls` names; wait until it
    does, at most BUILD_WAIT_S."""
    if calls not in CALLS:
        raise StepError("CALLS must be orders, payment or none")
    body = {"build": build, "downstream": CALLS[calls]}
    code, why = control(url, "/admin/build", body, _token(env), "the shop")
    if code:
        return code, why
    deadline = time.monotonic() + BUILD_WAIT_S
    while True:
        health = _health(url)
        if health.get("build") == build and _calls_now(health) == calls:
            return 0, f"{build} {CALLS_WORDS[calls]}"
        if time.monotonic() >= deadline:
            wanted = CALLS_WORDS[calls].replace("calls", "calling")
            return 1, (
                f"the shop did not run build {build} {wanted} within "
                f"{BUILD_WAIT_S:g} s: {_runs(health)}"
            )
        time.sleep(POLL_S)


def step(argv: list[str], env: Mapping[str, str]) -> tuple[int, str] | None:
    """Take the step the arguments name: its exit code and its line. None
    when the arguments name no step."""
    match argv:
        case ["checkout", url]:
            return 0, str(checkout(url))
        case ["slow-payments", url, seconds]:
            return slow_payments(url, seconds, env)
        case ["payment-reset", url]:
            return payment_reset(url, env)
        case ["paid", url]:
            return paid(url)
        case ["shop-build", url, build, calls]:
            return shop_build(url, build, calls, env)
        case ["shop-health", url]:
            return 0, str(checkout(url + "/health"))
    return None


def main(argv: list[str], env: Mapping[str, str] = os.environ) -> int:
    try:
        taken = step(argv, env)
    except StepError as error:
        print(error)
        return 2
    if taken is None:
        print(USAGE, file=sys.stderr)
        return 2
    code, line = taken
    print(line)
    return code


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))

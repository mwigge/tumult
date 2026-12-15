"""The steps of the experiments of the performance lab, run by Tumult.

Each experiment calls this program for a step, and the step prints one line
of JSON, which the tolerance of a probe reads. The shop is LAB_SHOP_URL; a
call to its control API sends LAB_CONTROL_TOKEN.

    ready BUILD                  wait until the shop answers on BUILD
    checkout                     ask for one checkout, print its HTTP status
    hold SECONDS                 wait while the load runs
    fault workers LOSE SECONDS   the shop loses LOSE workers for SECONDS
    fault latency MS SECONDS     each checkout of the shop takes MS more
    reset                        end every fault of the shop now

A step that fails exits 1 and says why in its line. The checkout step never
fails: it prints the status, 200 when the checkout worked, 503 when the
queue of the shop was full and 0 when nothing answered, and the tolerance
of the probe judges it. The program uses the standard library only: Tumult
runs it with the Python of the labs image.
"""

import json
import math
import os
import sys
import time
from collections.abc import Callable, Mapping, Sequence
from typing import Any
from urllib.error import HTTPError, URLError
from urllib.request import ProxyHandler, Request, build_opener

# A new build is a restart of the shop: it answers again within a second.
READY_WAIT_S = 20.0
POLL_S = 0.2
TIMEOUT_S = 3
MAX_HOLD_S = 3600
# Each fault of the shop and the name of its amount in the control API.
FAULTS = {"workers": "lose", "latency": "add_ms"}
USAGE = (
    "usage: shop_activity.py ready BUILD | checkout | hold SECONDS | "
    "fault workers|latency AMOUNT SECONDS | reset"
)
# The shop is on the network of the stack; no proxy stands between.
OPENER = build_opener(ProxyHandler({}))
Result = tuple[int, dict[str, Any]]


class StepError(ValueError):
    """A step the program cannot take. The message says why."""


def shop_url(env: Mapping[str, str]) -> str:
    url = env.get("LAB_SHOP_URL", "").rstrip("/")
    if not url:
        raise StepError("LAB_SHOP_URL is not set: the lab sets it for each run")
    return url


def health(url: str) -> dict[str, Any]:
    """What the shop says on /health."""
    # The address is the shop of the lab, which the lab checked.
    with OPENER.open(url + "/health", timeout=TIMEOUT_S) as response:  # nosec B310
        state = json.loads(response.read())
    if not isinstance(state, dict):
        raise ValueError("the shop gave no JSON object on /health")
    return state


def ready(
    url: str,
    build: str,
    wait_s: float = READY_WAIT_S,
    clock: Callable[[], float] = time.monotonic,
    sleep: Callable[[float], None] = time.sleep,
) -> Result:
    """Wait until the shop answers on `build`, up to `wait_s` seconds."""
    deadline = clock() + wait_s
    seen = None
    while True:
        try:
            state = health(url)
        except (OSError, ValueError) as error:
            reason = f"the shop did not answer: {error}"
        else:
            seen = state.get("build")
            if seen == build:
                return 0, {"ready": True, "build": build, "status": state.get("status")}
            reason = f"the shop runs build {seen}, not {build}"
        if clock() >= deadline:
            return 1, {"ready": False, "build": seen, "reason": reason}
        sleep(POLL_S)


def checkout(url: str) -> Result:
    """Ask for one checkout, as a user does; its HTTP status, 0 when nothing
    answers. The step does not fail: the tolerance of the probe judges it."""
    try:
        # The address is the shop of the lab, which the lab checked.
        with OPENER.open(
            url + "/checkout", timeout=TIMEOUT_S
        ) as response:  # nosec B310
            response.read()
            return 0, {"status": int(response.status)}
    except HTTPError as error:
        return 0, {"status": error.code}
    except OSError:
        return 0, {"status": 0}


def control(url: str, token: str, path: str, body: dict[str, Any]) -> Result:
    """POST `body` to the control API of the shop, with the control token."""
    request = Request(
        url + path,
        data=json.dumps(body).encode(),
        headers={"Content-Type": "application/json"},
        method="POST",
    )
    request.add_unredirected_header("Authorization", "Bearer " + token)
    try:
        # The address is the shop of the lab, which the lab checked.
        with OPENER.open(request, timeout=TIMEOUT_S) as response:  # nosec B310
            return 0, {"ok": True, "answer": json.loads(response.read())}
    except HTTPError as error:
        return 1, {
            "ok": False,
            "reason": f"the shop answered {path} with HTTP {error.code}",
        }
    except (URLError, OSError, ValueError) as error:
        return 1, {"ok": False, "reason": f"the shop did not answer {path}: {error}"}


def _number(text: str, name: str) -> float:
    try:
        value = float(text)
    except ValueError:
        raise StepError(f"{name} must be a number, not {text!r}") from None
    if not math.isfinite(value) or value <= 0:
        raise StepError(f"{name} must be a number above 0, not {text!r}")
    return value


def _token(env: Mapping[str, str]) -> str:
    token = env.get("LAB_CONTROL_TOKEN", "")
    if not token:
        raise StepError("LAB_CONTROL_TOKEN is not set: the lab sets it for each run")
    return token


def fault_body(kind: str, amount: str, seconds: str) -> dict[str, Any]:
    """The body of a fault call, such as {"fault": "workers", "lose": 6, ...}."""
    if kind not in FAULTS:
        raise StepError(f"the fault is one of {', '.join(FAULTS)}, not {kind!r}")
    value: float | int = _number(amount, FAULTS[kind])
    if kind == "workers":
        if not value.is_integer():
            raise StepError(f"lose must be a whole number of workers, not {amount!r}")
        value = int(value)
    return {
        "fault": kind,
        FAULTS[kind]: value,
        "duration_s": _number(seconds, "SECONDS"),
    }


def step(
    arguments: Sequence[str],
    env: Mapping[str, str],
    sleep: Callable[[float], None] = time.sleep,
) -> Result:
    """Take the step the arguments name, and give its exit code and line."""
    match list(arguments):
        case ["ready", build]:
            return ready(shop_url(env), build)
        case ["checkout"]:
            return checkout(shop_url(env))
        case ["hold", seconds]:
            held = _number(seconds, "SECONDS")
            if held > MAX_HOLD_S:
                raise StepError(f"SECONDS is at most {MAX_HOLD_S}")
            sleep(held)
            return 0, {"held_s": held}
        case ["fault", kind, amount, seconds]:
            body = fault_body(kind, amount, seconds)
            return control(shop_url(env), _token(env), "/admin/fault", body)
        case ["reset"]:
            return control(shop_url(env), _token(env), "/admin/reset", {})
    raise StepError(USAGE)


def main(arguments: Sequence[str], env: Mapping[str, str]) -> int:
    try:
        code, line = step(arguments, env)
    except StepError as error:
        code, line = 2, {"ok": False, "reason": str(error)}
    print(json.dumps(line))
    return code


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:], os.environ))

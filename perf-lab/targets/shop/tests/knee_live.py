#!/usr/bin/env python3
"""Live check of the knee of a running shop. It is not a pytest test.

oha sends a flat load at each step of a sweep of users, and the script reads
the 200 answers a second. Below the knee each user adds the same rate; past
it the rate stays flat. The knee is the top rate over the rate of one user.
With 8 workers it is near 8 users.

    python3 knee_live.py URL [--seconds 10] [--oha oha]

Exit 0 when the knee is within 20 % of the workers that /health reports, 1
when it is not, and 2 when oha is missing or the shop does not answer. The
script runs oha with its own arguments and no shell.
"""

from __future__ import annotations

import argparse
import http.client
import json
import shutil
import subprocess  # nosec B404
import sys
from dataclasses import dataclass
from typing import Any
from urllib.parse import urlsplit

USERS = (1, 2, 4, 6, 8, 10, 12, 16, 24, 32)
BAND = 0.2


@dataclass(frozen=True)
class Step:
    """One flat run: users, 200 answers a second, latency in ms, 503 count."""

    users: int
    ok_per_s: float
    p50_ms: float
    p95_ms: float
    p99_ms: float
    shed: int


def step_from_oha(users: int, report: dict[str, Any]) -> Step:
    """A step from the JSON report of one oha run."""
    codes = report.get("statusCodeDistribution", {})
    percentiles = report["latencyPercentiles"]
    return Step(
        users=users,
        ok_per_s=codes.get("200", 0) / report["summary"]["total"],
        p50_ms=percentiles["p50"] * 1000,
        p95_ms=percentiles["p95"] * 1000,
        p99_ms=percentiles["p99"] * 1000,
        shed=codes.get("503", 0),
    )


def knee(steps: list[Step]) -> float:
    """Users at the knee: the top rate over the rate one user adds."""
    first = min(steps, key=lambda step: step.users)
    per_user = first.ok_per_s / first.users
    if per_user <= 0:
        raise ValueError("The smallest step served nothing")
    return max(step.ok_per_s for step in steps) / per_user


def within(knee_users: float, workers: int, band: float = BAND) -> bool:
    return abs(knee_users - workers) <= band * workers


def health(url: str) -> dict[str, Any]:
    parts = urlsplit(url)
    if parts.scheme != "http" or not parts.hostname:
        raise ValueError("The URL must be http://host:port")
    connection = http.client.HTTPConnection(parts.hostname, parts.port, timeout=5)
    try:
        connection.request("GET", "/health")
        return json.loads(connection.getresponse().read())
    finally:
        connection.close()


def run_oha(oha: str, url: str, users: int, seconds: int) -> dict[str, Any]:
    command = [oha, "-z", f"{seconds}s", "-c", str(users), "--no-tui"]
    command += ["--output-format", "json", url.rstrip("/") + "/checkout"]
    done = subprocess.run(  # nosec B603
        command, capture_output=True, check=True, text=True, timeout=seconds + 60
    )
    return json.loads(done.stdout)


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("url")
    parser.add_argument("--seconds", type=int, default=10)
    parser.add_argument("--oha", default="oha")
    args = parser.parse_args(argv)
    oha = shutil.which(args.oha)
    if oha is None:
        print(f"oha not found: {args.oha}", file=sys.stderr)
        return 2
    try:
        shop = health(args.url)
    except (OSError, ValueError) as error:
        print(f"The shop does not answer: {error}", file=sys.stderr)
        return 2
    print(
        f"build {shop['build']}, {shop['workers']} workers, queue {shop['queue_size']}"
    )
    print("users  ok/s     p50 ms  p95 ms  p99 ms  503")
    steps = []
    for users in USERS:
        step = step_from_oha(users, run_oha(oha, args.url, users, args.seconds))
        steps.append(step)
        print(
            f"{step.users:>5}  {step.ok_per_s:>7.1f}  {step.p50_ms:>6.1f}"
            f"  {step.p95_ms:>6.1f}  {step.p99_ms:>6.1f}  {step.shed}"
        )
    users_at_knee = knee(steps)
    ok = within(users_at_knee, shop["workers"])
    low, high = (1 - BAND) * shop["workers"], (1 + BAND) * shop["workers"]
    print(f"knee {users_at_knee:.2f} users, wanted {low:.1f} to {high:.1f}: ", end="")
    print("PASS" if ok else "FAIL")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))

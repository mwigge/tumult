#!/usr/bin/env python3
"""The checks of scripts/proof/lab-reset/proof.sh against the running compose
project tumult-demo: the soft reset of a lab page, make lab-reset and make
lab-check.

Prints one line per check, `ok   ` or `FAIL `, and exits 1 when a check
fails. It reads the stack of the copy at --clone, with the .env that make
demo wrote there.

    check.py soft --clone PATH
    check.py ids --clone PATH --out FILE
    check.py hard LAB --clone PATH --before FILE
    check.py unknown --clone PATH
    check.py lab-check --clone PATH --log FILE
"""

import argparse
import http.cookiejar
import json
import re
import subprocess
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path

PROJECT = "tumult-demo"
# The host ports of the stack follow .env: scripts/proof/ports.py reads them.
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import ports  # noqa: E402

SHELL = ports.url("LABS_PORT", "")
FILES = ("demo", "kronika", "labs")
# The services make lab-reset starts again, by lab, as labs/labs.json has
# them, and services of the stack it must leave alone.
LABS = {
    "chaos": ["chaos-setup", "chaos-target"],
    "tour": [
        "demo-postgres",
        "demo-postgres-standby",
        "demo-app",
        "demo-sshd",
        "demo-traffic",
    ],
}
KEPT = ["tumultd", "labs", "tumult-mcp", "lab-setup"]
READY = ("healthy", "running", "exited 0")
FAULT = (
    "import json, urllib.request; "
    "token = open('/control/token').read().strip(); "
    "body = json.dumps({'fault': 'latency', 'duration_s': 15}).encode(); "
    "request = urllib.request.Request('http://chaos-target:5000/fault', data=body); "
    "request.add_header('Authorization', 'Bearer ' + token); "
    "request.add_header('Content-Type', 'application/json'); "
    "urllib.request.urlopen(request, timeout=5).read()"
)
HEALTH = (
    "import urllib.request; "
    "print(urllib.request.urlopen('http://chaos-target:5000/health', timeout=5).read().decode())"
)


class Stack:
    """The compose project of the copy, Krönika and the labs shell, and the
    checks that ran."""

    def __init__(self, clone):
        self.path = Path(clone)
        self.compose = ["docker", "compose", "--env-file", str(self.path / ".env")]
        self.compose += ["-p", PROJECT]
        for name in FILES:
            self.compose += ["-f", str(self.path / f"docker/docker-compose.{name}.yml")]
        self.kronika = (
            f"http://127.0.0.1:{self.env('KRONIKA_HOST_HTTP_PORT') or '14318'}"
        )
        self.admin = self.env("KRONIKA_BOOTSTRAP_TOKEN")
        self.browser = urllib.request.build_opener(
            urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar())
        )
        self.failed = 0

    def env(self, key):
        values = [
            line.split("=", 1)[1]
            for line in (self.path / ".env").read_text().splitlines()
            if line.startswith(key + "=")
        ]
        return values[-1] if values else ""

    def line(self, ok, text):
        print(("ok   " if ok else "FAIL ") + text, flush=True)
        if not ok:
            self.failed += 1
        return ok

    def run(self, *args, timeout=120):
        return subprocess.run(
            self.compose + list(args),
            capture_output=True,
            text=True,
            timeout=timeout,
            check=False,
        )

    def in_labs(self, code):
        ran = self.run("exec", "-T", "labs", "python", "-c", code)
        return ran.returncode, (ran.stdout + ran.stderr).strip()

    def containers(self):
        """Each container of the project by service: its id and its state."""
        out = self.run("ps", "-a", "--format", "json").stdout.strip()
        if out.startswith("["):
            rows = json.loads(out)
        else:
            rows = [json.loads(line) for line in out.splitlines() if line.strip()]
        found = {}
        for row in rows:
            state = row.get("Health") or row["State"]
            if row["State"] == "exited":
                state = f"exited {row.get('ExitCode')}"
            found[row["Service"]] = {"id": row["ID"], "state": state}
        return found

    def request(self, url, body=None, token=None, opener=None, origin=None):
        data = None if body is None else json.dumps(body).encode()
        request = urllib.request.Request(url, data=data)
        if data is not None:
            request.add_header("Content-Type", "application/json")
        if origin:
            request.add_header("Origin", origin)
        if token:
            request.add_header("Authorization", "Bearer " + token)
        try:
            with (opener or urllib.request.build_opener()).open(
                request, timeout=60
            ) as answer:
                status, text = answer.status, answer.read().decode()
        except urllib.error.HTTPError as error:
            status, text = error.code, error.read().decode()
        except OSError as error:
            return 0, {"error": str(error)}
        try:
            return status, json.loads(text)
        except ValueError:
            return status, {"text": text}

    def shell(self, path, body=None):
        origin = SHELL if body is not None else None
        return self.request(SHELL + path, body, opener=self.browser, origin=origin)

    def runs_in_kronika(self):
        _, listed = self.request(self.kronika + "/api/experiments", token=self.admin)
        return sorted(row["id"] for row in listed.get("experiments", []))


def target_fault(stack):
    code, out = stack.in_labs(HEALTH)
    try:
        return json.loads(out).get("fault") if code == 0 else f"error: {out}"
    except ValueError:
        return f"error: {out}"


def check_soft(stack):
    stack.shell("/chaos/api/status")
    code, out = stack.in_labs(FAULT)
    stack.line(code == 0, f"a latency fault is on chaos-target ({out or 'set'})")
    stack.line(target_fault(stack) == "latency", "chaos-target says latency")
    status, plan = stack.shell("/chaos/api/reset")
    stack.line(
        status == 200 and plan.get("calls") == 1,
        f"the chaos page says what Reset does ({status}: {plan.get('help')})",
    )
    status, done = stack.shell("/chaos/api/reset", {})
    stack.line(
        status == 200
        and done.get("message") == "Reset done: chaos-target took the reset.",
        f"Reset the lab on the chaos page answers ({status}: {done})",
    )
    stack.line(target_fault(stack) is None, "chaos-target has no fault after the reset")
    status, plan = stack.shell("/tour/api/reset")
    stack.line(
        status == 200
        and plan.get("calls") == 0
        and plan.get("hard") == "make lab-reset LAB=tour",
        f"the tour page names the hard reset ({status}: {plan})",
    )
    status, run = stack.shell(
        "/chaos/api/runs", {"scenario_id": "latency", "armed": True}
    )
    if not stack.line(status == 202, f"a chaos lesson starts ({status})"):
        return
    status, busy = stack.shell("/chaos/api/reset", {})
    stack.line(
        status == 409 and "running an experiment" in str(busy.get("detail")),
        f"no reset while a lab runs an experiment ({status}: {busy.get('detail')})",
    )
    deadline = time.monotonic() + 180
    while time.monotonic() < deadline:
        _, record = stack.shell(f"/chaos/api/runs/{run['id']}")
        if record.get("finished_at"):
            break
        time.sleep(2)
    stack.line(
        bool(record.get("finished_at")), f"the lesson ended ({record.get('status')})"
    )


def write_ids(stack, out):
    found = stack.containers()
    Path(out).write_text(
        json.dumps({"containers": found, "runs": stack.runs_in_kronika()})
    )
    stack.line(bool(found), f"noted {len(found)} containers and the runs in Krönika")


def check_hard(stack, lab, before_file):
    before = json.loads(Path(before_file).read_text())
    deadline = time.monotonic() + 180
    while True:
        after = stack.containers()
        up = all(after.get(name, {}).get("state") in READY for name in LABS[lab])
        if up or time.monotonic() >= deadline:
            break
        time.sleep(3)
    for name in LABS[lab]:
        old = before["containers"].get(name, {}).get("id")
        new = after.get(name, {})
        stack.line(
            new.get("id") not in {None, old} and new.get("state") in READY,
            f"{name} is a new container and is up ({new.get('state')})",
        )
    for name in KEPT:
        old = before["containers"].get(name, {}).get("id")
        stack.line(
            after.get(name, {}).get("id") == old,
            f"{name} kept its container through make lab-reset LAB={lab}",
        )
    stack.line(
        stack.runs_in_kronika() == before["runs"],
        f"Krönika keeps every run ({len(before['runs'])})",
    )
    if lab == "chaos":
        status, answer = stack.shell("/chaos/api/status")
        stack.line(
            status == 200 and answer.get("target", {}).get("healthy") is True,
            f"the chaos lab reaches its new target ({answer.get('target')})",
        )


def check_unknown(stack):
    ran = subprocess.run(
        ["make", "lab-reset", "LAB=nope"],
        cwd=stack.path,
        capture_output=True,
        text=True,
        timeout=60,
        check=False,
    )
    stack.line(
        ran.returncode != 0
        and "There is no lab 'nope'. The labs: tour, chaos, perf, dr, resilience."
        in ran.stderr,
        f"make lab-reset LAB=nope names the labs ({ran.stderr.strip()})",
    )


def check_lab_check(stack, log):
    text = re.sub(r"\x1b\[[0-9;]*m", "", Path(log).read_text())
    failed = [line.strip() for line in text.splitlines() if "  FAIL  " in line]
    stack.line(not failed, f"make lab-check has no FAIL line ({failed})")
    for words in (
        "ALL CHECKS PASSED",
        "the DORA view of Demo Firm is the same before and after the runs of the environment lab",
        "learner lists the runs of the environment lab only (lab)",
        "chaos: Reset answers: Reset done: chaos-target took the reset.",
    ):
        stack.line(words in text, f"make lab-check says: {words}")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "phase", choices=["soft", "ids", "hard", "unknown", "lab-check"]
    )
    parser.add_argument("lab", nargs="?", choices=sorted(LABS))
    parser.add_argument("--clone", required=True)
    parser.add_argument("--out")
    parser.add_argument("--before")
    parser.add_argument("--log")
    args = parser.parse_args()
    stack = Stack(args.clone)
    if args.phase == "soft":
        check_soft(stack)
    elif args.phase == "ids":
        write_ids(stack, args.out)
    elif args.phase == "hard":
        check_hard(stack, args.lab, args.before)
    elif args.phase == "unknown":
        check_unknown(stack)
    else:
        check_lab_check(stack, args.log)
    print(f"{stack.failed} check(s) failed" if stack.failed else "PASS", flush=True)
    sys.exit(1 if stack.failed else 0)


if __name__ == "__main__":
    main()

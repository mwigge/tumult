#!/usr/bin/env python3
"""The gate of the learn labs: make lab-check.

It deletes all the data of the demo stack and starts it again from nothing
(sh scripts/demo-up.sh --check, as make demo-check does), and waits until
Krönika, tumult-mcp, the labs shell and the services of each lab are up.
Then, for each lab of the lab table (labs/labs.json), it runs the lessons of
the `check` list of the lab through the labs shell, in the order of the
list, as the `kind` of the lab says. A lesson of the performance lab (kind
`predict`) starts its run with its `choice`, the right answer to its
question. A lesson of the tour asks the daemon for its run, and a person
approves it. This check approves it as admin, another user than the one who
asks, and says so (scripts/stack_run.py). It waits for each run to end, asks Krönika for each run in the
environment of the lab, and resets the lab as its Reset button
does. A lesson passes when its run ends completed: Tumult ran, and every
check of the lesson holds on the journal. A lesson that misses a target on
purpose, such as A missed target of the DR lab, has checks that expect
Tumult to mark the run deviated, so it passes too, and its line says what
Tumult said. The labs whose runs count for Demo Firm (the environment demo, as the
tour) go first. Then come the separation checks: the DORA view of Demo Firm
is the same before and after the runs of the environment lab, and the user
learner sees the environment lab only. Last comes the first-time journey,
labs/journey/run.sh, once J1 has written it: it runs with LAB_SHELL_URL,
KRONIKA_URL and LAB_ENV_FILE (the .env of the stack) set.

Each check prints one line, PASS or FAIL, as make demo-check does. The stack
stays up, so its runs can be looked at in Krönika. LAB_CHECK_WAIT is how
long it waits for the stack and for each run, in seconds (600 by default).
It takes the DORA view of Demo Firm once the view has stayed the same for
LAB_CHECK_SETTLE seconds (15 by default).

    python3 scripts/lab-check.py

Exit 0 when every check passes, and 1 when one fails.
"""

from __future__ import annotations

import http.cookiejar
import json
import os
import shutil
import subprocess
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path
from typing import Any

REPO = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(REPO / "labs/kit"))
sys.path.insert(0, str(REPO / "scripts"))

import stack_run  # noqa: E402
from labkit.table import Lesson, TableLab, load_table  # noqa: E402

ENV_FILE = REPO / ".env"
# The user the tour asks as (labs/engine/lab_setup.py).
TOUR_USER = "demo-tour"
COMPOSE = [
    "docker",
    "compose",
    "--env-file",
    str(ENV_FILE),
    "-p",
    "tumult-demo",
    "-f",
    str(REPO / "docker/docker-compose.demo.yml"),
    "-f",
    str(REPO / "docker/docker-compose.kronika.yml"),
    "-f",
    str(REPO / "docker/docker-compose.labs.yml"),
]
JOURNEY = REPO / "labs/journey/run.sh"
# The services of the stack the labs need, and the state each must reach.
# The seed fills the evidence of Demo Firm; it ends before the DORA view of
# Demo Firm is taken.
WANTED = {
    "tumultd": "healthy",
    "tumult-mcp": "healthy",
    "labs": "healthy",
    "lab-setup": "exited 0",
    "seed": "exited 0",
}
READY = ("healthy", "running", "exited 0")
# Demo Firm, the legal entity of the demo (demo/kronika/org.yaml), and the
# parts of its DORA view that move with the clock, not with the evidence.
DEMO_LEI = "529900T8BM49AURSDO55"
MOVING = ("as_of_ns", "register_checked_at_ns", "register_synced_at_ns")
GREEN, RED, YELLOW, PLAIN = "\033[32m", "\033[31m", "\033[33m", "\033[0m"
WAIT_S = float(os.environ.get("LAB_CHECK_WAIT", "600"))
POLL_S = float(os.environ.get("LAB_CHECK_POLL", "2"))
# How long the DORA view of Demo Firm must stay the same before the check
# takes it, so the traces of the runs before have landed.
SETTLE_S = float(os.environ.get("LAB_CHECK_SETTLE", "15"))
# How long the token of learner for the checks lives; the check revokes it
# once it is done with it.
LEARNER_TOKEN_S = 600
OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}))


class Check:
    """The lines of the check and the count of the ones that failed."""

    def __init__(self) -> None:
        self.failed = 0

    def line(self, ok: bool, text: str) -> bool:
        if ok:
            print(f"  {GREEN}PASS{PLAIN}  {text}", flush=True)
            return True
        print(f"  {RED}FAIL{PLAIN}  {text}", flush=True)
        self.failed += 1
        return False

    def warn(self, text: str) -> None:
        print(f"  {YELLOW}WARN{PLAIN}  {text}", flush=True)

    def finish(self) -> int:
        print("")
        print("-" * 66)
        if self.failed:
            self.line(False, f"{self.failed} check(s) failed")
        else:
            self.line(True, "ALL CHECKS PASSED")
        print("-" * 66)
        return 1 if self.failed else 0


def env_value(key: str) -> str:
    """The last value of `key` in the .env of the stack, or ''."""
    if not ENV_FILE.is_file():
        return ""
    values = [
        line.split("=", 1)[1]
        for line in ENV_FILE.read_text().splitlines()
        if line.startswith(key + "=")
    ]
    return values[-1] if values else ""


def compose(*args: str) -> str:
    ran = subprocess.run(
        COMPOSE + list(args),
        capture_output=True,
        text=True,
        check=False,
        stdin=subprocess.DEVNULL,
    )
    return ran.stdout if ran.returncode == 0 else ""


def request(
    url: str,
    body: Any = None,
    token: str = "",
    opener: urllib.request.OpenerDirector = OPENER,
    origin: str = "",
    timeout: float = 30,
) -> tuple[int, Any]:
    """The status and the JSON answer of a request; status 0 when nothing answers."""
    data = None if body is None else json.dumps(body).encode()
    sent = urllib.request.Request(url, data=data)
    if data is not None:
        sent.add_header("Content-Type", "application/json")
    if origin:
        sent.add_header("Origin", origin)
    if token:
        sent.add_header("Authorization", "Bearer " + token)
    try:
        with opener.open(sent, timeout=timeout) as answer:
            status, text = answer.status, answer.read().decode()
    except urllib.error.HTTPError as error:
        status, text = error.code, error.read().decode()
    except OSError as error:
        return 0, {"detail": str(error)}
    try:
        return status, json.loads(text)
    except ValueError:
        return status, {"detail": text[:200]}


class Stack:
    """The labs shell and the Krönika of the stack, as this machine reaches them."""

    def __init__(self) -> None:
        port = env_value("KRONIKA_HOST_HTTP_PORT") or "14318"
        self.kronika = f"http://127.0.0.1:{port}"
        self.admin = env_value("KRONIKA_BOOTSTRAP_TOKEN")
        published = compose("port", "labs", "8000").strip().splitlines()
        self.shell = f"http://{published[-1]}" if published else "http://127.0.0.1:8088"
        self.openers: dict[str, urllib.request.OpenerDirector] = {}

    def ask(self, path: str, token: str = "", body: Any = None) -> tuple[int, Any]:
        """A request to Krönika, by default with the token of admin."""
        return request(self.kronika + path, body, token or self.admin)

    def lab(self, lab: TableLab, path: str, body: Any = None, timeout: float = 30):
        """A request to a lab of the shell, as a browser on this machine sends
        it: with the session of the lab, and the origin of the shell."""
        if lab.id not in self.openers:
            jar = http.cookiejar.CookieJar()
            self.openers[lab.id] = urllib.request.build_opener(
                urllib.request.ProxyHandler({}), urllib.request.HTTPCookieProcessor(jar)
            )
            request(f"{self.shell}/{lab.path}/api/status", opener=self.openers[lab.id])
        origin = self.shell if body is not None else ""
        url = f"{self.shell}/{lab.path}{path}"
        return request(
            url, body, opener=self.openers[lab.id], origin=origin, timeout=timeout
        )


def start_stack(check: Check) -> bool:
    print("Starting the stack from nothing (scripts/demo-up.sh --check)...", flush=True)
    ran = subprocess.run(
        ["sh", str(REPO / "scripts/demo-up.sh"), "--check"],
        stdin=subprocess.DEVNULL,
        check=False,
    )
    return check.line(
        ran.returncode == 0,
        (
            "the stack started from nothing"
            if ran.returncode == 0
            else f"the stack did not start: scripts/demo-up.sh --check ended with {ran.returncode}"
        ),
    )


def states() -> dict[str, str]:
    """The state of each service of the stack: healthy, running, exited N,
    starting or unhealthy."""
    out = compose("ps", "--all", "--format", "json").strip()
    if out.startswith("["):
        rows = json.loads(out)
    else:
        rows = [json.loads(line) for line in out.splitlines() if line.strip()]
    found = {}
    for row in rows:
        if row.get("State") == "exited":
            found[row["Service"]] = f"exited {row.get('ExitCode')}"
        else:
            found[row["Service"]] = row.get("Health") or row.get("State", "")
    return found


def wait_for_stack(check: Check, labs: tuple[TableLab, ...]) -> bool:
    """Wait until the services the labs need are up, then say so for each.

    `labs` are the labs as they reach their services (LabTable.reach): a lab
    that uses the targets of other labs waits for their services too.
    """
    services = [name for lab in labs for name in lab.services]
    deadline = time.monotonic() + WAIT_S
    while True:
        found = states()
        shell_up = all(found.get(name) == want for name, want in WANTED.items())
        labs_up = all(found.get(name) in READY for name in services)
        if (shell_up and labs_up) or time.monotonic() >= deadline:
            break
        time.sleep(POLL_S)
    ok = True
    for name, want in WANTED.items():
        seen = found.get(name, "missing")
        text = f"{name} is {want}" + ("" if seen == want else f" (it is {seen})")
        ok = check.line(seen == want, text) and ok
    for lab in labs:
        shown = ", ".join(
            f"{name} {found.get(name, 'missing')}" for name in lab.services
        )
        up = all(found.get(name) in READY for name in lab.services)
        verb = "are up" if up else "are not all up"
        ok = check.line(up, f"the services of the {lab.id} lab {verb}: {shown}") and ok
    return ok


def run_id_of(saved: Any) -> str:
    """The id of a run in Krönika, from the link the lab gives to it."""
    url = saved.get("url", "") if isinstance(saved, dict) else ""
    return url.rsplit("/", 1)[-1] if "/experiments/" in url else ""


def saved_line(check: Check, lab: TableLab, lesson: Lesson, saved: Any) -> str:
    """Check that the lab says the run is saved; the id of the run in Krönika."""
    run_id = run_id_of(saved)
    if saved.get("saved") is True and run_id:
        return run_id
    reason = (
        saved.get("reason", "the lab said nothing") if isinstance(saved, dict) else ""
    )
    check.line(
        False, f"{lab.id}: the lesson {lesson.lesson} is not saved in Krönika: {reason}"
    )
    return ""


def run_tour_lesson(check: Check, stack: Stack, lab: TableLab, lesson: Lesson) -> str:
    """Run a lesson of the tour: the tour asks, admin approves, and the tour
    follows the run. The id of its run in Krönika, or ''."""
    name = f"{lab.id}: the lesson {lesson.lesson} with {lesson.experiment}"
    route = f"/api/lessons/{lesson.lesson}/runs"
    body = {"experiment": lesson.experiment, "armed": True}
    status, answer = stack.lab(lab, route, body, timeout=WAIT_S or 360)
    asked = answer.get("request") or {}
    if status != 200 or not asked:
        said = [s.get("said") for s in answer.get("steps") or [] if not s.get("ok")]
        why = " ".join(filter(None, said)) or answer.get("detail") or status
        check.line(False, f"{name} did not ask for its run ({why})")
        return ""
    run_id = str(asked["run_id"])
    kronika = stack_run.Kronika(stack.kronika, stack.admin)
    try:
        check.line(True, f"{name}: {stack_run.approve(kronika, run_id)}")
        answer = follow_tour(
            stack, lab, f"{route}/{run_id}?experiment={lesson.experiment}"
        )
        stack_run.check_people(kronika, run_id, TOUR_USER)
    except stack_run.NoRun as error:
        check.line(False, f"{name}: {error}")
        return ""
    run = answer.get("run") or {}
    rolled_back = answer.get("state") != "rollback_pending"
    if not run.get("as_planned") or not rolled_back:
        why = answer.get("said") or answer.get("detail") or run.get("status")
        check.line(False, f"{name} did not go as planned ({why})")
        return ""
    evidence = saved_line(check, lab, lesson, answer.get("kronika") or {})
    if evidence:
        check.line(
            True, f"{name} went as planned ({run['status']}) and is saved in Krönika"
        )
    return evidence


def follow_tour(stack: Stack, lab: TableLab, path: str) -> dict[str, Any]:
    """What the tour says of a run it asked for, once it ended or WAIT_S have
    passed."""
    deadline = time.monotonic() + WAIT_S
    while True:
        _, answer = stack.lab(lab, path)
        if answer.get("done") or time.monotonic() >= deadline:
            return answer
        time.sleep(POLL_S)


def run_kit_lesson(check: Check, stack: Stack, lab: TableLab, lesson: Lesson) -> str:
    """Run a lesson of a lab on the run routes of the kit; the id of its run
    in Krönika, or ''."""
    status, started = stack.lab(
        lab, "/api/runs", {"scenario_id": lesson.lesson, "armed": True}
    )
    return follow_run(check, stack, lab, lesson, status, started)


def run_predict_lesson(
    check: Check, stack: Stack, lab: TableLab, lesson: Lesson
) -> str:
    """Run a lesson of a lab that starts the run with a prediction on its
    lesson route, as the performance lab does; the id of its run in
    Krönika, or ''."""
    status, started = stack.lab(
        lab, f"/api/lessons/{lesson.lesson}/runs", {"choice": lesson.choice}
    )
    return follow_run(check, stack, lab, lesson, status, started)


def follow_run(
    check: Check,
    stack: Stack,
    lab: TableLab,
    lesson: Lesson,
    status: int,
    started: Any,
) -> str:
    """Follow a run a lab started on the run routes of the kit until it ends,
    for WAIT_S at most; the id of its run in Krönika, or ''."""
    name = f"{lab.id}: the lesson {lesson.lesson}"
    if status != 202:
        check.line(False, f"{name} did not start ({status}: {started.get('detail')})")
        return ""
    deadline = time.monotonic() + WAIT_S
    record: dict = {}
    while True:
        _, record = stack.lab(lab, f"/api/runs/{started['id']}")
        if record.get("finished_at") or time.monotonic() >= deadline:
            break
        time.sleep(POLL_S)
    if not record.get("finished_at"):
        why = record.get("status") or record.get("detail")
        check.line(False, f"{name} did not end within {WAIT_S:g} s ({why})")
        return ""
    checks = record.get("checks") or []
    if record.get("status") != "completed" or not all(c.get("passed") for c in checks):
        why = f"{record.get('status')}: {record.get('explanation')}"
        check.line(False, f"{name} did not complete ({why})")
        return ""
    run_id = saved_line(check, lab, lesson, record.get("kronika") or {})
    if run_id:
        check.line(
            True,
            f"{name} completed, its checks passed{expected_miss(record)}, "
            "and it is saved in Krönika",
        )
    return run_id


def expected_miss(record: dict) -> str:
    """What Tumult said of a run whose checks passed although it did not
    complete in Tumult: the lesson expects the miss. '' for a run Tumult
    marked completed."""
    native = record.get("native_status")
    if native in (None, "completed"):
        return ""
    return f" (Tumult said {native}, as the lesson expects)"


# How each kind of lab of the table runs a lesson.
RUNS = {
    "tour": run_tour_lesson,
    "kit": run_kit_lesson,
    "predict": run_predict_lesson,
}


def check_lab(check: Check, stack: Stack, lab: TableLab) -> list[str]:
    """Run the lessons of a lab, find each run in Krönika in the environment
    of the lab, then reset the lab. The ids of its runs in Krönika."""
    runs = []
    for lesson in lab.check:
        run_id = RUNS[lab.kind](check, stack, lab, lesson)
        if not run_id:
            continue
        status, detail = stack.ask(f"/api/experiments/{run_id}")
        seen = (detail.get("experiment") or {}).get("target_environment")
        text = f"{lab.id}: Krönika holds the run of {lesson.lesson} in the environment {lab.environment}"
        if status == 200 and seen == lab.environment:
            check.line(True, text)
            runs.append(run_id)
            continue
        check.line(
            False,
            f"{text} (it is in {seen})" if status == 200 else f"{text} ({status})",
        )
    status, done = stack.lab(lab, "/api/reset", {}, timeout=500)
    check.line(
        status == 200,
        f"{lab.id}: Reset answers: {done.get('message') or done.get('detail')}",
    )
    return runs


def dora_view(stack: Stack) -> dict:
    """The DORA view of Demo Firm without the parts that move with the clock."""
    _, view = stack.ask(f"/api/dora?lei={DEMO_LEI}")
    return {key: value for key, value in view.items() if key not in MOVING}


def demo_firm_view(stack: Stack) -> dict:
    """The DORA view of Demo Firm, once it has stayed the same for SETTLE_S."""
    deadline = time.monotonic() + WAIT_S
    view, since = dora_view(stack), time.monotonic()
    while time.monotonic() < deadline:
        time.sleep(POLL_S)
        again = dora_view(stack)
        if again != view:
            view, since = again, time.monotonic()
        elif time.monotonic() - since >= SETTLE_S:
            break
    return view


def check_dora(check: Check, before: dict, after: dict) -> None:
    changed = sorted(
        key for key in set(before) | set(after) if before.get(key) != after.get(key)
    )
    if not changed and before:
        check.line(
            True,
            "the DORA view of Demo Firm is the same before and after the runs of the environment lab",
        )
        return
    check.line(
        False,
        f"the DORA view of Demo Firm changed with the runs of the environment lab: {', '.join(changed) or 'no view'}",
    )


def check_learner(check: Check, stack: Stack, demo_runs: list[str]) -> None:
    """The user learner sees the runs of the environment lab, and no other."""
    password = env_value("LAB_LEARNER_PASSWORD")
    status, _ = request(
        stack.kronika + "/api/auth/login", {"username": "learner", "password": password}
    )
    check.line(
        status == 200 and bool(password), "learner signs in with the password of .env"
    )
    _, users = stack.ask("/api/users")
    learner = next(
        (u["id"] for u in users.get("users", []) if u.get("username") == "learner"), ""
    )
    status, minted = stack.ask(
        "/api/tokens",
        body={
            "name": "lab-check",
            "user_id": learner,
            "expires_at_ns": time.time_ns() + LEARNER_TOKEN_S * 1_000_000_000,
        },
    )
    token = minted.get("token", "")
    if not check.line(
        status == 201 and bool(token), "admin gives learner a token for the checks"
    ):
        return
    try:
        learner_sees(check, stack, token, demo_runs)
    finally:
        status, _ = stack.ask(f"/api/tokens/{minted.get('id', '')}/revoke", body={})
        check.line(status == 200, "the token of learner for the checks is revoked")


def learner_sees(check: Check, stack: Stack, token: str, demo_runs: list[str]) -> None:
    """With the token of learner: the runs of the environment lab, and no run
    of the demo."""
    _, mine = stack.ask("/api/experiments", token=token)
    envs = sorted(
        {row.get("target_environment") for row in mine.get("experiments", [])}
    )
    check.line(
        envs == ["lab"],
        f"learner lists the runs of the environment lab only ({', '.join(map(str, envs))})",
    )
    if not demo_runs:
        check.line(
            False,
            "learner does not see a run of the environment demo (no run of the demo to ask for)",
        )
        return
    status, _ = stack.ask(f"/api/experiments/{demo_runs[0]}", token=token)
    check.line(
        status == 404, f"learner does not see a run of the environment demo ({status})"
    )


def check_journey(check: Check, stack: Stack) -> None:
    """The walk-through of the first-time journey that J1 writes."""
    if not JOURNEY.is_file():
        check.warn(
            "the first-time journey is not written yet: J1 adds labs/journey/run.sh"
        )
        return
    ran = subprocess.run(
        ["sh", str(JOURNEY)],
        cwd=REPO,
        env={
            **os.environ,
            "LAB_SHELL_URL": stack.shell,
            "KRONIKA_URL": stack.kronika,
            "LAB_ENV_FILE": str(ENV_FILE),
        },
        capture_output=True,
        text=True,
        check=False,
        stdin=subprocess.DEVNULL,
    )
    for line in (ran.stdout + ran.stderr).splitlines():
        print(f"        {line}")
    text = "the first-time journey (labs/journey/run.sh)"
    check.line(
        ran.returncode == 0,
        text if ran.returncode == 0 else f"{text} ended with {ran.returncode}",
    )


def main() -> int:
    print(
        "lab-check deletes all the data of the demo stack, Krönika and SigNoz "
        "with it, and starts the stack again from nothing."
    )
    print("=" * 66)
    print(" Tumult lab check")
    print("=" * 66)
    check = Check()
    table = load_table(REPO / "labs/labs.json")
    labs = table.labs
    if shutil.which("docker") is None:
        check.line(
            False,
            "'docker' is not on PATH: this check runs the demo stack through Docker",
        )
        return check.finish()
    reached = tuple(table.reach(lab.id) for lab in labs)
    if not start_stack(check) or not wait_for_stack(check, reached):
        return check.finish()
    stack = Stack()
    demo_runs: list[str] = []
    print("\nRunning the lessons whose runs count for Demo Firm...", flush=True)
    for lab in labs:
        if lab.environment != "lab":
            demo_runs += check_lab(check, stack, lab)
    before = demo_firm_view(stack)
    print("\nRunning the lessons of the environment lab...", flush=True)
    for lab in labs:
        if lab.environment == "lab":
            check_lab(check, stack, lab)
    print("\nChecking that the runs of the labs stay apart...", flush=True)
    check_dora(check, before, demo_firm_view(stack))
    check_learner(check, stack, demo_runs)
    print("\nWalking the first-time journey...", flush=True)
    check_journey(check, stack)
    return check.finish()


if __name__ == "__main__":
    if len(sys.argv) > 1:
        # It deletes data, so a word it does not know never starts it.
        sys.exit(f"{__doc__}\nlab-check takes no arguments; nothing was started.")
    sys.exit(main())

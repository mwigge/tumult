#!/usr/bin/env python3
"""The checks of scripts/proof/lab-evidence/proof.sh against the running
compose project tumult-demo: a run of a learn lab lands in its Krönika.

Prints one line per check, `ok   ` or `FAIL `, and exits 1 when a check
fails. It reads the stack of the copy at --clone, with the .env that make
demo wrote there.

    python3 scripts/proof/lab-evidence/check.py evidence --clone PATH
    python3 scripts/proof/lab-evidence/check.py after --clone PATH
"""

import argparse
import http.cookiejar
import json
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
LESSON = "latency"
DEMO_LEI = "529900T8BM49AURSDO55"
LAB_LEI = "TMLT00LEARNLAB000165"
FILES = ("demo", "kronika", "labs")
WANTED = {"tumultd": "healthy", "lab-setup": "exited 0", "labs": "healthy"}
LAB_USERS = {
    "lab-runner": ("operator", []),
    "learner": ("operator", ["lab"]),
    "reviewer": ("approver", ["lab"]),
}
# Parts of a DORA view that move with the clock or the reload of the org
# file, not with the evidence.
MOVING = ("as_of_ns", "register_checked_at_ns", "register_synced_at_ns")


class Stack:
    """The compose project of the copy, Krönika and the labs shell, and the
    checks that ran."""

    def __init__(self, clone):
        self.path = Path(clone)
        self.compose = ["docker", "compose", "--env-file", str(self.path / ".env")]
        self.compose += ["-p", PROJECT]
        for name in FILES:
            self.compose += ["-f", str(self.path / f"docker/docker-compose.{name}.yml")]
        port = self.env("KRONIKA_HOST_HTTP_PORT") or "14318"
        self.port = port
        self.kronika = f"http://127.0.0.1:{port}"
        self.admin = self.env("KRONIKA_BOOTSTRAP_TOKEN")
        self.cookies = http.cookiejar.CookieJar()
        self.browser = urllib.request.build_opener(
            urllib.request.HTTPCookieProcessor(self.cookies)
        )
        self.failed = 0

    def env(self, key):
        """The last value of `key` in the .env of the copy, or ''."""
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

    def in_labs(self, command):
        """The output of a shell command in the labs container."""
        ran = self.run("exec", "-T", "labs", "sh", "-c", command)
        return (ran.stdout + ran.stderr).strip()

    def services(self):
        """Each container of the project by service: its row of `ps`."""
        out = self.run("ps", "-a", "--format", "json").stdout.strip()
        if out.startswith("["):
            rows = json.loads(out)
        else:
            rows = [json.loads(line) for line in out.splitlines() if line.strip()]
        return {row["Service"]: row for row in rows}

    def request(self, url, body=None, token=None, opener=None, origin=None):
        """The status and the JSON answer of a request."""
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
                request, timeout=30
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

    def ask(self, path, token=None, body=None):
        """A request to Krönika, by default with the token of admin."""
        return self.request(self.kronika + path, body, token or self.admin)

    def shell(self, path, body=None):
        """A request to the labs shell as a browser on this machine sends it."""
        origin = SHELL if body is not None else None
        return self.request(SHELL + path, body, opener=self.browser, origin=origin)


def state_of(row):
    if row["State"] == "exited":
        return f"exited {row.get('ExitCode')}"
    return row.get("Health") or row["State"]


def check_services(stack, wait=300):
    deadline = time.monotonic() + wait
    while True:
        rows = stack.services()
        states = {
            name: state_of(rows[name]) if name in rows else "missing" for name in WANTED
        }
        if states == WANTED or time.monotonic() >= deadline:
            break
        time.sleep(5)
    for name, want in WANTED.items():
        stack.line(states[name] == want, f"{name} is {want} (it is {states[name]})")


def check_users(stack):
    status, answer = stack.ask("/api/users")
    users = {u["username"]: u for u in answer.get("users", [])}
    for name, (role, scopes) in LAB_USERS.items():
        user = users.get(name, {})
        seen = (user.get("role"), user.get("env_scopes"))
        stack.line(
            status == 200 and seen == (role, scopes),
            f"Krönika has the user {name}, {role}, environments {scopes or 'all'} ({seen})",
        )
    return users


def check_token(stack):
    shown = stack.in_labs("stat -c '%a %u' /lab-daemon/lab-runner.token")
    stack.line(
        shown == "640 10001",
        f"the token of lab-runner is on the volume of labs, for labs alone ({shown})",
    )
    shown = stack.in_labs("env | grep -c '^KRONIKA_BOOTSTRAP_TOKEN=' || true")
    stack.line(shown == "0", f"labs has no bootstrap token ({shown})")


def demo_view(stack):
    """The DORA view of Demo Firm, without the parts that move with time."""
    status, view = stack.ask(f"/api/dora?lei={DEMO_LEI}")
    for key in MOVING:
        view.pop(key, None)
    return status, view


def settled_view(stack):
    """The DORA view of Demo Firm once it stayed the same for 15 seconds: the
    runs of the demo still land after its services are healthy."""
    deadline = time.monotonic() + 300
    seen, since = demo_view(stack), time.monotonic()
    while time.monotonic() < deadline and time.monotonic() - since < 15:
        time.sleep(2)
        again = demo_view(stack)
        if again != seen:
            seen, since = again, time.monotonic()
    return seen


def run_lesson(stack):
    """Run the lesson through the shell; its finished record, or None."""
    stack.shell("/chaos/api/status")
    status, run = stack.shell("/chaos/api/runs", {"scenario_id": LESSON, "armed": True})
    if not stack.line(
        status == 202, f"the chaos lab starts the {LESSON} lesson ({status})"
    ):
        return None
    deadline = time.monotonic() + 180
    record = {}
    while time.monotonic() < deadline:
        _, record = stack.shell(f"/chaos/api/runs/{run['id']}")
        if record.get("finished_at"):
            break
        time.sleep(2)
    stack.line(
        record.get("status") == "completed",
        f"the run completed ({record.get('status')}: {record.get('explanation')})",
    )
    return record


def check_saved(stack, record):
    """The run says it is saved, and Krönika holds it in the environment lab."""
    kronika = record.get("kronika") or {}
    url = kronika.get("url", "")
    run_id = url.rsplit("/", 1)[-1]
    stack.line(
        kronika.get("saved") is True
        and url.startswith(f"http://localhost:{stack.port}/experiments/"),
        f"the run says Saved in Krönika with a link ({kronika})",
    )
    status, detail = stack.ask(f"/api/experiments/{run_id}")
    experiment = detail.get("experiment") or {}
    stack.line(
        status == 200
        and experiment.get("target_environment") == "lab"
        and str(experiment.get("name", "")).startswith(f"lab chaos {LESSON}"),
        f"Krönika holds the run in the environment lab under a lab title "
        f"({status}, {experiment.get('name')}, {experiment.get('target_environment')})",
    )
    return run_id


def cited_by(stack, lei, run_id):
    """The articles of the DORA view of `lei` whose evidence names the run."""
    _, view = stack.ask(f"/api/dora?lei={lei}")
    found = []
    for article in view.get("articles", []):
        key = article.get("article")
        _, doc = stack.ask(f"/api/dora/{key}?lei={lei}")
        if run_id in json.dumps(doc):
            found.append(key)
    return found


def check_dora(stack, run_id, before):
    lab = cited_by(stack, LAB_LEI, run_id)
    stack.line(bool(lab), f"the DORA view of Tumult Learning Lab cites the run ({lab})")
    demo = cited_by(stack, DEMO_LEI, run_id)
    stack.line(not demo, f"the DORA view of Demo Firm does not cite the run ({demo})")
    status, after = demo_view(stack)
    changed = sorted(
        key for key in set(before) | set(after) if before.get(key) != after.get(key)
    )
    stack.line(
        status == 200 and not changed,
        f"the DORA view of Demo Firm is the same before and after the run (changed: {changed})",
    )


def check_learner(stack, users, run_id):
    password = stack.env("DEMO_PASSWORD") or "admin"
    status, answer = stack.request(
        stack.kronika + "/api/auth/login",
        {"username": "learner", "password": password},
    )
    stack.line(
        status == 200,
        f"learner signs in with the password of the demo ({status})",
    )
    learner = users.get("learner", {}).get("id", "")
    status, minted = stack.ask(
        "/api/tokens", body={"name": "proof", "user_id": learner}
    )
    token = minted.get("token", "")
    if not stack.line(
        status == 201, f"admin gives learner a token for the checks ({status})"
    ):
        return
    status, _ = stack.ask(f"/api/experiments/{run_id}", token=token)
    stack.line(status == 200, f"learner reads the lab run ({status})")
    _, listed = stack.ask("/api/experiments")
    demo = [
        row["id"]
        for row in listed.get("experiments", [])
        if row.get("target_environment") == "demo"
    ]
    if not stack.line(bool(demo), f"Krönika has runs of the demo ({len(demo)})"):
        return
    status, _ = stack.ask(f"/api/experiments/{demo[0]}", token=token)
    stack.line(status == 404, f"learner does not see a run of the demo ({status})")
    _, mine = stack.ask("/api/experiments", token=token)
    envs = sorted(
        {row.get("target_environment") for row in mine.get("experiments", [])}
    )
    stack.line(envs == ["lab"], f"learner lists the environment lab only ({envs})")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("phase", choices=["evidence", "after"])
    parser.add_argument("--clone", required=True)
    args = parser.parse_args()
    stack = Stack(args.clone)
    check_services(stack)
    users = check_users(stack)
    if args.phase == "evidence":
        check_token(stack)
        _, before = settled_view(stack)
        record = run_lesson(stack)
        if record is not None:
            run_id = check_saved(stack, record)
            check_dora(stack, run_id, before)
            check_learner(stack, users, run_id)
    print(f"{stack.failed} check(s) failed" if stack.failed else "PASS", flush=True)
    sys.exit(1 if stack.failed else 0)


if __name__ == "__main__":
    main()

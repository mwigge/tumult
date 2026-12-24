#!/usr/bin/env python3
"""The checks of scripts/proof/tour/proof.sh against the running compose
project tumult-demo: the first lesson of the Tour asks the daemon for a run
through tumult-mcp, admin approves it as another user, the run lands in its
Krönika, and the control panel of the demo is gone.

Prints one line per check, `ok   ` or `FAIL `, and exits 1 when a check
fails. It reads the stack of the copy at --clone, with the .env that make
demo wrote there.

    python3 scripts/proof/tour/check.py evidence --clone PATH
    python3 scripts/proof/tour/check.py after --clone PATH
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
sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
import ports  # noqa: E402
import stack_run  # noqa: E402

SHELL = ports.url("LABS_PORT", "")
FILES = ("demo", "kronika", "labs")
WANTED = {
    "tumultd": "healthy",
    "tumult-mcp": "healthy",
    "lab-setup": "exited 0",
    "labs": "healthy",
}
GONE = "demo-control-panel"
TOOLS = ["tumult_discover", "tumult_validate", "tumult_dry_run", "tumult_submit_run"]
FIRST = "/tour/api/lessons/first-run/runs"


class Stack:
    """The compose project of the copy, Krönika and the labs shell, and the
    checks that ran."""

    def __init__(self, clone):
        self.path = Path(clone)
        self.compose = ["docker", "compose", "--env-file", str(self.path / ".env")]
        self.compose += ["-p", PROJECT]
        for name in FILES:
            self.compose += ["-f", str(self.path / f"docker/docker-compose.{name}.yml")]
        self.port = self.env("KRONIKA_HOST_HTTP_PORT") or "14318"
        self.kronika = f"http://127.0.0.1:{self.port}"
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

    def in_service(self, service, command):
        """The output of a shell command in a container of the stack."""
        ran = self.run("exec", "-T", service, "sh", "-c", command)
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
                request, timeout=240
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

    def ask(self, path):
        """A request to Krönika with the token of admin."""
        return self.request(self.kronika + path, token=self.admin)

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
    return rows


def check_panel_gone(stack, rows):
    stack.line(GONE not in rows, f"the project has no service {GONE}")
    found = subprocess.run(
        ["docker", "ps", "-a", "--filter", f"name=^{GONE}$", "--format", "{{.Names}}"],
        capture_output=True,
        text=True,
        timeout=60,
        check=False,
    ).stdout.strip()
    stack.line(found == "", f"no container is named {GONE} ({found or 'none'})")


def check_tokens(stack):
    """labs holds a token for MCP of demo-tour, and no bootstrap token."""
    token = stack.in_service("labs", "cat /lab-daemon/demo-tour.token")
    status, who = stack.request(stack.kronika + "/api/mcp/principal", token=token)
    named = {key: who.get(key) for key in ("username", "role", "environments")}
    stack.line(
        named == {"username": "demo-tour", "role": "operator", "environments": []},
        f"the token of the tour names demo-tour, an operator (HTTP {status}, {named})",
    )
    status, _ = stack.request(stack.kronika + "/api/users", token=token)
    stack.line(status == 401, f"the token of the tour opens no API (HTTP {status})")
    mode = stack.in_service("labs", "stat -c '%a %u' /lab-daemon/demo-tour.token")
    stack.line(mode == "640 10001", f"the token is for labs alone ({mode})")
    shared = stack.in_service(
        "tumult-mcp", "env | grep -c '^TUMULT_MCP_TOKEN=' || true"
    )
    stack.line(shared == "0", f"tumult-mcp has no shared token ({shared})")
    shown = stack.in_service(
        "labs", "env | grep -c '^KRONIKA_BOOTSTRAP_TOKEN=' || true"
    )
    stack.line(shown == "0", f"labs has no bootstrap token ({shown})")


def check_home(stack):
    status, shell = stack.shell("/api/labs")
    labs = [(lab.get("path"), lab.get("start")) for lab in shell.get("labs", [])]
    stack.line(
        status == 200 and labs[:1] == [("tour/", True)],
        f"the home page starts with the tour ({labs})",
    )
    want = f"http://localhost:{stack.port}"
    stack.line(
        shell.get("kronika") == want,
        f"the home page links to Krönika at {want} ({shell.get('kronika')})",
    )


def check_status(stack):
    status, answer = stack.shell("/tour/api/status")
    mcp = answer.get("mcp") or {}
    stack.line(
        status == 200 and mcp.get("ready") is True and mcp.get("role") == "operator",
        f"the tour reaches tumult-mcp as an operator ({mcp})",
    )


def check_the_socket(stack):
    """The Docker proxy holds the Docker socket, and no service that runs or
    asks for a step does."""
    for service, want in (
        ("docker-proxy", "yes"),
        ("tumultd", "no"),
        ("tumult-mcp", "no"),
        ("labs", "no"),
    ):
        seen = stack.in_service(
            service, "test -S /var/run/docker.sock && echo yes || echo no"
        )
        stack.line(seen == want, f"{service} has the Docker socket: {seen}")


def run_first_lesson(stack, wait=300):
    """Run the first lesson of the tour: it asks, admin approves, and the
    tour follows the run. Its last answer, or an empty one."""
    status, result = stack.shell(FIRST, {"experiment": "postgres", "armed": True})
    steps = [(step.get("tool"), step.get("ok")) for step in result.get("steps", [])]
    stack.line(
        status == 200 and steps == [(tool, True) for tool in TOOLS],
        f"the first lesson asks for its run through tumult-mcp "
        f"({status}, {result.get('steps') or result})",
    )
    request = result.get("request") or {}
    if not stack.line(
        request.get("waits") is True and request.get("tier") == "T3",
        f"the run waits for a person ({request})",
    ):
        return {}
    follow = f"{FIRST}/{request['run_id']}?experiment=postgres"
    _, waiting = stack.shell(follow)
    stack.line(
        waiting.get("state") == "pending_approval" and waiting.get("run") is None,
        f"no step runs before the approval ({waiting.get('said')})",
    )
    try:
        said = stack_run.approve(
            stack_run.Kronika(stack.kronika, stack.admin), request["run_id"]
        )
    except stack_run.NoRun as error:
        stack.line(False, str(error))
        return {}
    stack.line(True, said)
    deadline = time.monotonic() + wait
    while True:
        _, result = stack.shell(follow)
        if result.get("done") or time.monotonic() >= deadline:
            break
        time.sleep(2)
    try:
        stack_run.check_people(
            stack_run.Kronika(stack.kronika, stack.admin),
            request["run_id"],
            "demo-tour",
        )
    except stack_run.NoRun as error:
        stack.line(False, str(error))
    run = result.get("run") or {}
    stack.line(
        run.get("status") == "completed" and run.get("as_planned") is True,
        f"the run completed as planned ({run or result.get('said')})",
    )
    return result


def check_saved(stack, result):
    """The lesson says Saved in Krönika, and Krönika holds the run in demo."""
    kronika = result.get("kronika") or {}
    url = kronika.get("url", "")
    stack.line(
        kronika.get("saved") is True
        and kronika.get("message") == "Saved in Krönika."
        and url.startswith(f"http://localhost:{stack.port}/experiments/"),
        f"the lesson says Saved in Krönika with a link ({kronika})",
    )
    run_id = (result.get("run") or {}).get("id", "")
    status, detail = stack.ask(f"/api/experiments/{run_id}")
    experiment = detail.get("experiment") or {}
    stack.line(
        status == 200
        and url.endswith("/" + run_id)
        and experiment.get("target_environment") == "demo",
        f"Krönika holds the run in the environment demo "
        f"({status}, {experiment.get('name')}, {experiment.get('target_environment')})",
    )


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("phase", choices=["evidence", "after"])
    parser.add_argument("--clone", required=True)
    args = parser.parse_args()
    stack = Stack(args.clone)
    rows = check_services(stack)
    check_panel_gone(stack, rows)
    if args.phase == "evidence":
        check_tokens(stack)
        check_home(stack)
        check_status(stack)
        check_the_socket(stack)
        result = run_first_lesson(stack)
        check_saved(stack, result)
    print(f"{stack.failed} check(s) failed" if stack.failed else "PASS", flush=True)
    sys.exit(1 if stack.failed else 0)


if __name__ == "__main__":
    main()

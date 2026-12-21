#!/usr/bin/env python3
"""The checks of scripts/proof/labs-shell/proof.sh against the running
compose project tumult-demo: the labs shell on 127.0.0.1:8088 and the chaos
lab at /chaos/.

Prints one line per check, `ok   ` or `FAIL `, and exits 1 when a check
fails. It reads the stack of the copy at --clone, with the .env that make
demo wrote there.

    python3 scripts/proof/labs-shell/check.py shell --clone PATH
    python3 scripts/proof/labs-shell/check.py after --clone PATH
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
LESSON = "latency"
# What each lab service must show once the stack is up.
WANTED = {"labs": "healthy", "chaos-target": "healthy", "chaos-setup": "exited 0"}
FILES = ("demo", "kronika", "labs")


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *_args, **_kwargs):
        return None


class Stack:
    """The compose project of the copy, a browser session of the shell, and
    the checks that ran."""

    def __init__(self, clone):
        self.path = Path(clone)
        self.compose = ["docker", "compose", "--env-file", str(self.path / ".env")]
        self.compose += ["-p", PROJECT]
        for name in FILES:
            self.compose += ["-f", str(self.path / f"docker/docker-compose.{name}.yml")]
        self.cookies = http.cookiejar.CookieJar()
        self.browser = urllib.request.build_opener(
            urllib.request.HTTPCookieProcessor(self.cookies)
        )
        self.failed = 0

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

    def http(self, path, body=None, opener=None):
        """The status, the headers and the body of a request to the shell, as
        a browser on this machine sends it: its cookies, and its origin on a
        write."""
        data = None if body is None else json.dumps(body).encode()
        request = urllib.request.Request(SHELL + path, data=data)
        if data is not None:
            request.add_header("Content-Type", "application/json")
            request.add_header("Origin", SHELL)
        try:
            with (opener or self.browser).open(request, timeout=15) as answer:
                return answer.status, answer.headers, answer.read().decode()
        except urllib.error.HTTPError as error:
            return error.code, error.headers, error.read().decode()
        except OSError as error:
            return 0, {}, str(error)

    def json(self, path, body=None):
        status, _, text = self.http(path, body)
        try:
            return status, json.loads(text)
        except ValueError:
            return status, {"text": text}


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


def check_ports_and_socket(stack, rows):
    published = {
        name: sorted(
            f"{entry['URL']}:{entry['PublishedPort']}"
            for entry in rows[name].get("Publishers") or []
            if entry.get("PublishedPort")
        )
        for name in WANTED
        if name in rows
    }
    stack.line(
        published.get("labs") == [f"127.0.0.1:{ports.port('LABS_PORT')}"],
        f"labs publishes 127.0.0.1:{ports.port('LABS_PORT')} only ({published.get('labs')})",
    )
    stack.line(
        not published.get("chaos-target"),
        f"chaos-target publishes no port ({published.get('chaos-target')})",
    )
    for name in WANTED:
        if name not in rows:
            continue
        mounts = subprocess.run(
            ["docker", "inspect", "-f", "{{json .Mounts}}", rows[name]["ID"]],
            capture_output=True,
            text=True,
            timeout=30,
            check=False,
        ).stdout
        stack.line("docker.sock" not in mounts, f"{name} has no Docker socket")


def workspace_version(stack):
    cargo = (stack.path / "Cargo.toml").read_text()
    section = cargo.split("[workspace.package]", 1)[1]
    return re.search(r'^version = "([^"]+)"', section, re.M)[1]


def check_image(stack):
    version = workspace_version(stack)
    shown = stack.in_labs("tumult --version")
    stack.line(
        shown == f"tumult {version}", f"tumult of this tree is in the image ({shown})"
    )
    shown = stack.in_labs("oha --version")
    stack.line("1.16.0" in shown, f"oha 1.16.0 is in the image ({shown})")
    shown = stack.in_labs("command -v psql")
    stack.line(
        shown == "/usr/lib/postgresql/16/bin/psql",
        f"psql of PostgreSQL 16 comes first on the PATH ({shown})",
    )
    shown = stack.in_labs("psql --version")
    stack.line(" 16." in shown, f"psql is 16 ({shown})")
    shown = stack.in_labs("tumult discover | grep -c 'script; bundled, tree '")
    stack.line(
        shown.isdigit() and int(shown) > 0,
        f"tumult discover lists the bundled plugins ({shown})",
    )
    shown = stack.in_labs("test -e /var/run/docker.sock && echo there || echo none")
    stack.line(shown == "none", "the labs container sees no Docker socket")
    return version


def check_pages(stack, version):
    status, _, body = stack.http("/")
    stack.line(
        status == 200 and "Tumult learn labs" in body,
        f"the home page answers ({status})",
    )
    status, labs = stack.json("/api/labs")
    stack.line(
        status == 200
        and [lab["path"] for lab in labs.get("labs", [])]
        == ["tour/", "chaos/", "perf/", "dr/", "resilience/"]
        and labs.get("running") is None,
        f"/api/labs lists the Tour and the four labs and no run ({labs})",
    )
    plain = urllib.request.build_opener(NoRedirect)
    status, headers, _ = stack.http("/chaos", opener=plain)
    stack.line(
        status == 307 and str(headers.get("location", "")).endswith("/chaos/"),
        f"/chaos moves to /chaos/ ({status} {headers.get('location')})",
    )
    status, _, body = stack.http("/chaos/")
    stack.line(
        status == 200 and 'href="kit/shell.css"' in body,
        f"the chaos lab page answers at /chaos/ ({status})",
    )
    status, lab = stack.json("/chaos/api/status")
    stack.line(
        status == 200
        and lab.get("engine") == {"available": True, "version": f"tumult {version}"}
        and lab.get("target") == {"healthy": True},
        f"the chaos lab has its engine and chaos-target ready ({lab})",
    )
    cookie = [c for c in stack.cookies if c.name == "chaos_lab_session"]
    stack.line(
        bool(cookie) and cookie[0].path == "/chaos",
        "the session of the chaos lab has the path of the lab",
    )


def check_run(stack):
    status, run = stack.json("/chaos/api/runs", {"scenario_id": LESSON, "armed": True})
    if not stack.line(
        status == 202, f"the chaos lab starts the {LESSON} lesson ({status})"
    ):
        return
    _, labs = stack.json("/api/labs")
    stack.line(
        labs.get("running") == "chaos lab",
        f"the shell names the lab that runs ({labs})",
    )
    status, busy = stack.json("/chaos/api/runs", {"scenario_id": LESSON, "armed": True})
    stack.line(status == 409, f"a second run waits for the first ({status} {busy})")
    deadline = time.monotonic() + 180
    while time.monotonic() < deadline:
        _, record = stack.json(f"/chaos/api/runs/{run['id']}")
        if record.get("finished_at"):
            break
        time.sleep(2)
    stack.line(
        record.get("status") == "completed" and record.get("verdict") == "deviated",
        f"the run completed and the fault broke the objective ({record.get('status')},"
        f" {record.get('verdict')}: {record.get('explanation')})",
    )
    checks = record.get("checks") or []
    stack.line(
        bool(checks) and all(check["passed"] for check in checks),
        f"every journal check of the run passed ({checks})",
    )
    status, _, journal = stack.http(f"/chaos/api/runs/{run['id']}/journal")
    stack.line(
        status == 200
        and re.search(r"^status: (completed|deviated)$", journal, re.M) is not None,
        f"the journal of the run downloads from the shell ({status})",
    )
    _, labs = stack.json("/api/labs")
    stack.line(labs.get("running") is None, "the shell is free again after the run")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("phase", choices=["shell", "after"])
    parser.add_argument("--clone", required=True)
    args = parser.parse_args()
    stack = Stack(args.clone)
    rows = check_services(stack)
    if args.phase == "shell":
        check_ports_and_socket(stack, rows)
        version = check_image(stack)
        check_pages(stack, version)
        check_run(stack)
    else:
        status, _, body = stack.http("/")
        stack.line(
            status == 200 and "Tumult learn labs" in body,
            f"the shell answers after make demo-check ({status})",
        )
    print(f"{stack.failed} check(s) failed" if stack.failed else "PASS", flush=True)
    sys.exit(1 if stack.failed else 0)


if __name__ == "__main__":
    main()

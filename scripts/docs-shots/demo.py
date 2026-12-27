#!/usr/bin/env python3
"""The docs pictures that need the stack of make demo: its labs, its Tour and
the containers they break.

It takes the groups of shots.json with the stack `demo`, in their order, or
the named ones. `--reset` first DELETES ALL THE DATA of the stack with
`make demo-reset`; the pictures of the group `reset` are the last lines of
that. Without it, start from a stack that no one used: some lessons run in
their order, and two walks sign in as learner and reviewer for the first time.

Every run of the Tour is approved by admin, with the token of .env. A walk
or a picture that fails does not stop the others. Exits 1 when one failed.

shoot.sh sets DOCS_SHOTS_OUT (the pictures) and DOCS_SHOTS_WORK (a private
folder that goes with the command).

Usage: demo.py [--reset] [group ...]
"""

from __future__ import annotations

import json
import os
import subprocess
import sys
import threading
import time
from pathlib import Path

import cast
import data
import shots

ROOT = Path(__file__).resolve().parents[2]
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(ROOT / "scripts/proof"))
import ports  # noqa: E402

DAEMON = "tumult-kronika-tumultd"
DATABASE = "demo-postgres"
PROXY = "demo-docker-proxy"
WALKS = {
    "journey": "labs/journey/walk.py",
    "dr": "scripts/proof/dr-lab/browser.py",
    "resilience": "scripts/proof/resilience-lab/browser.py",
}


def step(message: str) -> None:
    sys.stdout.write(f"== docs-shots: {message}\n")
    sys.stdout.flush()


def env_file() -> Path:
    return Path(os.environ.get("LAB_ENV_FILE", ROOT / ".env")).resolve()


def docker(*args: str) -> subprocess.CompletedProcess:
    return subprocess.run(
        ["docker", *args], capture_output=True, text=True, check=False
    )


class Demo:
    """The stack of make demo, as the pictures ask it."""

    def __init__(self, work: Path, out: Path):
        self.work, self.out = work, out
        self.python = os.environ.get("LAB_BROWSER_PYTHON", "python3")
        self.stack: data.Stack | None = None

    def logged(self, name: str, *command: str) -> None:
        """Run a command of the repository, with its output in the work dir."""
        with (self.work / name).open("w", encoding="utf-8") as log:
            done = subprocess.run(
                command, cwd=ROOT, stdout=log, stderr=subprocess.STDOUT, check=False
            )
        if done.returncode != 0:
            said = (self.work / name).read_text(encoding="utf-8", errors="replace")
            raise SystemExit(f"{' '.join(command)} failed:\n{said[-3000:]}")

    def reset(self) -> None:
        step("make demo-reset: all the data of the stack goes")
        self.logged("demo-reset.log", "make", "demo-reset")
        # make demo ends with the same lines; not on a terminal, they name
        # the file of the passwords and show none.
        self.logged("demo-hints.log", "sh", "scripts/demo-up.sh", "--hints")

    def connect(self) -> data.Stack:
        """stack.json and the tumult CLI of the running stack."""
        file = env_file()
        if not file.is_file():
            raise SystemExit(f"no {file.name}: start the stack with make demo")
        env = lambda key: ports.from_env_file(key, file)  # noqa: E731
        (self.work / "bin").mkdir(exist_ok=True)
        for name in ("tumult", "tumult-net-proxyd"):
            source = f"{DAEMON}:/usr/local/bin/{name}"
            copied = docker("cp", "-q", source, str(self.work / "bin" / name))
            if copied.returncode != 0:
                raise SystemExit(f"no Krönika of make demo: {copied.stderr.strip()}")
        path = self.work / "stack.json"
        path.touch(mode=0o600)
        path.write_text(
            json.dumps(
                {
                    "url": ports.url("KRONIKA_HOST_HTTP_PORT", ""),
                    "grpc": ports.url("KRONIKA_HOST_GRPC_PORT", ""),
                    "labs_url": ports.url("LABS_PORT", ""),
                    "tumult": str(self.work / "bin/tumult"),
                    "admin_password": env("KRONIKA_BOOTSTRAP_ADMIN_PASSWORD"),
                    "token": env("KRONIKA_BOOTSTRAP_TOKEN"),
                    "ingest_token": env("KRONIKA_INGEST_TOKEN"),
                }
            ),
            encoding="utf-8",
        )
        return data.Stack(self.work)

    def walk(self, group: str, entries: list[dict]) -> int:
        """Run the walk of a group and keep its pictures of the list."""
        raw = self.work / f"walk-{group}"
        raw.mkdir(exist_ok=True)
        args = [str(raw)]
        env = {
            **os.environ,
            "LAB_ENV_FILE": str(env_file()),
            "LABS_URL": ports.url("LABS_PORT"),
        }
        if group == "journey":
            args = ["--theme", "light", "--width", "1440", "--shots", str(raw)]
            # As a reader does, admin signs in for the first time. shoot.mjs
            # signs in with the new password after it.
            args += ["--admin", str(self.work / "admin-password.json")]
            env["LAB_SHELL_URL"] = ports.url("LABS_PORT", "")
            env["KRONIKA_URL"] = ports.url("KRONIKA_HOST_HTTP_PORT", "")
            # The walk watches a child that walks; this is that child.
            env["LAB_JOURNEY_CHILD"] = "1"
        done = subprocess.run(
            [self.python, "-B", str(HERE / "lab.py"), str(ROOT / WALKS[group]), *args],
            env=env,
            check=False,
        )
        missing = shots.pick(entries, raw, self.out)
        return missing + int(done.returncode != 0)

    def topology(self) -> None:
        """The five proof runs of make demo-topology, on a lake of the work
        dir, which the picture then reads."""
        lake = self.stack.home / "topology.duckdb"
        env = {
            **os.environ,
            "LAB_ENV_FILE": str(env_file()),
            "TUMULT_TOPOLOGY_DEMO_STORE": str(lake),
        }
        subprocess.run(
            ["bash", "scripts/demo-topology.sh"], cwd=ROOT, env=env, check=True
        )


class LostDocker:
    """Stop the way of the steps to Docker while a run has the database
    paused, so neither the run nor its rollback can unpause it. At the end
    both work again."""

    def __init__(self) -> None:
        self.stop = threading.Event()
        self.thread = threading.Thread(target=self.watch)

    def watch(self) -> None:
        while not self.stop.is_set():
            paused = docker("inspect", "-f", "{{.State.Paused}}", DATABASE)
            if paused.stdout.strip() == "true":
                docker("stop", "--time", "1", PROXY)
                return
            time.sleep(0.1)

    def __enter__(self) -> None:
        self.thread.start()

    def __exit__(self, *_: object) -> None:
        self.stop.set()
        self.thread.join()
        docker("unpause", DATABASE)
        docker("start", PROXY)
        for _ in range(60):
            health = docker("inspect", "-f", "{{.State.Health.Status}}", PROXY)
            if health.stdout.strip() == "healthy":
                return
            time.sleep(1)
        raise SystemExit(f"{PROXY} did not get healthy again")


def settle_rollbacks(stack: data.Stack) -> None:
    """Retry each failed rollback, now that Tumult reaches Docker again."""
    for run in stack.admin.get("/api/runs")["runs"]:
        if run["state"] == "rollback_pending":
            stack.admin.post(f"/api/runs/{run['id']}/retry-rollback")


def take_group(demo: Demo, group: str, entries: list[dict]) -> int:
    """Take the pictures of one group; how many failed."""
    walked = [shot for shot in entries if shot.get("by") == "proof"]
    failed = demo.walk(group, walked) if walked and group in WALKS else 0
    if group == "topology" and entries:
        demo.topology()
    if group == "rollback" and entries:
        with LostDocker():
            failed += shots.take(demo.work, str(demo.out), entries)
        settle_rollbacks(demo.stack)
        return failed
    # A command may change the stack, such as make lab-reset: it runs after
    # the pages of its group.
    pages = [shot for shot in entries if shot.get("by") != "terminal"]
    commands = [shot for shot in entries if shot.get("by") == "terminal"]
    failed += shots.take(demo.work, str(demo.out), pages)
    failed += cast.terminals(demo.stack, commands)
    return failed + shots.take(demo.work, str(demo.out), commands)


def main() -> int:
    args = sys.argv[1:]
    known = [group["name"] for group in shots.groups("demo")]
    named = [arg for arg in args if arg != "--reset"]
    if any(name not in known for name in named):
        sys.stderr.write(f"{__doc__}\ngroups: {' '.join(known)}\n")
        return 2
    demo = Demo(Path(os.environ["DOCS_SHOTS_WORK"]), Path(os.environ["DOCS_SHOTS_OUT"]))
    fresh = "--reset" in args
    if fresh:
        demo.reset()
    demo.stack = demo.connect()
    wanted = shots.wanted("demo")
    failed = 0
    for group in known:
        if (named and group not in named) or (group == "reset" and not fresh):
            continue
        entries = [shot for shot in wanted if shot["group"] == group]
        if not entries:
            continue
        step(f"the pictures of the group {group}")
        try:
            failed += take_group(demo, group, entries)
        except (SystemExit, subprocess.CalledProcessError) as error:
            sys.stdout.write(f"   FAIL: the group {group}: {error}\n")
            failed += 1
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())

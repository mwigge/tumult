#!/usr/bin/env python3
"""Start one lab of the demo stack again from new: make lab-reset LAB=<id>.

The lab table (labs/labs.json) names the services and the volumes of each
lab. This removes the containers of those services with their anonymous
volumes, removes the named volumes of the lab, and starts the services
again. A lab that uses the targets of other labs, such as the resilience
lab, starts their services and volumes again. Every other service of the stack keeps running, and Krönika keeps
every run. Then it waits until each service of the lab is up: healthy,
running, or exited 0 for a setup that runs once. LAB_RESET_WAIT is how long
it waits, in seconds (180 by default).

    python3 scripts/lab-reset.py LAB

Exit 0 when the lab is up again, 1 when a step fails, and 2 for a lab the
table does not have or a stack that make demo has not set up.
"""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(REPO / "labs/kit"))

from labkit.table import TableLab, load_table  # noqa: E402

PROJECT = "tumult-demo"
COMPOSE = [
    "compose",
    "--env-file",
    ".env",
    "-p",
    PROJECT,
    "-f",
    "docker/docker-compose.demo.yml",
    "-f",
    "docker/docker-compose.kronika.yml",
    "-f",
    "docker/docker-compose.labs.yml",
]
READY = ("healthy", "running", "exited 0")
POLL_S = 2


class Failed(RuntimeError):
    """A step of the reset failed: the message says which."""


def docker(step: str, *args: str) -> str:
    """Run docker in the clone: its output, or Failed naming the `step` when
    it ends with an error."""
    ran = subprocess.run(
        ["docker", *args], cwd=REPO, capture_output=True, text=True, check=False
    )
    if ran.returncode != 0:
        detail = (ran.stderr or ran.stdout).strip()
        raise Failed(f"docker {step} ended with {ran.returncode}: {detail}")
    return ran.stdout


def compose(*args: str) -> str:
    return docker(f"compose {args[0]}", *COMPOSE, *args)


def joined(names: tuple[str, ...]) -> str:
    """Names in a sentence: a, b and c."""
    if len(names) == 1:
        return names[0]
    return f"{', '.join(names[:-1])} and {names[-1]}"


def remove_volumes(lab: TableLab) -> None:
    """Remove each named volume of the lab that the stack has, by its labels."""
    for volume in lab.volumes:
        listed = docker(
            "volume ls",
            "volume",
            "ls",
            "--quiet",
            "--filter",
            f"label=com.docker.compose.project={PROJECT}",
            "--filter",
            f"label=com.docker.compose.volume={volume}",
        ).split()
        for name in listed:
            docker("volume rm", "volume", "rm", name)


def states(lab: TableLab) -> dict[str, str]:
    """The state of each service of the lab: healthy, running, exited N,
    starting, unhealthy, or missing."""
    out = compose("ps", "--all", "--format", "json", *lab.services).strip()
    if out.startswith("["):
        rows = json.loads(out)
    else:
        rows = [json.loads(line) for line in out.splitlines() if line.strip()]
    found = {name: "missing" for name in lab.services}
    for row in rows:
        if row.get("State") == "exited":
            found[row["Service"]] = f"exited {row.get('ExitCode')}"
        else:
            found[row["Service"]] = row.get("Health") or row.get("State", "missing")
    return found


def wait_until_up(lab: TableLab, wait_s: float) -> dict[str, str]:
    """Wait until each service of the lab is up. Failed names the first one
    that ended with an error, or that is not up when the time is over."""
    deadline = time.monotonic() + wait_s
    while True:
        found = states(lab)
        waiting = [name for name, state in found.items() if state not in READY]
        if not waiting:
            return found
        broken = [name for name in waiting if found[name].startswith("exited ")]
        if broken or time.monotonic() >= deadline:
            name = (broken or waiting)[0]
            logs = " ".join(["docker", *COMPOSE, "logs", name])
            raise Failed(
                f"{name} is {found[name]} after the reset of the {lab.id} lab. "
                f"See: {logs}"
            )
        time.sleep(POLL_S)


def reset(lab: TableLab, wait_s: float) -> None:
    """Start the services of `lab` again from new: what the lab reaches, its
    own and those of the labs it uses (LabTable.reach)."""
    if lab.uses:
        print(f"The {lab.id} lab uses the targets of the {joined(lab.uses)} labs.")
    print(f"Resetting the {lab.id} lab: {joined(lab.services)} start again from new.")
    compose("rm", "--stop", "--force", "--volumes", *lab.services)
    remove_volumes(lab)
    compose("up", "--detach", *lab.services)
    found = wait_until_up(lab, wait_s)
    shown = ", ".join(f"{name} {state}" for name, state in found.items())
    print(f"The {lab.id} lab is up again: {shown}. Krönika keeps every run.")


def main(argv: list[str]) -> int:
    table = load_table(REPO / "labs/labs.json")
    lab_id = argv[0] if argv else ""
    if not lab_id:
        print(
            "Name the lab to reset: make lab-reset LAB=<id>. "
            f"The labs: {', '.join(table.ids)}.",
            file=sys.stderr,
        )
        return 2
    try:
        lab = table.reach(lab_id)
    except LookupError as error:
        print(error.args[0], file=sys.stderr)
        return 2
    if not (REPO / ".env").is_file():
        print(
            "The demo stack has no .env yet. Start it with make demo, then "
            "reset a lab.",
            file=sys.stderr,
        )
        return 2
    if shutil.which("docker") is None:
        print("Docker is required to reset a lab of the demo stack.", file=sys.stderr)
        return 2
    try:
        reset(lab, float(os.environ.get("LAB_RESET_WAIT", "180")))
    except Failed as failed:
        print(failed, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))

#!/usr/bin/env python3
"""The memory each service of the demo stack really uses (round 3.1.1, O6).

The lead runs it through measure.sh after a settled `make demo`. It reads
`docker stats` of each running container of the compose project
tumult-demo MEMORY_SAMPLES times, MEMORY_INTERVAL seconds apart (6 and 10 by
default), and keeps the highest use of each service. A service that ran
once and ended, such as the seed, has `stops when done`. It writes
memory.tsv to PROOF_WORK (default: a new temp folder) and prints the total.

With --readme it also writes the column Measured use of the table "What the
install starts" in the README, and the line "Measured use in all". A
service of the table with no container has `not started`. It starts and
stops nothing.
"""

from __future__ import annotations

import os
import re
import subprocess
import sys
import tempfile
import time
from pathlib import Path

REPO = Path(__file__).resolve().parents[3]
PROJECT = "tumult-demo"
UNITS = {
    "B": 1 / 1024 / 1024,
    "KiB": 1 / 1024,
    "MiB": 1,
    "GiB": 1024,
    "kB": 1e3 / 1024 / 1024,
    "MB": 1e6 / 1024 / 1024,
    "GB": 1e9 / 1024 / 1024,
}
STOPPED = "stops when done"
NOT_STARTED = "not started"
# Each cell of the column: a size, or why a service has none. Before the
# lead measures, the column says when it is measured.
CELL = re.compile(
    r"\d+ MB|\d+(\.\d)? GB|stops when done|not started|measured at release"
)
HEADER = "| Service | What it is for | Address | Memory limit | Measured use |"
TOTAL = re.compile(r"^Measured use in all: .*$", re.M)


def mib(usage: str) -> float:
    """The use of a MemUsage of docker stats, such as `96MiB / 768MiB`, in MiB."""
    found = re.match(r"\s*([\d.]+)\s*([A-Za-z]+)\s*/", usage)
    if not found or found[2] not in UNITS:
        raise ValueError(f"not a memory use of docker stats: {usage!r}")
    return float(found[1]) * UNITS[found[2]]


def cell(value: float | str) -> str:
    """A cell of the column: MiB as the README writes sizes, or a reason."""
    if isinstance(value, str):
        return value
    if value < 1024:
        return f"{round(value)} MB"
    return f"{value / 1024:.1f}".removesuffix(".0") + " GB"


def docker(*args: str) -> str:
    ran = subprocess.run(["docker", *args], capture_output=True, text=True, check=False)
    if ran.returncode != 0:
        raise RuntimeError(f"docker {args[0]} failed: {ran.stderr.strip()}")
    return ran.stdout


def containers() -> list[tuple[str, str, str]]:
    """The id, the service and the state of each container of the stack."""
    out = docker(
        "ps",
        "--all",
        "--filter",
        f"label=com.docker.compose.project={PROJECT}",
        "--format",
        '{{.ID}}\t{{.Label "com.docker.compose.service"}}\t{{.State}}',
    )
    rows = [line.split("\t") for line in out.splitlines() if line.strip()]
    return [(row[0], row[1], row[2]) for row in rows if len(row) == 3]


def measure(samples: int, interval: float) -> dict[str, float | str]:
    """The highest use of each running service in MiB, or STOPPED."""
    found: dict[str, float | str] = {}
    running: dict[str, str] = {}
    for container, service, state in containers():
        if state == "running":
            running[container] = service
            found[service] = 0.0
        else:
            found.setdefault(service, STOPPED)
    for taken in range(samples):
        if taken:
            time.sleep(interval)
        if not running:
            break
        out = docker(
            "stats",
            "--no-stream",
            "--format",
            "{{.Container}}\t{{.MemUsage}}",
            *running,
        )
        for line in out.splitlines():
            container, _, usage = line.partition("\t")
            service = running.get(container)
            if service is not None:
                found[service] = max(float(found[service]), mib(usage))
    return found


def total(found: dict[str, float | str]) -> float:
    return sum(value for value in found.values() if not isinstance(value, str))


def fill_readme(text: str, found: dict[str, float | str]) -> str:
    """The README with the column Measured use and the total filled in."""
    head, table = text.split(HEADER, 1)
    lines = table.split("\n")
    for index, line in enumerate(lines[2:], 2):
        if not line.startswith("| `"):
            break
        cells = line.strip().strip("|").split("|")
        service = cells[0].strip().strip("`")
        cells[4] = f" {cell(found.get(service, NOT_STARTED))} "
        lines[index] = "|" + "|".join(cells) + "|"
    filled = head + HEADER + "\n".join(lines)
    return TOTAL.sub(f"Measured use in all: {cell(total(found))}.", filled, count=1)


def main(argv: list[str]) -> int:
    try:
        stack = containers()
    except RuntimeError as error:
        print(error, file=sys.stderr)
        return 2
    if not stack:
        print(
            f"No container of the compose project {PROJECT}. Start the stack "
            "with make demo, let it settle, then measure.",
            file=sys.stderr,
        )
        return 2
    samples = int(os.environ.get("MEMORY_SAMPLES", "6"))
    interval = float(os.environ.get("MEMORY_INTERVAL", "10"))
    found = measure(samples, interval)
    work = Path(os.environ.get("PROOF_WORK") or tempfile.mkdtemp())
    work.mkdir(parents=True, exist_ok=True)
    lines = ["service\tmeasured_mib"] + [
        f"{service}\t{value if isinstance(value, str) else round(value, 1)}"
        for service, value in sorted(found.items())
    ]
    (work / "memory.tsv").write_text("\n".join(lines) + "\n")
    for service, value in sorted(found.items()):
        print(f"  {service:<24} {cell(value)}")
    print(
        f"Measured use in all: {cell(total(found))}. Written to {work / 'memory.tsv'}"
    )
    if "--readme" in argv:
        readme = REPO / "README.md"
        readme.write_text(fill_readme(readme.read_text(), found))
        print(f"Wrote the column Measured use of {readme}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))

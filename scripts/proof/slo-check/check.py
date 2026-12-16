#!/usr/bin/env python3
"""The rehearsal of `tumult slo check` on the recorded journals of the labs.

Each lab keeps, next to a recorded journal, what the real `tumult slo check`
printed for it with the SLO file of the lab target
(`<lesson>.slo-check.txt`). The tests of the labs answer the check of a run
with that output, so the labs read what the real command prints. This
script runs the command again with a Tumult binary on each pair, and says
whether it prints the same, so a change of the command or of an SLO file
shows. With --bless it writes what the command prints now. It needs no
stack and no daemon: the check opens no lake.

    python3 scripts/proof/slo-check/check.py TUMULT [--bless]

Prints one line per pair, `ok   ` or `FAIL `, and exits 1 when one differs.
"""

import argparse
import os
import subprocess
import sys
import tempfile
from pathlib import Path
from typing import NamedTuple

REPO = Path(__file__).resolve().parents[3]
TIMEOUT_S = 30


class Pair(NamedTuple):
    """An SLO file, a recorded journal, and what the check printed for them."""

    slo: Path
    journal: Path
    output: Path


def pairs(root: Path) -> list[Pair]:
    """Each output a test of a lab reads, with the SLO file and the journal
    it is of. Lessons 2 and 3 of the DR lab run the restore of lesson 1 with
    other times, so the journal of lesson 1 gives their output too."""
    chaos = root / "chaos-lab/tests/journals"
    perf = root / "perf-lab/tests/journals"
    dr = root / "dr-lab/tests/journals"
    resilience = root / "resilience-lab/tests/journals"
    kit = root / "labs/kit/tests/slo-check"
    teaching = root / "chaos-lab/agent/slos/teaching-api.slo.yaml"
    shop = root / "perf-lab/perflab/slos/checkout.slo.yaml"
    orders = root / "dr-lab/drlab/slos/orders.slo.yaml"
    found = [
        Pair(
            teaching,
            chaos / "latency-estimate.journal.toon",
            chaos / "latency-estimate.slo-check.txt",
        )
    ]
    for lesson in (
        "baseline",
        "tail",
        "soak",
        "saturation",
        "fault",
        "regression",
        "slo",
    ):
        found.append(
            Pair(
                shop, perf / f"{lesson}.journal.toon", perf / f"{lesson}.slo-check.txt"
            )
        )
    for lesson, journal in (
        ("backup-restore", "backup-restore"),
        ("rto-rpo", "backup-restore"),
        ("missed-target", "backup-restore"),
        ("switchover", "switchover"),
        ("failover", "failover"),
    ):
        found.append(
            Pair(orders, dr / f"{journal}.journal.toon", dr / f"{lesson}.slo-check.txt")
        )
    for lesson in (
        "payday-failover",
        "slow-third-party",
        "timeout-and-fallback",
        "budget-small",
        "budget-heavy",
    ):
        found.append(
            Pair(
                shop,
                resilience / f"{lesson}.journal.toon",
                resilience / f"{lesson}.slo-check.txt",
            )
        )
    for name, journal in (
        ("met", resilience / "slow-third-party.journal.toon"),
        ("missed", resilience / "payday-failover.journal.toon"),
        ("nothing", perf / "baseline.journal.toon"),
    ):
        found.append(Pair(shop, journal, kit / f"{name}.txt"))
    return found


def said(tumult: str, pair: Pair) -> str:
    """What `tumult slo check` prints for the pair, in a home of its own."""
    with tempfile.TemporaryDirectory() as home:
        done = subprocess.run(
            [tumult, "slo", "check", str(pair.slo), "--journal", str(pair.journal)],
            capture_output=True,
            text=True,
            timeout=TIMEOUT_S,
            check=False,
            env={
                "PATH": os.defpath,
                "HOME": home,
                "NO_COLOR": "1",
                "TUMULT_LAKE_PATH": str(Path(home) / "lake.duckdb"),
            },
        )
    return done.stdout


def rehearse(tumult: str, found: list[Pair], *, bless: bool) -> list[str]:
    """The pairs whose check prints something else now, in words; with
    `bless`, write what it prints instead."""
    problems = []
    for pair in found:
        try:
            now = said(tumult, pair)
        except (OSError, subprocess.SubprocessError) as error:
            problems.append(
                f"{pair.output.name}: tumult slo check did not run: {error}"
            )
            continue
        if now == pair.output.read_text():
            continue
        if bless:
            pair.output.write_text(now)
            continue
        problems.append(
            f"{pair.output.name}: tumult slo check prints {now!r}, the lab keeps "
            f"{pair.output.read_text()!r}"
        )
    return problems


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("tumult")
    parser.add_argument("--bless", action="store_true")
    options = parser.parse_args()
    found = pairs(REPO)
    problems = rehearse(options.tumult, found, bless=options.bless)
    for pair in found:
        failed = [line for line in problems if line.startswith(pair.output.name + ":")]
        name = pair.output.relative_to(REPO)
        print(("FAIL " if failed else "ok   ") + f"{name}: {failed or 'the same'}")
    sys.exit(1 if problems else 0)


if __name__ == "__main__":
    main()

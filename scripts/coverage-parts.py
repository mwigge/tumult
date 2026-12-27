#!/usr/bin/env python3
"""Measure the coverage of the workspace in parts, and merge their reports.

The tests of the whole workspace under coverage take longer than one runner of
GitHub lives. So .github/workflows/coverage.yml measures each part on a runner
of its own. A line counts as covered when the tests of any part run it, and
the floor holds for all parts together.

Usage:
  python3 scripts/coverage-parts.py packages PART
      The arguments for cargo tarpaulin that name the crates of PART.
  python3 scripts/coverage-parts.py merge FOLDER --fail-under PERCENT
      Merge FOLDER/<part>/cobertura.xml of every part. Exit 1 under PERCENT,
      or when a part has no report.
"""

from __future__ import annotations

import argparse
import sys
import tomllib
import xml.etree.ElementTree as ElementTree  # nosec B405: our own reports
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
# The crates whose tests take long, by the time they took on 2026-12-27. The
# other crates are the part REST, so a new crate is measured too.
PARTS = {
    "api": ["tumult-api"],
    "mcp": ["tumult-mcp"],
    "cli": ["tumult-cli"],
    "daemon": ["tumultd", "tumult-ingest"],
    "lake": ["tumult-lake", "tumult-exec"],
    "intelligence": ["tumult-intelligence", "tumult-compliance"],
}
REST = "rest"
# It runs on Windows only, so no test of it runs here.
NOT_HERE = {"tumult-windows"}
# How many files with the most lines that no test runs are shown.
SHOWN = 15


def names() -> list[str]:
    return [*PARTS, REST]


def packages(part: str) -> list[str]:
    """The crates of `part`."""
    if part in PARTS:
        return PARTS[part]
    manifest = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))
    named = {crate for crates in PARTS.values() for crate in crates} | NOT_HERE
    return [crate for crate in manifest["workspace"]["members"] if crate not in named]


def add_report(report: Path, lines: dict[tuple[str, int], bool]) -> None:
    """Add the lines of `report` to `lines`: whether a test ran each."""
    tree = ElementTree.parse(report)  # nosec B314: tarpaulin wrote it
    for source in tree.iter("class"):
        for line in source.iter("line"):
            key = (source.attrib["filename"], int(line.attrib["number"]))
            ran = int(line.attrib["hits"]) > 0
            lines[key] = lines.get(key, False) or ran


def merge(folder: Path, floor: float) -> int:
    lines: dict[tuple[str, int], bool] = {}
    for part in names():
        report = folder / part / "cobertura.xml"
        if not report.is_file():
            print(f"There is no report of the part {part}.", file=sys.stderr)
            return 1
        add_report(report, lines)
    if not lines:
        print("The reports hold no line.", file=sys.stderr)
        return 1
    covered = sum(lines.values())
    percent = 100 * covered / len(lines)
    missed: dict[str, int] = {}
    for (name, _), ran in lines.items():
        missed[name] = missed.get(name, 0) + (not ran)
    print("The files with the most lines that no test runs:")
    for name, count in sorted(missed.items(), key=lambda one: (-one[1], one[0]))[
        :SHOWN
    ]:
        print(f"  {count:5} {name}")
    print(f"{percent:.2f} % coverage, {covered} of {len(lines)} lines")
    if percent < floor:
        print(f"{percent:.2f} % is under the floor of {floor:g} %.", file=sys.stderr)
        return 1
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    commands = parser.add_subparsers(dest="command", required=True)
    of_part = commands.add_parser("packages")
    of_part.add_argument("part", choices=names())
    all_parts = commands.add_parser("merge")
    all_parts.add_argument("folder", type=Path)
    all_parts.add_argument("--fail-under", type=float, required=True)
    args = parser.parse_args()
    if args.command == "merge":
        return merge(args.folder, args.fail_under)
    print(" ".join(f"--packages {crate}" for crate in packages(args.part)))
    return 0


if __name__ == "__main__":
    sys.exit(main())

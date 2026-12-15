#!/usr/bin/env python3
"""The standalone chaos lab runs the newest published release of Tumult.

chaos-lab/scripts/install_tumult.py pins a release by its version and the
checksums of its two Linux archives. A release is a heading with a date in
CHANGELOG.md, such as `## [3.1.0] - 2026-12-14`. The pin must be the newest
release.

The release of the version of this tree has no checksums until its tag is
built. So while the newest release is the version of this tree, the release
before it passes too. Once the version moves on, the pin must move to the
newest release. A release can not ship a lab that is two releases behind.

This check reads files only. It can not see whether a release is published;
the heading with a date stands for that.

Usage: python3 scripts/check-lab-pin.py [ROOT]
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
INSTALLER = "chaos-lab/scripts/install_tumult.py"
RELEASE = re.compile(r"^## \[(\d+\.\d+\.\d+)\] - \d{4}-\d{2}-\d{2}\s*$", re.M)
PIN = re.compile(r'^VERSION = "(\d+\.\d+\.\d+)"$', re.M)
Version = tuple[int, int, int]


def version(text: str) -> Version:
    """`3.0.10` as numbers, so 3.0.10 comes after 3.0.9."""
    major, minor, patch = (int(part) for part in text.split("."))
    return (major, minor, patch)


def name(value: Version) -> str:
    return ".".join(str(part) for part in value)


def releases(changelog: str) -> list[Version]:
    """The versions of the headings with a date, newest first."""
    return sorted(
        {version(found) for found in RELEASE.findall(changelog)}, reverse=True
    )


def tree_version(cargo: str) -> Version:
    """The version of `[workspace.package]` in Cargo.toml."""
    section = cargo.split("[workspace.package]", 1)[1]
    return version(re.search(r'^version = "([^"]+)"', section, re.M)[1])


def allowed(released: list[Version], tree: Version) -> list[Version]:
    """The pins that pass: the newest release, and while the tree is at that
    version, the release before it too."""
    if released[0] == tree:
        return released[:2]
    return released[:1]


def problems(root: Path) -> list[str]:
    released = releases((root / "CHANGELOG.md").read_text(encoding="utf-8"))
    if not released:
        return ["CHANGELOG.md names no release with a date"]
    pinned = PIN.search((root / INSTALLER).read_text(encoding="utf-8"))
    if pinned is None:
        return [f'{INSTALLER} has no VERSION = "x.y.z"']
    pin = version(pinned[1])
    tree = tree_version((root / "Cargo.toml").read_text(encoding="utf-8"))
    passing = allowed(released, tree)
    if pin in passing:
        return []
    newest = name(released[0])
    return [
        f"{INSTALLER} pins Tumult {name(pin)}, but the newest release in "
        f"CHANGELOG.md is {newest} (this tree is {name(tree)}, so the pin "
        f"may be {' or '.join(name(value) for value in passing)}). Move the "
        f"pin: set VERSION to {newest} and the two unknown-linux-musl "
        f"checksums from the SHA256SUMS.txt of the v{newest} release."
    ]


def main(argv: list[str]) -> int:
    root = Path(argv[1]) if len(argv) > 1 else ROOT
    found = problems(root)
    for problem in found:
        print(problem, file=sys.stderr)
    if found:
        return 1
    pin = PIN.search((root / INSTALLER).read_text(encoding="utf-8"))[1]
    print(f"The standalone chaos lab runs Tumult {pin}.")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))

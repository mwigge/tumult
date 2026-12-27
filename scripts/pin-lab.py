#!/usr/bin/env python3
"""Pin the installer of the standalone chaos lab to a release that is built.

The checksums of a release exist only once its archives do, so the tree names
the release before it. The lab of a release needs the Tumult of that release:
release.yml runs this over the installer it puts in the bundle. The pinned
installer then reads both archives, so a release whose lab could not install
its own Tumult stops before it is published.

Usage: python3 scripts/pin-lab.py VERSION FOLDER_OF_THE_ARCHIVES INSTALLER
"""

from __future__ import annotations

import hashlib
import importlib.util
import re
import sys
from pathlib import Path


def pinned(text: str, version: str, folder: Path) -> str:
    """The installer `text` for `version`, with the checksums of its two
    Linux archives in `folder`."""
    text, found = re.subn(
        r'^VERSION = "[^"]+"$', f'VERSION = "{version}"', text, flags=re.M
    )
    if found != 1:
        raise ValueError(f"{found} lines set VERSION, not one")
    for machine in ("x86_64", "aarch64"):
        archive = folder / f"tumult-v{version}-{machine}-unknown-linux-musl.tar.gz"
        checksum = hashlib.sha256(archive.read_bytes()).hexdigest()
        text, found = re.subn(
            rf'("{machine}",\s+")[0-9a-f]{{64}}"', rf'\g<1>{checksum}"', text
        )
        if found != 1:
            raise ValueError(f"{found} checksums of {machine}, not one")
    return text


def read_by_the_lab(installer: Path, folder: Path) -> None:
    """Read both archives in `folder` as the `installer` does in the lab."""
    spec = importlib.util.spec_from_file_location("installer", installer)
    lab = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(lab)
    for machine, _ in lab.ASSETS.values():
        name = lab.asset_name(machine)
        lab.programs((folder / f"{name}.tar.gz").read_bytes(), name)


def main(argv: list[str]) -> int:
    if len(argv) != 4:
        print(__doc__, file=sys.stderr)
        return 2
    installer = Path(argv[3])
    text = pinned(installer.read_text(encoding="utf-8"), argv[1], Path(argv[2]))
    installer.write_text(text, encoding="utf-8")
    read_by_the_lab(installer, Path(argv[2]))
    print(f"The lab of this release runs Tumult {argv[1]}.")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))

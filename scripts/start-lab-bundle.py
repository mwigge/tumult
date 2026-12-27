#!/usr/bin/env python3
"""Start the standalone chaos lab of a release before it is published.

The bundle is unpacked in a folder of its own and started with its own
start.sh, as a user does. Its installer takes Tumult from the published
release, which is not there yet. So the installer of the bundle reads the
archive that is built, and the two programs it finds take the place of its
build stage `binary`. The lab has to become healthy and to run the Tumult of
the release. At the end its containers and volumes go away.

Usage: python3 scripts/start-lab-bundle.py VERSION FOLDER_OF_THE_ARCHIVES
"""

from __future__ import annotations

import hashlib
import importlib.util
import os
import platform
import subprocess
import sys
import tarfile
import tempfile
from pathlib import Path

# Compose reads the programs from here in place of the stage that downloads.
OVERRIDE = """services:
  lab:
    build:
      additional_contexts:
        binary: .lab/binary
"""


def unpacked(version: str, archives: Path, folder: Path) -> Path:
    """The chaos lab of the bundle of `version`, unpacked in `folder`."""
    name = f"tumult-chaos-lab-v{version}"
    with tarfile.open(archives / f"{name}.tar.gz") as bundle:
        bundle.extractall(folder, filter="data")
    return folder / name / "chaos-lab"


def put_programs(lab: Path, archives: Path) -> None:
    """Write the programs that the installer of `lab` takes from its archive,
    checked by the checksum it pins."""
    spec = importlib.util.spec_from_file_location(
        "installer", lab / "scripts/install_tumult.py"
    )
    installer = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(installer)
    machine, checksum = installer.ASSETS[platform.machine()]
    name = installer.asset_name(machine)
    data = (archives / f"{name}.tar.gz").read_bytes()
    if hashlib.sha256(data).hexdigest() != checksum:
        raise RuntimeError(f"the lab pins another {name}.tar.gz")
    target = lab / ".lab/binary/usr/local/bin"
    target.mkdir(parents=True)
    for program, content in installer.programs(data, name).items():
        (target / program).write_bytes(content)
        (target / program).chmod(0o755)
    (lab / ".lab/release.yml").write_text(OVERRIDE, encoding="utf-8")


def compose(lab: Path, *args: str, **options) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        ["docker", "compose", *args], cwd=lab, env=environment(), text=True, **options
    )


def environment() -> dict[str, str]:
    return {**os.environ, "COMPOSE_FILE": "docker-compose.yml:.lab/release.yml"}


def check(lab: Path, version: str) -> None:
    """Start `lab`, which waits until it is healthy, and ask for its Tumult."""
    subprocess.run(["./start.sh"], cwd=lab, env=environment(), check=True)
    asked = ("exec", "-T", "lab", "tumult", "--version")
    said = compose(lab, *asked, check=True, capture_output=True).stdout.strip()
    if said != f"tumult {version}":
        raise RuntimeError(f"the lab runs {said}, not tumult {version}")


def main(argv: list[str]) -> int:
    if len(argv) != 3:
        print(__doc__, file=sys.stderr)
        return 2
    version, archives = argv[1], Path(argv[2]).resolve()
    with tempfile.TemporaryDirectory() as folder:
        lab = unpacked(version, archives, Path(folder))
        put_programs(lab, archives)
        try:
            check(lab, version)
        except (RuntimeError, subprocess.CalledProcessError) as error:
            compose(lab, "logs", "--no-color", "--tail=100", check=False)
            print(
                f"The chaos lab of the bundle did not start: {error}.", file=sys.stderr
            )
            return 1
        finally:
            compose(lab, "down", "-v", check=False)
    print(f"The chaos lab of the bundle runs Tumult {version}.")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))

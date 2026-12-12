"""Install the pinned tools of the labs image during its build.

Each file is fetched whole, its SHA-256 is checked, and only then is it
written. `oha` (load) goes to the folder of programs. The client package of
PostgreSQL 16 (psql, pg_dump, pg_restore) goes to a folder for
`apt-get install`, which takes its dependencies from the Debian of the base.

    python install_tools.py BIN_DIR DEB_DIR
"""

import hashlib
import os
import platform
import sys
import tempfile
import urllib.request
from collections.abc import Callable
from pathlib import Path
from typing import NamedTuple

MAX_BYTES = 100_000_000
ARCHES = {"x86_64": "amd64", "amd64": "amd64", "aarch64": "arm64", "arm64": "arm64"}
OHA = "https://github.com/hatoo/oha/releases/download/v1.16.0/oha-linux-{}"
# apt-archive keeps every version; the live PGDG pool drops old ones. The
# base image is Debian 13 (trixie), so the packages are pgdg13.
PGDG = "https://apt-archive.postgresql.org/pub/repos/apt/pool/main/p/postgresql-16/"
CLIENT = "postgresql-client-16_16.16-1.pgdg13+1_{}.deb"
# The tools that are programs; the others are packages for apt.
PROGRAMS = frozenset({"oha"})


class Pin(NamedTuple):
    url: str
    sha256: str
    name: str
    mode: int


def _client(arch: str, sha256: str) -> Pin:
    name = CLIENT.format(arch)
    return Pin(PGDG + name.replace("+", "%2B"), sha256, name, 0o644)


PINS: dict[str, dict[str, Pin]] = {
    "oha": {
        "amd64": Pin(
            OHA.format("amd64"),
            "620bb9e16fb53eabc9a3fc45f88bdb41fefa3fee5c05e75892011ce320391716",
            "oha",
            0o755,
        ),
        "arm64": Pin(
            OHA.format("arm64"),
            "99a790eb8c3e0feaca974bd6b32f0f8d4426a0c5b289f39e833e5b2c7529cd39",
            "oha",
            0o755,
        ),
    },
    "postgresql-client-16": {
        "amd64": _client(
            "amd64", "67f09aad40784836121a9d5ddf21d3153bd62104b209176db01924015b2510b9"
        ),
        "arm64": _client(
            "arm64", "b3d12bb3964655a659bbce7431bb7a79c9fa1fb367edd3da4c45d89659759957"
        ),
    },
}

Fetch = Callable[[str], bytes]


def architecture(machine: str) -> str:
    """The arch of the pins for a machine name, as `platform.machine()` gives it."""
    if machine not in ARCHES:
        raise RuntimeError(
            f"The labs image is built for Linux amd64 and arm64, not {machine}."
        )
    return ARCHES[machine]


def fetch(url: str, limit: int = MAX_BYTES) -> bytes:
    """The whole body of a file, or an error when it is larger than `limit`."""
    # The URLs are the fixed release constants above; the checksum checks the body.
    with urllib.request.urlopen(url, timeout=120) as response:  # nosec B310
        data = response.read(limit + 1)
    if len(data) > limit:
        raise RuntimeError(f"{url} is larger than {limit} bytes.")
    return data


def install(pin: Pin, folder: Path, get: Fetch = fetch) -> Path:
    """Write the file of `pin` into `folder`, only when its checksum matches."""
    data = get(pin.url)
    if hashlib.sha256(data).hexdigest() != pin.sha256:
        raise RuntimeError(f"The checksum of {pin.name} does not match its pin.")
    folder.mkdir(parents=True, exist_ok=True)
    target = folder / pin.name
    descriptor, temporary = tempfile.mkstemp(dir=folder, prefix=pin.name + ".")
    with os.fdopen(descriptor, "wb") as handle:
        handle.write(data)
    os.chmod(temporary, pin.mode)
    os.replace(temporary, target)
    return target


def install_all(
    machine: str,
    bin_dir: Path,
    deb_dir: Path,
    get: Fetch = fetch,
    pins: dict[str, dict[str, Pin]] = PINS,
) -> None:
    """Install every tool of the pins for the arch of `machine`."""
    arch = architecture(machine)
    for tool, arches in pins.items():
        install(arches[arch], bin_dir if tool in PROGRAMS else deb_dir, get)


if __name__ == "__main__":
    install_all(platform.machine(), Path(sys.argv[1]), Path(sys.argv[2]))

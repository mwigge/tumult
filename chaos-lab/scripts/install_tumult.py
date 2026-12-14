"""Install the verified, architecture-specific Tumult release during image build.

The pin is the newest published release of the major version of this tree.
To move it, take the two `unknown-linux-musl` lines of the `SHA256SUMS.txt`
of the release, and set VERSION and the checksums below from them.
"""

import hashlib
import io
import platform
import tarfile
import urllib.request
from pathlib import Path

VERSION = "3.0.10"
ASSETS = {
    "x86_64": (
        "x86_64",
        "a64c793d574e45d4313a5c25121e1c7f15d8de3b84947d2544b2c1e20a910a07",
    ),
    "aarch64": (
        "aarch64",
        "fee0462e5ac9ff71d276ff9075f2d1bc37f10fb8f4d8a8feb275cc56ae301a35",
    ),
}


def asset_name(architecture: str) -> str:
    """The name release.yml gives the archive of this architecture, and its folder."""
    return f"tumult-v{VERSION}-{architecture}-unknown-linux-musl"


def main() -> None:
    """Only verified executable members are copied; paths are never extracted."""
    machine = platform.machine()
    if machine not in ASSETS:
        raise RuntimeError("This lab supports Linux amd64 and arm64 containers.")
    architecture, checksum = ASSETS[machine]
    name = asset_name(architecture)
    url = f"https://github.com/mwigge/tumult/releases/download/v{VERSION}/{name}.tar.gz"
    # URL components above are fixed release constants; SHA256 verifies the body.
    with urllib.request.urlopen(url, timeout=120) as response:  # nosec B310
        data = response.read(100_000_001)
    if len(data) > 100_000_000 or hashlib.sha256(data).hexdigest() != checksum:
        raise RuntimeError("Tumult release checksum verification failed.")
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as archive:
        for binary in ("tumult", "tumult-net-proxyd"):
            member = archive.getmember(f"{name}/{binary}")
            if not member.isfile() or member.size > 150_000_000:
                raise RuntimeError("Unexpected Tumult archive member.")
            source = archive.extractfile(member)
            if source is None:
                raise RuntimeError("Missing Tumult executable.")
            target = Path("/usr/local/bin") / binary
            target.write_bytes(source.read())
            target.chmod(0o755)


if __name__ == "__main__":
    main()

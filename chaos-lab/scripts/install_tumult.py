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

VERSION = "3.1.4"
ASSETS = {
    "x86_64": (
        "x86_64",
        "5b3e6f678caba16b25a613de4df8eb2cc44efdaca8ad99ad2b97ebf9dd8cbddf",
    ),
    "aarch64": (
        "aarch64",
        "e444c42412a31fdd0e661cf3481d95b6fa634dd55f892f0c0ff7b54f449db064",
    ),
}


# The largest archive and the largest program that are taken. 3.1.2 has 76 MB
# and 209 MB. release.yml reads each archive of a release by these limits.
MAX_ARCHIVE = 200_000_000
MAX_PROGRAM = 500_000_000


def asset_name(architecture: str) -> str:
    """The name release.yml gives the archive of this architecture, and its folder."""
    return f"tumult-v{VERSION}-{architecture}-unknown-linux-musl"


def programs(data: bytes, name: str) -> dict[str, bytes]:
    """The two programs of the archive `data`, whose folder is `name`.

    Only these regular files are read; paths are never extracted.
    """
    if len(data) > MAX_ARCHIVE:
        raise RuntimeError(f"The Tumult archive is over {MAX_ARCHIVE} bytes.")
    found = {}
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as archive:
        for binary in ("tumult", "tumult-net-proxyd"):
            member = archive.getmember(f"{name}/{binary}")
            if not member.isfile():
                raise RuntimeError(f"{binary} in the Tumult archive is no file.")
            if member.size > MAX_PROGRAM:
                raise RuntimeError(
                    f"{binary} has {member.size} bytes, over the {MAX_PROGRAM} "
                    "that this lab takes."
                )
            source = archive.extractfile(member)
            if source is None:
                raise RuntimeError("Missing Tumult executable.")
            found[binary] = source.read()
    return found


def main() -> None:
    """Copy the programs of the verified archive to the system path."""
    machine = platform.machine()
    if machine not in ASSETS:
        raise RuntimeError("This lab supports Linux amd64 and arm64 containers.")
    architecture, checksum = ASSETS[machine]
    name = asset_name(architecture)
    url = f"https://github.com/mwigge/tumult/releases/download/v{VERSION}/{name}.tar.gz"
    # URL components above are fixed release constants; SHA256 verifies the body.
    with urllib.request.urlopen(url, timeout=120) as response:  # nosec B310
        data = response.read(MAX_ARCHIVE + 1)
    if hashlib.sha256(data).hexdigest() != checksum:
        raise RuntimeError("Tumult release checksum verification failed.")
    for binary, content in programs(data, name).items():
        target = Path("/usr/local/bin") / binary
        target.write_bytes(content)
        target.chmod(0o755)


if __name__ == "__main__":
    main()

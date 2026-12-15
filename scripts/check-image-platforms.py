#!/usr/bin/env python3
"""A published image has an image for each platform named.

The release publishes ghcr.io/mwigge/tumult, tumultd and tumult-mcp for
linux/amd64 and linux/arm64. This check reads the index of an image with
`docker buildx imagetools inspect --raw` and names the platform of each
entry. buildx adds an entry for the provenance of each image, with the
platform unknown/unknown: that entry is no image, so it does not count.
The check names the platforms. It never counts the entries: an index of
one amd64 image and its attestation has two entries and one platform.

Usage: python3 scripts/check-image-platforms.py IMAGE PLATFORM...
  e.g. python3 scripts/check-image-platforms.py \\
           ghcr.io/mwigge/tumult:3.1.1 linux/amd64 linux/arm64
"""

from __future__ import annotations

import json
import subprocess
import sys
from collections.abc import Iterable

ATTESTATION = "attestation-manifest"


def platforms(index: dict) -> list[str]:
    """The platforms of the images of an index, as os/architecture with the
    variant when there is one. An image that is no index names none."""
    found = set()
    for entry in index.get("manifests", []):
        kind = entry.get("annotations", {}).get("vnd.docker.reference.type")
        platform = entry.get("platform", {})
        if kind == ATTESTATION or platform.get("os", "unknown") == "unknown":
            continue
        parts = [platform["os"], platform["architecture"], platform.get("variant")]
        found.add("/".join(part for part in parts if part))
    return sorted(found)


def has(found: list[str], wanted: str) -> bool:
    """linux/arm64 names linux/arm64/v8 too; linux/arm64/v8 names only it."""
    return any(name == wanted or name.startswith(f"{wanted}/") for name in found)


def missing(index: dict, wanted: Iterable[str]) -> list[str]:
    """The platforms of `wanted` that the index has no image for."""
    found = platforms(index)
    return [name for name in wanted if not has(found, name)]


def read_index(image: str) -> dict:
    """The raw index of the image, as the registry has it."""
    try:
        done = subprocess.run(
            ["docker", "buildx", "imagetools", "inspect", "--raw", image],
            capture_output=True,
            text=True,
            timeout=120,
            check=False,
        )
    except subprocess.TimeoutExpired as error:
        raise RuntimeError(f"Could not read the index of {image}: {error}") from error
    if done.returncode != 0:
        raise RuntimeError(
            f"Could not read the index of {image}: {done.stderr.strip()}"
        )
    try:
        return json.loads(done.stdout)
    except json.JSONDecodeError as error:
        raise RuntimeError(f"The index of {image} is not JSON: {error}") from error


def main(argv: list[str]) -> int:
    if len(argv) < 2 or any(arg.startswith("-") for arg in argv):
        print(__doc__.split("\n\n")[-1], file=sys.stderr)
        return 2
    image, wanted = argv[0], argv[1:]
    try:
        index = read_index(image)
    except RuntimeError as error:
        print(error, file=sys.stderr)
        return 1
    lacking = missing(index, wanted)
    if lacking:
        has_now = ", ".join(platforms(index)) or "no platform"
        print(
            f"{image} has no image for {', '.join(lacking)}. It has: {has_now}.",
            file=sys.stderr,
        )
        return 1
    print(f"{image} has an image for {', '.join(wanted)}.")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))

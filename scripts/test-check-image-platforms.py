#!/usr/bin/env python3
"""Tests for scripts/check-image-platforms.py: a published image has an
image for each platform the release names. The check names the platforms;
it never counts the entries of the index."""

import importlib.util
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name("check-image-platforms.py")
_spec = importlib.util.spec_from_file_location("check_image_platforms", SCRIPT)
platform_check = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(platform_check)

IMAGE = "ghcr.io/mwigge/tumult:9.9.9"
BOTH = ("linux/amd64", "linux/arm64")


def image(architecture, variant=None):
    """An entry of an index for the image of one platform."""
    platform = {"architecture": architecture, "os": "linux"}
    if variant:
        platform["variant"] = variant
    return {
        "mediaType": "application/vnd.oci.image.manifest.v1+json",
        "digest": "sha256:" + architecture.ljust(64, "0"),
        "size": 1,
        "platform": platform,
    }


def attestation(of):
    """An entry of an index that buildx adds for the provenance of an
    image: its platform is unknown/unknown, and it is no image."""
    return {
        "mediaType": "application/vnd.oci.image.manifest.v1+json",
        "digest": "sha256:" + "a" * 64,
        "size": 1,
        "annotations": {
            "vnd.docker.reference.digest": of["digest"],
            "vnd.docker.reference.type": "attestation-manifest",
        },
        "platform": {"architecture": "unknown", "os": "unknown"},
    }


def index(*entries):
    return {
        "schemaVersion": 2,
        "mediaType": "application/vnd.oci.image.index.v1+json",
        "manifests": list(entries),
    }


AMD64 = image("amd64")
ARM64 = image("arm64")
# The index of 3.1.0: one image for amd64 and its attestation. It has two
# entries, and still only one platform.
AMD64_ONLY = index(AMD64, attestation(AMD64))
BOTH_INDEX = index(AMD64, attestation(AMD64), ARM64, attestation(ARM64))


class PlatformTests(unittest.TestCase):
    def test_an_index_of_two_entries_with_one_image_lacks_arm64(self):
        self.assertEqual(len(AMD64_ONLY["manifests"]), 2)
        self.assertEqual(platform_check.platforms(AMD64_ONLY), ["linux/amd64"])
        self.assertEqual(platform_check.missing(AMD64_ONLY, BOTH), ["linux/arm64"])

    def test_an_index_with_an_image_for_each_platform_lacks_nothing(self):
        self.assertEqual(
            platform_check.platforms(BOTH_INDEX), ["linux/amd64", "linux/arm64"]
        )
        self.assertEqual(platform_check.missing(BOTH_INDEX, BOTH), [])

    def test_the_variant_v8_of_arm64_is_an_image_for_linux_arm64(self):
        found = index(AMD64, image("arm64", "v8"))
        self.assertEqual(platform_check.missing(found, BOTH), [])
        self.assertEqual(
            platform_check.missing(found, ["linux/arm64/v7"]), ["linux/arm64/v7"]
        )

    def test_an_image_that_is_no_index_has_no_platform_it_can_name(self):
        single = {
            "schemaVersion": 2,
            "mediaType": "application/vnd.oci.image.manifest.v1+json",
            "config": {"digest": "sha256:" + "c" * 64},
            "layers": [],
        }
        self.assertEqual(platform_check.platforms(single), [])
        self.assertEqual(platform_check.missing(single, BOTH), list(BOTH))


def run_check(raw, *platforms, fails=False):
    """Run the script with a stand-in docker that prints `raw` as the index
    of the image. Returns the result and the arguments docker got."""
    with tempfile.TemporaryDirectory() as folder:
        stub = Path(folder)
        (stub / "index.json").write_text(json.dumps(raw))
        docker = stub / "docker"
        docker.write_text(
            "#!/bin/sh\n"
            f'echo "$*" > "{stub}/args"\n'
            f'[ "$STUB_FAILS" != 1 ] || {{ echo "not found" >&2; exit 1; }}\n'
            f'cat "{stub}/index.json"\n'
        )
        docker.chmod(0o755)
        result = subprocess.run(
            [sys.executable, str(SCRIPT), IMAGE, *platforms],
            env={
                **os.environ,
                "PATH": f"{stub}:{os.environ['PATH']}",
                "STUB_FAILS": "1" if fails else "0",
            },
            capture_output=True,
            text=True,
            timeout=20,
        )
        args = (stub / "args").read_text().split() if (stub / "args").exists() else []
        return result, args


class CommandTests(unittest.TestCase):
    def test_it_reads_the_raw_index_of_the_image_with_buildx(self):
        result, args = run_check(BOTH_INDEX, *BOTH)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(args, ["buildx", "imagetools", "inspect", "--raw", IMAGE])
        self.assertIn(
            f"{IMAGE} has an image for linux/amd64, linux/arm64", result.stdout
        )

    def test_it_fails_and_names_the_platform_the_image_lacks(self):
        result, _ = run_check(AMD64_ONLY, *BOTH)
        self.assertEqual(result.returncode, 1)
        self.assertIn(
            f"{IMAGE} has no image for linux/arm64. It has: linux/amd64.",
            result.stderr,
        )

    def test_it_fails_when_docker_cannot_read_the_image(self):
        result, _ = run_check(BOTH_INDEX, *BOTH, fails=True)
        self.assertEqual(result.returncode, 1)
        self.assertIn(f"Could not read the index of {IMAGE}", result.stderr)

    def test_it_needs_an_image_and_at_least_one_platform(self):
        result, args = run_check(BOTH_INDEX)
        self.assertEqual(result.returncode, 2)
        self.assertIn("Usage:", result.stderr)
        self.assertEqual(args, [])


if __name__ == "__main__":
    unittest.main()

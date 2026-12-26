#!/usr/bin/env python3
"""Tests of scripts/check-distributions.py. They ask no service."""

import datetime
import importlib.util
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name("check-distributions.py")
spec = importlib.util.spec_from_file_location("check_distributions", SCRIPT)
distributions = importlib.util.module_from_spec(spec)
spec.loader.exec_module(distributions)

OLD, NEW = "sha256:" + "a" * 64, "sha256:" + "b" * 64
CYCLES = {
    "debian": [
        {"cycle": "14", "codename": "Forky", "releaseDate": "2027-07-01"},
        {"cycle": "13", "codename": "Trixie", "releaseDate": "2025-08-09"},
        {"cycle": "12", "codename": "Bookworm", "releaseDate": "2023-06-10"},
    ],
    "alpine-linux": [
        {"cycle": "3.24", "latest": "3.24.4", "releaseDate": "2026-06-09"},
        {"cycle": "3.25", "latest": "3.25.1", "releaseDate": "2026-12-03"},
    ],
    "python": [
        {"cycle": "3.13", "eol": "2029-10-31", "releaseDate": "2024-10-07"},
        {"cycle": "3.1", "eol": "2012-04-09", "releaseDate": "2009-06-27"},
    ],
    "nodejs": [{"cycle": "20", "eol": "2026-04-30", "releaseDate": "2023-04-18"}],
    "redis": [{"cycle": "7.4", "eol": False, "releaseDate": "2024-07-29"}],
}


class Rules(unittest.TestCase):
    def setUp(self):
        day = datetime.date(2026, 12, 25)
        self.check = distributions.Check(CYCLES.get, lambda name, tag: NEW, day)

    def test_the_newest_versions_have_no_fault(self):
        for ref in (
            "debian:trixie-slim",
            "rust:1.92.0-trixie",
            "alpine:3.25.1",
            "python:3.13-slim",
            f"python:3.13-slim@{NEW}",
            "redis:7.4-alpine",
            "redis:7-alpine",
            "python:3.13.18",
            "ghcr.io/mwigge/tumult:latest",
        ):
            with self.subTest(ref=ref):
                self.assertEqual(self.check.faults(ref), [])

    def test_an_older_debian_is_a_fault_and_one_not_out_yet_is_not_asked_for(self):
        for ref in ("debian:bookworm-slim", "node:20-bookworm-slim"):
            with self.subTest(ref=ref):
                self.assertIn("move to trixie", " ".join(self.check.faults(ref)))

    def test_an_older_alpine_or_an_older_patch_of_it_is_a_fault(self):
        for tag in ("3.24.4", "3.25.0"):
            found = self.check.faults(f"alpine:{tag}")
            self.assertEqual(found, ["the newest Alpine is 3.25.1"])

    def test_a_version_with_no_security_fixes_is_a_fault(self):
        self.assertEqual(
            self.check.faults("node:20-slim"), ["node 20 gets no security fixes"]
        )
        self.assertEqual(
            self.check.faults("python:3.99"), ["endoflife.date knows no python 3.99"]
        )

    def test_a_digest_that_its_tag_left_behind_is_a_fault(self):
        found = self.check.faults(f"python:3.13-slim@{OLD}")
        self.assertEqual(found, [f"the tag 3.13-slim has newer patches: pin {NEW}"])
        self.assertIn("name the tag", self.check.faults(f"python@{OLD}")[0])


class Files(unittest.TestCase):
    def test_every_way_a_file_names_an_image_is_read(self):
        text = (
            "ARG BASE=tumult\nARG PYTHON_IMAGE=python:3.13\nFROM ${BASE}\n"
            "FROM rust:1.92.0-trixie AS builder\nCOPY --from=builder /a /b\n"
            "COPY --from=debian:trixie /a /b\n    image: postgres:16-alpine\n"
            '    image: "redis:7"\n    image: ${KRONIKA_IMAGE:-x}\n'
        )
        self.assertEqual(
            distributions.images(text),
            [
                "python:3.13",
                "rust:1.92.0-trixie",
                "debian:trixie",
                "postgres:16-alpine",
                "redis:7",
            ],
        )

    def test_the_files_of_this_repository_name_images(self):
        named = [
            ref
            for f in distributions.files()
            for ref in distributions.images(f.read_text())
        ]
        self.assertGreater(len(named), 20)
        for ref in named:
            self.assertIsNotNone(distributions.REF.fullmatch(ref), ref)

    def test_the_release_and_the_weekly_scan_run_the_check(self):
        flows = SCRIPT.parents[1] / ".github/workflows"
        for name in ("release.yml", "security.yml"):
            with self.subTest(workflow=name):
                text = (flows / name).read_text(encoding="utf-8")
                self.assertTrue("python3 scripts/check-distributions.py" in text)


if __name__ == "__main__":
    unittest.main()

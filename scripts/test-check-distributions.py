#!/usr/bin/env python3
"""Tests of scripts/check-distributions.py. They ask no service."""

import datetime
import importlib.util
import re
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
    "fedora": [
        {"cycle": "45", "latest": "45", "releaseDate": "2026-11-03"},
        {"cycle": "44", "latest": "44", "releaseDate": "2026-04-28"},
    ],
    "rocky-linux": [
        {"cycle": "9", "latest": "9.9", "releaseDate": "2022-07-14"},
        {"cycle": "10", "latest": "10.3", "releaseDate": "2025-06-11"},
    ],
    "python": [
        {"cycle": "3.13", "eol": "2029-10-31", "releaseDate": "2024-10-07"},
        {"cycle": "3.1", "eol": "2012-04-09", "releaseDate": "2009-06-27"},
    ],
    "nodejs": [{"cycle": "20", "eol": "2026-04-30", "releaseDate": "2023-04-18"}],
    "redis": [{"cycle": "7.4", "eol": False, "releaseDate": "2024-07-29"}],
    "clickhouse": [
        {"cycle": "26.8", "eol": "2027-08-27", "releaseDate": "2026-08-27"},
        {"cycle": "25.12", "eol": "2026-05-21", "releaseDate": "2025-12-18"},
    ],
    "grafana": [
        {"cycle": "13.4", "eol": "2028-03-08", "releaseDate": "2026-12-08"},
        {"cycle": "10.4", "eol": "2025-06-05", "releaseDate": "2024-03-06"},
    ],
}
# The tags of an image, each with the day it came out.
TAGS = {
    "library/archlinux": {
        "base": "2026-12-22",
        "base-20261101.0.620000": "2026-11-01",
        "base-20261220.0.641360": "2026-12-20",
        "base-devel-20261221.0.641360": "2026-12-21",
    },
    "grafana/tempo": {
        "3.1.0": "2026-09-29",
        "3.1.1": "2026-10-21",
        "3.1.2": "2026-12-10",
        "3.2.0-rc.1": "2026-10-01",
        "main-9152011": "2026-10-01",
        "latest": "2026-12-10",
    },
    "signoz/signoz-community": {"v0.99.9": "2026-01-01", "v0.157.2": "2026-12-23"},
    "grafana/grafana": {"13.4.1": "2026-12-22"},
}


class Rules(unittest.TestCase):
    def setUp(self):
        day = datetime.date(2026, 12, 25)
        self.check = distributions.Check(
            CYCLES.get,
            lambda name, tag: NEW,
            day,
            lambda name: list(TAGS[name]),
            lambda name, tag: TAGS[name][tag],
        )

    def test_the_newest_versions_have_no_fault(self):
        for ref in (
            "debian:trixie-slim",
            "rust:1.92.0-trixie",
            "alpine:3.25.1",
            "fedora:45",
            "rockylinux/rockylinux:10.3",
            "archlinux:base-20261220.0.641360",
            "python:3.13-slim",
            f"python:3.13-slim@{NEW}",
            "redis:7.4-alpine",
            "redis:7-alpine",
            "python:3.13.18",
            "ghcr.io/mwigge/tumult:latest",
            "clickhouse/clickhouse-server:26.8.78.4",
            "grafana/grafana:13.4.1",
            f"grafana/tempo:3.1.2@{NEW}",
            "signoz/signoz-community:v0.157.2",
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

    def test_an_older_fedora_or_rocky_is_a_fault(self):
        for ref, newest in (
            ("fedora:44", "the newest Fedora is 45"),
            ("rockylinux/rockylinux:9.9", "the newest Rocky Linux is 10.3"),
            ("rockylinux/rockylinux:10.2", "the newest Rocky Linux is 10.3"),
        ):
            with self.subTest(ref=ref):
                self.assertEqual(self.check.faults(ref), [newest])

    def test_an_arch_of_more_than_30_days_ago_is_a_fault(self):
        # Arch has no versions: its image is made new each week.
        newest = "behind for more than 30 days: the newest is base-20261220.0.641360"
        self.assertEqual(
            self.check.faults("archlinux:base-20261101.0.620000"), [newest]
        )
        self.assertEqual(self.check.faults("archlinux:base-20261125.0.630000"), [])
        self.assertIn("name a day", self.check.faults("archlinux:base")[0])

    def test_a_version_with_no_security_fixes_is_a_fault(self):
        self.assertEqual(
            self.check.faults("node:20-slim"), ["node 20 gets no security fixes"]
        )
        self.assertEqual(
            self.check.faults("python:3.99"), ["endoflife.date knows no python 3.99"]
        )
        for ref in ("clickhouse/clickhouse-server:25.12.11", "grafana/grafana:10.4.0"):
            with self.subTest(ref=ref):
                said = " ".join(self.check.faults(ref))
                self.assertIn("gets no security fixes", said)

    def test_a_tool_that_is_behind_for_more_than_30_days_is_a_fault(self):
        # 3.1.1 came out 65 days before the day of the check. The fault names
        # the newest version, and no version that is not stable.
        self.assertEqual(
            self.check.faults("grafana/tempo:3.1.0"),
            ["behind for more than 30 days: the newest is 3.1.2"],
        )

    def test_a_tool_may_wait_30_days_before_it_moves(self):
        # 3.1.2 is 15 days old: the image of 3.1.1 is behind, not too long.
        self.assertEqual(self.check.faults("grafana/tempo:3.1.1"), [])
        self.check.today = datetime.date(2027, 1, 9)
        self.assertEqual(self.check.faults("grafana/tempo:3.1.1"), [])
        self.check.today = datetime.date(2027, 1, 10)
        self.assertEqual(len(self.check.faults("grafana/tempo:3.1.1")), 1)

    def test_versions_are_compared_by_number_and_not_as_text(self):
        # As text v0.99.9 comes after v0.157.2.
        self.assertEqual(self.check.faults("signoz/signoz-community:v0.157.2"), [])
        said = self.check.faults("signoz/signoz-community:v0.99.9")
        self.assertEqual(said, [])  # v0.157.2 is two days old
        self.check.today = datetime.date(2027, 3, 1)
        said = self.check.faults("signoz/signoz-community:v0.99.9")
        self.assertIn("the newest is v0.157.2", said[0])

    def test_a_tool_without_a_version_is_a_fault(self):
        for tag in ("", ":latest", ":main-9152011"):
            with self.subTest(tag=tag):
                said = self.check.faults(f"grafana/tempo{tag}")
                self.assertIn("name a stable version", " ".join(said))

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

    def test_the_images_of_the_install_check_each_have_a_rule(self):
        path = distributions.ROOT / "scripts/install-check/Dockerfile"
        self.assertIn(path, distributions.files())
        names = [
            distributions.REF.fullmatch(ref)["name"]
            for ref in distributions.images(path.read_text())
        ]
        ruled = {"debian", "archlinux", *distributions.NEWEST}
        self.assertEqual(len(names), 5)
        self.assertLessEqual(set(names), ruled)

    def test_each_tool_of_the_observability_stacks_is_followed(self):
        # Such an image that no rule covers grows old without a word.
        stacks = [
            path
            for path in distributions.files()
            if re.search("grafana-full|observability|collector", str(path))
            or path.parent.name == "signoz"
        ]
        self.assertGreaterEqual(len(stacks), 5, stacks)
        covered = distributions.FOLLOWED | set(distributions.PRODUCTS)
        for path in stacks:
            for ref in distributions.images(path.read_text()):
                name = distributions.REF.fullmatch(ref)["name"]
                with self.subTest(file=path.name, image=name):
                    self.assertIn(name, covered)
        self.assertLessEqual(distributions.FOLLOWED, self.names())

    def names(self):
        """The name of every image of the repository."""
        return {
            distributions.REF.fullmatch(ref)["name"]
            for path in distributions.files()
            for ref in distributions.images(path.read_text())
        }

    def test_the_release_and_the_weekly_scan_run_the_check(self):
        flows = SCRIPT.parents[1] / ".github/workflows"
        for name in ("release.yml", "security.yml"):
            with self.subTest(workflow=name):
                text = (flows / name).read_text(encoding="utf-8")
                self.assertTrue("python3 scripts/check-distributions.py" in text)


if __name__ == "__main__":
    unittest.main()

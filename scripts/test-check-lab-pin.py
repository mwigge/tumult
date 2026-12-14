#!/usr/bin/env python3
"""Tests for scripts/check-lab-pin.py: the standalone chaos lab runs the
newest published release of Tumult."""

import importlib.util
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = Path(__file__).with_name("check-lab-pin.py")
_spec = importlib.util.spec_from_file_location("check_lab_pin", SCRIPT)
pin_check = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(pin_check)

CHANGELOG = """# Changelog

## [Unreleased]

## [3.1.0] - 2026-12-14

### Added

- A line.

## [3.0.10] - 2026-12-08

## [3.0.9] - 2026-12-07
"""

INSTALLER = '''"""Install the verified Tumult release."""

VERSION = "{version}"
ASSETS = {{}}
'''


def tree(folder, version, pin, changelog=CHANGELOG):
    """A tree with the files the check reads: the workspace version, the
    changelog and the installer of the chaos lab."""
    root = Path(folder)
    (root / "Cargo.toml").write_text(
        '[workspace]\nmembers = []\n\n[workspace.package]\nversion = "'
        + version
        + '"\nedition = "2024"\n',
        encoding="utf-8",
    )
    (root / "CHANGELOG.md").write_text(changelog, encoding="utf-8")
    installer = root / "chaos-lab/scripts/install_tumult.py"
    installer.parent.mkdir(parents=True)
    installer.write_text(INSTALLER.format(version=pin), encoding="utf-8")
    return root


def problems(version, pin, changelog=CHANGELOG):
    with tempfile.TemporaryDirectory() as folder:
        return pin_check.problems(tree(folder, version, pin, changelog))


class Pin(unittest.TestCase):
    def test_a_pin_on_the_newest_release_passes(self):
        self.assertEqual(problems("3.1.1", "3.1.0"), [])

    def test_a_pin_behind_the_newest_release_fails_and_says_how_to_move_it(self):
        found = problems("3.1.1", "3.0.10")
        self.assertEqual(len(found), 1)
        self.assertIn("pins Tumult 3.0.10", found[0])
        self.assertIn("the newest release in CHANGELOG.md is 3.1.0", found[0])
        self.assertIn("set VERSION to 3.1.0", found[0])
        self.assertIn("SHA256SUMS.txt of the v3.1.0 release", found[0])

    def test_the_release_before_passes_while_the_tree_is_at_the_newest_release(self):
        # The release commit and the time until its tag is built and the pin
        # can move: the archives of 3.1.0 have no checksums yet.
        self.assertEqual(problems("3.1.0", "3.0.10"), [])
        self.assertEqual(problems("3.1.0", "3.1.0"), [])

    def test_two_releases_behind_fails_while_the_tree_is_at_the_newest_release(self):
        found = problems("3.1.0", "3.0.9")
        self.assertEqual(len(found), 1)
        self.assertIn("pins Tumult 3.0.9", found[0])
        self.assertIn("3.1.0 or 3.0.10", found[0])

    def test_a_pin_newer_than_every_release_fails(self):
        found = problems("3.1.1", "3.1.1")
        self.assertEqual(len(found), 1)
        self.assertIn("pins Tumult 3.1.1", found[0])

    def test_a_heading_without_a_date_is_not_a_release(self):
        changelog = CHANGELOG.replace(
            "## [Unreleased]", "## [3.1.1] - 2026-12-DD\n\n## [3.2.0]"
        )
        self.assertEqual(problems("3.1.1", "3.1.0", changelog), [])
        self.assertEqual(len(problems("3.1.1", "3.1.1", changelog)), 1)

    def test_versions_are_compared_as_numbers_not_as_text(self):
        changelog = "## [3.0.9] - 2026-12-07\n\n## [3.0.10] - 2026-12-08\n"
        self.assertEqual(problems("3.0.11", "3.0.10", changelog), [])
        self.assertEqual(len(problems("3.0.11", "3.0.9", changelog)), 1)

    def test_a_changelog_with_no_release_fails(self):
        found = problems("0.1.0", "0.1.0", "# Changelog\n\n## [Unreleased]\n")
        self.assertEqual(found, ["CHANGELOG.md names no release with a date"])

    def test_an_installer_with_no_version_fails(self):
        with tempfile.TemporaryDirectory() as folder:
            root = tree(folder, "3.1.1", "3.1.0")
            (root / "chaos-lab/scripts/install_tumult.py").write_text(
                "VERSION = PIN\n", encoding="utf-8"
            )
            found = pin_check.problems(root)
        self.assertEqual(
            found, ['chaos-lab/scripts/install_tumult.py has no VERSION = "x.y.z"']
        )


class Command(unittest.TestCase):
    def run_check(self, root):
        return subprocess.run(
            [sys.executable, str(SCRIPT), str(root)],
            capture_output=True,
            text=True,
            check=False,
        )

    def test_a_stale_pin_exits_non_zero_with_the_reason(self):
        with tempfile.TemporaryDirectory() as folder:
            done = self.run_check(tree(folder, "3.1.1", "3.0.10"))
        self.assertEqual(done.returncode, 1)
        self.assertIn("pins Tumult 3.0.10", done.stderr)

    def test_a_good_pin_exits_zero_and_names_it(self):
        with tempfile.TemporaryDirectory() as folder:
            done = self.run_check(tree(folder, "3.1.1", "3.1.0"))
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertIn("Tumult 3.1.0", done.stdout)

    def test_the_pin_of_this_tree_passes(self):
        done = self.run_check(ROOT)
        self.assertEqual(done.returncode, 0, done.stderr)


if __name__ == "__main__":
    unittest.main()

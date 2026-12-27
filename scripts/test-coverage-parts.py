#!/usr/bin/env python3
"""Tests of scripts/coverage-parts.py and of the workflow that uses it."""

from __future__ import annotations

import importlib.util
import re
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SCRIPT = ROOT / "scripts/coverage-parts.py"
WORKFLOW = ROOT / ".github/workflows/coverage.yml"

SPEC = importlib.util.spec_from_file_location("coverage_parts", SCRIPT)
PARTS = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(PARTS)


def report(folder, part, files):
    """The report of `part` as tarpaulin writes it: {file: {line: hits}}."""
    classes = "".join(
        f'<class name="x" filename="{name}"><methods/><lines>'
        + "".join(f'<line number="{n}" hits="{h}"/>' for n, h in lines.items())
        + "</lines></class>"
        for name, lines in files.items()
    )
    (folder / part).mkdir()
    (folder / part / "cobertura.xml").write_text(
        '<?xml version="1.0"?><coverage><packages><package name="p"><classes>'
        f"{classes}</classes></package></packages></coverage>"
    )


def run(*args):
    return subprocess.run(
        [sys.executable, "-B", str(SCRIPT), *map(str, args)],
        capture_output=True,
        text=True,
        check=False,
    )


class PackageTests(unittest.TestCase):
    def test_every_crate_is_in_exactly_one_part(self):
        manifest = (ROOT / "Cargo.toml").read_text()
        members = re.search(r"^members = \[\n(.*?)^\]", manifest, re.M | re.S)[1]
        crates = re.findall(r'^    "([\w-]+)",', members, re.M)
        self.assertGreater(len(crates), 30)
        measured = []
        for part in PARTS.names():
            done = run("packages", part)
            self.assertEqual(done.returncode, 0, done.stderr)
            flags = done.stdout.split()
            self.assertEqual(set(flags[::2]), {"--packages"})
            measured += flags[1::2]
        # tumult-windows runs on Windows only.
        self.assertEqual(sorted(measured), sorted(set(crates) - {"tumult-windows"}))

    def test_a_part_that_is_not_there_is_an_error(self):
        done = run("packages", "nonsense")
        self.assertNotEqual(done.returncode, 0)
        self.assertEqual(done.stdout, "")
        self.assertIn("api", done.stderr)


class MergeTests(unittest.TestCase):
    def merged(self, first, second, floor="90", left_out=None):
        """Merge the reports of all parts, of which two hold lines."""
        with tempfile.TemporaryDirectory() as folder:
            folder = Path(folder)
            reports = dict.fromkeys(PARTS.names(), {})
            one, two, *_ = PARTS.names()
            reports |= {one: first, two: second}
            for part, files in reports.items():
                if part != left_out:
                    report(folder, part, files)
            return run("merge", folder, "--fail-under", floor)

    def test_a_line_is_covered_when_one_part_runs_it(self):
        done = self.merged(
            {"a.rs": {1: 1, 2: 0}}, {"a.rs": {1: 0, 2: 7}, "b.rs": {1: 1}}
        )
        self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
        self.assertIn("100.00 % coverage, 3 of 3 lines", done.stdout)

    def test_a_line_that_no_part_runs_counts_once(self):
        done = self.merged({"a.rs": {1: 0, 2: 1}}, {"a.rs": {1: 0, 2: 1}}, floor="50")
        self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
        self.assertIn("50.00 % coverage, 1 of 2 lines", done.stdout)
        self.assertIn("a.rs", done.stdout)

    def test_one_line_under_the_floor_fails(self):
        lines = {n: int(n > 100) for n in range(1, 1001)}
        self.assertEqual(self.merged({"a.rs": lines}, {}).returncode, 0)
        done = self.merged({"a.rs": lines | {101: 0}}, {})
        self.assertEqual(done.returncode, 1)
        self.assertIn("89.90 % is under the floor of 90 %", done.stderr)

    def test_a_part_without_a_report_fails(self):
        """The lines of its crates would not count, and the rest would pass."""
        missing = PARTS.names()[-1]
        done = self.merged({"a.rs": {1: 1}}, {}, left_out=missing)
        self.assertEqual(done.returncode, 1)
        self.assertIn(f"no report of the part {missing}", done.stderr)

    def test_reports_with_no_line_fail(self):
        done = self.merged({}, {})
        self.assertEqual(done.returncode, 1)
        self.assertIn("no line", done.stderr)


class WorkflowTests(unittest.TestCase):
    TEXT = WORKFLOW.read_text()

    def test_it_measures_each_part_and_merges_them(self):
        parts = re.search(r"^        part: \[(.+)\]$", self.TEXT, re.M)
        self.assertIsNotNone(parts, "no parts")
        self.assertEqual(parts[1].split(", "), PARTS.names())
        self.assertIn("    needs: measure\n", self.TEXT)

    def test_the_floor_is_ninety_percent_of_all_parts(self):
        self.assertIn("coverage-parts.py merge reports --fail-under 90\n", self.TEXT)
        # A floor on one part would say nothing: another part runs its lines.
        tarpaulin = [
            line for line in self.TEXT.splitlines() if "cargo tarpaulin " in line
        ]
        self.assertEqual(len(tarpaulin), 1)
        self.assertNotIn("--fail-under", tarpaulin[0])


if __name__ == "__main__":
    unittest.main()

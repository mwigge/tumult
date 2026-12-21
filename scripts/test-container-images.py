#!/usr/bin/env python3
"""Checks of the container images and the stacks that run them.

They read the files only: the Dockerfiles, the compose files, the table of
programs (docker/image-programs.toml) and the manifests of the bundled
plugins. Nothing here starts docker.
"""

import csv
import re
import tomllib
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
TABLE = ROOT / "docker/image-programs.toml"
CLI_IMAGE = ROOT / "docker/Dockerfile.tumult"
PLUGINS_PAGE = ROOT / "docs/plugins/index.md"

# What a runtime stage must never install: a compiler or a build tool.
BUILD_TOOLS = (
    "build-essential",
    "cargo",
    "clang",
    "g++",
    "gcc",
    "make",
    "pkg-config",
    "rustc",
)


def table():
    return tomllib.loads(TABLE.read_text())


def stages(path):
    """The stages of a Dockerfile: for each FROM, its line and its
    instructions, one line each, comments left out."""
    text = re.sub(r"\\\n\s*", " ", path.read_text())
    found = []
    for line in text.splitlines():
        line = " ".join(line.split())
        if not line or line.startswith("#"):
            continue
        if line.startswith("FROM "):
            found.append((line, []))
        elif found:
            found[-1][1].append(line)
    return found


def runtime(path):
    """The FROM line and the instructions of the last stage."""
    return stages(path)[-1]


def installed(lines):
    """The packages that `apt-get install` of these lines installs."""
    names = []
    for line in lines:
        for part in re.findall(r"apt-get install ([^&;]+)", line):
            names += [word for word in part.split() if not word.startswith("-")]
    return set(names)


def manifest_entries():
    """Each entry of each `programs` list of the bundled manifests, with
    the plugin that names it."""
    found = []
    for manifest in sorted((ROOT / "plugins").glob("*/plugin.toon")):
        for listed in re.findall(
            r"^\s+programs\[\d+\]: (.+)$", manifest.read_text(), re.M
        ):
            for entry in next(csv.reader([listed])):
                found.append((manifest.parent.name, entry))
    return found


def alternatives(entry):
    """The names of one entry, and whether it may be missing."""
    return entry.rstrip("?").split("|"), entry.endswith("?")


def native_programs():
    """The programs that the Rust code of the native tools starts by name."""
    patterns = (
        r'Command::new\("([a-z][\w.-]*)"\)',
        r'_BINARY"\)\s*\.unwrap_or_else\(\|_\| "([a-z][\w-]*)"',
        r'const PROXYD_BIN: &str = "([a-z][\w-]*)"',
        r'kill_command\("([a-z][\w-]*)"',
        r'Command::new\("/bin/([a-z]+)"\)',
    )
    found = set()
    for source in ROOT.glob("tumult-*/src/**/*.rs"):
        if "test" in source.name or source.parts[-2] == "tests":
            continue
        text = source.read_text().split("#[cfg(test)]", 1)[0]
        for pattern in patterns:
            found.update(re.findall(pattern, text))
    return found


class ProgramTableTests(unittest.TestCase):
    """Every program that a bundled tool starts has a row in the table, and
    the tumult image installs the package of each row."""

    def test_every_program_a_bundled_tool_names_has_a_row(self):
        rows = table()
        known = set(rows["packages"]) | set(rows["outside"])
        named = {
            name for _, entry in manifest_entries() for name in alternatives(entry)[0]
        }
        named |= set(rows["native"])
        self.assertEqual(sorted(named - known), [], "programs with no row")
        self.assertEqual(sorted(known - named), [], "rows no tool names")

    def test_the_native_list_names_each_program_the_native_tools_start(self):
        self.assertEqual(sorted(native_programs()), sorted(table()["native"]))

    def test_each_needed_program_has_a_package_or_says_why_not(self):
        rows = table()
        for plugin, entry in manifest_entries():
            names, optional = alternatives(entry)
            if optional or any(name in rows["packages"] for name in names):
                continue
            with self.subTest(plugin=plugin, entry=entry):
                self.assertTrue(all(name in rows["outside"] for name in names))

    def test_the_tumult_image_installs_the_package_of_each_row(self):
        rows = table()
        _, lines = runtime(CLI_IMAGE)
        there = installed(lines) | set(rows["base"])
        for program, package in rows["packages"].items():
            with self.subTest(program=program, package=package):
                if package == "tumult":
                    copy = f"COPY --from=builder /build/target/release/{program} /usr/local/bin/"
                    self.assertIn(copy, lines)
                    continue
                self.assertIn(package, there)

    def test_the_tumult_image_runs_on_debian_slim_with_no_build_tools(self):
        base, lines = runtime(CLI_IMAGE)
        self.assertEqual(base, "FROM debian:bookworm-slim AS runtime")
        self.assertEqual(sorted(installed(lines) & set(BUILD_TOOLS)), [])
        copies = " ".join(line for line in lines if line.startswith("COPY --from="))
        self.assertNotIn("cargo", copies.replace("/build/target", ""))
        self.assertNotIn("rustup", copies)

    def test_the_tumult_image_keeps_no_package_lists(self):
        _, lines = runtime(CLI_IMAGE)
        for line in lines:
            if "apt-get install" not in line:
                continue
            with self.subTest(line=line[:60]):
                self.assertIn("rm -rf /var/lib/apt/lists/*", line)

    def test_the_plugins_page_shows_the_table(self):
        rows = table()
        page = PLUGINS_PAGE.read_text()
        by_package = {}
        for program, package in rows["packages"].items():
            by_package.setdefault(package, []).append(f"`{program}`")
        for package, programs in sorted(by_package.items()):
            with self.subTest(package=package):
                row = f"| `{package}` | {', '.join(sorted(programs))} |"
                self.assertTrue(row in page, row)
        for program, why in sorted(rows["outside"].items()):
            with self.subTest(program=program):
                row = f"| `{program}` | {why} |"
                self.assertTrue(row in page, row)


if __name__ == "__main__":
    unittest.main()

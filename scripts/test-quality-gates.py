#!/usr/bin/env python3
"""Static checks that the local gates are the gates of CI.

`make precommit` runs the checks of the CI jobs, every crate reads the
workspace lints, and every script test runs in CI. The Labs workflow checks
every lab package with the coverage floor it sets, and every workflow pins
its actions by commit.
"""

import json
import re
import tomllib
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CI = (ROOT / ".github/workflows/ci.yml").read_text(encoding="utf-8")
MAKEFILE = (ROOT / "Makefile").read_text(encoding="utf-8")
SITE_PREVIEW = (ROOT / ".github/workflows/site-preview.yml").read_text(encoding="utf-8")
# The tests of the site and diagram scripts run in the site preview, which
# has the built site, the pinned diagram tools and a browser.
SITE_TESTS = ("test-site-check.py", "test-site-shots.py", "test-render-diagrams.py")
# The CI jobs that `make precommit` runs too.
MIRRORED_JOBS = ("fmt", "test", "demo-crates", "deny", "docs-check")
# Steps that set up a runner rather than check the code.
SETUP = (
    "cargo install ",
    "sudo ",
    "df ",
    "npm --prefix web ci",
    "npx playwright install ",
    "curl ",
    "echo ",
    "unzip ",
)


def job(name):
    """The text of one job of ci.yml."""
    match = re.search(rf"^  {re.escape(name)}:\n(.*?)(?=^  \S|\Z)", CI, re.M | re.S)
    assert match, f"no job {name} in ci.yml"
    return match[1]


def commands(text):
    """The shell commands of the `run:` steps of a job, one per entry."""
    found = re.findall(r"run: (?!\|)(.+)", text)
    for block in re.findall(r"run: \|\n((?:          .*\n)+)", text):
        found += block.replace("\\\n", " ").splitlines()
    out = []
    for line in found:
        for command in line.split("&&"):
            command = re.sub(r'^(\w+=("[^"]*"|\S+)\s+)+', "", " ".join(command.split()))
            # CI reads the base of a pull request from the event; precommit
            # uses the default base of the script.
            command = re.sub(r' "[^"]*\$\{[^}]*\}[^"]*"$', "", command)
            if not command.startswith(SETUP):
                out.append(command)
    return out


def recipe(target, seen=()):
    """The recipe of a make target with the targets it runs, `$(MAKE) x`
    written `make x`."""
    match = re.search(rf"^{re.escape(target)}:(.*)\n((?:\t.*\n)*)", MAKEFILE, re.M)
    assert match, f"no target {target} in the Makefile"
    text = match[2].replace("$(MAKE)", "make")
    called = match[1].split() + re.findall(r"^\tmake (\S+)", text, re.M)
    for name in called:
        if name not in seen:
            text += recipe(name, (*seen, target, name))
    return text


class Precommit(unittest.TestCase):
    def test_precommit_runs_every_check_of_the_mirrored_ci_jobs(self):
        text = recipe("precommit")
        for name in MIRRORED_JOBS:
            for command in commands(job(name)):
                with self.subTest(job=name, command=command):
                    self.assertTrue(command in text, "not in make precommit")

    def test_precommit_mutates_the_changed_lines_and_checks_the_prose(self):
        text = recipe("precommit")
        self.assertIn("\tmake mutants\n", text)
        self.assertIn("scripts/mutants.sh origin/main", text)
        self.assertIn("\tpython3 scripts/check-prose.py\n", text)

    def test_dependencies_are_audited_by_cargo_deny_alone(self):
        # deny.toml holds the documented exceptions; a second audit tool with
        # its own list would disagree with CI.
        self.assertNotIn("cargo audit", recipe("precommit"))
        self.assertFalse((ROOT / ".cargo/audit.toml").exists())


class McpConformance(unittest.TestCase):
    """CI runs the official conformance suite against tumult-mcp."""

    FOLDER = ROOT / "scripts/mcp-conformance"
    SUITE = "@modelcontextprotocol/conformance"

    def test_the_suite_is_one_version_and_installs_without_scripts(self):
        wanted = json.loads((self.FOLDER / "package.json").read_text("utf-8"))
        version = wanted["devDependencies"][self.SUITE]
        self.assertRegex(version, r"^\d+\.\d+\.\d+(-[\w.]+)?$")
        lock = json.loads((self.FOLDER / "package-lock.json").read_text("utf-8"))
        locked = lock["packages"][f"node_modules/{self.SUITE}"]
        self.assertEqual(locked["version"], version)
        self.assertIn("npm ci --ignore-scripts", commands(job("test")))
        self.assertIn("bash run.sh", commands(job("test")))

    def test_each_revision_has_its_list_of_expected_failures(self):
        script = (self.FOLDER / "run.sh").read_text("utf-8")
        revisions = re.search(r"for revision in (.+); do", script)[1].split()
        self.assertEqual(revisions, ["2025-11-25", "2026-07-28"])
        lists = sorted(self.FOLDER.glob("expected-failures-*.yaml"))
        self.assertEqual(
            [path.name for path in lists],
            [f"expected-failures-{revision}.yaml" for revision in revisions],
        )

    def test_an_expected_failure_is_one_check_below_its_reason(self):
        # A whole scenario in the list would hide its other checks too.
        for path in self.FOLDER.glob("expected-failures-*.yaml"):
            text = path.read_text("utf-8").split("\nserver:\n", 1)[1]
            for group in text.split("\n\n"):
                reason, *entries = re.split(r"^  (?=- )", group, flags=re.M)
                with self.subTest(file=path.name, group=group):
                    self.assertRegex(reason, r"^\s*# \w")
                    self.assertTrue(entries)
                    for entry in entries:
                        self.assertRegex(entry, r"^- [\w-]+:[\w-]+\n?$")


class SqlLint(unittest.TestCase):
    def test_precommit_lints_the_sql_as_ci_does(self):
        text = recipe("precommit")
        lints = [c for c in commands(job("scripts-quality")) if "sqlfluff lint" in c]
        self.assertGreaterEqual(len(lints), 2, "the schema of Postgres and the corpus")
        for command in lints:
            with self.subTest(command=command):
                self.assertTrue(command in text, "not in make precommit")

    def test_ci_lints_the_sql_corpus_of_every_crate(self):
        lints = [c for c in commands(job("scripts-quality")) if "sqlfluff lint" in c]
        self.assertIn(
            ".quality-venv/bin/sqlfluff lint --config .sqlfluff-corpus "
            "*/tests/golden/sql-corpus.sql",
            lints,
        )


class Prose(unittest.TestCase):
    def test_ci_checks_the_prose_of_the_lines_a_pull_request_adds(self):
        docs = job("docs-check")
        self.assertIn("fetch-depth: 0", docs)
        self.assertIn("BASE_REF: ${{ github.base_ref }}", docs)
        self.assertIn(
            'run: python3 scripts/check-prose.py "origin/${BASE_REF:-main}"', docs
        )


class ScriptTests(unittest.TestCase):
    def test_every_script_test_runs_in_ci(self):
        quality = job("scripts-quality")
        for test in sorted((ROOT / "scripts").glob("test-*.py")):
            where = SITE_PREVIEW if test.name in SITE_TESTS else quality
            with self.subTest(test=test.name):
                self.assertIn(f"run: python3 scripts/{test.name}\n", where)


def manifest(path):
    return tomllib.loads(path.read_text(encoding="utf-8"))


def workflow(name):
    return (ROOT / ".github/workflows" / name).read_text(encoding="utf-8")


# Folders that hold no package of a lab, even with a pyproject.toml inside.
NOT_LAB = {"node_modules", ".venv", ".lab", "site-packages"}
# The tests of the scripts that start, check, reset and measure the labs.
LAB_SCRIPT_TESTS = sorted(
    [path.name for path in (ROOT / "scripts").glob("test-*lab*.py")]
    + ["test-measure-memory.py"]
)


def lab_proofs():
    """Each folder of scripts/proof that a test of a lab package reads, such
    as the live proof of the resilience lab, whose checks the lab keeps in
    step with its lessons."""
    found = set()
    for pattern in ("labs/**/tests/*.py", "*-lab/**/tests/*.py"):
        for path in ROOT.glob(pattern):
            if NOT_LAB.isdisjoint(path.relative_to(ROOT).parts):
                text = path.read_text(encoding="utf-8")
                found.update(re.findall(r"scripts/proof/([\w-]+)", text))
    return found


def lab_packages():
    """Each folder under labs/ or under a top folder named *-lab that holds
    a pyproject.toml."""
    found = set()
    for pattern in ("labs/**/pyproject.toml", "*-lab/**/pyproject.toml"):
        for path in ROOT.glob(pattern):
            if NOT_LAB.isdisjoint(path.relative_to(ROOT).parts):
                found.add(path.parent.relative_to(ROOT).as_posix())
    return found


def matrix_rows(text):
    """The rows of the matrix of labs.yml: each `- package:` with its keys."""
    blocks = re.findall(r"^ +- package: .*\n(?: +\w+: .*\n)*", text, re.M)
    return [dict(re.findall(r"(\w+): (.*)", block)) for block in blocks]


def check_sh_tests():
    """For each pytest line of chaos-lab/scripts/check.sh, the package it
    tests, with its coverage modules and floor."""
    text = (ROOT / "chaos-lab/scripts/check.sh").read_text(encoding="utf-8")
    found = {}
    for line in re.findall(r"^\.venv/bin/python -m pytest (.*)$", text, re.M):
        where = re.match(r"\.\./(\S+)/tests ", line)
        package = where[1] if where else "chaos-lab"
        modules = sorted(re.findall(r"--cov=(\S+)", line))
        found[package] = (modules, int(re.search(r"--cov-fail-under=(\d+)", line)[1]))
    return found


def coverage(package):
    """The coverage modules and floor a package sets: in its pyproject.toml,
    else in check.sh, else no floor (0)."""
    config = manifest(ROOT / package / "pyproject.toml").get("tool", {})
    config = config.get("coverage", {})
    modules, floor = check_sh_tests().get(package, ([], 0))
    modules = sorted(config.get("run", {}).get("source", modules))
    return modules, config.get("report", {}).get("fail_under", floor)


def trigger_paths(text, event):
    block = re.search(
        rf"^  {event}:\n(?:    .*\n)*?    paths:\n((?:      - .*\n)+)", text, re.M
    )
    assert block, f"no paths for {event}"
    return re.findall(r'- "([^"]+)"', block[1])


def from_chaos_lab(path):
    """A path as the npm scripts name it: they run in chaos-lab."""
    name = path.as_posix()
    if name.startswith("chaos-lab/"):
        return name.removeprefix("chaos-lab/")
    return f"../{name}"


def matches(pattern, path):
    """A path filter of GitHub: `**` crosses folders, `*` does not."""
    parts = re.split(r"(\*\*|\*)", pattern)
    regex = "".join(
        ".*" if part == "**" else "[^/]*" if part == "*" else re.escape(part)
        for part in parts
    )
    return re.fullmatch(regex, path) is not None


class LabsWorkflow(unittest.TestCase):
    def test_every_lab_package_has_a_row_in_labs_yml(self):
        rows = [row["package"] for row in matrix_rows(workflow("labs.yml"))]
        self.assertGreaterEqual(len(rows), 6)
        self.assertEqual(sorted(rows), sorted(lab_packages()))

    def test_each_row_keeps_the_coverage_floor_and_modules_of_its_package(self):
        for row in matrix_rows(workflow("labs.yml")):
            modules, floor = coverage(row["package"])
            with self.subTest(package=row["package"]):
                self.assertEqual(int(row["floor"]), floor)
                self.assertEqual(
                    sorted(re.findall(r"--cov=(\S+)", row["cover"])), modules
                )

    def test_each_row_is_linted_typed_audited_and_tested(self):
        text = workflow("labs.yml")
        self.assertIn("        working-directory: ${{ matrix.package }}\n", text)
        for step in (
            "ruff check ${{ matrix.lint }}",
            "black --check ${{ matrix.lint }}",
            "mypy ${{ matrix.types }}",
            "bandit -r ${{ matrix.audit }} -ll",
            "python -m pytest ${{ matrix.cover }} --cov-report=term-missing"
            " --cov-fail-under=${{ matrix.floor }}",
        ):
            with self.subTest(step=step):
                self.assertIn(f"      - run: {step}\n", text)
        for row in matrix_rows(text):
            with self.subTest(package=row["package"]):
                self.assertEqual(
                    {"package", "lint", "types", "audit", "cover", "floor"}, set(row)
                )

    def test_the_tools_of_the_lab_checks_are_pinned(self):
        self.assertIn(
            "run: python -m pip install -r chaos-lab/requirements-dev.txt\n",
            workflow("labs.yml"),
        )
        for name in ("requirements-dev.txt", "agent/requirements.txt"):
            text = (ROOT / "chaos-lab" / name).read_text(encoding="utf-8")
            for line in text.splitlines():
                if line and not line.startswith(("#", "-r ")):
                    with self.subTest(requirement=line):
                        self.assertRegex(line, r"^[\w.-]+==[\w.]+$")

    def test_labs_yml_runs_the_tests_of_the_lab_scripts(self):
        text = workflow("labs.yml")
        self.assertGreaterEqual(len(LAB_SCRIPT_TESTS), 4)
        for name in LAB_SCRIPT_TESTS:
            with self.subTest(test=name):
                self.assertIn(f"      - run: python3 scripts/{name}\n", text)

    def test_a_lab_test_reads_the_live_proof_of_the_resilience_lab(self):
        # The rule below runs labs.yml for each proof a lab test reads.
        self.assertIn("resilience-lab", lab_proofs())

    def test_labs_yml_runs_when_a_lab_or_a_lab_script_changes(self):
        changed = [f"{package}/pyproject.toml" for package in lab_packages()]
        changed += [f"scripts/{name}" for name in LAB_SCRIPT_TESTS]
        changed += [f"scripts/proof/{name}/check.py" for name in lab_proofs()]
        changed += [
            "labs/labs.json",
            "docker/docker-compose.labs.yml",
            "scripts/lab-check.py",
            "scripts/lab-reset.py",
            "scripts/check-lab-pin.py",
            "scripts/proof/memory/measure.sh",
            ".github/workflows/labs.yml",
        ]
        for event in ("push", "pull_request"):
            paths = trigger_paths(workflow("labs.yml"), event)
            for path in changed:
                with self.subTest(event=event, path=path):
                    self.assertTrue(any(matches(p, path) for p in paths))

    def test_the_page_of_every_lab_is_linted_and_format_checked(self):
        package = (ROOT / "chaos-lab/package.json").read_text(encoding="utf-8")
        lint = re.search(r'"lint": "([^"]+)"', package)[1].split()
        formatted = re.search(r'"format:check": "([^"]+)"', package)[1].split()
        pages = [
            path.relative_to(ROOT)
            for pattern in ("labs/**/web/*.js", "*-lab/**/web/*.js")
            for path in ROOT.glob(pattern)
            if NOT_LAB.isdisjoint(path.relative_to(ROOT).parts)
        ]
        self.assertGreaterEqual(len(pages), 6)
        for page in pages:
            name = from_chaos_lab(page)
            with self.subTest(page=name):
                self.assertIn(name, lint)
                self.assertIn(name.rsplit("/", 1)[0], formatted)
        text = workflow("labs.yml")
        for step in ("npm ci", "npm run lint", "npm run format:check"):
            with self.subTest(step=step):
                self.assertIn(f"      - run: {step}\n", text)


class Actions(unittest.TestCase):
    def test_every_action_of_every_workflow_is_pinned_by_its_commit(self):
        # A tag can move to other code; a commit can not.
        found = 0
        for path in sorted((ROOT / ".github/workflows").glob("*.yml")):
            for action in re.findall(r"^\s*(?:- )?uses: (\S+)", path.read_text(), re.M):
                found += 1
                with self.subTest(workflow=path.name, action=action):
                    self.assertRegex(action, r"^[\w.-]+/[\w./-]+@[0-9a-f]{40}$")
        self.assertGreater(found, 20)


class Lints(unittest.TestCase):
    def test_every_member_crate_reads_the_workspace_lints(self):
        members = manifest(ROOT / "Cargo.toml")["workspace"]["members"]
        self.assertGreater(len(members), 30)
        missing = [
            member
            for member in members
            if manifest(ROOT / member / "Cargo.toml").get("lints")
            != {"workspace": True}
        ]
        self.assertEqual(missing, [], "add `[lints] workspace = true`")

    def test_the_workspace_lints_hold_the_clippy_rules_of_ci(self):
        lints = manifest(ROOT / "Cargo.toml")["workspace"]["lints"]
        # Warnings are errors through RUSTFLAGS in CI, not in the manifest,
        # so a newer Rust cannot fail the build of a user.
        self.assertIsNone(lints["rust"].get("warnings"))
        self.assertRegex(CI, r"(?m)^  RUSTFLAGS: -Dwarnings$")
        rules = {
            "pedantic": ("warn", -1),
            "print_stdout": ("deny", 0),
            "print_stderr": ("deny", 0),
            "dbg_macro": ("deny", 0),
        }
        # A group needs a lower priority than the single lints of the table,
        # or clippy fails on lint_groups_priority.
        found = {name: lints["clippy"].get(name) for name in rules}
        found = {
            name: (
                (value["level"], value.get("priority", 0))
                if isinstance(value, dict)
                else (value, 0)
            )
            for name, value in found.items()
        }
        self.assertEqual(found, rules)

    def test_clippy_command_lines_rely_on_the_workspace_lints(self):
        lines = [
            line.strip().rstrip("; \\")
            for text in (CI, MAKEFILE)
            for line in text.splitlines()
            if "cargo clippy" in line and not line.lstrip().startswith("#")
        ]
        self.assertTrue(lines)
        for line in lines:
            with self.subTest(line=line):
                self.assertNotIn("clippy::", line)
                self.assertTrue(line.endswith("-- -D warnings"), line)


if __name__ == "__main__":
    unittest.main()

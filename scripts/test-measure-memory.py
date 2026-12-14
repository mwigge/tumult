#!/usr/bin/env python3
"""scripts/proof/memory/measure.sh: the memory each service of the demo stack
really uses, for the column Measured use of the README. It runs here against
a stand-in docker."""

import importlib.util
import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
HERE = ROOT / "scripts/proof/memory"

# A stand-in for docker. It logs each call to STUB_LOG. `ps` prints the
# containers of STUB_PS (id, service, state); each `stats` prints the next
# sample of STUB_STATS, a list of {id: MemUsage}.
STUB_DOCKER = r"""
import json
import os
import sys

ARGS = sys.argv[1:]
with open(os.environ["STUB_LOG"], "a") as log:
    log.write("docker " + " ".join(ARGS) + "\n")
if ARGS[0] == "ps":
    for row in json.loads(os.environ["STUB_PS"]):
        print("\t".join(row))
if ARGS[0] == "stats":
    count = os.environ["STUB_COUNT"]
    taken = int(open(count).read() or 0) if os.path.exists(count) else 0
    open(count, "w").write(str(taken + 1))
    sample = json.loads(os.environ["STUB_STATS"])[taken]
    for container in ARGS:
        if container in sample:
            print(container + "\t" + sample[container])
"""
CONTAINERS = [
    ["c-tumultd", "tumultd", "running"],
    ["c-seed", "seed", "exited"],
    ["c-labs", "labs", "running"],
    ["c-signoz", "signoz", "running"],
]
SAMPLES = [
    {
        "c-tumultd": "412.5MiB / 1.5GiB",
        "c-labs": "96MiB / 768MiB",
        "c-signoz": "1.9GiB / 4GiB",
    },
    {
        "c-tumultd": "500MiB / 1.5GiB",
        "c-labs": "90.2MiB / 768MiB",
        "c-signoz": "2.1GiB / 4GiB",
    },
    {
        "c-tumultd": "450MiB / 1.5GiB",
        "c-labs": "512KiB / 768MiB",
        "c-signoz": "2GiB / 4GiB",
    },
]


def measure_module():
    spec = importlib.util.spec_from_file_location("measure", HERE / "measure.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def run_measure(*args, containers=CONTAINERS, samples=SAMPLES):
    """Run measure.sh in a copy of the repository with the stand-in docker.
    Returns the result, the docker calls, memory.tsv and the README."""
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        repo = root / "repo"
        (repo / "scripts/proof/memory").mkdir(parents=True)
        for name in ("measure.sh", "measure.py"):
            shutil.copy(HERE / name, repo / "scripts/proof/memory" / name)
        shutil.copy(ROOT / "README.md", repo / "README.md")
        stub = root / "bin"
        stub.mkdir()
        (stub / "docker").write_text(f"#!{sys.executable}\n{STUB_DOCKER}")
        (stub / "docker").chmod(0o755)
        log, out = root / "calls.log", root / "out"
        log.write_text("")
        result = subprocess.run(
            ["bash", str(repo / "scripts/proof/memory/measure.sh"), *args],
            cwd=root,
            env={
                "PATH": f"{stub}:{os.environ['PATH']}",
                "STUB_LOG": str(log),
                "STUB_PS": json.dumps(containers),
                "STUB_STATS": json.dumps(samples),
                "STUB_COUNT": str(root / "count"),
                "PROOF_WORK": str(out),
                "MEMORY_SAMPLES": str(len(samples)),
                "MEMORY_INTERVAL": "0",
            },
            capture_output=True,
            text=True,
            timeout=30,
        )
        tsv = (out / "memory.tsv").read_text() if (out / "memory.tsv").exists() else ""
        return result, log.read_text(), tsv, (repo / "README.md").read_text()


def column(readme):
    """The cells of the column Measured use of the stack table, by service."""
    rows = {}
    for line in readme.split("| Measured use |", 1)[1].splitlines()[2:]:
        if not line.startswith("|"):
            break
        cells = [cell.strip() for cell in line.strip().strip("|").split("|")]
        rows[cells[0].strip("`")] = cells[4]
    return rows


class MeasureTests(unittest.TestCase):
    def test_it_keeps_the_highest_use_of_each_service_over_the_samples(self):
        result, calls, tsv, readme = run_measure()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(
            tsv.splitlines(),
            [
                "service\tmeasured_mib",
                "labs\t96.0",
                "seed\tstops when done",
                "signoz\t2150.4",
                "tumultd\t500.0",
            ],
        )
        self.assertIn("Measured use in all: 2.7 GB", result.stdout)
        # It reads Docker and changes nothing: no README without --readme.
        self.assertEqual(readme, (ROOT / "README.md").read_text())
        verbs = {line.split()[1] for line in calls.splitlines()}
        self.assertEqual(verbs, {"ps", "stats"})
        self.assertEqual(calls.count("docker stats"), len(SAMPLES))
        self.assertIn(
            "docker ps --all --filter label=com.docker.compose.project=tumult-demo",
            calls,
        )

    def test_readme_writes_the_column_and_the_total_and_nothing_else(self):
        result, _, _, readme = run_measure("--readme")
        self.assertEqual(result.returncode, 0, result.stderr)
        cells = column(readme)
        self.assertEqual(cells["tumultd"], "500 MB")
        self.assertEqual(cells["labs"], "96 MB")
        self.assertEqual(cells["signoz"], "2.1 GB")
        self.assertEqual(cells["seed"], "stops when done")
        self.assertEqual(cells["forecastd"], "not started")
        self.assertIn("Measured use in all: 2.7 GB.", " ".join(readme.split()))
        # Every other line of the README stays as it was.
        before = (ROOT / "README.md").read_text().splitlines()
        after = readme.splitlines()
        self.assertEqual(len(before), len(after))
        changed = [b for b, a in zip(before, after) if b != a]
        self.assertTrue(changed)
        for line in changed:
            self.assertTrue(
                line.startswith("| `") or line.startswith("Measured use in all:"),
                line,
            )

    def test_every_cell_it_writes_is_one_the_readme_test_takes(self):
        measure = measure_module()
        for value in (0.4, 96, 1023.4, 1024, 2150.4, "stops when done", "not started"):
            with self.subTest(value=value):
                self.assertRegex(measure.cell(value), rf"^(?:{measure.CELL.pattern})$")
        self.assertRegex("measured at release", rf"^(?:{measure.CELL.pattern})$")

    def test_it_reads_every_unit_docker_stats_prints(self):
        mib = measure_module().mib
        self.assertEqual(mib("512KiB / 768MiB"), 0.5)
        self.assertEqual(mib("1.5GiB / 4GiB"), 1536)
        self.assertEqual(mib("96MiB / 768MiB"), 96)
        self.assertEqual(mib("2048B / 1GiB"), 2048 / 1024 / 1024)
        self.assertEqual(round(mib("1.5MB / 1GB"), 3), round(1.5e6 / 1024 / 1024, 3))
        with self.assertRaises(ValueError):
            mib("-- / --")

    def test_with_no_container_of_the_stack_it_says_so_and_writes_nothing(self):
        result, calls, tsv, _ = run_measure("--readme", containers=[])
        self.assertEqual(result.returncode, 2)
        self.assertIn(
            "No container of the compose project tumult-demo. Start the stack "
            "with make demo, let it settle, then measure.",
            result.stderr,
        )
        self.assertEqual(tsv, "")
        self.assertNotIn("docker stats", calls)

    def test_a_service_that_ran_once_counts_as_stopped_not_as_zero(self):
        _, _, tsv, _ = run_measure(
            containers=[["c-seed", "seed", "exited"]], samples=[{}]
        )
        self.assertEqual(tsv.splitlines()[1:], ["seed\tstops when done"])


if __name__ == "__main__":
    unittest.main()

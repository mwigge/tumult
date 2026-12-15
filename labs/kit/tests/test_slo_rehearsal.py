"""The rehearsal of `tumult slo check` on the recorded journals of the labs
(scripts/proof/slo-check/check.py) covers each output a test of a lab reads,
says when a Tumult prints something else, and writes the new output with
--bless. These tests use a stand-in Tumult; the lead runs the script with
the Tumult of the tree."""

import importlib.util
import sys
from pathlib import Path

import pytest

REPO = Path(__file__).resolve().parents[3]
SCRIPT = REPO / "scripts/proof/slo-check/check.py"
# A stand-in of `tumult slo check`: it prints the file next to the journal
# named <journal>.said, and exits as the real command does for its result.
STAND_IN = """#!{python}
import pathlib, sys
said = pathlib.Path(sys.argv[5] + ".said").read_text()
print(said, end="")
raise SystemExit(0 if "Target met" in said else 1 if "Target missed" in said else 4)
"""


@pytest.fixture(scope="module")
def rehearsal():
    spec = importlib.util.spec_from_file_location("slo_rehearsal", SCRIPT)
    assert spec and spec.loader
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


def test_the_rehearsal_covers_each_recorded_output_of_a_lab(rehearsal):
    outputs = sorted(
        path.relative_to(REPO)
        for pattern in (
            "*-lab/tests/journals/*.slo-check.txt",
            "labs/kit/tests/slo-check/*.txt",
        )
        for path in REPO.glob(pattern)
    )
    pairs = rehearsal.pairs(REPO)
    assert sorted(pair.output.relative_to(REPO) for pair in pairs) == outputs
    for pair in pairs:
        assert pair.slo.is_file(), pair
        assert pair.journal.is_file(), pair


@pytest.fixture
def stand_in(tmp_path: Path) -> Path:
    binary = tmp_path / "tumult"
    binary.write_text(STAND_IN.format(python=sys.executable))
    binary.chmod(0o700)
    return binary


def one_pair(rehearsal, folder: Path, said: str, kept: str):
    journal = folder / "run.journal.toon"
    journal.write_text("status: completed\n")
    (folder / "run.journal.toon.said").write_text(said)
    output = folder / "run.slo-check.txt"
    output.write_text(kept)
    slo = folder / "checkout.slo.yaml"
    slo.write_text("id: lab-checkout-availability\n")
    return rehearsal.Pair(slo, journal, output)


def test_a_tumult_that_prints_the_same_passes(rehearsal, tmp_path, stand_in):
    pair = one_pair(
        rehearsal, tmp_path, "Target met by this run\n", "Target met by this run\n"
    )
    assert rehearsal.rehearse(str(stand_in), [pair], bless=False) == []


def test_a_tumult_that_prints_something_else_is_a_problem_and_bless_keeps_it(
    rehearsal, tmp_path, stand_in
):
    pair = one_pair(
        rehearsal, tmp_path, "Target missed by this run\n", "Target met by this run\n"
    )
    [problem] = rehearsal.rehearse(str(stand_in), [pair], bless=False)
    assert problem.startswith("run.slo-check.txt: tumult slo check prints")
    assert pair.output.read_text() == "Target met by this run\n"
    assert rehearsal.rehearse(str(stand_in), [pair], bless=True) == []
    assert pair.output.read_text() == "Target missed by this run\n"


def test_a_tumult_that_does_not_run_is_a_problem(rehearsal, tmp_path):
    pair = one_pair(rehearsal, tmp_path, "", "Target met by this run\n")
    [problem] = rehearsal.rehearse(str(tmp_path / "no-tumult"), [pair], bless=False)
    assert "did not run" in problem

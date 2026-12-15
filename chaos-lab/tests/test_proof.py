"""The live proof of the chaos lab (scripts/proof/chaos-lab) reads the line
of the SLO check of a run as the lab writes it. The proof itself needs a
running lab; these tests keep it in step with the lab without one."""

import asyncio
import importlib.util
import sys
from pathlib import Path

import pytest
from test_lessons import engine_at, fake_tumult, finished_run

from labkit.slo import slo_id

PROOF = Path(__file__).resolve().parents[2] / "scripts/proof/chaos-lab"


@pytest.fixture(scope="module")
def check():
    spec = importlib.util.spec_from_file_location(
        "chaos_proof_check", PROOF / "check.py"
    )
    assert spec and spec.loader
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


def test_the_proof_names_the_slo_of_the_lab(check):
    from agent.engine import SLO_FILE

    assert check.SLO == slo_id(SLO_FILE)


def test_the_proof_takes_the_slo_line_of_a_latency_run(check, tmp_path, monkeypatch):
    fake_tumult(monkeypatch)
    run = asyncio.run(finished_run(engine_at(tmp_path), "latency"))
    assert check.slo_line_problem(run, check.SLO, ("missed",)) is None
    assert "says missed, not met" in check.slo_line_problem(run, check.SLO, ("met",))
    assert "names lab-teaching-api-availability, not other" in (
        check.slo_line_problem(run, "other", ("missed",))
    )
    assert check.slo_line_problem({}, check.SLO, ("missed",)) == (
        "the run has no SLO check"
    )
    quiet = {"slo_check": {**run["slo_check"], "words": ""}}
    assert check.slo_line_problem(quiet, check.SLO, ("missed",)) == (
        "the SLO check says nothing in words"
    )

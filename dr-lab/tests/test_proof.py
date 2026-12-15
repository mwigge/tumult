"""The live proof of the DR lab (scripts/proof/dr-lab) reads the line of the
SLO check of each run as the lab writes it. The proof itself needs the
stack; these tests keep it in step with the lab without one."""

import asyncio
import importlib.util
import sys
from pathlib import Path

import pytest
from test_engine import LESSON_IDS, finished, make_lab, run_lessons

from drlab.engine import SLO_FILE
from labkit.slo import slo_id

PROOF = Path(__file__).resolve().parents[2] / "scripts/proof/dr-lab"


@pytest.fixture(scope="module")
def check():
    spec = importlib.util.spec_from_file_location("dr_proof_check", PROOF / "check.py")
    assert spec and spec.loader
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


def test_the_proof_names_the_slo_of_the_lab(check):
    assert check.SLO == slo_id(SLO_FILE)
    # A lesson of the lab loses the orders app on purpose: it may miss the
    # SLO, and a run with a probe of the orders app has events to judge.
    assert check.SLO_RESULTS == ("met", "missed")


def test_the_proof_takes_the_slo_line_of_a_run_of_the_lab(
    check, tmp_path, pair, orders_app, fake_tumult, pg_tools
):
    lab = make_lab(tmp_path, pair, orders_app, fake_tumult)

    async def switchover() -> dict:
        await lab.initialize()
        await run_lessons(lab, LESSON_IDS)
        started = await lab.start("switchover", choice=0)
        return await finished(lab, started["id"])

    run = asyncio.run(switchover())
    assert check.slo_line_problem(run, check.SLO, check.SLO_RESULTS) is None
    assert "says missed, not met" in check.slo_line_problem(run, check.SLO, ("met",))
    assert check.slo_line_problem({}, check.SLO, check.SLO_RESULTS) == (
        "the run has no SLO check"
    )

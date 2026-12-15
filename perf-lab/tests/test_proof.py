"""The live proof of the performance lab (scripts/proof/perf-lab) runs the
lessons as the lab has them, and reads the line of the SLO check of each run
as the lab writes it. The proof itself needs the stack; these tests keep it
in step with the lessons without one."""

import asyncio
import importlib.util
import json
import sys
from pathlib import Path

import pytest
from conftest import TOKEN, slo_check_of

from perflab.engine import SLO_ID, PerfLab, load_lessons

PROOF = Path(__file__).resolve().parents[2] / "scripts/proof/perf-lab"


@pytest.fixture(scope="module")
def check():
    spec = importlib.util.spec_from_file_location(
        "perf_proof_check", PROOF / "check.py"
    )
    assert spec and spec.loader
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


def test_the_proof_runs_each_lesson_that_runs_in_order(check):
    lessons = load_lessons().lessons
    assert list(check.LESSONS) == [item.id for item in lessons if item.kind == "run"]
    assert set(check.NATIVE) == set(check.LESSONS)
    assert check.NATIVE["slo"] == "deviated"


def test_the_proof_expects_the_slo_check_each_recorded_run_got(check):
    assert check.SLO == SLO_ID
    for lesson_id in check.LESSONS:
        assert slo_check_of(lesson_id)["result"] == check.SLO_RESULTS[lesson_id]
    assert check.SLO_RESULTS["slo"] == "missed"


@pytest.mark.parametrize("lesson_id", ["baseline", "slo"])
def test_the_proof_takes_the_slo_line_of_a_run_of_the_lab(
    check, tmp_path, shop, fake_tumult, lesson_id
):
    lab = PerfLab(
        data_dir=tmp_path / "data",
        shop_url=shop.url,
        control_token=TOKEN,
        tumult_bin=str(fake_tumult),
        oha_bin="/opt/oha/bin/oha",
    )

    async def run() -> dict:
        await lab.initialize()
        done(lab, check.LESSONS[: check.LESSONS.index(lesson_id)])
        started = await lab.start(lesson_id, choice=1)
        return await wait(lab, started["id"])

    record = asyncio.run(run())
    assert check.slo_check_problem(lesson_id, record) is None
    # A run whose line is another result, or no line, is a problem.
    other = {**record, "slo_check": {**record["slo_check"], "result": "met"}}
    assert "says met, not" in check.slo_check_problem(lesson_id, other)
    assert "no SLO check" in check.slo_check_problem(lesson_id, {})


def done(lab: PerfLab, lesson_ids) -> None:
    """Mark lessons done, as a completed run of each does."""
    for number, lesson_id in enumerate(lesson_ids):
        folder = lab.data_dir / f"{number:032x}"
        folder.mkdir()
        record = {
            "id": folder.name,
            "scenario_id": lesson_id,
            "status": "completed",
            "events": [],
            "started_at": "2026-12-15T00:00:00+00:00",
        }
        (folder / "run.json").write_text(json.dumps(record))
    lab._load()


async def wait(lab: PerfLab, run_id: str) -> dict:
    for _ in range(400):
        run = await lab.get(run_id)
        if run and run["status"] not in {"running", "stopping", "finalizing"}:
            return run
        await asyncio.sleep(0.05)
    raise AssertionError("the run did not end")

"""The live proof of the resilience lab (scripts/proof/resilience-lab) runs
the lessons as the lab has them: the same hooks, the same builds, the same
right answers and the same bound of the p95, a Reset of the same calls as
the lab table, and a stage for the slow third party after Payday failover
and before the other labs. The proof itself needs the stack; these tests
keep it in step with the lessons without one."""

import asyncio
import importlib.util
import re
import subprocess
import sys
from pathlib import Path

import pytest
from test_engine import make_lab, run_lesson

from labkit.table import load_table
from perflab.engine import SLO_ID
from reslab.engine import gameday_plan, load_lessons, not_allowed

REPO = Path(__file__).resolve().parents[2]
PROOF = REPO / "scripts/proof/resilience-lab"


@pytest.fixture(scope="module")
def check():
    spec = importlib.util.spec_from_file_location(
        "resilience_proof_check", PROOF / "check.py"
    )
    assert spec and spec.loader
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


@pytest.fixture(scope="module")
def manifest():
    return load_lessons()


def hook_events(lesson) -> list[str]:
    """The events the lab writes for the hooks of a lesson that all answer."""
    events = []
    for moment, hooks in (("Before", lesson.before), ("After", lesson.after)):
        for hook in hooks:
            status = 202 if hook.call == "/admin/build" else 200
            events.append(
                f"{moment} the run: {hook.target} answered {hook.call} with "
                f"HTTP {status}."
            )
    return events


def test_the_proof_runs_each_slow_third_party_lesson_as_the_lab_has_it(check, manifest):
    assert [lesson_id for lesson_id, *_ in check.SLOW_LESSONS] == [
        "slow-third-party",
        "timeout-and-fallback",
    ]
    for lesson_id, choice, build, paid in check.SLOW_LESSONS:
        lesson = manifest.lesson(lesson_id)
        assert lesson.predict.choices.index(lesson.predict.answer) == choice
        assert lesson.shop_build["build"] == build
        [step] = [item for item in lesson.checks if item.fact == check.PAID]
        assert step.value == paid
        assert hook_events(lesson) == check.SLOW_HOOKS


def test_the_proof_holds_the_fallback_run_to_the_bound_of_its_lesson(check, manifest):
    lesson = manifest.lesson("timeout-and-fallback")
    [bound] = [item for item in lesson.checks if item.fact == "load.latency_p95_ms"]
    assert check.FALLBACK_P95_MS == bound.value


def test_the_proof_expects_the_reset_calls_of_the_lab_table(check):
    table = load_table(REPO / "labs/labs.json")
    calls = table.lab("resilience").reset
    # The services that take the reset, then the checks of the apps.
    assert check.RESET == [call.service for call in calls if call.method == "POST"]
    assert check.CHECKS == [call.service for call in calls if call.method == "GET"]
    assert {"chaos-setup": "exited 0", "chaos-target": "healthy"}.items() <= (
        check.WANTED.items()
    )


def test_the_proof_runs_the_slow_third_party_after_payday_and_before_the_other_labs(
    check,
):
    assert "slow-third-party" in check.STAGES
    stages = re.findall(r"^check ([a-z-]+)", (PROOF / "proof.sh").read_text(), re.M)
    assert stages.index("lesson") < stages.index("slow-third-party")
    assert stages.index("slow-third-party") < stages.index("other-labs")


def test_the_proof_runs_the_gameday_after_the_slow_third_party(check):
    assert "gameday" in check.STAGES
    stages = re.findall(r"^check ([a-z-]+)", (PROOF / "proof.sh").read_text(), re.M)
    assert stages.index("slow-third-party") < stages.index("gameday")
    assert stages.index("gameday") < stages.index("other-labs")


def test_the_proof_runs_the_gameday_as_the_lab_has_it(check, manifest):
    lesson = manifest.lesson(check.GAMEDAY_LESSON)
    assert check.GAMEDAY_LESSON == "the-gameday"
    assert lesson.predict.choices.index(lesson.predict.answer) == check.GAMEDAY_CHOICE
    assert hook_events(lesson) == check.GAMEDAY_HOOKS
    assert check.GAMEDAY_RUNS == tuple(
        run["title"] for run in gameday_plan(lesson)["runs"]
    )
    forecast = lesson.forecast[check.GAMEDAY_CHOICE]
    assert check.FORECAST_RTO_S == forecast.expected_recovery_s
    assert check.LESSON_COUNT == len(manifest.lessons)
    checks = [item for item in lesson.checks if item.fact == "gameday.score"]
    assert [item.value for item in checks] == [check.BAR]


def test_the_proof_reads_the_evidence_after_the_gameday_and_before_the_other_labs(
    check,
):
    assert "evidence" in check.STAGES
    stages = re.findall(r"^check ([a-z-]+)", (PROOF / "proof.sh").read_text(), re.M)
    assert stages.index("gameday") < stages.index("evidence")
    assert stages.index("evidence") < stages.index("other-labs")


def test_the_proof_answers_read_the_evidence_as_its_manifest_has_it(check, manifest):
    lesson = manifest.lesson(check.EVIDENCE_LESSON)
    assert lesson.kind == "read"
    assert lesson.order == len(manifest.lessons) - 1
    assert check.right_answers(REPO) == {
        question.id: question.choices.index(question.answer)
        for question in lesson.questions
    }
    # Each question has a check of its answer in Krönika.
    assert set(check.EVIDENCE_CHECKS) == {question.id for question in lesson.questions}


def test_the_proof_names_the_slo_of_the_shop_and_what_each_lesson_does_to_it(check):
    assert check.SLO == SLO_ID
    # The failover fails checkouts; a slow third party may or may not; a
    # GameDay holds many runs, so the lab says where to read each.
    assert check.SLO_RESULTS == {
        "payday-failover": ("missed",),
        "slow-third-party": ("met", "missed"),
        "timeout-and-fallback": ("met", "missed"),
        "the-gameday": (None,),
        "budget-to-evidence": ("met",),
    }


def test_the_proof_takes_the_slo_line_of_a_run_of_the_lab(
    check, tmp_path, shop, pair, orders_app, fake_tumult, payment
):
    lab = make_lab(tmp_path, shop, pair, orders_app, fake_tumult, payment)
    run = asyncio.run(run_lesson(lab))
    results = check.SLO_RESULTS["payday-failover"]
    assert check.slo_line_problem(run, check.SLO, results) is None
    assert "says missed, not met" in check.slo_line_problem(run, check.SLO, ("met",))
    assert check.slo_line_problem({}, check.SLO, results) == "the run has no SLO check"


def test_the_browser_part_reads_the_lessons_and_the_answers_from_the_manifest():
    browser = (PROOF / "browser.py").read_text()
    assert "resilience-lab/reslab/lessons.json" in browser
    counted = '.lesson-card")).to_have_count('
    assert browser.count(counted) == 2
    assert browser.count(counted + "len(LESSONS))") == 2


def test_the_proof_starts_in_a_python_that_has_only_its_own_path():
    # The lead runs check.py with the python of the host, not under pytest,
    # so it must find every lab package it imports on its own, with the
    # standard library alone.
    # The python of the host has no FastAPI or pydantic: block them here.
    host = (
        "import runpy, sys; "
        "sys.modules.update(fastapi=None, pydantic=None, yaml=None); "
        f"sys.argv = [{str(PROOF / 'check.py')!r}, '--help']; "
        "runpy.run_path(sys.argv[0], run_name='__main__')"
    )
    done = subprocess.run(
        [sys.executable, "-I", "-c", host],
        capture_output=True,
        text=True,
        timeout=60,
    )
    assert done.returncode == 0, done.stderr[-800:]


def test_the_proof_runs_from_budget_to_evidence_as_the_lab_has_it(check, manifest):
    lesson = manifest.lesson(check.BUDGET_LESSON)
    assert [item.id for item in manifest.lessons].index(lesson.id) == (
        check.BUDGET_PLACE
    )
    assert len(lesson.checks) == check.BUDGET_CHECKS
    small = lesson.tests[check.BUDGET_SMALL]
    heavy = lesson.tests[check.BUDGET_HEAVY]
    assert small.experiment == lesson.experiment_file
    assert "none" in small.bands and "none" not in heavy.bands
    title = small.experiment.read_text().splitlines()[0]
    assert title == f"title: {check.BUDGET_TITLE}"
    assert lesson.predict.choices.index(lesson.predict.answer) == check.BUDGET_SMALL
    assert hook_events(lesson) == check.SLOW_HOOKS
    setup = (REPO / "docker/docker-compose.labs.yml").read_text()
    for slo_id in check.LAB_SLOS:
        assert any(
            f"id: {slo_id}" in path.read_text()
            for path in REPO.glob("*/*/slos/*.slo.yaml")
        )
    assert setup.count(":/lab-slos/") == len(check.LAB_SLOS)


def test_the_proof_runs_the_budget_after_the_evidence_and_before_the_other_labs(
    check,
):
    assert "budget" in check.STAGES
    stages = re.findall(r"^check ([a-z-]+)", (PROOF / "proof.sh").read_text(), re.M)
    assert stages.index("evidence") < stages.index("budget")
    assert stages.index("budget") < stages.index("other-labs")


# From budget to evidence in the stack: lab-setup sends 14 days of made-up
# traffic of the shop, so Krönika gives the SLO of the checkout the band care.
CARE = (
    "40.48 % of the error budget is left, under 50 %: test with care, with a "
    "small blast radius and off peak."
)


class Stack:
    """The stack as a stage of the proof sees it: Krönika answers `advice`
    for the SLO of the checkout, and the lab answers `started` to a run."""

    kronika = "http://127.0.0.1:1"

    def __init__(self, advice: dict, started: tuple[int, dict] = (202, {})):
        self.advice = advice
        self.started = started
        self.lines: list[tuple[bool, str]] = []
        self.asked: list[tuple[str, dict | None]] = []

    def line(self, ok: bool, text: str) -> bool:
        self.lines.append((ok, text))
        return ok

    def request(self, url: str, token: str | None = None) -> tuple[int, dict]:
        self.asked.append((url, None))
        return 200, {"slo": {"test_advice": self.advice}}

    def lab(self, path: str, body: dict | None = None) -> tuple[int, dict]:
        self.asked.append((path, body))
        return self.started


@pytest.mark.parametrize("band,holds", [("care", True), ("room", False), (None, False)])
def test_the_proof_holds_only_when_krönika_reads_care_for_the_checkout(
    check, band, holds
):
    advice = {"band": band, "reason": CARE}
    stack = Stack(advice)
    assert check.advice_now(stack, "a-token") == advice
    assert [ok for ok, _ in stack.lines] == [holds]


def test_in_care_the_proof_asks_for_the_heavy_test_and_reads_why_the_lab_refuses(
    check, manifest
):
    lesson = manifest.lesson(check.BUDGET_LESSON)
    advice = {"band": "care", "reason": CARE, "read": True}
    refused = not_allowed(SLO_ID, advice, lesson.tests[check.BUDGET_HEAVY])
    stack = Stack(advice, (400, {"detail": refused}))
    tests = check.manifest_lesson(REPO, check.BUDGET_LESSON)["tests"]
    check.check_refused(stack, advice, tests)
    assert stack.asked == [
        (f"/api/lessons/{check.BUDGET_LESSON}/runs", {"choice": check.BUDGET_HEAVY})
    ]
    assert [ok for ok, _ in stack.lines] == [True]


def test_a_band_that_allows_the_heavy_test_fails_the_proof_and_starts_nothing(
    check,
):
    stack = Stack({"band": "room", "reason": "room"})
    tests = check.manifest_lesson(REPO, check.BUDGET_LESSON)["tests"]
    check.check_refused(stack, {"band": "room", "reason": "room"}, tests)
    assert stack.asked == []
    assert stack.lines == [
        (
            False,
            "budget: the band room allows the heavy test, so the lab cannot "
            "refuse it",
        )
    ]


def lab_row(evidence: dict) -> dict:
    """The row dora.art25.1 of the DORA view of the lab with `evidence` for
    Checkout, as GET /api/dora/25 gives it."""
    return {
        "id": "dora.art25.1",
        "entities": [
            {"entity_id": "lab-0002", "evidence": []},
            {"entity_id": "lab-0001", "evidence": [evidence]},
        ],
    }


def evidence_row(band: str | None) -> dict:
    """The evidence of the run `a-run` of the small test, as
    tumult-compliance/src/dora/report.rs writes it, citing the SLO of the
    checkout with the band `band` at the start of the run."""
    return {
        "evidence_id": "a-run",
        "source": "run",
        "kind": "performance",
        "exercise_type": None,
        "experiment": "lab resilience the small test of the checkout",
        "at_ns": 1796896800000000000,
        "age_days": 0.0,
        "outcome": "passed",
        "phi": 1.0,
        "o": 1.0,
        "s": 1.0,
        "v": 1.0,
        "slos": [
            {
                "slo_id": SLO_ID,
                "name": "Checkouts of the lab shop work",
                "band_at_start": band,
                "budget_burned": 0.0,
            }
        ],
    }


def test_the_proof_reads_the_slo_the_evidence_of_the_run_cites(check):
    evidence = evidence_row(None)
    cost = evidence["slos"][0]
    assert check.cited_slo(lab_row(evidence), "a-run") == cost
    assert check.cited_slo(lab_row(evidence), "another-run") == {}
    evidence.pop("slos")
    assert check.cited_slo(lab_row(evidence), "a-run") == {}


class Dora(Stack):
    """The stack whose DORA view of the lab answers the row `row`."""

    def __init__(self, row: dict):
        super().__init__({})
        self.row = row

    def request(self, url: str, token: str | None = None) -> tuple[int, dict]:
        self.asked.append((url, None))
        return 200, {"requirements": [self.row]}


@pytest.mark.parametrize("band,holds", [("care", True), (None, False), ("room", False)])
def test_the_proof_holds_only_when_art_25_cites_the_run_with_the_band_care_at_its_start(
    check, band, holds
):
    # tumult run in the lab reads the band from Krönika before its first
    # step, so its journal keeps care and Art. 25 cites it.
    stack = Dora(lab_row(evidence_row(band)))
    check.check_slo_cited(stack, "a-token", "a-run")
    assert [ok for ok, _ in stack.lines] == [True, holds]

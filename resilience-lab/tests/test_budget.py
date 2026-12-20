"""The sixth lesson, From budget to evidence: the learner reads the test
advice of the SLO of the checkout in Krönika, picks the test it allows, and
runs it. The lab reads the same advice when the run starts and starts no
test the advice does not allow. Each test names the SLO, so its journal
keeps what it cost, and the checks read it with the test advice of the
check of the run (tests/journals, see conftest)."""

import asyncio
import json
import re
import uuid
from pathlib import Path

import pytest
from conftest import BUDGET_HEAVY, BUDGET_SMALL, Server, journal_of
from test_engine import finished, make_lab
from test_lessons import broken, experiment_text, org_function

from labkit import journal_reader
from labkit.journal import check_results, journal_facts
from labkit.kronika import Kronika
from labkit.slo import check_facts, read_check
from perflab.engine import SLO_FILE as SHOP_SLO
from reslab.engine import (
    ADVICE_BANDS,
    AdvisedTest,
    lesson_plan,
    load_lessons,
    not_allowed,
)

LESSON = "budget-to-evidence"
LESSON_PLACE = 5
SLO = "lab-checkout-availability"
HEAVY, SMALL = 0, 1
NO_EVENT = "The window holds no event yet, so its error budget cannot be read."
CARE = (
    "40 % of the error budget is left, under 50 %: test with care, with a small "
    "blast radius and off peak."
)
ROOM = (
    "80 % of the error budget is left and the burn rate is 0.5: chaos and load "
    "tests on this SLI are affordable."
)
TOKEN = "kro_lab_runner_token_of_the_budget_tests"
# The values the lab fills in for a test of the lesson.
PAYMENT_VALUES = {"python", "helper", "checkout", "payment", "shop"}


@pytest.fixture(scope="module")
def manifest():
    return load_lessons()


@pytest.fixture(scope="module")
def lesson(manifest):
    return manifest.lesson(LESSON)


def toon(path: Path) -> dict:
    return journal_reader.read_toon(path.read_text())


def test_the_sixth_lesson_follows_read_the_evidence_and_offers_two_tests(lesson):
    assert (lesson.order, lesson.kind, lesson.requires) == (
        6,
        "run",
        ["read-the-evidence"],
    )
    assert lesson.title == "From budget to evidence"
    assert lesson.slo == "shop"
    assert lesson.slo_file == SHOP_SLO
    assert [test.experiment.name for test in lesson.tests] == [
        "budget-heavy.toon",
        "budget-small.toon",
    ]
    assert lesson.experiment_file == lesson.tests[SMALL].experiment
    assert len(lesson.predict.choices) == len(lesson.tests)
    # The small test is allowed in every band, so it is never a wrong pick.
    assert lesson.predict.choices.index(lesson.predict.answer) == SMALL


def test_the_heavy_test_injects_a_fault_under_load_and_room_alone_allows_it(lesson):
    heavy = lesson.tests[HEAVY]
    assert heavy.bands == ["room"]
    experiment = toon(heavy.experiment)
    assert experiment["kind"] == "chaos"
    assert experiment["load"]["vus"] == 4
    steps = [step["name"] for step in experiment["method"]]
    assert "slow-payments" in steps
    assert experiment["regulatory"]["scenarios"] == ["third_party_failure"]


def test_the_small_test_injects_no_fault_and_every_band_allows_it(lesson):
    small = lesson.tests[SMALL]
    assert small.bands == list(ADVICE_BANDS)
    experiment = toon(small.experiment)
    assert experiment["kind"] == "performance"
    assert experiment["load"]["vus"] == 1
    assert experiment["rollbacks"] == []
    steps = [
        (
            "hold"
            if step["provider"].get("plugin") == "tumult-hold"
            else step["provider"]["arguments"][1]
        )
        for step in experiment["method"]
    ]
    assert steps == ["hold", "paid"]
    assert "scenarios" not in experiment["regulatory"]


@pytest.mark.parametrize("place", [HEAVY, SMALL])
def test_each_test_names_the_slo_of_the_checkout_and_art_25(lesson, place):
    experiment = toon(lesson.tests[place].experiment)
    assert experiment["title"].startswith("lab resilience the ")
    assert experiment["target"] == {
        "system": "shop",
        "technology": "http",
        "environment": "lab",
        "criticality": org_function("lab-0001")["tier"],
    }
    named = [(item["id"], item.get("slo")) for item in experiment["nfr"]]
    assert ("checkouts-work", SLO) in named
    checkouts = next(item for item in experiment["nfr"] if item.get("slo"))
    # Each sample of the probe checkout is one event of the SLO.
    assert checkouts["metric"] == "probe.checkout.error_rate"
    requirements = [item["id"] for item in experiment["regulatory"]["requirements"]]
    assert "dora.art25.1" in requirements
    text = lesson.tests[place].experiment.read_text()
    assert set(re.findall(r"\$\{(\w+)\}", text)) <= PAYMENT_VALUES


def test_both_tests_end_the_fault_first_and_put_the_shop_back_after(lesson):
    before = [(hook.target, hook.call, hook.body) for hook in lesson.before]
    after = [(hook.target, hook.call, hook.body) for hook in lesson.after]
    assert before == [
        ("chaos-target", "/reset", {}),
        ("shop", "/admin/build", {"build": "1.5.0", "downstream": "payment"}),
    ]
    assert after == [
        ("shop", "/admin/build", {"build": "1.0.0"}),
        ("chaos-target", "/reset", {}),
    ]


def test_the_plan_of_the_lesson_shows_each_test_with_the_bands_that_allow_it(
    lesson,
):
    plan = lesson_plan(lesson)
    assert (plan["kind"], plan["users"], plan["seconds"]) == ("performance", 1, 20)
    assert [
        (test["kind"], test["users"], test["seconds"], test["bands"])
        for test in plan["tests"]
    ] == [
        ("chaos", 4, 30, ["room"]),
        ("performance", 1, 20, list(ADVICE_BANDS)),
    ]
    assert plan["slo"]["id"] == SLO


@pytest.mark.parametrize(
    "journal", [BUDGET_SMALL, BUDGET_HEAVY], ids=["small", "heavy"]
)
def test_each_check_passes_on_the_journal_of_each_test(lesson, journal):
    facts = facts_of(journal)
    results = check_results(lesson, facts)
    assert [check["fact"] for check in results if not check["passed"]] == []
    # The run alone left the budget in room: the check says why.
    assert facts["slo_check.band"] == "room"
    assert facts[f"slo.{SLO}.valid_events"] >= 10


def facts_of(journal: Path) -> dict:
    """The facts of a recorded journal of a test, with its SLO check."""
    output = journal.with_name(journal.name.replace(".journal.toon", ".slo-check.txt"))
    return journal_facts(journal) | check_facts(
        read_check(SHOP_SLO, 0, output.read_text(), "")
    )


@pytest.mark.parametrize(
    "fact,value",
    [
        ("slo_check.band", "freeze"),
        ("objectives.checkouts-work", "breached"),
        (f"slo.{SLO}.budget_burned", 0.2),
    ],
)
def test_a_test_that_spends_the_budget_fails_the_check_that_says_so(
    lesson, fact, value
):
    facts = facts_of(BUDGET_SMALL) | {fact: value}
    failed = [c["fact"] for c in check_results(lesson, facts) if not c["passed"]]
    assert failed == [fact]


def copy_of_small(folder: Path) -> str:
    """A copy of the small test next to it, which no test of the lesson names."""
    small = folder / "experiments/budget-small.toon"
    (folder / "experiments/budget-copy.toon").write_text(small.read_text())
    return "experiments/budget-copy.toon"


@pytest.mark.parametrize(
    "field,words,change",
    [
        (
            f"lessons[{LESSON_PLACE}].tests",
            "a lesson of the test advice has one test for each choice of its question",
            lambda lesson, folder: lesson["tests"].pop(0),
        ),
        (
            f"lessons[{LESSON_PLACE}].experiment",
            "the experiment of the lesson is one of its tests",
            lambda lesson, folder: lesson.update(experiment=copy_of_small(folder)),
        ),
        (
            f"lessons[{LESSON_PLACE}].slo",
            "a lesson of the test advice reads the advice of an SLO",
            lambda lesson, folder: lesson.pop("slo"),
        ),
        (
            f"lessons[{LESSON_PLACE}].tests[0].experiment",
            "the SLO file names the SLO lab-checkout-availability, and no "
            "objective of the experiment names it (none)",
            lambda lesson, folder: experiment_text(
                folder,
                "    slo: lab-checkout-availability\n",
                "",
                "budget-heavy",
            ),
        ),
        (
            f"lessons[{LESSON_PLACE}].tests[0].experiment",
            "tests the shop, target.system shop",
            lambda lesson, folder: experiment_text(
                folder, "kind: chaos\n", "kind: security\n", "budget-heavy"
            ),
        ),
        (
            f"lessons[{LESSON_PLACE}].tests[1].experiment",
            "there is no file experiments/none.toon next to the manifest",
            lambda lesson, folder: lesson["tests"][1].update(
                experiment="experiments/none.toon"
            ),
        ),
        (
            f"lessons[{LESSON_PLACE}].tests[0].bands[0]",
            "use room, care, protect, freeze, none",
            lambda lesson, folder: lesson["tests"][0].update(bands=["hot"]),
        ),
        (
            f"lessons[{LESSON_PLACE}].tests[1].bands[1]",
            "room is already named above",
            lambda lesson, folder: lesson["tests"][1].update(bands=["room", "room"]),
        ),
    ],
    ids=[
        "a-choice-with-no-test",
        "experiment-of-no-test",
        "no-slo",
        "a-test-of-no-slo",
        "a-test-of-another-kind",
        "a-test-of-no-file",
        "a-band-tumult-has-not",
        "a-band-twice",
    ],
)
def test_a_broken_lesson_of_the_advice_stops_the_lab_and_names_the_field(
    tmp_path, field, words, change
):
    refused = broken(tmp_path, change, index=LESSON_PLACE)
    assert field in refused.fields
    assert words in str(refused)


@pytest.mark.parametrize(
    "index,field,words",
    [
        (4, "tests", "a read lesson runs nothing, so it has no tests"),
        (3, "tests", "a GameDay lesson runs its GameDay, so it has no tests"),
    ],
    ids=["read", "gameday"],
)
def test_only_a_run_lesson_of_one_experiment_has_tests(tmp_path, index, field, words):
    def tests(lesson: dict, folder: Path) -> None:
        lesson["tests"] = [
            {"experiment": "experiments/budget-small.toon", "bands": ["room"]}
        ]

    refused = broken(tmp_path, tests, index=index)
    assert f"lessons[{index}].{field}" in refused.fields
    assert words in str(refused)


# The run of the lesson.


class StubKronika:
    """Krönika as the lab asks it: the page of the SLO of the checkout, with
    the test advice of its window, and no run."""

    def __init__(self, band: str | None, reason: str) -> None:
        self.band, self.reason = band, reason
        self.server = Server(self._answer)

    def _answer(self, handler, body):
        if handler.path != f"/api/slos/{SLO}":
            return 404, {"error": "not found"}
        advice = {"band": self.band, "reason": self.reason}
        return 200, {"slo": {"id": SLO, "test_advice": advice}, "versions": []}

    def asked(self) -> list[str]:
        return [path for method, path, body in self.server.seen]

    def close(self) -> None:
        self.server.close()


def lessons_done(data_dir: Path) -> None:
    """The lessons before, done: a completed run of each run lesson, and
    the right answers of Read the evidence, as the lab keeps them."""
    for place, lesson in enumerate(
        ["payday-failover", "slow-third-party", "timeout-and-fallback", "the-gameday"]
    ):
        run_id = uuid.uuid4().hex
        folder = data_dir / run_id
        folder.mkdir(parents=True)
        record = {
            "id": run_id,
            "scenario_id": lesson,
            "status": "completed",
            "events": [],
            "started_at": f"2026-12-15T10:0{place}:00+00:00",
        }
        (folder / "run.json").write_text(json.dumps(record))
    answers = {"read-the-evidence": "2026-12-15T10:05:00+00:00"}
    (data_dir / "answers.json").write_text(json.dumps(answers))


def lab_in_stack(tmp_path, shop, pair, orders_app, fake_tumult, payment, kronika):
    lessons_done(tmp_path / "data")
    token = tmp_path / "lab-runner.token"
    token.write_text(TOKEN + "\n")
    at = Kronika(kronika.server.url, token, "http://localhost:1")
    return make_lab(tmp_path, shop, pair, orders_app, fake_tumult, payment, kronika=at)


async def run_pick(lab, choice: int) -> dict:
    await lab.initialize()
    started = await lab.start(LESSON, choice=choice)
    return await finished(lab, started["id"])


@pytest.fixture
def lab(tmp_path, shop, pair, orders_app, fake_tumult, payment):
    return make_lab(tmp_path, shop, pair, orders_app, fake_tumult, payment)


@pytest.fixture
def no_band():
    stub = StubKronika(None, NO_EVENT)
    yield stub
    stub.close()


@pytest.fixture
def room():
    stub = StubKronika("room", ROOM)
    yield stub
    stub.close()


def test_with_no_band_the_lab_runs_the_small_test_and_keeps_the_advice(
    tmp_path, shop, pair, orders_app, fake_tumult, payment, no_band
):
    lab = lab_in_stack(tmp_path, shop, pair, orders_app, fake_tumult, payment, no_band)
    run = asyncio.run(run_pick(lab, SMALL))
    assert run["status"] == "completed", run["explanation"]
    assert run["advice"] == {"band": None, "reason": NO_EVENT, "read": True}
    assert f"/api/slos/{SLO}" in no_band.asked()
    folder = lab.data_dir / run["id"]
    experiment = journal_reader.read_toon((folder / "experiment.toon").read_text())
    assert experiment["title"] == "lab resilience the small test of the checkout"
    assert "${" not in (folder / "experiment.toon").read_text()
    args = json.loads((folder / "args").read_text())
    assert args[args.index("--slo") + 1] == str(SHOP_SLO)
    assert (run["kind"], run["users"], run["seconds"]) == ("performance", 1, 20)
    assert run["slo_check"]["band"] == "room"
    assert run["prediction"]["right"] is True
    assert run["explanation"] == (
        "Every check of the lesson passed. Read what the run cost the SLO and "
        "the test advice of its check. Then open the DORA view of Tumult "
        "Learning Lab and find the run under Art. 25."
    )
    assert run["events"][0]["message"] == (
        "Starting the lesson From budget to evidence: 1 user on the checkout "
        "for 20 seconds on build 1.5.0, with no fault. Krönika gives no band: "
        f"{NO_EVENT} You predicted: The small test: 1 user for 20 seconds, with "
        "no fault."
    )


def test_a_test_the_advice_does_not_allow_is_not_started_and_the_lab_says_why(
    tmp_path, shop, pair, orders_app, fake_tumult, payment, no_band
):
    lab = lab_in_stack(tmp_path, shop, pair, orders_app, fake_tumult, payment, no_band)
    asyncio.run(lab.initialize())
    with pytest.raises(ValueError) as refused:
        asyncio.run(lab.start(LESSON, choice=HEAVY))
    assert str(refused.value) == (
        f"The test advice of the SLO {SLO} does not allow this test now. Krönika "
        f"gives no band: {NO_EVENT} This test runs only in room. Pick a test the "
        "advice allows."
    )
    assert not (fake_tumult.parent / "args").exists()
    assert lab.slot.holder is None
    assert shop.builds() == []


def test_in_care_the_heavy_test_is_not_started(
    tmp_path, shop, pair, orders_app, fake_tumult, payment
):
    care = StubKronika("care", CARE)
    try:
        lab = lab_in_stack(tmp_path, shop, pair, orders_app, fake_tumult, payment, care)
        asyncio.run(lab.initialize())
        with pytest.raises(ValueError, match="Krönika gives the band care: 40 %"):
            asyncio.run(lab.start(LESSON, choice=HEAVY))
    finally:
        care.close()


def test_in_room_the_heavy_test_runs_with_its_fault(
    tmp_path, shop, pair, orders_app, fake_tumult, payment, room
):
    lab = lab_in_stack(tmp_path, shop, pair, orders_app, fake_tumult, payment, room)
    run = asyncio.run(run_pick(lab, HEAVY))
    assert run["status"] == "completed", run["explanation"]
    assert run["advice"]["band"] == "room"
    folder = lab.data_dir / run["id"]
    experiment = journal_reader.read_toon((folder / "experiment.toon").read_text())
    assert experiment["title"] == "lab resilience the heavy test of the checkout"
    assert (run["kind"], run["users"]) == ("chaos", 4)
    # Room allows the heavy test, so the pick was right.
    assert run["prediction"]["right"] is True
    assert "while the payment provider gets slow" in run["events"][0]["message"]


def test_a_lab_alone_reads_no_advice_so_only_the_small_test_starts(
    tmp_path, shop, pair, orders_app, fake_tumult, payment
):
    lessons_done(tmp_path / "data")
    lab = make_lab(tmp_path, shop, pair, orders_app, fake_tumult, payment)
    asyncio.run(lab.initialize())
    with pytest.raises(ValueError, match="The lab cannot read the advice: The lab"):
        asyncio.run(lab.start(LESSON, choice=HEAVY))
    run = asyncio.run(run_pick(lab, SMALL))
    assert run["status"] == "completed", run["explanation"]
    assert run["advice"]["read"] is False


def test_the_lesson_runs_only_with_a_pick(
    tmp_path, shop, pair, orders_app, fake_tumult, payment, no_band
):
    lab = lab_in_stack(tmp_path, shop, pair, orders_app, fake_tumult, payment, no_band)
    asyncio.run(lab.initialize())
    with pytest.raises(ValueError, match="Pick a test first"):
        asyncio.run(lab.start(LESSON, choice=None))


def test_the_lesson_waits_for_read_the_evidence(lab):
    asyncio.run(lab.initialize())
    with pytest.raises(RuntimeError, match="Read the evidence"):
        asyncio.run(lab.start(LESSON, choice=SMALL))


def test_a_small_test_that_failed_checkouts_fails_the_lesson_and_says_which(
    tmp_path, shop, pair, orders_app, fake_tumult, payment, no_band
):
    text = BUDGET_SMALL.read_text()
    old = '"checkouts-work",error_rate,probe.checkout.error_rate,lte,0.005,0,met,'
    assert text.count(old) == 1
    journal_of(fake_tumult, text.replace(old, old.replace(",met,", ",breached,")))
    lab = lab_in_stack(tmp_path, shop, pair, orders_app, fake_tumult, payment, no_band)
    run = asyncio.run(run_pick(lab, SMALL))
    assert run["status"] == "failed"
    assert "objectives.checkouts-work" in run["explanation"]


def test_in_the_stack_the_lesson_links_the_slo_page_and_the_dora_view(
    tmp_path, shop, pair, orders_app, fake_tumult, payment, no_band
):
    lab = lab_in_stack(tmp_path, shop, pair, orders_app, fake_tumult, payment, no_band)
    scenario = next(item for item in lab.scenarios() if item["id"] == LESSON)
    assert scenario["slo_url"] == f"http://localhost:1/slos/{SLO}"
    assert scenario["dora_url"] == (
        "http://localhost:1/scores?view=dora&lei=TMLT00LEARNLAB000165"
    )
    assert [test["bands"] for test in scenario["tests"]] == [
        ["room"],
        list(ADVICE_BANDS),
    ]
    assert "answer" not in json.dumps(scenario["predict"])
    alone = make_lab(tmp_path / "alone", shop, pair, orders_app, fake_tumult, payment)
    scenario = next(item for item in alone.scenarios() if item["id"] == LESSON)
    assert (scenario["slo_url"], scenario["dora_url"]) == (None, None)


@pytest.mark.parametrize(
    "bands,words",
    [
        (["room"], "This test runs only in room."),
        (["room", "care"], "This test runs only in room or care."),
        (
            ["care", "protect", "none"],
            "This test runs only in care, protect or no band.",
        ),
    ],
)
def test_the_lab_names_each_band_a_test_runs_in(lesson, bands, words):
    test = AdvisedTest.model_validate(
        {"experiment": "experiments/budget-small.toon", "bands": bands},
        context={"folder": lesson.experiment_file.parents[1]},
    )
    advice = {"band": "freeze", "reason": "The error budget is spent.", "read": True}
    said = not_allowed(SLO, advice, test)
    assert said.endswith(f"{words} Pick a test the advice allows.")
    assert "Krönika gives the band freeze: The error budget is spent." in said

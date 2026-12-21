"""The lesson The GameDay: the GameDay file and its two runs, the run sheet
they hold, the forecast saved as the estimate block of the failover, and
the checks, judged on the journal of a GameDay (tests/journals, see
conftest)."""

import json
import re
from pathlib import Path

import pytest
from conftest import GAMEDAY
from test_lessons import broken, copy_lab

from drlab.engine import fill_values
from labkit import journal_reader
from labkit.journal import check_results, journal_facts
from labkit.manifest import ManifestError, gameday_files
from reslab.engine import LESSONS, gameday_plan, lesson_plan, load_lessons

FOLDER = LESSONS.parent / "experiments"
LESSON = "the-gameday"
# The values the lab fills in for the files of the GameDay.
DAY_VALUES = {
    "checkout",
    "shop",
    "orders",
    "payment",
    "pg_primary",
    "ledger",
}


@pytest.fixture(scope="module")
def manifest():
    return load_lessons()


@pytest.fixture(scope="module")
def lesson(manifest):
    return manifest.lesson(LESSON)


def read(path: Path) -> dict:
    return journal_reader.read_toon(path.read_text())


@pytest.fixture(scope="module")
def day(lesson):
    return read(lesson.experiment_file)


@pytest.fixture(scope="module")
def runs(lesson):
    return [read(path) for path in gameday_files(lesson.experiment_file)]


def test_the_gameday_is_the_last_lesson_that_runs_before_the_evidence_is_read(
    manifest, lesson
):
    run = [item.id for item in manifest.lessons if item.kind == "run"]
    assert run[-2] == LESSON
    # Read the evidence comes after it, and runs nothing; From budget to
    # evidence follows that.
    assert manifest.lesson("read-the-evidence").requires == [LESSON]
    assert run[-1] == "budget-to-evidence"
    assert (lesson.order, lesson.requires) == (4, ["timeout-and-fallback"])
    assert lesson.title == "The GameDay"
    assert lesson.timeout_s == 360
    assert lesson.slo is None


def test_the_gameday_runs_the_fallback_then_the_failover_under_one_shared_load(
    lesson, day, runs
):
    assert gameday_files(lesson.experiment_file) == (
        (FOLDER / "gameday-fallback.toon").resolve(),
        (FOLDER / "gameday-payday.toon").resolve(),
    )
    assert day["title"] == "lab resilience the GameDay"
    assert day["load"] == {
        "tool": "oha",
        "script": "${checkout}",
        "vus": 4,
        "duration_s": 100,
        "profile": {"type": "soak", "sample_interval_s": 2},
    }
    assert [(run["kind"], run["target"]["environment"]) for run in runs] == [
        ("chaos", "lab"),
        ("dr", "lab"),
    ]
    # No run has a load of its own: the shared load is the GameDay's.
    assert [run.get("load") for run in runs] == [None, None]
    # Each run first has the shop call what it tests, then waits until the
    # shop runs that build and calls it.
    first = [
        [
            (step["provider"]["function"], step["provider"]["arguments"])
            for step in run["method"][:2]
        ]
        for run in runs
    ]
    assert first == [
        [
            ("send", shop_build("1.5.0", "payment")),
            ("wait_until", shop_runs("1.5.0", "payment")),
        ],
        [
            ("send", shop_build("1.0.0", True)),
            ("wait_until", shop_runs("1.0.0", "downstream")),
        ],
    ]
    assert day["scoring"] == {
        "pass_threshold": 1,
        "mttr_target_s": 30,
        "recovery_required": False,
    }


def shop_build(build: str, downstream: object) -> dict:
    """The arguments of the step that sets the build of the shop."""
    return {
        "url": "${shop}/admin/build",
        "headers": {"authorization": "Bearer ${secrets.lab.control_token}"},
        "json": {"build": build, "downstream": downstream},
        "timeout_s": 3,
    }


def shop_runs(build: str, calls: str) -> dict:
    """The arguments of the step that waits until the shop runs `build` and
    its health names what it `calls`."""
    return {
        "url": "${shop}/health",
        "json_pointer": "/build",
        "json_equals": build,
        # The block it calls is the only one after the faults, and the
        # body ends with it: the other block is not there.
        "body_regex": (
            r'"faults":\s*\[[^\]]*\],\s*"' + calls + r'":\s*\{[^{}]*\}\}\s*$'
        ),
        "interval_s": 0.5,
        "deadline_s": 20,
        "timeout_s": 3,
    }


def steps_of(experiment: dict) -> list[tuple[str, list]]:
    return [
        (step["name"], step["provider"].get("arguments"))
        for step in experiment["method"]
    ]


def test_each_run_is_its_lesson_with_no_load_of_its_own(manifest, runs):
    fallback, payday = runs
    lesson = read(manifest.lesson("timeout-and-fallback").experiment_file)
    failover = read(manifest.lesson("payday-failover").experiment_file)
    # The slow third party: the same fault at the same time and the same
    # read of how the shop paid, then the end of the fault, which the run
    # after it needs.
    assert steps_of(fallback)[2:6] == steps_of(lesson)[0:4]
    assert steps_of(fallback)[7] == steps_of(lesson)[5]
    assert [name for name, _ in steps_of(fallback)][6:] == [
        "hold-to-the-end-of-the-fault",
        "how-the-shop-paid",
        "end-the-slow-payments",
    ]
    assert fallback["rollbacks"] == lesson["rollbacks"]
    # The failover: the same steps and the same targets.
    assert steps_of(payday)[2:7] == steps_of(failover)[0:5]
    for part in ("rto_target_s", "rpo_target_s", "recovery", "steady_state_hypothesis"):
        assert payday[part] == failover[part], part
    assert [item["id"] for item in payday["nfr"]] == ["rpo", "back-to-normal"]
    assert all("slo" not in item for item in payday["nfr"])
    assert payday["regulatory"]["scenarios"] == ["switchover", "ict_asset_failure"]
    assert fallback["regulatory"]["scenarios"] == ["third_party_failure"]


def test_the_shared_load_lasts_longer_than_the_runs_hold_it(day, runs):
    held = 0.0
    for run in runs:
        for step in run["method"]:
            arguments = step["provider"].get("arguments") or []
            if step["provider"].get("plugin") == "tumult-hold":
                held += float(arguments["seconds"])
            held += step.get("pause_after_s", 0)
    # The holds, the 15 s of markers and the 10 s to decide take 65 s; the
    # steps between them and the recovery watch take some seconds more.
    assert held + 15 == 65
    assert day["load"]["duration_s"] >= held + 15 + 30


def test_each_run_holds_its_part_of_the_run_sheet(day, runs):
    for run in runs:
        assert run["steady_state_hypothesis"]["title"]
        assert run["blast_radius"].startswith("The ")
        [guard] = run["guards"]
        assert guard["min_breaches"] == 3
        probe = guard["probe"]
        if probe["provider"].get("plugin") != "tumult-http":
            assert probe["tolerance"] == {"type": "regex", "pattern": "^200$"}
            continue
        assert probe["provider"]["arguments"]["expect_status"] == 200
        assert probe["tolerance"] == {"type": "regex", "pattern": '"status":200\\b'}
    plan = day["plan"]
    assert [role["role"] for role in plan["roles"]] == [
        "facilitator",
        "responder",
        "scribe",
    ]
    assert plan["teams"] == ["learners"]
    assert [item["at_min"] for item in plan["agenda"]] == [0, 1, 4]


def test_the_files_of_the_gameday_name_the_values_the_lab_fills_in(lesson):
    texts = [
        path.read_text()
        for path in (lesson.experiment_file, *gameday_files(lesson.experiment_file))
    ]
    named = set().union(*(re.findall(r"\$\{(\w+)\}", text) for text in texts))
    assert named == DAY_VALUES
    for text in texts:
        filled = fill_values(text, {name: f"/value/{name}" for name in DAY_VALUES})
        # The control token is Tumult's to fill, from the environment of the run.
        assert set(re.findall(r"\$\{[^}]*\}", filled)) <= {
            "${secrets.lab.control_token}"
        }
        journal_reader.read_toon(filled)


def test_the_forecast_has_an_estimate_block_for_each_choice(lesson):
    assert len(lesson.forecast) == len(lesson.predict.choices)
    right = lesson.forecast[lesson.predict.choices.index(lesson.predict.answer)]
    assert (right.expected_outcome, right.expected_recovery_s) == ("recovered", 15)
    assert lesson.predict.choices.index(lesson.predict.answer) == 0
    assert [item.expected_outcome for item in lesson.forecast] == [
        "recovered",
        "deviated",
        "deviated",
    ]
    assert lesson.forecast[2].expected_data_loss is True
    for item in lesson.forecast:
        assert item.rationale.startswith("Run sheet forecast: ")


def test_the_plan_of_the_gameday_names_its_runs_and_its_run_sheet(lesson):
    plan = lesson_plan(lesson)
    assert plan == gameday_plan(lesson)
    assert plan["kind"] == "gameday"
    assert (plan["users"], plan["seconds"], plan["window_s"]) == (4, 100, 2)
    assert (plan["build"], plan["rto_target_s"], plan["rpo_target_s"]) == (
        "1.5.0",
        30,
        5,
    )
    assert plan["slo"] is None
    assert plan["scoring"] == {"pass_threshold": 1, "bar": 0.9}
    fallback, payday = plan["runs"]
    assert (
        fallback["title"] == "lab resilience gameday a slow third party on build 1.5.0"
    )
    assert fallback["hypothesis"] == "Checkouts work"
    assert fallback["abort"] == [
        {"name": "stop-if-checkouts-fail", "probe": "checkout-works", "times": 3}
    ]
    assert payday["abort"] == [
        {"name": "stop-if-the-shop-is-down", "probe": "the-shop-answers", "times": 3}
    ]
    assert payday["kind"] == "dr"
    assert payday["blast_radius"].startswith("The orders database pair")
    assert payday["steps"][0] == "the-shop-calls-the-orders-app"
    assert [role["who"] for role in plan["roles"]] == [
        "you, the learner",
        "Tumult, which promotes the standby",
        "Krönika, which keeps each journal",
    ]
    assert plan["agenda"][0] == {
        "at_min": 0,
        "title": "Read the run sheet and forecast the failover",
    }
    assert plan["steps"] == [fallback["title"], payday["title"]]


def test_the_lab_resets_the_pair_ends_the_fault_and_sets_the_shop_before_and_after(
    lesson,
):
    pair = [
        ("lab-pg-standby", "/stop", {"mode": "fast"}),
        ("lab-pg-primary", "/start", {}),
        ("lab-pg-standby", "/reset", {}),
    ]
    before = [(hook.target, hook.call, hook.body) for hook in lesson.before]
    after = [(hook.target, hook.call, hook.body) for hook in lesson.after]
    assert before == [("chaos-target", "/reset", {}), *pair] + [
        ("shop", "/admin/build", {"build": "1.5.0", "downstream": "payment"})
    ]
    assert after == [
        ("shop", "/admin/build", {"build": "1.0.0"}),
        ("chaos-target", "/reset", {}),
        *pair,
    ]


def test_each_check_of_the_gameday_passes_on_its_journal_and_exit_code(lesson):
    facts = journal_facts(GAMEDAY) | {"exit_code": 0}
    results = check_results(lesson, facts)
    assert [check["fact"] for check in results if not check["passed"]] == []
    assert facts["run.1.load_result"] is False
    assert facts["run.2.load_result"] is False
    assert facts["load_result"] is True


def test_a_gameday_below_the_bar_fails_its_checks_and_its_exit_code(tmp_path, lesson):
    text = GAMEDAY.read_text()
    below = re.sub(r"(\n  overall: )[0-9.]+\n", r"\g<1>0.85\n", text, count=1)
    path = tmp_path / "gameday.journal.toon"
    path.write_text(below)
    results = check_results(lesson, journal_facts(path) | {"exit_code": 1})
    assert [check["fact"] for check in results if not check["passed"]] == [
        "gameday.score",
        "gameday.passed",
        "exit_code",
    ]


def day_text(folder: Path, old: str, new: str, name: str) -> None:
    path = folder / f"experiments/{name}"
    text = path.read_text()
    assert text.count(old) == 1, old
    path.write_text(text.replace(old, new))


@pytest.mark.parametrize(
    "field,words,change",
    [
        (
            "lessons[3].experiment",
            "run 2 of the GameDay has a load of its own: a run of a GameDay "
            "runs under the shared load of the GameDay",
            lambda lesson, folder: day_text(
                folder,
                "rollbacks[0]:\n",
                "rollbacks[0]:\nload:\n  tool: oha\n  script: ${checkout}\n",
                "gameday-payday.toon",
            ),
        ),
        (
            "lessons[3].experiment",
            "run 2 of the GameDay must first have the shop call what it tests: "
            "a first step that sends the build of the shop with orders",
            lambda lesson, folder: day_text(
                folder,
                "          downstream: true\n",
                "          downstream: payment\n",
                "gameday-payday.toon",
            ),
        ),
        (
            "lessons[3].experiment",
            "run 1 of the GameDay tests the shop, target.system shop",
            lambda lesson, folder: day_text(
                folder,
                "  system: shop\n",
                "  system: dr-orders\n",
                "gameday-fallback.toon",
            ),
        ),
        (
            "lessons[3].experiment",
            "the GameDay of a lesson of this lab loads the checkout of the shop "
            "with oha: load.script ${checkout}",
            lambda lesson, folder: day_text(
                folder,
                "  script: ${checkout}\n",
                "  script: ${orders}\n",
                "the-gameday.gameday.toon",
            ),
        ),
        (
            "lessons[3].experiment",
            "a GameDay of this lab has one failover: the run its forecast is for",
            lambda lesson, folder: day_text(
                folder,
                "  - path: gameday-payday.toon\n",
                "  - path: gameday-fallback.toon\n",
                "the-gameday.gameday.toon",
            ),
        ),
        (
            "lessons[3].before",
            "for the first run of the GameDay, a lesson of a slow payment "
            "provider has the shop pay at the payment provider",
            lambda lesson, folder: lesson["before"][4]["body"].update(downstream=True),
        ),
        (
            "lessons[3].forecast",
            "a GameDay lesson has one forecast for each choice of its question",
            lambda lesson, folder: lesson["forecast"].pop(),
        ),
        (
            "lessons[3].forecast",
            "a GameDay lesson has one forecast for each choice of its question",
            lambda lesson, folder: lesson.pop("forecast"),
        ),
        (
            "lessons[3].slo",
            "a GameDay lesson reads no SLO: its runs have no load of their own",
            lambda lesson, folder: lesson.update(slo="shop"),
        ),
    ],
    ids=[
        "run-with-a-load",
        "run-that-does-not-set-the-shop",
        "run-of-another-system",
        "load-elsewhere",
        "no-failover",
        "shop-not-set-for-the-first-run",
        "a-forecast-short",
        "no-forecast",
        "slo",
    ],
)
def test_a_broken_gameday_stops_the_lab_and_names_the_field(
    tmp_path, field, words, change
):
    refused = broken(tmp_path, change, index=3)
    assert field in refused.fields
    assert words in str(refused)


def test_only_a_gameday_lesson_has_a_forecast(tmp_path):
    path = copy_lab(tmp_path)
    manifest = json.loads(path.read_text())
    forecast = manifest["lessons"][3]["forecast"]
    manifest["lessons"][0]["forecast"] = forecast
    path.write_text(json.dumps(manifest))
    with pytest.raises(ManifestError) as refused:
        load_lessons(path)
    assert "lessons[0].forecast" in refused.value.fields
    assert "only a GameDay lesson has a forecast" in str(refused.value)


def health(build: str, *blocks: str) -> str:
    """The health body of the shop as it sends it: one block for each name
    of `blocks`, after the faults, as the shop adds them."""
    body = {
        "status": "ok",
        "build": build,
        "faults": [{"fault": "workers", "lose": 6, "remaining_s": 3.0}],
    }
    for name in blocks:
        body[name] = {"url": "http://x", "calls": 3, "failed": 0, "fallbacks": 1}
    return json.dumps(body)


def test_the_wait_for_the_build_takes_only_the_block_it_calls(runs):
    """A run waits until the shop calls what it tests and nothing else: the
    other block of the health must not be there."""
    waits = {}
    for run in runs:
        step = run["method"][1]["provider"]["arguments"]
        waits[step["json_equals"]] = step["body_regex"]
    payment, orders = waits["1.5.0"], waits["1.0.0"]

    assert re.search(payment, health("1.5.0", "payment"))
    assert not re.search(payment, health("1.5.0", "downstream"))
    assert not re.search(payment, health("1.5.0", "payment", "downstream"))
    assert not re.search(payment, health("1.5.0", "downstream", "payment"))
    assert re.search(orders, health("1.0.0", "downstream"))
    assert not re.search(orders, health("1.0.0", "payment"))
    assert not re.search(orders, health("1.0.0", "downstream", "payment"))
    assert not re.search(orders, health("1.0.0", "payment", "downstream"))

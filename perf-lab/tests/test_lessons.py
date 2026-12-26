"""The eight lessons of the performance lab: the manifest, the experiments and
the checks of the seven that run, judged on journals of real runs
(tests/journals) and on what the real tumult slo check printed for them, and
the last one, which reads the runs in Krönika."""

import json
from pathlib import Path

import pytest
import yaml
from conftest import JOURNALS, slo_check_of

from labkit import journal_reader
from labkit.journal import check_results, journal_facts
from labkit.manifest import ManifestError
from labkit.slo import check_facts, slo_id
from perflab.engine import LESSONS, SLO_FILE, lesson_plan, load_lessons

ORDER = ["baseline", "tail", "soak", "saturation", "fault", "regression", "slo"]
# The org file of the demo stack: the legal entities Krönika scores.
ORG = Path(__file__).resolve().parents[2] / "demo/kronika/org.yaml"
# What each lesson runs: the build, the users and the seconds of the load.
PLANS = {
    "baseline": ("1.0.0", 4, 30),
    "tail": ("1.1.1", 4, 30),
    "soak": ("1.3.0", 4, 60),
    "saturation": ("1.0.0", 32, 30),
    "fault": ("1.0.0", 4, 30),
    "regression": ("1.1.0", 4, 30),
    "slo": ("1.0.0", 48, 30),
}


@pytest.fixture(scope="module")
def manifest():
    return load_lessons()


def experiment_of(lesson) -> dict:
    return journal_reader.read_toon(lesson.experiment_file.read_text())


def test_the_lab_has_eight_lessons_each_after_the_one_before(manifest):
    assert manifest.lab == "perf"
    assert [lesson.id for lesson in manifest.lessons] == [*ORDER, "art9"]
    assert [lesson.kind for lesson in manifest.lessons] == ["run"] * 7 + ["read"]
    assert [lesson.requires for lesson in manifest.lessons] == [
        [],
        ["baseline"],
        ["tail"],
        ["soak"],
        ["saturation"],
        ["fault"],
        ["regression"],
        ["slo"],
    ]


def test_the_last_lesson_reads_the_art_9_row_of_the_lab_in_krönika(manifest):
    lesson = manifest.lesson("art9")
    assert lesson.title == "Read your runs as DORA evidence"
    assert lesson.predict is None and lesson.compare is None
    # The DORA view of Tumult Learning Lab, the legal entity of the labs.
    [page] = lesson.reading
    lab = next(
        entity
        for entity in yaml.safe_load(ORG.read_text())["legal_entities"]
        if entity["name"] == "Tumult Learning Lab"
    )
    assert lab["profile"] == "full"
    assert page.kronika == f"/scores?view=dora&lei={lab['lei']}"
    # The link reads "Open the DORA view of ... in Krönika", as in the other labs.
    assert page.title == "the DORA view of Tumult Learning Lab"
    assert "RTS 2024/1774 Art. 9" in page.summary
    assert [question.id for question in lesson.questions] == [
        "function",
        "which-runs",
        "failed",
        "window",
        "not-seen",
    ]


@pytest.mark.parametrize("lesson_id", ORDER)
def test_each_lesson_sets_the_build_then_loads_the_shop_with_oha(manifest, lesson_id):
    lesson = manifest.lesson(lesson_id)
    plan = lesson_plan(lesson)
    assert (plan["build"], plan["users"], plan["seconds"]) == PLANS[lesson_id]
    assert plan["window_s"] == 2
    assert lesson.before[0].call == "/admin/build"
    experiment = experiment_of(lesson)
    assert experiment["target"]["system"] == "shop"
    assert experiment["load"]["tool"] == "oha"
    assert experiment["load"]["script"] == "${shop}/checkout"
    # The hypothesis waits until the shop runs the build of the lesson.
    ready, *others = experiment["steady_state_hypothesis"]["probes"]
    assert ready["provider"]["plugin"] == "tumult-http"
    assert ready["provider"]["function"] == "wait_until"
    assert ready["provider"]["arguments"]["url"] == "${shop}/health"
    assert ready["provider"]["arguments"]["json_pointer"] == "/build"
    assert ready["provider"]["arguments"]["json_equals"] == plan["build"]
    # Only the SLO lesson asks for one checkout each second, as a user
    # does: a probe that buys spends a little of the time the load
    # measures, and the other lessons teach those numbers.
    assert [probe["name"] for probe in others] == (
        ["checkout"] if lesson_id == "slo" else []
    )
    for checkout in others:
        assert checkout["provider"]["function"] == "check"
        assert checkout["provider"]["arguments"] == {
            "url": "${shop}/checkout",
            "expect_status": 200,
            "timeout_s": 3,
        }


@pytest.mark.parametrize("lesson_id", ORDER)
def test_the_title_of_each_run_names_its_lesson_and_build(manifest, lesson_id):
    lesson = manifest.lesson(lesson_id)
    title = experiment_of(lesson)["title"]
    assert title.split()[:3] == ["lab", "perf", lesson_id]
    assert lesson_plan(lesson)["build"] in title


@pytest.mark.parametrize("lesson_id", ORDER)
def test_the_method_holds_until_the_load_ends_and_the_lesson_waits_for_both(
    manifest, lesson_id
):
    lesson = manifest.lesson(lesson_id)
    experiment = experiment_of(lesson)
    held = sum(
        float(step["provider"]["arguments"]["seconds"])
        for step in experiment["method"]
        if step["provider"].get("plugin") == "tumult-hold"
    )
    seconds = experiment["load"]["duration_s"]
    assert held > seconds
    assert lesson.timeout_s >= held + 30


def test_only_the_baseline_load_of_a_build_names_its_version(manifest):
    # Krönika compares the runs of one version. A run under 32 users or a
    # fault is not a baseline of build 1.0.0, so it names no version.
    versions = {
        lesson.id: experiment_of(lesson)["target"].get("version")
        for lesson in manifest.lessons
        if lesson.kind == "run"
    }
    assert versions == {
        "baseline": "1.0.0",
        "tail": "1.1.1",
        "soak": "1.3.0",
        "saturation": None,
        "fault": None,
        "regression": "1.1.0",
        "slo": None,
    }


def test_only_the_regression_lesson_compares_builds(manifest):
    compares = {
        lesson.id: lesson.compare.model_dump() if lesson.compare else None
        for lesson in manifest.lessons
    }
    assert compares == {
        "baseline": None,
        "tail": None,
        "soak": None,
        "saturation": None,
        "fault": None,
        "regression": {
            "baseline": "1.0.0",
            "lesson": "baseline",
            "verdict": "regressed",
        },
        "slo": None,
        "art9": None,
    }
    assert lesson_plan(manifest.lesson("regression"))["compare"] == {
        "baseline": "1.0.0",
        "candidate": "1.1.0",
    }
    assert lesson_plan(manifest.lesson("baseline"))["compare"] is None


def test_the_regression_lesson_puts_the_load_of_the_baseline_on_the_new_build(
    manifest,
):
    # A regression is a change between builds under the same load, judged
    # on the same promises: only the build and its version differ.
    baseline = experiment_of(manifest.lesson("baseline"))
    regression = experiment_of(manifest.lesson("regression"))
    assert regression["load"] == baseline["load"]
    assert regression["nfr"] == baseline["nfr"]
    assert regression["kind"] == baseline["kind"] == "performance"
    assert regression["target"] == {**baseline["target"], "version": "1.1.0"}


@pytest.mark.parametrize("lesson_id", ORDER)
def test_each_check_on_an_objective_names_an_objective_of_the_experiment(
    manifest, lesson_id
):
    lesson = manifest.lesson(lesson_id)
    objectives = {item["id"] for item in experiment_of(lesson)["nfr"]}
    named = {
        check.fact.removeprefix("objectives.")
        for check in lesson.checks
        if check.fact.startswith("objectives.")
    }
    assert named
    assert named <= objectives
    assert [item["id"] for item in lesson_plan(lesson)["objectives"]] == [
        item["id"] for item in experiment_of(lesson)["nfr"]
    ]


def facts_of_run(name: str) -> dict[str, object]:
    """The facts of the recorded run of a lesson, with the SLO check the
    real tumult slo check printed for it."""
    return journal_facts(JOURNALS / f"{name}.journal.toon") | check_facts(
        slo_check_of(name)
    )


@pytest.mark.parametrize("lesson_id", ORDER)
def test_each_lesson_passes_its_checks_on_a_real_run_of_it(manifest, lesson_id):
    lesson = manifest.lesson(lesson_id)
    facts = facts_of_run(lesson_id)
    failed = [check for check in check_results(lesson, facts) if not check["passed"]]
    assert failed == []


@pytest.mark.parametrize(
    "lesson_id,other",
    [
        ("baseline", "tail"),
        ("tail", "baseline"),
        ("soak", "baseline"),
        ("saturation", "baseline"),
        ("fault", "baseline"),
        ("regression", "baseline"),
        ("slo", "saturation"),
    ],
)
def test_each_lesson_fails_its_checks_on_a_run_of_another_lesson(
    manifest, lesson_id, other
):
    lesson = manifest.lesson(lesson_id)
    assert lesson.failed_checks(facts_of_run(other))


def test_the_shop_has_one_slo_file_for_the_checkout_of_its_function():
    slo = yaml.safe_load(SLO_FILE.read_text())
    assert sorted(path.name for path in SLO_FILE.parent.iterdir()) == [SLO_FILE.name]
    assert slo["id"] == slo_id(SLO_FILE) == "lab-checkout-availability"
    assert (slo["service"], slo["environment"]) == ("shop", "lab")
    assert slo["sli"] == {
        "kind": "availability",
        "source": "spans",
        "operations": ["checkout"],
        "good": {"http_status_below": 500},
    }
    # The function of Tumult Learning Lab that the shop serves.
    org = yaml.safe_load(ORG.read_text())
    [function] = [item for item in org["functions"] if item["id"] == slo["function"]]
    assert "shop" in function["services"]


def test_the_slo_lesson_names_the_slo_of_the_shop_and_asks_for_the_journey(manifest):
    lesson = manifest.lesson("slo")
    experiment = experiment_of(lesson)
    named = [item for item in experiment["nfr"] if item.get("slo")]
    assert [(item["id"], item["slo"], item["criticality"]) for item in named] == [
        ("checkouts-work", "lab-checkout-availability", "blocking")
    ]
    # The probe of the operation the SLO names: one checkout, as a user buys.
    probes = experiment["steady_state_hypothesis"]["probes"]
    checkout = next(probe for probe in probes if probe["name"] == "checkout")
    assert checkout["provider"]["arguments"]["url"] == "${shop}/checkout"
    assert lesson.journey is not None
    assert lesson.journey.answer == "Buy in the shop: GET /checkout"
    assert lesson.predict.answer == lesson.predict.choices[1]
    plan = lesson_plan(lesson)
    assert plan["slo"] == {
        "id": "lab-checkout-availability",
        "file": "perf-lab/perflab/slos/checkout.slo.yaml",
        "text": SLO_FILE.read_text(),
    }
    assert plan["journey"] == {
        "prompt": lesson.journey.prompt,
        "choices": lesson.journey.choices,
    }
    assert lesson_plan(manifest.lesson("baseline"))["slo"] is None


def test_the_slo_lesson_spends_the_budget_on_purpose_and_the_check_says_so():
    facts = facts_of_run("slo")
    assert facts["slo_check.result"] == "missed"
    assert facts["slo_check.attainment"] < 0.5
    assert facts["slo.lab-checkout-availability.budget_burned"] > 0
    assert facts["load.error_rate"] > 0.01


def test_the_recorded_runs_show_what_each_lesson_teaches():
    def facts(name):
        return journal_facts(JOURNALS / f"{name}.journal.toon")

    baseline, tail, soak = facts("baseline"), facts("tail"), facts("soak")
    saturation, fault = facts("saturation"), facts("fault")
    # The tail: p50 and p95 stay where they were, p99 grows many times.
    assert tail["load.latency_p95_ms"] < 1.5 * baseline["load.latency_p95_ms"]
    assert tail["load.latency_p99_ms"] > 5 * baseline["load.latency_p99_ms"]
    # The leak hides in the p95 of the whole soak.
    assert soak["load.latency_p95_ms"] < 50
    # Past the capacity: about twice the throughput of 4 users, at most
    # 400 a second, and each checkout waits about 4 times longer.
    assert 1.5 < saturation["load.throughput_rps"] / baseline["load.throughput_rps"]
    assert saturation["load.throughput_rps"] <= 400
    assert saturation["load.latency_p95_ms"] > 3 * baseline["load.latency_p95_ms"]
    # The fault: slower, and no checkout failed.
    assert fault["load.latency_p95_ms"] > 1.2 * baseline["load.latency_p95_ms"]
    assert fault["load.error_rate"] == 0
    # The new build: about 30 % slower, and it keeps every promise.
    regression = facts("regression")
    assert regression["load.latency_p95_ms"] > 1.2 * baseline["load.latency_p95_ms"]
    assert regression["load.error_rate"] == 0
    assert regression["status"] == "completed"


def test_the_recorded_journals_hold_no_path_of_a_machine():
    for path in JOURNALS.glob("*.journal.toon"):
        text = path.read_text()
        for word in ("/home/", "/tmp/", "/var/", "/Users/"):
            assert word not in text, (path.name, word)


def write_manifest(folder: Path, change) -> Path:
    """A copy of the lesson manifest and its experiments, changed by `change`."""
    data = json.loads(LESSONS.read_text())
    change(data)
    (folder / "experiments").mkdir()
    for path in (LESSONS.parent / "experiments").iterdir():
        (folder / "experiments" / path.name).write_text(path.read_text())
    target = folder / "lessons.json"
    target.write_text(json.dumps(data))
    return target


def first(data: dict) -> dict:
    return data["lessons"][0]


def last(data: dict) -> dict:
    return data["lessons"][-1]


def read_lesson(data: dict) -> None:
    """The first lesson as a read lesson that still asks for a prediction."""
    lesson = first(data)
    for name in ("experiment", "phases", "checks", "before", "timeout_s"):
        lesson.pop(name)
    lesson.update(kind="read", questions=[lesson["predict"]])


@pytest.mark.parametrize(
    "field,reason,change",
    [
        (
            "lessons[0].predict",
            "a run lesson of this lab asks for a prediction first",
            lambda data: first(data).pop("predict"),
        ),
        (
            "lessons[0].predict.answer",
            "is not one of the choices",
            lambda data: first(data)["predict"].update(answer="About 9000"),
        ),
        (
            "lessons[0].before",
            "sets the build of the shop first",
            lambda data: first(data).update(before=[]),
        ),
        (
            "lessons[0].predict",
            "a read lesson asks its questions, so it has no predict",
            read_lesson,
        ),
        (
            "lessons[7].compare",
            "a read lesson runs nothing, so it compares no builds",
            lambda data: last(data).update(
                compare={
                    "baseline": "1.0.0",
                    "lesson": "baseline",
                    "verdict": "regressed",
                }
            ),
        ),
        (
            "lessons[7].journey",
            "a read lesson runs nothing, so it sets no SLO",
            lambda data: last(data).update(journey=slo_lesson(data)["journey"]),
        ),
        (
            "lessons[0].journey",
            "a lesson asks for the journey of the SLO it runs with: an objective "
            "of its experiment names the SLO of the shop, lab-checkout-availability",
            lambda data: first(data).update(journey=slo_lesson(data)["journey"]),
        ),
    ],
)
def test_a_lesson_that_breaks_a_rule_of_the_lab_is_refused(
    tmp_path, field, reason, change
):
    path = write_manifest(tmp_path, change)
    with pytest.raises(ManifestError) as refused:
        load_lessons(path)
    assert field in refused.value.fields
    assert reason in str(refused.value)


def slo_lesson(data: dict) -> dict:
    return next(lesson for lesson in data["lessons"] if lesson["id"] == "slo")


def test_an_experiment_that_names_another_slo_than_the_shop_has_is_refused(tmp_path):
    path = write_manifest(tmp_path, lambda data: None)
    experiment = tmp_path / "experiments" / "slo.toon"
    text = experiment.read_text()
    assert text.count("    slo: lab-checkout-availability\n") == 1
    experiment.write_text(
        text.replace("    slo: lab-checkout-availability\n", "    slo: lab-other\n")
    )
    with pytest.raises(ManifestError) as refused:
        load_lessons(path)
    assert refused.value.fields == ("lessons[6].experiment",)
    assert (
        "an objective names the SLO lab-other, and the shop has one SLO, "
        "lab-checkout-availability (perf-lab/perflab/slos/checkout.slo.yaml)"
    ) in str(refused.value)


@pytest.mark.parametrize(
    "old,new,reason",
    [
        ("  tool: oha\n", "  tool: k6\n", "target.system shop and load.tool oha"),
        ("  system: shop\n", "  system: chaos-target\n", "target.system shop"),
        ("${shop}/checkout", "${shop}/health", "at ${shop}/checkout"),
        ("  vus: 4\n", "", "for a number of users and seconds"),
        ("    type: soak\n", "    type: spike\n", "a soak profile"),
        ("    sample_interval_s: 2\n", "", "a soak profile with sample_interval_s"),
    ],
)
def test_an_experiment_that_does_not_load_the_shop_in_windows_is_refused(
    tmp_path, old, new, reason
):
    path = write_manifest(
        tmp_path, lambda data: first(data).update(experiment="experiments/other.toon")
    )
    baseline = (tmp_path / "experiments" / "baseline.toon").read_text()
    assert old in baseline
    (tmp_path / "experiments" / "other.toon").write_text(baseline.replace(old, new))
    with pytest.raises(ManifestError) as refused:
        load_lessons(path)
    assert refused.value.fields == ("lessons[0].experiment",)
    assert reason in str(refused.value)


def compare_lesson(data: dict) -> dict:
    """The lesson of the manifest that compares two builds."""
    return next(lesson for lesson in data["lessons"] if "compare" in lesson)


def set_compare(**fields):
    return lambda data: compare_lesson(data)["compare"].update(fields)


@pytest.mark.parametrize(
    "field,reason,change",
    [
        (
            "lessons[5].compare",
            "its experiment must name target.version 1.2.0, not 1.1.0",
            lambda data: compare_lesson(data)["before"][0]["body"].update(
                build="1.2.0"
            ),
        ),
        (
            "lessons[5].compare.baseline",
            "is the build of the lesson itself",
            set_compare(baseline="1.1.0"),
        ),
        (
            "lessons[5].compare.verdict",
            "Input should be 'improved', 'unchanged', 'regressed' or 'inconclusive'",
            set_compare(verdict="slower"),
        ),
        (
            "lessons[5].compare.runs",
            "Extra inputs are not permitted",
            set_compare(runs=3),
        ),
    ],
)
def test_a_lesson_that_compares_builds_wrongly_is_refused(
    tmp_path, field, reason, change
):
    path = write_manifest(tmp_path, change)
    with pytest.raises(ManifestError) as refused:
        load_lessons(path)
    assert field in refused.value.fields
    assert reason in str(refused.value)


@pytest.mark.parametrize(
    "lesson,reason",
    [
        ("nothing", "names no earlier lesson"),
        ("regression", "names no earlier lesson"),
        ("tail", "runs build 1.1.1, not the baseline 1.0.0"),
        ("fault", "names no version"),
    ],
)
def test_a_comparison_with_a_lesson_that_did_not_measure_the_baseline_is_refused(
    tmp_path, lesson, reason
):
    path = write_manifest(tmp_path, set_compare(lesson=lesson))
    with pytest.raises(ManifestError) as refused:
        load_lessons(path)
    assert refused.value.fields == ("lessons[5].compare.lesson",)
    assert reason in str(refused.value)


def test_a_comparison_with_a_baseline_under_another_load_is_refused(tmp_path):
    path = write_manifest(
        tmp_path, lambda data: first(data).update(experiment="experiments/other.toon")
    )
    baseline = (tmp_path / "experiments" / "baseline.toon").read_text()
    (tmp_path / "experiments" / "other.toon").write_text(
        baseline.replace("  vus: 4\n", "  vus: 8\n")
    )
    with pytest.raises(ManifestError) as refused:
        load_lessons(path)
    assert refused.value.fields == ("lessons[5].compare.lesson",)
    assert "puts another load on the shop" in str(refused.value)

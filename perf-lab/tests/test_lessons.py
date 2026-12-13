"""The five lessons of the performance lab: the manifest, the experiments and
the checks, judged on journals of real runs (tests/journals)."""

import json
from pathlib import Path

import pytest
from conftest import JOURNALS

from labkit import journal_reader
from labkit.journal import check_results, journal_facts
from labkit.manifest import ManifestError
from perflab.engine import LESSONS, lesson_plan, load_lessons

ORDER = ["baseline", "tail", "soak", "saturation", "fault"]
# What each lesson runs: the build, the users and the seconds of the load.
PLANS = {
    "baseline": ("1.0.0", 4, 30),
    "tail": ("1.1.1", 4, 30),
    "soak": ("1.3.0", 4, 60),
    "saturation": ("1.0.0", 32, 30),
    "fault": ("1.0.0", 4, 30),
}


@pytest.fixture(scope="module")
def manifest():
    return load_lessons()


def experiment_of(lesson) -> dict:
    return journal_reader.read_toon(lesson.experiment_file.read_text())


def test_the_lab_has_five_lessons_each_after_the_one_before(manifest):
    assert manifest.lab == "perf"
    assert [lesson.id for lesson in manifest.lessons] == ORDER
    assert [lesson.requires for lesson in manifest.lessons] == [
        [],
        ["baseline"],
        ["tail"],
        ["soak"],
        ["saturation"],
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
    [probe] = experiment["steady_state_hypothesis"]["probes"]
    assert probe["provider"]["arguments"][1:] == ["ready", plan["build"]]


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
        float(step["provider"]["arguments"][2])
        for step in experiment["method"]
        if step["provider"]["arguments"][1] == "hold"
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
    }
    assert versions == {
        "baseline": "1.0.0",
        "tail": "1.1.1",
        "soak": "1.3.0",
        "saturation": None,
        "fault": None,
    }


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


@pytest.mark.parametrize("lesson_id", ORDER)
def test_each_lesson_passes_its_checks_on_a_real_run_of_it(manifest, lesson_id):
    lesson = manifest.lesson(lesson_id)
    facts = journal_facts(JOURNALS / f"{lesson_id}.journal.toon")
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
    ],
)
def test_each_lesson_fails_its_checks_on_a_run_of_another_lesson(
    manifest, lesson_id, other
):
    lesson = manifest.lesson(lesson_id)
    facts = journal_facts(JOURNALS / f"{other}.journal.toon")
    assert lesson.failed_checks(facts)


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


def read_lesson(data: dict) -> None:
    lesson = first(data)
    for name in ("experiment", "phases", "checks", "before", "timeout_s"):
        lesson.pop(name)
    lesson.update(kind="read", questions=[lesson["predict"]])


@pytest.mark.parametrize(
    "field,reason,change",
    [
        (
            "lessons[0].predict",
            "Field required",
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
        ("lessons[0].kind", "has lessons that run only", read_lesson),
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

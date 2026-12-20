"""A lab describes its lessons in a JSON manifest; a broken one fails at start."""

import copy
import json
import math
import os
from pathlib import Path
from typing import Literal

import pytest
from pydantic import ValidationError

from labkit.manifest import (
    Check,
    Lesson,
    Manifest,
    ManifestError,
    gameday_files,
    load_manifest,
    manifest_schema,
)

SCHEMA = Path(__file__).resolve().parents[1] / "lesson-manifest.schema.json"
VALID = {
    "format": "tumult-lab-lessons/v2",
    "lab": "perf",
    "lessons": [
        {
            "id": "load-step",
            "order": 2,
            "title": "A step in load",
            "description": "Raise the request rate in one step.",
            "teaches": "Latency grows before errors do.",
            "requires": ["baseline"],
            "experiment": "experiments/step.toon",
            "parameters": {"rate_rps": {"min": 1, "max": 50, "default": 10}},
            "phases": [
                {"id": "baseline", "title": "Baseline"},
                {"id": "load", "title": "Under load"},
            ],
            "checks": [
                {"fact": "status", "op": "in", "value": ["completed", "deviated"]},
                {"fact": "rollbacks", "op": "at_least", "value": 1},
            ],
        },
        {
            "id": "baseline",
            "order": 1,
            "title": "Measure a baseline",
            "description": "Measure the service before any change.",
            "teaches": "A result means little without a baseline.",
            "experiment": "experiments/baseline.toon",
            "phases": [{"id": "baseline", "title": "Baseline"}],
            "checks": [{"fact": "hypothesis_before", "op": "equals", "value": True}],
        },
    ],
}
READ_LESSON = {
    "id": "auditor",
    "order": 3,
    "kind": "read",
    "title": "Read it like an auditor",
    "description": "Find your runs in the DR register of Krönika.",
    "teaches": "A test counts as evidence once Krönika holds its run.",
    "requires": ["baseline", "load-step"],
    "reading": [
        {
            "title": "DR register",
            "summary": "Every DR run and record, by target.",
            "kronika": "/dr",
        },
        {
            "title": "Run sheet",
            "summary": "The plan of the day: hypothesis, blast radius and roles.",
        },
    ],
    "questions": [
        {
            "id": "counts",
            "prompt": "Which run counts for the restore row?",
            "choices": ["Any run of the day", "A run with a restore step"],
            "answer": "A run with a restore step",
            "explain": "The row reads the restore step of the run.",
        },
        {
            "id": "where",
            "prompt": "Where does an auditor find your run?",
            "choices": ["In Krönika", "In the lab only", "Nowhere"],
            "answer": "In Krönika",
            "explain": "Each lab run lands in Krönika, in the environment lab.",
        },
    ],
}
TARGETS = frozenset({"shop"})


def full(manifest: dict) -> None:
    """Hooks and a longer time limit on the first lesson, and a read lesson."""
    first(manifest).update(
        before=[{"target": "shop", "call": "/admin/build", "body": {"build": "1.1.0"}}],
        after=[{"target": "shop", "call": "/admin/reset", "timeout_s": 120}],
        timeout_s=240,
    )
    manifest["lessons"].append(copy.deepcopy(READ_LESSON))


LAB_EXPERIMENT = """\
title: lab step in load
target:
  system: shop
  environment: lab
method[0]:
"""


def write(folder: Path, manifest: object, experiment: str = LAB_EXPERIMENT) -> Path:
    """Write a manifest and the experiment files it names into `folder`."""
    experiments = folder / "experiments"
    experiments.mkdir(exist_ok=True)
    for name in ("step.toon", "baseline.toon"):
        (experiments / name).write_text(experiment)
    path = folder / "lessons.json"
    path.write_text(json.dumps(manifest))
    return path


def edited(change) -> dict:
    manifest = copy.deepcopy(VALID)
    change(manifest)
    return manifest


def first(manifest: dict) -> dict:
    return manifest["lessons"][0]


def test_a_valid_manifest_loads_its_lessons_in_order(tmp_path):
    manifest = load_manifest(write(tmp_path, VALID))
    assert manifest.lab == "perf"
    assert [lesson.id for lesson in manifest.lessons] == ["baseline", "load-step"]
    step = manifest.lesson("load-step")
    assert step.kind == "run"
    assert step.title == "A step in load"
    assert step.teaches == "Latency grows before errors do."
    assert step.requires == ["baseline"]
    assert step.experiment == (tmp_path / "experiments/step.toon").resolve()
    assert step.parameters["rate_rps"].default == 10
    assert [phase.id for phase in step.phases] == ["baseline", "load"]
    assert [check.fact for check in step.checks] == ["status", "rollbacks"]
    assert step.timeout_s == 45
    assert step.before == [] and step.after == []
    baseline = manifest.lesson("baseline")
    assert baseline.parameters == {}
    assert baseline.requires == []
    with pytest.raises(ValueError, match="Unknown lesson"):
        manifest.lesson("missing")


def test_a_v1_manifest_is_refused_and_says_how_to_move_to_v2(tmp_path):
    def v1(manifest):
        manifest.update(format="tumult-lab-lessons/v1")
        manifest.pop("lab")

    with pytest.raises(ManifestError) as refused:
        load_manifest(write(tmp_path, edited(v1)))
    assert refused.value.fields == ("format", "lab")
    assert (
        "- format: tumult-lab-lessons/v1 is the format before lab ids: set format "
        "to tumult-lab-lessons/v2 and add lab, the id of the lab, such as chaos"
    ) in str(refused.value)


def test_a_lesson_with_no_run_loads_what_to_read_and_its_questions(tmp_path):
    manifest = load_manifest(write(tmp_path, edited(full)), targets=TARGETS)
    auditor = manifest.lesson("auditor")
    assert [lesson.id for lesson in manifest.lessons][-1] == "auditor"
    assert auditor.kind == "read"
    assert auditor.requires == ["baseline", "load-step"]
    assert [(item.title, item.kronika) for item in auditor.reading] == [
        ("DR register", "/dr"),
        ("Run sheet", None),
    ]
    question = auditor.questions[0]
    assert question.id == "counts"
    assert question.choices == ["Any run of the day", "A run with a restore step"]
    assert question.answer == "A run with a restore step"
    assert question.explain == "The row reads the restore step of the run."
    assert auditor.experiment is None
    assert auditor.phases == [] and auditor.checks == []
    with pytest.raises(ValueError, match="Lesson auditor runs nothing"):
        _ = auditor.experiment_file
    step = manifest.lesson("load-step")
    assert step.experiment_file == (tmp_path / "experiments/step.toon").resolve()


def test_a_run_lesson_names_its_hooks_and_its_time_limit(tmp_path):
    manifest = load_manifest(write(tmp_path, edited(full)), targets=TARGETS)
    step = manifest.lesson("load-step")
    assert step.timeout_s == 240
    before, after = step.before[0], step.after[0]
    assert (before.target, before.call, before.body) == (
        "shop",
        "/admin/build",
        {"build": "1.1.0"},
    )
    assert before.timeout_s == 30
    assert (after.target, after.call, after.body, after.timeout_s) == (
        "shop",
        "/admin/reset",
        {},
        120,
    )
    for limit in (46, 3600):
        longer = edited(lambda m, limit=limit: first(m).update(timeout_s=limit))
        assert load_manifest(write(tmp_path, longer)).lessons[1].timeout_s == limit


def test_a_hook_may_call_only_a_target_the_lab_names(tmp_path):
    path = write(tmp_path, edited(full))
    with pytest.raises(ManifestError) as refused:
        load_manifest(path)
    assert refused.value.fields == (
        "lessons[0].before[0].target",
        "lessons[0].after[0].target",
    )
    assert (
        "- lessons[0].before[0].target: the lab has no target shop to call; it "
        "names no targets, so its lessons have no hooks"
    ) in str(refused.value)
    with pytest.raises(ManifestError) as refused:
        load_manifest(path, targets={"dr-standby", "dr-primary"})
    assert (
        "the lab has no target shop to call; its targets are dr-primary, dr-standby"
    ) in str(refused.value)


BROKEN = [
    ("format", lambda m: m.update(format="tumult-lab-lessons/v9")),
    ("format", lambda m: m.pop("format")),
    ("lab", lambda m: m.pop("lab")),
    ("lab", lambda m: m.update(lab="Perf lab")),
    ("lab", lambda m: m.update(lab="")),
    ("lab", lambda m: m.update(lab=7)),
    ("colour", lambda m: m.update(colour="red")),
    ("lessons", lambda m: m.update(lessons=[])),
    ("lessons[0].title", lambda m: first(m).pop("title")),
    ("lessons[0].title", lambda m: first(m).update(title="   ")),
    ("lessons[0].teaches", lambda m: first(m).update(teaches=["a", "b"])),
    ("lessons[0].colour", lambda m: first(m).update(colour="red")),
    ("lessons[0].id", lambda m: first(m).update(id="Load step")),
    ("lessons[1].id", lambda m: m["lessons"][1].update(id="load-step")),
    ("lessons[0].order", lambda m: first(m).update(order=0)),
    ("lessons[0].order", lambda m: first(m).update(order="2")),
    ("lessons[0].order", lambda m: first(m).update(order=True)),
    ("lessons[1].order", lambda m: m["lessons"][1].update(order=2)),
    ("lessons[0].experiment", lambda m: first(m).pop("experiment")),
    ("lessons[0].experiment", lambda m: first(m).update(experiment=None)),
    ("lessons[0].phases", lambda m: first(m).pop("phases")),
    ("lessons[0].checks", lambda m: first(m).pop("checks")),
    ("lessons[0].kind", lambda m: first(m).update(kind="quiz")),
    ("lessons[0].requires[0]", lambda m: first(m).update(requires=["warm-up"])),
    ("lessons[0].requires[0]", lambda m: first(m).update(requires=["load-step"])),
    (
        "lessons[1].requires[0]",
        lambda m: m["lessons"][1].update(requires=["load-step"]),
    ),
    (
        "lessons[0].requires[1]",
        lambda m: first(m).update(requires=["baseline", "baseline"]),
    ),
    ("lessons[0].requires", lambda m: first(m).update(requires="baseline")),
    ("lessons[0].timeout_s", lambda m: first(m).update(timeout_s=0)),
    ("lessons[0].timeout_s", lambda m: first(m).update(timeout_s=3601)),
    ("lessons[0].timeout_s", lambda m: first(m).update(timeout_s="60")),
    ("lessons[0].timeout_s", lambda m: first(m).update(timeout_s=60.5)),
    ("lessons[0].timeout_s", lambda m: first(m).update(timeout_s=True)),
    ("lessons[0].experiment", lambda m: first(m).update(experiment="missing.toon")),
    ("lessons[0].experiment", lambda m: first(m).update(experiment="../step.toon")),
    ("lessons[0].experiment", lambda m: first(m).update(experiment="/etc/hostname")),
    ("lessons[0].experiment", lambda m: first(m).update(experiment="experiments")),
    (
        "lessons[0].parameters.rate_rps.min",
        lambda m: first(m)["parameters"]["rate_rps"].update(min=60),
    ),
    (
        "lessons[0].parameters.rate_rps.default",
        lambda m: first(m)["parameters"]["rate_rps"].update(default=80),
    ),
    (
        "lessons[0].parameters.rate_rps.max",
        lambda m: first(m)["parameters"]["rate_rps"].update(max="50"),
    ),
    (
        "lessons[0].parameters.rate_rps.default",
        lambda m: first(m)["parameters"]["rate_rps"].update(default=False),
    ),
    (
        "lessons[0].parameters.rate_rps.unit",
        lambda m: first(m)["parameters"]["rate_rps"].update(unit="rps"),
    ),
    (
        "lessons[0].parameters.Rate",
        lambda m: first(m)["parameters"].update(
            Rate={"min": 1, "max": 2, "default": 1}
        ),
    ),
    ("lessons[0].phases", lambda m: first(m).update(phases=[])),
    ("lessons[0].phases[1].id", lambda m: first(m)["phases"][1].update(id="baseline")),
    ("lessons[0].phases[0].title", lambda m: first(m)["phases"][0].pop("title")),
    ("lessons[0].checks", lambda m: first(m).update(checks=[])),
    ("lessons[0].checks[0].fact", lambda m: first(m)["checks"][0].update(fact="mood")),
    ("lessons[0].checks[0].op", lambda m: first(m)["checks"][0].update(op="like")),
    ("lessons[0].checks[0].op", lambda m: first(m)["checks"][0].update(op="at_most")),
    ("lessons[0].checks[0].value", lambda m: first(m)["checks"][0].update(value=[])),
    (
        "lessons[0].checks[0].value",
        lambda m: first(m)["checks"][0].update(value=["complete"]),
    ),
    (
        "lessons[0].checks[0].value",
        lambda m: first(m)["checks"][0].update(op="equals", value=["completed"]),
    ),
    ("lessons[0].checks[1].value", lambda m: first(m)["checks"][1].update(value="1")),
    ("lessons[0].checks[1].value", lambda m: first(m)["checks"][1].update(value=-1)),
    ("lessons[0].checks[1].value", lambda m: first(m)["checks"][1].update(value=1.5)),
    (
        "lessons[1].checks[0].value",
        lambda m: m["lessons"][1]["checks"][0].update(value="true"),
    ),
    (
        "lessons[1].checks[0].value",
        lambda m: m["lessons"][1]["checks"][0].update(
            fact="objectives.rto", value="passed"
        ),
    ),
    (
        "lessons[1].checks[0].fact",
        lambda m: m["lessons"][1]["checks"][0].update(fact="objectives."),
    ),
    (
        "lessons[1].checks[0].op",
        lambda m: m["lessons"][1]["checks"][0].update(
            fact="load.latency_p95_ms", op="in", value=[20]
        ),
    ),
    (
        "lessons[1].checks[0].value",
        lambda m: m["lessons"][1]["checks"][0].update(
            fact="load.latency_p99_ms", op="at_least", value=-1
        ),
    ),
    (
        "lessons[1].checks[0].value",
        lambda m: m["lessons"][1]["checks"][0].update(
            fact="load.total_requests", op="at_least", value=1.5
        ),
    ),
    (
        "lessons[1].checks[0].fact",
        lambda m: m["lessons"][1]["checks"][0].update(
            fact="load.latency_p90_ms", op="at_most", value=20
        ),
    ),
    (
        "lessons[1].checks[0].fact",
        lambda m: m["lessons"][1]["checks"][0].update(fact="step."),
    ),
    (
        "lessons[1].checks[0].value",
        lambda m: m["lessons"][1]["checks"][0].update(fact="step.promote", value=1),
    ),
    (
        "lessons[1].checks[0].op",
        lambda m: m["lessons"][1]["checks"][0].update(
            fact="step.promote", op="at_least", value="ok"
        ),
    ),
    (
        "lessons[1].checks[0].value",
        lambda m: m["lessons"][1]["checks"][0].update(
            fact="windows.cover_outage", value="yes"
        ),
    ),
    (
        "lessons[1].checks[0].value",
        lambda m: m["lessons"][1]["checks"][0].update(
            fact="windows.with_errors_during_outage", op="at_least", value=0.5
        ),
    ),
    (
        "lessons[1].checks[0].fact",
        lambda m: m["lessons"][1]["checks"][0].update(
            fact="windows.with_errors", op="at_least", value=1
        ),
    ),
    (
        "lessons[1].checks[0].op",
        lambda m: m["lessons"][1]["checks"][0].update(
            fact="slo.lab-checkout.rts_met", op="at_most", value=1
        ),
    ),
    (
        "lessons[1].checks[0].value",
        lambda m: m["lessons"][1]["checks"][0].update(
            fact="slo.lab-checkout.budget_burned", op="at_most", value=-0.1
        ),
    ),
    (
        "lessons[1].checks[0].fact",
        lambda m: m["lessons"][1]["checks"][0].update(
            fact="slo.lab-checkout.burn", op="at_most", value=1
        ),
    ),
    (
        "lessons[1].checks[0].fact",
        lambda m: m["lessons"][1]["checks"][0].update(
            fact="slo.Lab_Checkout.budget_burned", op="at_most", value=1
        ),
    ),
    (
        "lessons[1].checks[0].fact",
        lambda m: m["lessons"][1]["checks"][0].update(fact="gameday.mood"),
    ),
    (
        "lessons[1].checks[0].value",
        lambda m: m["lessons"][1]["checks"][0].update(fact="gameday.passed", value=1),
    ),
    (
        "lessons[1].checks[0].op",
        lambda m: m["lessons"][1]["checks"][0].update(
            fact="gameday.score", op="in", value=[1]
        ),
    ),
    (
        "lessons[1].checks[0].value",
        lambda m: m["lessons"][1]["checks"][0].update(
            fact="gameday.runs", op="at_least", value=1.5
        ),
    ),
    (
        "lessons[1].checks[0].fact",
        lambda m: m["lessons"][1]["checks"][0].update(fact="run.0.hypothesis_before"),
    ),
    (
        "lessons[1].checks[0].fact",
        lambda m: m["lessons"][1]["checks"][0].update(fact="run.1.mood"),
    ),
    (
        "lessons[1].checks[0].fact",
        lambda m: m["lessons"][1]["checks"][0].update(
            fact="run.1.run.1.hypothesis_before"
        ),
    ),
    (
        "lessons[1].checks[0].fact",
        lambda m: m["lessons"][1]["checks"][0].update(
            fact="run.1.gameday.passed", value=True
        ),
    ),
    (
        "lessons[1].checks[0].value",
        lambda m: m["lessons"][1]["checks"][0].update(
            fact="run.2.objectives.rto", value="passed"
        ),
    ),
    (
        "lessons[1].checks[0].value",
        lambda m: m["lessons"][1]["checks"][0].update(fact="exit_code", value=-1),
    ),
]


@pytest.mark.parametrize(
    "field,change",
    BROKEN,
    ids=[f"{index}-{case[0]}" for index, case in enumerate(BROKEN)],
)
def test_a_broken_manifest_is_refused_naming_the_field(tmp_path, field, change):
    path = write(tmp_path, edited(change))
    with pytest.raises(ManifestError) as refused:
        load_manifest(path)
    assert field in refused.value.fields
    assert f"- {field}: " in str(refused.value)
    assert str(path) in str(refused.value)


def read_lesson(manifest: dict) -> dict:
    return manifest["lessons"][2]


def question(manifest: dict) -> dict:
    return read_lesson(manifest)["questions"][0]


def hook(manifest: dict) -> dict:
    return first(manifest)["before"][0]


# Each case starts from the manifest with hooks and a read lesson, and names
# the field it breaks and words of the reason.
BROKEN_KINDS = [
    (
        "lessons[2].experiment",
        "a read lesson runs nothing, so it has no experiment",
        lambda m: read_lesson(m).update(experiment="experiments/step.toon"),
    ),
    (
        "lessons[2].checks",
        "a read lesson runs nothing, so it has no checks",
        lambda m: read_lesson(m).update(checks=copy.deepcopy(first(m)["checks"])),
    ),
    (
        "lessons[2].phases",
        "a read lesson runs nothing, so it has no phases",
        lambda m: read_lesson(m).update(phases=[{"id": "a", "title": "A"}]),
    ),
    (
        "lessons[2].before",
        "a read lesson runs nothing, so it has no before",
        lambda m: read_lesson(m).update(before=copy.deepcopy(first(m)["before"])),
    ),
    (
        "lessons[2].timeout_s",
        "a read lesson runs nothing, so it has no timeout_s",
        lambda m: read_lesson(m).update(timeout_s=60),
    ),
    (
        "lessons[2].questions",
        "a read lesson needs one question or more",
        lambda m: read_lesson(m).pop("questions"),
    ),
    (
        "lessons[2].questions",
        "at least 1 item",
        lambda m: read_lesson(m).update(questions=[]),
    ),
    (
        "lessons[0].questions",
        "a run lesson is judged on its journal, so it has no questions",
        lambda m: first(m).update(questions=copy.deepcopy(READ_LESSON["questions"])),
    ),
    (
        "lessons[0].reading",
        "a run lesson is judged on its journal, so it has no reading",
        lambda m: first(m).update(reading=copy.deepcopy(READ_LESSON["reading"])),
    ),
    (
        "lessons[2].questions[0].answer",
        "Some run is not one of the choices",
        lambda m: question(m).update(answer="Some run"),
    ),
    (
        "lessons[2].questions[0].choices",
        "at least 2 items",
        lambda m: question(m).update(choices=["A run with a restore step"]),
    ),
    (
        "lessons[2].questions[0].choices[1]",
        "Any run of the day is already a choice above",
        lambda m: question(m).update(
            choices=["Any run of the day", "Any run of the day"],
            answer="Any run of the day",
        ),
    ),
    (
        "lessons[2].questions[1].id",
        "counts is already used above",
        lambda m: read_lesson(m)["questions"][1].update(id="counts"),
    ),
    (
        "lessons[2].questions[0].explain",
        "Field required",
        lambda m: question(m).pop("explain"),
    ),
    (
        "lessons[2].reading[0].kronika",
        "String should match pattern",
        lambda m: read_lesson(m)["reading"][0].update(kronika="dr"),
    ),
    (
        "lessons[2].reading[0].kronika",
        "String should match pattern",
        lambda m: read_lesson(m)["reading"][0].update(kronika="//evil.example/dr"),
    ),
    (
        "lessons[0].before[0].target",
        "the lab has no target bank to call; its targets are shop",
        lambda m: hook(m).update(target="bank"),
    ),
    (
        "lessons[0].before[0].call",
        "String should match pattern",
        lambda m: hook(m).update(call="admin/build"),
    ),
    (
        "lessons[0].before[0].call",
        "must stay under the target: no .. in the path",
        lambda m: hook(m).update(call="/admin/../secrets"),
    ),
    (
        "lessons[0].before[0].timeout_s",
        "greater than or equal to 1",
        lambda m: hook(m).update(timeout_s=0),
    ),
    (
        "lessons[0].before[0].timeout_s",
        "less than or equal to 600",
        lambda m: hook(m).update(timeout_s=601),
    ),
    (
        "lessons[0].before[0].body",
        "valid dictionary",
        lambda m: hook(m).update(body=["build", "1.1.0"]),
    ),
    (
        "lessons[0].before[0].method",
        "Extra inputs are not permitted",
        lambda m: hook(m).update(method="DELETE"),
    ),
]


@pytest.mark.parametrize(
    "field,reason,change",
    BROKEN_KINDS,
    ids=[f"{index}-{case[0]}" for index, case in enumerate(BROKEN_KINDS)],
)
def test_a_broken_hook_or_lesson_with_no_run_is_refused_naming_the_field(
    tmp_path, field, reason, change
):
    def broken(manifest):
        full(manifest)
        change(manifest)

    with pytest.raises(ManifestError) as refused:
        load_manifest(write(tmp_path, edited(broken)), targets=TARGETS)
    assert field in refused.value.fields
    assert reason in str(refused.value)


@pytest.mark.parametrize(
    "experiment,reason",
    [
        (
            LAB_EXPERIMENT.replace("environment: lab", "environment: demo"),
            "must set target.environment to lab, not demo",
        ),
        (
            LAB_EXPERIMENT.replace("  environment: lab\n", ""),
            "must set target.environment to lab, not none",
        ),
        (
            "title: lab step in load\nmethod[0]:\n",
            "must set target.environment to lab, not none",
        ),
        (
            LAB_EXPERIMENT.replace("title: lab step", "title: step"),
            "its title must start with 'lab ', not 'step in load'",
        ),
        (
            LAB_EXPERIMENT.replace("title: lab step in load", "title: laboratory"),
            "its title must start with 'lab ', not 'laboratory'",
        ),
        (
            LAB_EXPERIMENT.replace("title: lab step in load\n", ""),
            "its title must start with 'lab ', not none",
        ),
        (
            "title: lab step in load\ntarget: shop\n",
            "must set target.environment to lab, not none",
        ),
        (
            "title: lab step in load\ntarget\n",
            "cannot be read as an experiment: line 2: not a key line: target",
        ),
    ],
    ids=[
        "demo-environment",
        "no-environment",
        "no-target",
        "title-without-prefix",
        "title-laboratory",
        "no-title",
        "target-is-text",
        "unreadable",
    ],
)
def test_a_lab_experiment_must_run_in_the_lab_environment_with_a_lab_title(
    tmp_path, experiment, reason
):
    path = write(tmp_path, VALID, experiment)
    with pytest.raises(ManifestError) as refused:
        load_manifest(path)
    assert refused.value.fields == ("lessons[0].experiment", "lessons[1].experiment")
    assert reason in str(refused.value)


def test_a_symlink_out_of_the_lab_folder_is_not_an_experiment(tmp_path):
    outside = tmp_path / "outside.toon"
    outside.write_text("title: elsewhere\n")
    lab = tmp_path / "lab"
    lab.mkdir()
    path = write(lab, edited(lambda m: first(m).update(experiment="escape.toon")))
    (lab / "escape.toon").symlink_to(outside)
    with pytest.raises(ManifestError) as refused:
        load_manifest(path)
    assert refused.value.fields == ("lessons[0].experiment",)
    assert "inside the lab folder" in str(refused.value)


GAMEDAY = """\
title: lab the day
load:
  tool: oha
  script: http://shop:5000/checkout
experiments[2]:
  - path: first.toon
    compliance_maps[0]:
  - path: second.toon
    compliance_maps[0]:
"""


def write_gameday(
    folder: Path, gameday: str = GAMEDAY, experiment: str = LAB_EXPERIMENT
) -> Path:
    """A manifest whose lesson load-step runs a GameDay of two experiments."""
    day = "experiments/day.gameday.toon"
    path = write(folder, edited(lambda m: first(m).update(experiment=day)))
    (folder / day).write_text(gameday)
    for name in ("first.toon", "second.toon"):
        (folder / "experiments" / name).write_text(experiment)
    return path


def test_a_run_lesson_may_run_a_gameday_of_lab_experiments(tmp_path):
    manifest = load_manifest(write_gameday(tmp_path))
    experiments = (tmp_path / "experiments").resolve()
    day = manifest.lesson("load-step").experiment_file
    assert day == experiments / "day.gameday.toon"
    assert gameday_files(day) == (
        experiments / "first.toon",
        experiments / "second.toon",
    )
    assert gameday_files(manifest.lesson("baseline").experiment_file) == ()


@pytest.mark.parametrize(
    "gameday,experiment,reason",
    [
        (
            GAMEDAY.replace("title: lab the day", "title: the day"),
            LAB_EXPERIMENT,
            "its title must start with 'lab ', not 'the day'",
        ),
        (
            GAMEDAY,
            LAB_EXPERIMENT.replace("environment: lab", "environment: demo"),
            "names the experiment first.toon, which must set target.environment "
            "to lab, not demo",
        ),
        (
            GAMEDAY.replace("first.toon", "missing.toon"),
            LAB_EXPERIMENT,
            "names the experiment missing.toon, and there is no such file next "
            "to it",
        ),
        (
            GAMEDAY.replace("first.toon", "../first.toon"),
            LAB_EXPERIMENT,
            "names the experiment ../first.toon: each experiment of a GameDay "
            "is a file next to it",
        ),
        (
            GAMEDAY.replace("first.toon", "day.gameday.toon"),
            LAB_EXPERIMENT,
            "names the experiment day.gameday.toon, which is a GameDay",
        ),
        (
            "title: lab the day\nexperiments[0]:\n",
            LAB_EXPERIMENT,
            "a GameDay names one experiment or more",
        ),
    ],
    ids=["title", "environment", "missing", "outside", "nested", "empty"],
)
def test_a_gameday_runs_only_lab_experiments_next_to_it(
    tmp_path, gameday, experiment, reason
):
    with pytest.raises(ManifestError) as refused:
        load_manifest(write_gameday(tmp_path, gameday, experiment))
    assert refused.value.fields == ("lessons[0].experiment",)
    assert reason in str(refused.value)


@pytest.mark.parametrize(
    "text,reason",
    [
        (None, "cannot read"),
        ('{"format": ', "not JSON: line 1 column 12"),
        ('{"format": "a", "format": "b"}', "the key format appears twice"),
        ('{"lessons": [{"order": NaN}]}', "NaN"),
        (b"\xff\xfe", "not UTF-8 text"),
    ],
)
def test_a_manifest_file_that_is_not_clean_json_is_refused(tmp_path, text, reason):
    path = tmp_path / "lessons.json"
    if isinstance(text, bytes):
        path.write_bytes(text)
    elif text is not None:
        path.write_text(text)
    with pytest.raises(ManifestError) as refused:
        load_manifest(path)
    assert refused.value.fields == ("file",)
    assert reason in str(refused.value)


def test_a_manifest_that_is_not_an_object_is_refused(tmp_path):
    path = tmp_path / "lessons.json"
    path.write_text("[]")
    with pytest.raises(ManifestError) as refused:
        load_manifest(path)
    assert refused.value.fields == ("manifest",)


def test_every_problem_is_named_not_only_the_first(tmp_path):
    def two_problems(manifest):
        first(manifest).update(order=0)
        manifest["lessons"][1].pop("title")

    with pytest.raises(ManifestError) as refused:
        load_manifest(write(tmp_path, edited(two_problems)))
    assert refused.value.fields == ("lessons[0].order", "lessons[1].title")


def test_lessons_load_only_through_the_loader_that_knows_their_folder():
    with pytest.raises(ValidationError, match="load_manifest"):
        Manifest.model_validate(VALID)


def test_parameter_values_stay_inside_their_ranges(tmp_path):
    lesson = load_manifest(write(tmp_path, VALID)).lesson("load-step")
    assert lesson.parameter_values() == {"rate_rps": 10}
    assert lesson.parameter_values({"rate_rps": 50}) == {"rate_rps": 50}
    assert lesson.parameter_values({"rate_rps": 1.5}) == {"rate_rps": 1.5}
    for value in (51, 0, 0.5, math.inf):
        with pytest.raises(ValueError, match="rate_rps must be between 1 and 50"):
            lesson.parameter_values({"rate_rps": value})
    for value in (True, "20", None, math.nan):
        with pytest.raises(ValueError, match="rate_rps must be a number"):
            lesson.parameter_values({"rate_rps": value})
    with pytest.raises(ValueError, match="no parameter speed"):
        lesson.parameter_values({"speed": 1})


@pytest.mark.parametrize(
    "check,facts,holds",
    [
        (
            {"fact": "status", "op": "in", "value": ["completed", "deviated"]},
            {"status": "deviated"},
            True,
        ),
        (
            {"fact": "status", "op": "in", "value": ["completed", "deviated"]},
            {"status": "aborted"},
            False,
        ),
        ({"fact": "status", "op": "in", "value": ["completed"]}, {}, False),
        (
            {"fact": "status", "op": "in", "value": ["completed"]},
            {"status": None},
            False,
        ),
        (
            {"fact": "status", "op": "equals", "value": "halted"},
            {"status": "halted"},
            True,
        ),
        (
            {"fact": "hypothesis_after", "op": "equals", "value": True},
            {"hypothesis_after": True},
            True,
        ),
        (
            {"fact": "hypothesis_after", "op": "equals", "value": True},
            {"hypothesis_after": 1},
            False,
        ),
        (
            {"fact": "load_result", "op": "equals", "value": False},
            {"load_result": 0},
            False,
        ),
        ({"fact": "rollbacks", "op": "equals", "value": 1}, {"rollbacks": True}, False),
        ({"fact": "rollbacks", "op": "equals", "value": 2}, {"rollbacks": 2}, True),
        (
            {"fact": "rollback_failures", "op": "at_most", "value": 0},
            {"rollback_failures": 0},
            True,
        ),
        (
            {"fact": "rollback_failures", "op": "at_most", "value": 0},
            {"rollback_failures": 1},
            False,
        ),
        ({"fact": "rollbacks", "op": "at_least", "value": 2}, {"rollbacks": 2}, True),
        ({"fact": "rollbacks", "op": "at_least", "value": 2}, {"rollbacks": 1}, False),
        (
            {"fact": "rollbacks", "op": "at_least", "value": 1},
            {"rollbacks": True},
            False,
        ),
        # A body value a step got may be text: a bound on a number is not
        # met by it, and the check fails instead of raising.
        (
            {"fact": "step.paid.body.payment.fallbacks", "op": "at_least", "value": 1},
            {"step.paid.body.payment.fallbacks": "many"},
            False,
        ),
        (
            {"fact": "step.paid.body.payment.fallbacks", "op": "at_least", "value": 1},
            {"step.paid.body.payment.fallbacks": 2},
            True,
        ),
        (
            {"fact": "rpo_measured_s", "op": "at_most", "value": 5},
            {"rpo_measured_s": 4.5},
            True,
        ),
        (
            {"fact": "rpo_measured_s", "op": "at_most", "value": 5},
            {"rpo_measured_s": 5.5},
            False,
        ),
        (
            {"fact": "rpo_measured_s", "op": "at_most", "value": 5},
            {"rpo_measured_s": None},
            False,
        ),
        (
            {"fact": "rpo_measured_s", "op": "equals", "value": 3},
            {"rpo_measured_s": 3.0},
            True,
        ),
        (
            {"fact": "rto_measured_s", "op": "at_most", "value": 30},
            {"rto_measured_s": 12.9},
            True,
        ),
        (
            {"fact": "rto_measured_s", "op": "at_most", "value": 30},
            {"rto_measured_s": None},
            False,
        ),
        (
            {"fact": "objectives.rto-api", "op": "equals", "value": "met"},
            {"objectives.rto-api": "met"},
            True,
        ),
        (
            {"fact": "objectives.rto-api", "op": "equals", "value": "met"},
            {"objectives.rto-api": "breached"},
            False,
        ),
        (
            {"fact": "load.latency_p95_ms", "op": "at_most", "value": 50},
            {"load.latency_p95_ms": 21.4},
            True,
        ),
        (
            {"fact": "load.latency_p95_ms", "op": "at_most", "value": 50},
            {"load.latency_p95_ms": 80.2},
            False,
        ),
        (
            {"fact": "load.latency_p99_ms", "op": "at_least", "value": 200},
            {"load.latency_p99_ms": None},
            False,
        ),
        (
            {"fact": "load.throughput_rps", "op": "at_least", "value": 300},
            {"load.throughput_rps": 391.5},
            True,
        ),
        (
            {"fact": "load.error_rate", "op": "at_most", "value": 0},
            {"load.error_rate": 0.01},
            False,
        ),
        (
            {"fact": "load.total_requests", "op": "at_least", "value": 1000},
            {"load.total_requests": 5821},
            True,
        ),
        (
            {"fact": "load.total_requests", "op": "at_least", "value": 1000},
            {"load.total_requests": 5821.5},
            False,
        ),
        (
            {"fact": "step.writes-to", "op": "equals", "value": "lab-pg-standby:5432"},
            {"step.writes-to": "lab-pg-standby:5432"},
            True,
        ),
        (
            {"fact": "step.writes-to", "op": "equals", "value": "lab-pg-standby:5432"},
            {"step.writes-to": "lab-pg-primary:5432"},
            False,
        ),
        (
            {"fact": "step.writes-to", "op": "in", "value": ["a:1", "b:2"]},
            {"step.writes-to": "b:2"},
            True,
        ),
        # A step that printed nothing has no fact.
        (
            {"fact": "step.writes-to", "op": "equals", "value": "lab-pg-standby:5432"},
            {},
            False,
        ),
        (
            {"fact": "windows.cover_outage", "op": "equals", "value": True},
            {"windows.cover_outage": True},
            True,
        ),
        # A run that saw no outage, or did not recover, has no window facts.
        (
            {"fact": "windows.cover_outage", "op": "equals", "value": True},
            {},
            False,
        ),
        (
            {"fact": "windows.with_errors_during_outage", "op": "at_least", "value": 2},
            {"windows.with_errors_during_outage": 5},
            True,
        ),
        (
            {"fact": "windows.during_outage", "op": "at_least", "value": 2},
            {"windows.during_outage": 1},
            False,
        ),
        (
            {"fact": "slo.lab-checkout.budget_burned", "op": "at_most", "value": 0.01},
            {"slo.lab-checkout.budget_burned": 0.0012},
            True,
        ),
        (
            {"fact": "slo.lab-checkout.budget_burned", "op": "at_most", "value": 0.01},
            {"slo.lab-checkout.budget_burned": None},
            False,
        ),
        (
            {"fact": "slo.lab-checkout.downtime_seen_s", "op": "at_least", "value": 3},
            {"slo.lab-checkout.downtime_seen_s": 12.4},
            True,
        ),
        (
            {"fact": "slo.lab-checkout.bad_events", "op": "at_least", "value": 1},
            {"slo.lab-checkout.bad_events": 0},
            False,
        ),
        (
            {"fact": "slo.lab-checkout.valid_events", "op": "at_least", "value": 1},
            {"slo.lab-checkout.valid_events": 60},
            True,
        ),
        (
            {"fact": "slo.lab-checkout.rts_met", "op": "equals", "value": False},
            {"slo.lab-checkout.rts_met": False},
            True,
        ),
        # Not known: no alert of the SLO would detect the outage.
        (
            {"fact": "slo.lab-checkout.rts_met", "op": "equals", "value": False},
            {"slo.lab-checkout.rts_met": None},
            False,
        ),
        # The facts of a GameDay journal: the day, and each of its runs.
        (
            {"fact": "gameday.score", "op": "at_least", "value": 0.9},
            {"gameday.score": 0.97},
            True,
        ),
        (
            {"fact": "gameday.score", "op": "at_least", "value": 0.9},
            {"gameday.score": 0.85},
            False,
        ),
        (
            {"fact": "gameday.passed", "op": "equals", "value": True},
            {"gameday.passed": False},
            False,
        ),
        (
            {"fact": "gameday.stopped", "op": "equals", "value": False},
            {"gameday.stopped": False},
            True,
        ),
        (
            {"fact": "gameday.runs", "op": "equals", "value": 2},
            {"gameday.runs": 2},
            True,
        ),
        # A load that was not measured has no load impact.
        (
            {"fact": "gameday.load_impact", "op": "at_least", "value": 0.5},
            {"gameday.load_impact": None},
            False,
        ),
        (
            {"fact": "gameday.load_impact", "op": "at_most", "value": 0.99},
            {"gameday.load_impact": 0.91},
            True,
        ),
        (
            {"fact": "run.2.objectives.rto", "op": "equals", "value": "met"},
            {"run.2.objectives.rto": "met"},
            True,
        ),
        (
            {"fact": "run.2.objectives.rto", "op": "equals", "value": "met"},
            {"run.1.objectives.rto": "met"},
            False,
        ),
        (
            {
                "fact": "run.1.step.how-the-shop-paid",
                "op": "equals",
                "value": "fallback",
            },
            {"run.1.step.how-the-shop-paid": "waited"},
            False,
        ),
        (
            {"fact": "run.2.rto_measured_s", "op": "at_least", "value": 1},
            {"run.2.rto_measured_s": 11.2},
            True,
        ),
        (
            {"fact": "run.12.status", "op": "equals", "value": "completed"},
            {"run.12.status": "completed"},
            True,
        ),
        (
            {"fact": "exit_code", "op": "equals", "value": 0},
            {"exit_code": 0},
            True,
        ),
        (
            {"fact": "exit_code", "op": "equals", "value": 0},
            {"exit_code": 1},
            False,
        ),
    ],
)
def test_a_check_holds_only_when_its_journal_fact_matches(check, facts, holds):
    assert Check.model_validate(check).holds(facts) is holds


def test_a_lesson_names_the_checks_a_journal_fails(tmp_path):
    lesson = load_manifest(write(tmp_path, VALID)).lesson("load-step")
    assert lesson.failed_checks({"status": "completed", "rollbacks": 1}) == ()
    failed = lesson.failed_checks({"status": "aborted", "rollbacks": 1})
    assert [check.fact for check in failed] == ["status"]
    assert len(lesson.failed_checks({})) == 2


class FaultLesson(Lesson):
    """A lab that adds a field of its own to every lesson."""

    fault: Literal["latency", "http-errors"]


def test_a_lab_adds_its_own_lesson_fields(tmp_path):
    with_fault = edited(
        lambda m: [lesson.update(fault="latency") for lesson in m["lessons"]]
    )
    path = write(tmp_path, with_fault)
    manifest = load_manifest(path, Manifest[FaultLesson])
    assert manifest.lesson("load-step").fault == "latency"
    with pytest.raises(ManifestError) as refused:
        load_manifest(path)
    assert "lessons[0].fault" in refused.value.fields
    first(with_fault)["fault"] = "disk-full"
    with pytest.raises(ManifestError) as refused:
        load_manifest(write(tmp_path, with_fault), Manifest[FaultLesson])
    assert refused.value.fields == ("lessons[0].fault",)


def test_the_committed_schema_is_the_schema_of_the_models():
    text = json.dumps(manifest_schema(), indent=2) + "\n"
    if os.environ.get("TUMULT_BLESS") == "1":
        SCHEMA.write_text(text)
    assert SCHEMA.read_text() == text
    schema = json.loads(text)
    lesson = schema["$defs"]["Lesson"]
    assert schema["additionalProperties"] is False
    assert schema["required"] == ["format", "lab", "lessons"]
    assert schema["properties"]["format"]["const"] == "tumult-lab-lessons/v2"
    assert set(lesson["required"]) >= {"id", "order", "title", "teaches"}
    assert lesson["properties"]["parameters"]["additionalProperties"] is False
    assert {"Hook", "Question", "Reading"} <= set(schema["$defs"])
    # Each kind of lesson has fields of its own, and no field of the other kind.
    (kinds,) = lesson["allOf"]
    assert kinds["if"] == {
        "properties": {"kind": {"const": "read"}},
        "required": ["kind"],
    }
    assert kinds["then"]["required"] == ["questions"]
    assert kinds["then"]["properties"]["experiment"] is False
    assert kinds["then"]["properties"]["before"] is False
    assert kinds["else"]["required"] == ["experiment", "phases", "checks"]
    assert kinds["else"]["properties"] == {"reading": False, "questions": False}


FALLBACKS = "step.how-the-shop-paid.body.payment.fallbacks"
WAITED = {"fact": FALLBACKS, "op": "equals", "value": 0, "missing": 0}


@pytest.mark.parametrize(
    "facts, holds",
    [
        # The body was read and has no count: the shop waited, as before.
        ({"step.how-the-shop-paid.body.payment.calls": 8}, True),
        ({FALLBACKS: 0}, True),
        ({FALLBACKS: 2}, False),
        # The body has no payment block: the shop does not call the
        # payment provider, and the check fails.
        ({"step.how-the-shop-paid.body.status": "ok"}, False),
        # No body of the step was read: the check fails.
        ({}, False),
        ({"step.other.body.payment.calls": 8}, False),
    ],
)
def test_a_missing_body_value_reads_as_its_missing_value_when_its_block_was_read(
    facts, holds
):
    assert Check.model_validate(WAITED).holds(facts) is holds


def test_only_a_body_value_takes_a_missing_value():
    with pytest.raises(ValueError, match="missing"):
        Check.model_validate(
            {"fact": "status", "op": "equals", "value": "completed", "missing": "x"}
        )


def test_a_check_with_no_missing_value_reads_as_before():
    check = {"fact": "status", "op": "equals", "value": "completed"}

    assert Check.model_validate(check).model_dump() == check
    assert Check.model_validate(WAITED).model_dump() == WAITED

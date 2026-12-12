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
    load_manifest,
    manifest_schema,
)

SCHEMA = Path(__file__).resolve().parents[1] / "lesson-manifest.schema.json"
VALID = {
    "format": "tumult-lab-lessons/v1",
    "lessons": [
        {
            "id": "load-step",
            "order": 2,
            "title": "A step in load",
            "description": "Raise the request rate in one step.",
            "teaches": "Latency grows before errors do.",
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
    assert [lesson.id for lesson in manifest.lessons] == ["baseline", "load-step"]
    step = manifest.lesson("load-step")
    assert step.title == "A step in load"
    assert step.teaches == "Latency grows before errors do."
    assert step.experiment == (tmp_path / "experiments/step.toon").resolve()
    assert step.parameters["rate_rps"].default == 10
    assert [phase.id for phase in step.phases] == ["baseline", "load"]
    assert [check.fact for check in step.checks] == ["status", "rollbacks"]
    assert manifest.lesson("baseline").parameters == {}
    with pytest.raises(ValueError, match="Unknown lesson"):
        manifest.lesson("missing")


BROKEN = [
    ("format", lambda m: m.update(format="tumult-lab-lessons/v9")),
    ("format", lambda m: m.pop("format")),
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
            {"fact": "objectives.rto-api", "op": "equals", "value": "met"},
            {"objectives.rto-api": "met"},
            True,
        ),
        (
            {"fact": "objectives.rto-api", "op": "equals", "value": "met"},
            {"objectives.rto-api": "breached"},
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
    assert set(lesson["required"]) >= {
        "id",
        "order",
        "title",
        "teaches",
        "experiment",
        "phases",
        "checks",
    }
    assert lesson["properties"]["parameters"]["additionalProperties"] is False

"""Lesson manifest: each lab lists its lessons as data in one JSON file.

A lab loads its manifest at start with `load_manifest`. A manifest that is not
valid stops the lab with a `ManifestError` that names each broken field. The
JSON Schema of the format is `lesson-manifest.schema.json` in the kit folder;
`manifest_schema()` makes it from the models below.

A lab adds fields of its own by subclassing `Lesson`, and loads its manifest
with `Manifest[ItsLesson]`.

Every experiment of a lab runs in the environment `lab` (`target.environment`)
and has a title that starts with `lab `. So in Krönika its runs are in the
environment `lab`, and the score tree puts them under the team `learners`.
The loader refuses an experiment file that does not.
"""

import json
import math
import re
from collections.abc import Callable, Mapping
from pathlib import Path
from typing import Annotated, Any, Literal, NamedTuple, Self, overload

from pydantic import (
    BaseModel,
    BeforeValidator,
    ConfigDict,
    Field,
    StrictInt,
    StrictStr,
    StringConstraints,
    ValidationError,
    ValidationInfo,
    field_validator,
    model_validator,
)
from pydantic_core import ErrorDetails

from labkit import journal_reader

LAB_ENVIRONMENT = "lab"
LAB_TITLE_PREFIX = "lab "
STATUSES = ("completed", "deviated", "aborted", "failed", "interrupted", "halted")
OBJECTIVE_STATES = ("met", "breached", "inconclusive")
OBJECTIVE = re.compile(r"objectives\.[A-Za-z0-9_.:-]{1,120}")
SCHEMA_DIALECT = "https://json-schema.org/draft/2020-12/schema"

Id = Annotated[str, StringConstraints(strict=True, pattern=r"^[a-z0-9-]{1,80}$")]
Name = Annotated[str, StringConstraints(strict=True, pattern=r"^[a-z][a-z0-9_]{0,39}$")]
Title = Annotated[
    str,
    StringConstraints(strict=True, strip_whitespace=True, min_length=1, max_length=120),
]
Sentence = Annotated[
    str,
    StringConstraints(strict=True, strip_whitespace=True, min_length=1, max_length=400),
]


def _number(value: object) -> object:
    if (
        isinstance(value, bool)
        or not isinstance(value, (int, float))
        or not math.isfinite(value)
    ):
        raise ValueError("must be a finite number")
    return value


Number = Annotated[int | float, BeforeValidator(_number)]


class Problem(ValueError):
    """A broken field below the place a validator runs, such as `[1].id`."""

    def __init__(self, field: str, reason: str) -> None:
        super().__init__(reason)
        self.field = field


class ManifestError(ValueError):
    """A lesson manifest that a lab cannot start with. It names each broken field."""

    def __init__(self, path: Path, problems: list[tuple[str, str]]) -> None:
        self.path = path
        self.problems = tuple(problems)
        lines = "\n".join(f"- {field}: {reason}" for field, reason in self.problems)
        super().__init__(f"Lesson manifest {path} is broken:\n{lines}")

    @property
    def fields(self) -> tuple[str, ...]:
        return tuple(field for field, _ in self.problems)


class Fact(NamedTuple):
    """What a check may ask of one fact of a journal."""

    ops: frozenset[str]
    accepts: Callable[[object], bool]
    says: str


def _is_flag(value: object) -> bool:
    return isinstance(value, bool)


def _is_count(value: object) -> bool:
    return isinstance(value, int) and not isinstance(value, bool) and value >= 0


def _is_amount(value: object) -> bool:
    return (
        isinstance(value, (int, float))
        and not isinstance(value, bool)
        and math.isfinite(value)
        and value >= 0
    )


TEXT = frozenset({"equals", "in"})
FLAG = frozenset({"equals"})
NUMBER = frozenset({"equals", "at_least", "at_most"})
YES_NO = Fact(FLAG, _is_flag, "true or false")
COUNT = Fact(NUMBER, _is_count, "a whole number, 0 or more")
# The facts follow the names of `facts()` in scripts/check-proof-journals.py.
FACTS = {
    "status": Fact(
        TEXT, lambda value: value in STATUSES, "one of " + ", ".join(STATUSES)
    ),
    "hypothesis_before": YES_NO,
    "hypothesis_after": YES_NO,
    "rollbacks": COUNT,
    "rollback_failures": COUNT,
    "load_result": YES_NO,
    "rpo_measured_s": Fact(NUMBER, _is_amount, "a number, 0 or more"),
}
OBJECTIVE_FACT = Fact(
    TEXT,
    lambda value: value in OBJECTIVE_STATES,
    "one of " + ", ".join(OBJECTIVE_STATES),
)


def fact_named(name: str) -> Fact | None:
    """The fact a check names: one of `FACTS`, or `objectives.<id>`."""
    if OBJECTIVE.fullmatch(name):
        return OBJECTIVE_FACT
    return FACTS.get(name)


def _lab_experiment_problem(path: Path) -> str | None:
    """Why the experiment file at `path` is not one a lab runs; None when it is."""
    try:
        document = journal_reader.read_toon(path.read_text(encoding="utf-8"))
    except (OSError, UnicodeError, ValueError) as error:
        return f"cannot be read as an experiment: {error}"
    if not isinstance(document, dict):
        return "cannot be read as an experiment: it has no keys"
    target = document.get("target")
    environment = target.get("environment") if isinstance(target, dict) else None
    if environment != LAB_ENVIRONMENT:
        return (
            f"must set target.environment to {LAB_ENVIRONMENT}, not "
            f"{environment or 'none'}, so its runs are in the lab environment "
            "of Krönika"
        )
    title = document.get("title")
    if not isinstance(title, str) or not title.startswith(LAB_TITLE_PREFIX):
        shown = f"'{title}'" if isinstance(title, str) else "none"
        return (
            f"its title must start with '{LAB_TITLE_PREFIX}', not {shown}, so "
            "Krönika puts its runs under the team learners"
        )
    return None


def _unique(field: str, values: list[Any]) -> None:
    """Raise a Problem at the first item whose `field` an earlier item has."""
    seen: set[Any] = set()
    for index, value in enumerate(values):
        if value in seen:
            raise Problem(f"[{index}].{field}", f"{value} is already used above")
        seen.add(value)


class Parameter(BaseModel):
    """A value the learner may set for a lesson, inside a range."""

    model_config = ConfigDict(extra="forbid", frozen=True)

    min: Number = Field(description="The lowest value allowed.")
    max: Number = Field(description="The highest value allowed.")
    default: Number = Field(description="The value when the learner sets none.")

    @model_validator(mode="after")
    def _default_in_range(self) -> Self:
        if self.min > self.max:
            raise Problem("min", f"{self.min} is above max {self.max}")
        if not self.min <= self.default <= self.max:
            raise Problem(
                "default", f"{self.default} is outside {self.min} to {self.max}"
            )
        return self

    def value(self, name: str, given: object) -> int | float:
        """`given` when it is a number inside the range; else a ValueError."""
        if (
            isinstance(given, bool)
            or not isinstance(given, (int, float))
            or math.isnan(given)
        ):
            raise ValueError(f"{name} must be a number")
        if not self.min <= given <= self.max:
            raise ValueError(
                f"{name} must be between {self.min} and {self.max}, not {given}"
            )
        return given


class Phase(BaseModel):
    """One step of a lesson run, in the order the learner sees it."""

    model_config = ConfigDict(extra="forbid", frozen=True)

    id: Id = Field(description="The name of the step in run records.")
    title: Title = Field(description="The name the learner sees.")


class Check(BaseModel):
    """A test of one fact of the run's journal, such as its status."""

    model_config = ConfigDict(extra="forbid", frozen=True)

    fact: StrictStr = Field(
        description="A journal fact: status, hypothesis_before, hypothesis_after, "
        "rollbacks, rollback_failures, load_result, rpo_measured_s or "
        "objectives.<objective id>."
    )
    op: Literal["equals", "in", "at_least", "at_most"] = Field(
        description="How the fact is compared with the value."
    )
    value: Any = Field(description="One value, or a list of values for `in`.")

    @model_validator(mode="after")
    def _fits_the_fact(self) -> Self:
        fact = fact_named(self.fact)
        if fact is None:
            known = ", ".join(FACTS)
            raise Problem(
                "fact",
                f"{self.fact} is not a journal fact: use {known} or objectives.<id>",
            )
        if self.op not in fact.ops:
            ops = " or ".join(sorted(fact.ops))
            raise Problem("op", f"{self.fact} takes {ops}, not {self.op}")
        values = self.value if self.op == "in" else [self.value]
        if self.op == "in" and (not isinstance(values, list) or not values):
            raise Problem("value", "in takes a list of one or more values")
        wrong = [value for value in values if not fact.accepts(value)]
        if wrong:
            raise Problem("value", f"{json.dumps(wrong[0])} is not {fact.says}")
        return self

    def holds(self, facts: Mapping[str, object]) -> bool:
        """True when `facts` has the fact and it passes. A missing fact fails."""
        seen = facts.get(self.fact)
        fact = fact_named(self.fact)
        if fact is None or not fact.accepts(seen):
            return False
        match self.op:
            case "in":
                return seen in self.value
            case "at_least":
                return bool(self.value <= seen)
            case "at_most":
                return bool(self.value >= seen)
        return seen == self.value


class Lesson(BaseModel):
    """One lesson: what it teaches, the experiment it runs and how it is judged."""

    model_config = ConfigDict(extra="forbid", frozen=True)

    id: Id = Field(description="The lesson name in URLs and run records.")
    order: StrictInt = Field(ge=1, description="The place in the lesson list.")
    title: Title = Field(description="The name the learner sees.")
    description: Sentence = Field(description="What the lesson does, in one line.")
    teaches: Sentence = Field(description="What the learner takes away.")
    experiment: Path = Field(
        description="The experiment file, relative to the manifest folder."
    )
    parameters: dict[Name, Parameter] = Field(
        default_factory=dict,
        description="The values a learner may set, each with its range.",
        json_schema_extra={"additionalProperties": False},
    )
    phases: list[Phase] = Field(
        min_length=1, description="The steps of a run, in order."
    )
    checks: list[Check] = Field(
        min_length=1, description="Tests of the journal that a good run passes."
    )

    @field_validator("experiment")
    @classmethod
    def _inside_the_lab(cls, experiment: Path, info: ValidationInfo) -> Path:
        folder = (info.context or {}).get("folder")
        if folder is None:
            raise ValueError(
                "read lessons with load_manifest, which knows their folder"
            )
        if experiment.is_absolute() or ".." in experiment.parts:
            raise ValueError(
                "must be a path inside the lab folder, such as experiments/name.toon"
            )
        path = (folder / experiment).resolve()
        if not path.is_relative_to(folder.resolve()):
            raise ValueError("must be a path inside the lab folder; this one leads out")
        if not path.is_file():
            raise ValueError(f"there is no file {experiment} next to the manifest")
        problem = _lab_experiment_problem(path)
        if problem:
            raise ValueError(f"the experiment {experiment} {problem}")
        return path

    @field_validator("phases")
    @classmethod
    def _phases_differ(cls, phases: list[Phase]) -> list[Phase]:
        _unique("id", [phase.id for phase in phases])
        return phases

    def parameter_values(
        self, given: Mapping[str, object] | None = None
    ) -> dict[str, int | float]:
        """The values for a run: each default, or the given value inside its range."""
        given = given or {}
        unknown = sorted(set(given) - set(self.parameters))
        if unknown:
            raise ValueError(f"Lesson {self.id} has no parameter {unknown[0]}")
        return {
            name: parameter.value(name, given.get(name, parameter.default))
            for name, parameter in self.parameters.items()
        }

    def failed_checks(self, facts: Mapping[str, object]) -> tuple[Check, ...]:
        """The checks that the facts of a journal do not pass, in manifest order."""
        return tuple(check for check in self.checks if not check.holds(facts))


class Manifest[L: Lesson](BaseModel):
    """The lessons of one lab, kept in their order.

    The loader also checks what a schema cannot: ids and orders differ,
    phase ids differ, each experiment file is in the lab folder, each default
    is inside its range, and each check fits the fact it names.
    """

    model_config = ConfigDict(extra="forbid", frozen=True)

    format: Literal["tumult-lab-lessons/v1"] = Field(
        description="The version of this format."
    )
    lessons: list[L] = Field(min_length=1, description="The lessons.")

    @field_validator("lessons")
    @classmethod
    def _in_order(cls, lessons: list[Lesson]) -> list[Lesson]:
        _unique("id", [lesson.id for lesson in lessons])
        _unique("order", [lesson.order for lesson in lessons])
        return sorted(lessons, key=lambda lesson: lesson.order)

    def lesson(self, lesson_id: str) -> L:
        """The lesson with this id; a ValueError when there is none."""
        for lesson in self.lessons:
            if lesson.id == lesson_id:
                return lesson
        raise ValueError("Unknown lesson")


def _field(location: tuple[int | str, ...]) -> str:
    """A pydantic error location as a field path, such as `lessons[0].title`."""
    text = ""
    for part in location:
        if isinstance(part, int):
            text += f"[{part}]"
        elif part != "[key]":
            text += f".{part}" if text else part
    return text or "manifest"


def _problem(error: ErrorDetails) -> tuple[str, str]:
    field = _field(error["loc"])
    cause = error.get("ctx", {}).get("error")
    if isinstance(cause, Problem):
        joint = "" if cause.field.startswith("[") else "."
        return field + joint + cause.field, str(cause)
    if isinstance(cause, ValueError):
        return field, str(cause)
    return field, error["msg"]


def _object(pairs: list[tuple[str, Any]]) -> dict[str, Any]:
    result: dict[str, Any] = {}
    for key, value in pairs:
        if key in result:
            raise ValueError(f"the key {key} appears twice in one object")
        result[key] = value
    return result


def _constant(name: str) -> None:
    raise ValueError(f"{name} is not a JSON number")


def _read(path: Path) -> object:
    """The JSON value of the file; a ManifestError on the field `file` if not."""
    try:
        text = path.read_text(encoding="utf-8")
    except UnicodeDecodeError as error:
        raise ManifestError(path, [("file", "it is not UTF-8 text")]) from error
    except OSError as error:
        reason = f"cannot read it: {error.strerror or error}"
        raise ManifestError(path, [("file", reason)]) from error
    try:
        return json.loads(text, object_pairs_hook=_object, parse_constant=_constant)
    except json.JSONDecodeError as error:
        reason = f"not JSON: line {error.lineno} column {error.colno}: {error.msg}"
        raise ManifestError(path, [("file", reason)]) from error
    except ValueError as error:
        raise ManifestError(path, [("file", str(error))]) from error


@overload
def load_manifest(path: Path) -> Manifest[Lesson]: ...
@overload
def load_manifest[M: Manifest[Any]](path: Path, model: type[M]) -> M: ...
def load_manifest(path: Path, model: type[Manifest[Any]] = Manifest) -> Manifest[Any]:
    """Read and check a lesson manifest; a ManifestError names each broken field.

    `model` is `Manifest[ItsLesson]` for a lab that adds lesson fields.
    """
    data = _read(path)
    try:
        return model.model_validate(data, context={"folder": path.parent})
    except ValidationError as error:
        problems = [_problem(item) for item in error.errors()]
        raise ManifestError(path, problems) from error


def manifest_schema() -> dict[str, Any]:
    """The JSON Schema of the manifest format, as in lesson-manifest.schema.json."""
    schema = Manifest[Lesson].model_json_schema()
    return {"$schema": SCHEMA_DIALECT, **schema, "title": "Tumult lab lesson manifest"}

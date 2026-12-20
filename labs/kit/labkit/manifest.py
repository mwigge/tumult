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

A run lesson may run a GameDay instead: its `experiment` is then a GameDay
file, whose title starts with `lab ` and whose experiments are lab
experiments next to it (`gameday_files`).

A manifest names its lab (`lab`). A lesson may need other lessons first
(`requires`). A run lesson runs an experiment, may call the control API of a
lab target before and after the run (`before`, `after`), and has a time
limit (`timeout_s`). A read lesson (`kind: read`) runs nothing: the learner
reads (`reading`) and answers its questions (`questions`).
"""

import json
import math
import re
from collections.abc import Callable, Collection, Mapping
from pathlib import Path
from typing import Annotated, Any, Literal, NamedTuple, Self, overload

from pydantic import (
    BaseModel,
    BeforeValidator,
    ConfigDict,
    Field,
    SerializerFunctionWrapHandler,
    StrictInt,
    StrictStr,
    StringConstraints,
    ValidationError,
    ValidationInfo,
    field_validator,
    model_serializer,
    model_validator,
)
from pydantic_core import ErrorDetails

from labkit import journal_reader
from labkit.slo import BANDS
from labkit.slo import RESULTS as SLO_CHECK_RESULTS

FORMAT = "tumult-lab-lessons/v2"
OLD_FORMAT = "tumult-lab-lessons/v1"
LAB_ENVIRONMENT = "lab"
LAB_TITLE_PREFIX = "lab "
STATUSES = ("completed", "deviated", "aborted", "failed", "interrupted", "halted")
OBJECTIVE_STATES = ("met", "breached", "inconclusive")
OBJECTIVE = re.compile(r"objectives\.[A-Za-z0-9_.:-]{1,120}")
STEP = re.compile(r"step\.[A-Za-z0-9_.:-]{1,120}")
# A value of the JSON body a tumult-http step got: `step.<name>.body.<key>`,
# with a `.<key>` for each object it is in (labkit.journal).
STEP_BODY = re.compile(
    r"step\.[A-Za-z0-9_:-]{1,120}\.body(?:\.[A-Za-z0-9_-]{1,64}){1,8}"
)
# What a run cost an SLO its objectives name: `slo.<SLO id>.<number>`.
SLO = re.compile(r"slo\.[a-z0-9]+(?:-[a-z0-9]+)*\.(\w+)")
SCHEMA_DIALECT = "https://json-schema.org/draft/2020-12/schema"
# The time limit of a run before the limit was a field, and the longest one.
DEFAULT_TIMEOUT_S = 45
MAX_TIMEOUT_S = 3600
DEFAULT_HOOK_TIMEOUT_S = 30
MAX_HOOK_TIMEOUT_S = 600
# The fields of each kind of lesson. A lesson of one kind has none of the other.
RUN_ONLY = (
    "experiment",
    "parameters",
    "phases",
    "checks",
    "before",
    "after",
    "timeout_s",
)
READ_ONLY = ("reading", "questions")

Id = Annotated[str, StringConstraints(strict=True, pattern=r"^[a-z0-9-]{1,80}$")]
# The id of a lab is also its path in the labs shell, such as `chaos`.
LabId = Annotated[
    str, StringConstraints(strict=True, pattern=r"^[a-z][a-z0-9-]{0,30}$")
]
Name = Annotated[str, StringConstraints(strict=True, pattern=r"^[a-z][a-z0-9_]{0,39}$")]
TargetName = Annotated[
    str, StringConstraints(strict=True, pattern=r"^[a-z][a-z0-9-]{0,39}$")
]
# A path of the control API of a target, such as /admin/build.
CallPath = Annotated[
    str,
    StringConstraints(strict=True, pattern=r"^(?:/[A-Za-z0-9_.-]{1,80}){1,10}$"),
]
# A page of Krönika, such as /dr or /scores?view=dora.
PagePath = Annotated[
    str,
    StringConstraints(strict=True, pattern=r"^(?:/[A-Za-z0-9_.?=&%-]{1,80}){1,10}$"),
]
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


def _is_number(value: object) -> bool:
    return (
        isinstance(value, (int, float))
        and not isinstance(value, bool)
        and math.isfinite(value)
    )


def _is_body_value(value: object) -> bool:
    return isinstance(value, (str, bool)) or _is_number(value)


TEXT = frozenset({"equals", "in"})
FLAG = frozenset({"equals"})
NUMBER = frozenset({"equals", "at_least", "at_most"})
YES_NO = Fact(FLAG, _is_flag, "true or false")
COUNT = Fact(NUMBER, _is_count, "a whole number, 0 or more")
AMOUNT = Fact(NUMBER, _is_amount, "a number, 0 or more")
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
    **{
        f"load.{name}": COUNT if name == "total_requests" else AMOUNT
        for name in journal_reader.LOAD_FACTS
    },
    "rto_measured_s": AMOUNT,
    "rpo_measured_s": AMOUNT,
    # What the windows of a load saw of the outage of the run (labkit.journal).
    "windows.during_outage": COUNT,
    "windows.with_errors_during_outage": COUNT,
    "windows.cover_outage": YES_NO,
}
OBJECTIVE_FACT = Fact(
    TEXT,
    lambda value: value in OBJECTIVE_STATES,
    "one of " + ", ".join(OBJECTIVE_STATES),
)
# What a step of the method printed, such as the server an app writes to.
STEP_FACT = Fact(TEXT, lambda value: isinstance(value, str), "the text a step printed")
# A value of the JSON body a tumult-http step got: text, a number or true
# or false.
STEP_BODY_FACT = Fact(
    TEXT | NUMBER, _is_body_value, "a text, a number, or true or false"
)
# A band of the test advice of an SLO: room, care, protect or freeze.
BAND = Fact(TEXT, lambda value: value in BANDS, "one of " + ", ".join(BANDS))
# What a run cost an SLO its objectives name, from `slo_impacts` of the
# journal: the share of the error budget of one window, the downtime its
# events saw, the events, whether the outage meets the criterion of
# RTS 2024/1772 Art. 9(3), and the band of the SLO when the run started.
SLO_FACTS = {
    "budget_burned": AMOUNT,
    "downtime_seen_s": AMOUNT,
    "bad_events": COUNT,
    "valid_events": COUNT,
    "rts_met": YES_NO,
    "band_at_start": BAND,
}
# The facts of the journal of a GameDay (labkit.journal): its score and its
# parts, its runs, whether it stopped, and whether it passed: it ran every
# experiment, and its score is 0.90 or more. And the exit code of the Tumult
# command of the run, which the lab adds to the facts of its journal.
DAY_FACTS = {
    "gameday.score": AMOUNT,
    "gameday.pass_rate": AMOUNT,
    "gameday.recovery": AMOUNT,
    "gameday.load_impact": AMOUNT,
    "gameday.compliance": AMOUNT,
    "gameday.runs": COUNT,
    "gameday.stopped": YES_NO,
    "gameday.passed": YES_NO,
    "exit_code": COUNT,
}
# The result of `tumult slo check` on the SLO file of the lab target, which
# the lab runs once a run ended (labkit.slo): met, missed or nothing to
# judge, the share of the samples that were good, the samples, and the
# test advice of those samples with its reason.
CHECK_FACTS = {
    "slo_check.result": Fact(
        TEXT,
        lambda value: value in SLO_CHECK_RESULTS,
        "one of " + ", ".join(SLO_CHECK_RESULTS),
    ),
    "slo_check.attainment": AMOUNT,
    "slo_check.good_events": COUNT,
    "slo_check.valid_events": COUNT,
    "slo_check.band": BAND,
    "slo_check.reason": Fact(
        TEXT, lambda value: isinstance(value, str), "the reason of the advice"
    ),
}
# A fact of run <n> of a GameDay, from 1: `run.<n>.<a fact of one run>`.
RUN = re.compile(r"run\.([1-9][0-9]{0,2})\.(.+)")


def _run_fact(name: str) -> Fact | None:
    """The fact of the journal of one run: one of `FACTS`, `objectives.<id>`,
    `step.<name>` or `slo.<SLO id>.<one of SLO_FACTS>`."""
    if OBJECTIVE.fullmatch(name):
        return OBJECTIVE_FACT
    if STEP_BODY.fullmatch(name):
        return STEP_BODY_FACT
    if STEP.fullmatch(name):
        return STEP_FACT
    found = SLO.fullmatch(name)
    if found:
        return SLO_FACTS.get(found[1])
    return FACTS.get(name)


def fact_named(name: str) -> Fact | None:
    """The fact a check names: a fact of the journal of one run, a fact of
    `DAY_FACTS`, of `CHECK_FACTS`, or `run.<n>.<a fact of one run>` of a
    GameDay."""
    found = RUN.fullmatch(name)
    if found:
        return _run_fact(found[2])
    return DAY_FACTS.get(name) or CHECK_FACTS.get(name) or _run_fact(name)


def is_gameday(document: object) -> bool:
    """Whether a TOON document, as `journal_reader.read_toon` reads it, is a
    GameDay file: it lists its experiments."""
    return isinstance(document, dict) and "experiments" in document


def _document(path: Path) -> dict[str, Any] | str:
    """The TOON document at `path`, or why it cannot be read."""
    try:
        document = journal_reader.read_toon(path.read_text(encoding="utf-8"))
    except (OSError, UnicodeError, ValueError) as error:
        return f"cannot be read as an experiment: {error}"
    if not isinstance(document, dict):
        return "cannot be read as an experiment: it has no keys"
    return document


def _gameday_names(document: dict[str, Any]) -> list[object]:
    """The `path` of each experiment a GameDay names, as written."""
    steps = document.get("experiments")
    if not isinstance(steps, list):
        return []
    return [step.get("path") if isinstance(step, dict) else None for step in steps]


def gameday_files(path: Path) -> tuple[Path, ...]:
    """The experiment files of the GameDay file at `path`, in its order, each
    next to it; () for an experiment file. Read a lesson with
    `load_manifest` first: it checks each of them."""
    document = _document(path)
    if not is_gameday(document) or isinstance(document, str):
        return ()
    return tuple(
        (path.parent / str(name)).resolve() for name in _gameday_names(document)
    )


def _gameday_step_problem(folder: Path, name: object) -> str | None:
    """Why the experiment `name` of a GameDay in `folder` is not one a lab
    runs, after its name; None when it is."""
    if not isinstance(name, str) or len(Path(name).parts) != 1 or name in {".", ".."}:
        return ": each experiment of a GameDay is a file next to it"
    path = folder / name
    if not path.is_file():
        return ", and there is no such file next to it"
    if not path.resolve().is_relative_to(folder.resolve()):
        return ", which leads out of the folder of the GameDay"
    if is_gameday(_document(path)):
        return ", which is a GameDay: a GameDay runs experiments only"
    problem = _lab_experiment_problem(path)
    return f", which {problem}" if problem else None


def _lab_gameday_problem(path: Path, document: dict[str, Any]) -> str | None:
    """Why the GameDay file at `path` is not one a lab runs; None when it is.
    Its title starts with `lab `, and each experiment it names is a lab
    experiment next to it."""
    problem = _title_problem(document)
    if problem:
        return problem
    names = _gameday_names(document)
    if not names:
        return "is a GameDay with no experiment: a GameDay names one experiment or more"
    for name in names:
        problem = _gameday_step_problem(path.parent, name)
        if problem:
            return f"names the experiment {name}{problem}"
    return None


def _title_problem(document: dict[str, Any]) -> str | None:
    title = document.get("title")
    if not isinstance(title, str) or not title.startswith(LAB_TITLE_PREFIX):
        shown = f"'{title}'" if isinstance(title, str) else "none"
        return (
            f"its title must start with '{LAB_TITLE_PREFIX}', not {shown}, so "
            "Krönika puts its runs under the team learners"
        )
    return None


def _lab_experiment_problem(path: Path) -> str | None:
    """Why the experiment file at `path` is not one a lab runs; None when it
    is. A GameDay file runs when each experiment it names runs."""
    document = _document(path)
    if isinstance(document, str):
        return document
    if is_gameday(document):
        return _lab_gameday_problem(path, document)
    target = document.get("target")
    environment = target.get("environment") if isinstance(target, dict) else None
    if environment != LAB_ENVIRONMENT:
        return (
            f"must set target.environment to {LAB_ENVIRONMENT}, not "
            f"{environment or 'none'}, so its runs are in the lab environment "
            "of Krönika"
        )
    return _title_problem(document)


def _unique(field: str, values: list[Any]) -> None:
    """Raise a Problem at the first item whose `field` an earlier item has."""
    seen: set[Any] = set()
    for index, value in enumerate(values):
        if value in seen:
            raise Problem(f"[{index}].{field}", f"{value} is already used above")
        seen.add(value)


def _prerequisites_come_first(lessons: list["Lesson"]) -> None:
    """Raise a Problem at the first prerequisite that is not an earlier lesson.

    A lesson needs only lessons before it in the order. So the list reads
    from start to end, and no two lessons wait on each other.
    """
    orders = {lesson.id: lesson.order for lesson in lessons}
    for index, lesson in enumerate(lessons):
        named: set[str] = set()
        for place, need in enumerate(lesson.requires):
            field = f"[{index}].requires[{place}]"
            if need in named:
                raise Problem(field, f"{need} is already named above")
            named.add(need)
            if need == lesson.id:
                raise Problem(field, "a lesson cannot need itself")
            if need not in orders:
                raise Problem(field, f"there is no lesson {need}")
            if orders[need] >= lesson.order:
                raise Problem(
                    field,
                    f"{need} comes after this lesson; a lesson needs only "
                    "lessons before it",
                )


def _kinds_in_schema(schema: dict[str, Any]) -> None:
    """Add to the JSON Schema of a lesson what each kind needs and refuses."""
    schema["allOf"] = [
        {
            "if": {"properties": {"kind": {"const": "read"}}, "required": ["kind"]},
            "then": {
                "required": ["questions"],
                "properties": dict.fromkeys(RUN_ONLY, False),
            },
            "else": {
                "required": ["experiment", "phases", "checks"],
                "properties": dict.fromkeys(READ_ONLY, False),
            },
        }
    ]


def lab_experiment(experiment: Path | None, info: ValidationInfo) -> Path:
    """The file of a field that names an experiment, relative to the folder
    of the manifest `load_manifest` reads; a ValueError says why it is not
    an experiment or GameDay file a lab runs. A lab with a lesson field of
    its own that names an experiment checks it with this."""
    folder = (info.context or {}).get("folder")
    if folder is None:
        raise ValueError("read lessons with load_manifest, which knows their folder")
    if experiment is None:
        raise ValueError("must name an experiment file, not null")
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
        "rollbacks, rollback_failures, load_result, a number of the load "
        "result (load.throughput_rps, load.latency_p50_ms, load.latency_p95_ms, "
        "load.latency_p99_ms, load.error_rate, load.total_requests), "
        "rto_measured_s, rpo_measured_s, what the windows of the load saw of "
        "the outage (windows.during_outage, windows.with_errors_during_outage, "
        "windows.cover_outage), objectives.<objective id>, "
        "step.<name of a step of the method>: the text the step printed, "
        "step.<name>.body.<key>: a value of the JSON body a tumult-http step "
        "got, with a .<key> for each object it is in, or "
        "slo.<SLO id>.<budget_burned, downtime_seen_s, bad_events, "
        "valid_events, rts_met or band_at_start>: what the run cost an SLO it "
        "names, and the band of its test advice when the run started. The "
        "result of tumult slo check on the SLO file of the lab target: "
        "slo_check.result (met, missed or nothing_to_judge), "
        "slo_check.attainment, slo_check.good_events, "
        "slo_check.valid_events, and the test advice of the run, "
        "slo_check.band (room, care, protect or freeze) and "
        "slo_check.reason. A "
        "GameDay journal gives the facts of the day (gameday.score, "
        "gameday.pass_rate, gameday.recovery, gameday.load_impact, "
        "gameday.compliance, gameday.runs, gameday.stopped, gameday.passed), "
        "the load facts of its shared load, and run.<n>.<fact> for each of its "
        "runs. exit_code is the exit code of the Tumult command of the run."
    )
    op: Literal["equals", "in", "at_least", "at_most"] = Field(
        description="How the fact is compared with the value."
    )
    value: Any = Field(description="One value, or a list of values for `in`.")
    missing: Any = Field(
        default=None,
        description="Only for step.<name>.body.<key>: the value the fact reads "
        "as when the object the key is in is there and leaves the key out, "
        "such as 0 for a count. When that object is not there, the check fails.",
    )

    @model_validator(mode="after")
    def _fits_the_fact(self) -> Self:
        fact = fact_named(self.fact)
        if fact is None:
            known = ", ".join([*FACTS, *DAY_FACTS, *CHECK_FACTS])
            raise Problem(
                "fact",
                f"{self.fact} is not a journal fact: use {known}, "
                "objectives.<id>, step.<name>, slo.<SLO id>.<"
                + ", ".join(SLO_FACTS)
                + "> or run.<n>.<a fact of one run>",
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
        if self.missing is not None:
            if ".body." not in self.fact:
                raise Problem("missing", "only a step.<name>.body.<key> fact takes it")
            if not fact.accepts(self.missing):
                raise Problem(
                    "missing", f"{json.dumps(self.missing)} is not {fact.says}"
                )
        return self

    @model_serializer(mode="wrap")
    def _leave_out_no_missing(
        self, handler: SerializerFunctionWrapHandler
    ) -> dict[str, Any]:
        """A check with no missing value reads as it did before it had one."""
        data = handler(self)
        if self.missing is None:
            data.pop("missing", None)
        return data

    def _block_was_read(self, facts: Mapping[str, object]) -> bool:
        """Whether `facts` hold a value of the object the fact is a key of."""
        block = self.fact.rsplit(".", 1)[0] + "."
        return any(name.startswith(block) for name in facts)

    def holds(self, facts: Mapping[str, object]) -> bool:
        """True when `facts` has the fact and it passes. A missing fact fails,
        unless the check names its `missing` value and the object the fact
        is a key of is there."""
        seen = facts.get(self.fact)
        if seen is None and self.missing is not None and self._block_was_read(facts):
            seen = self.missing
        fact = fact_named(self.fact)
        if fact is None or not fact.accepts(seen):
            return False
        compared = self.op in ("at_least", "at_most")
        if compared and not (_is_number(seen) and _is_number(self.value)):
            return False
        match self.op:
            case "in":
                return seen in self.value
            case "at_least":
                return bool(self.value <= seen)
            case "at_most":
                return bool(self.value >= seen)
        return seen == self.value


class Hook(BaseModel):
    """A call to the control API of a lab target, before or after a run.

    The lab sends it as a POST of `body` to `call` on the target, with the
    control token of the lab.
    """

    model_config = ConfigDict(extra="forbid", frozen=True)

    target: TargetName = Field(
        description="The target to call, one of the targets the lab names."
    )
    call: CallPath = Field(
        description="The path of the call on the target, such as /admin/build."
    )
    body: dict[str, Any] = Field(
        default_factory=dict, description="The JSON object the call sends."
    )
    timeout_s: StrictInt = Field(
        DEFAULT_HOOK_TIMEOUT_S,
        ge=1,
        le=MAX_HOOK_TIMEOUT_S,
        description="How many seconds the call may take.",
    )

    @field_validator("target")
    @classmethod
    def _a_target_of_the_lab(cls, target: str, info: ValidationInfo) -> str:
        targets = sorted((info.context or {}).get("targets", ()))
        if target in targets:
            return target
        if not targets:
            raise ValueError(
                f"the lab has no target {target} to call; it names no targets, "
                "so its lessons have no hooks"
            )
        raise ValueError(
            f"the lab has no target {target} to call; its targets are "
            + ", ".join(targets)
        )

    @field_validator("call")
    @classmethod
    def _under_the_target(cls, call: str) -> str:
        if ".." in call.split("/"):
            raise ValueError("must stay under the target: no .. in the path")
        return call


class Reading(BaseModel):
    """Something a read lesson asks the learner to read, such as a page of Krönika."""

    model_config = ConfigDict(extra="forbid", frozen=True)

    title: Title = Field(description="The name the learner sees.")
    summary: Sentence = Field(description="What to look for, in one line.")
    kronika: PagePath | None = Field(
        None, description="A page of Krönika to open, such as /dr."
    )


class Question(BaseModel):
    """A question of a read lesson, with the choices the learner picks from."""

    model_config = ConfigDict(extra="forbid", frozen=True)

    id: Id = Field(description="The name of the question in the answers.")
    prompt: Sentence = Field(description="The question the learner sees.")
    choices: list[Sentence] = Field(
        min_length=2, max_length=6, description="The answers to pick from."
    )
    answer: Sentence = Field(description="The right choice, as it reads.")
    explain: Sentence = Field(description="Why that choice is right.")

    @field_validator("choices")
    @classmethod
    def _choices_differ(cls, choices: list[str]) -> list[str]:
        for index, choice in enumerate(choices):
            if choice in choices[:index]:
                raise Problem(f"[{index}]", f"{choice} is already a choice above")
        return choices

    @model_validator(mode="after")
    def _answer_is_a_choice(self) -> Self:
        if self.answer not in self.choices:
            raise Problem("answer", f"{self.answer} is not one of the choices")
        return self


class Lesson(BaseModel):
    """One lesson: what it teaches, what it runs or asks, and how it is judged."""

    model_config = ConfigDict(
        extra="forbid", frozen=True, json_schema_extra=_kinds_in_schema
    )

    id: Id = Field(description="The lesson name in URLs and run records.")
    order: StrictInt = Field(ge=1, description="The place in the lesson list.")
    title: Title = Field(description="The name the learner sees.")
    description: Sentence = Field(description="What the lesson does, in one line.")
    teaches: Sentence = Field(description="What the learner takes away.")
    kind: Literal["run", "read"] = Field(
        "run",
        description="run: the lesson runs an experiment. read: the learner "
        "reads and answers questions, and nothing runs.",
    )
    requires: list[Id] = Field(
        default_factory=list,
        description="The lessons to finish first, each one before this lesson.",
    )
    experiment: Path | None = Field(
        None,
        description="The experiment file, relative to the manifest folder, or "
        "a GameDay file whose experiments are files next to it.",
    )
    parameters: dict[Name, Parameter] = Field(
        default_factory=dict,
        description="The values a learner may set, each with its range.",
        json_schema_extra={"additionalProperties": False},
    )
    phases: list[Phase] = Field(
        default_factory=list,
        min_length=1,
        description="The steps of a run, in order.",
    )
    checks: list[Check] = Field(
        default_factory=list,
        min_length=1,
        description="Tests of the journal that a good run passes.",
    )
    before: list[Hook] = Field(
        default_factory=list,
        description="Calls to lab targets before the run, in order.",
    )
    after: list[Hook] = Field(
        default_factory=list,
        description="Calls to lab targets after the run, also when it failed "
        "or was stopped.",
    )
    timeout_s: StrictInt = Field(
        DEFAULT_TIMEOUT_S,
        ge=1,
        le=MAX_TIMEOUT_S,
        description="How many seconds the run may take before the lab stops it.",
    )
    reading: list[Reading] = Field(
        default_factory=list, description="What the learner reads first."
    )
    questions: list[Question] = Field(
        default_factory=list,
        min_length=1,
        description="The questions the learner answers to finish the lesson.",
    )

    @field_validator("experiment")
    @classmethod
    def _inside_the_lab(cls, experiment: Path | None, info: ValidationInfo) -> Path:
        return lab_experiment(experiment, info)

    @field_validator("phases")
    @classmethod
    def _phases_differ(cls, phases: list[Phase]) -> list[Phase]:
        _unique("id", [phase.id for phase in phases])
        return phases

    @field_validator("questions")
    @classmethod
    def _questions_differ(cls, questions: list[Question]) -> list[Question]:
        _unique("id", [question.id for question in questions])
        return questions

    @model_validator(mode="after")
    def _fields_of_its_kind(self) -> Self:
        if self.kind == "read":
            for name in RUN_ONLY:
                if name in self.model_fields_set:
                    raise Problem(
                        name, f"a read lesson runs nothing, so it has no {name}"
                    )
            if not self.questions:
                raise Problem("questions", "a read lesson needs one question or more")
            return self
        for name in READ_ONLY:
            if name in self.model_fields_set:
                raise Problem(
                    name,
                    f"a run lesson is judged on its journal, so it has no {name}",
                )
        if self.experiment is None:
            raise Problem("experiment", "a run lesson needs an experiment file")
        if not self.phases:
            raise Problem("phases", "a run lesson needs one phase or more")
        if not self.checks:
            raise Problem("checks", "a run lesson needs one check or more")
        return self

    @property
    def experiment_file(self) -> Path:
        """The experiment file of a run lesson; a ValueError for a read lesson."""
        if self.experiment is None:
            raise ValueError(f"Lesson {self.id} runs nothing: it has no experiment")
        return self.experiment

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
    is inside its range, each check fits the fact it names, each prerequisite
    is an earlier lesson, and each hook calls a target the lab names.
    """

    model_config = ConfigDict(extra="forbid", frozen=True)

    format: Literal["tumult-lab-lessons/v2"] = Field(
        description="The version of this format."
    )
    lab: LabId = Field(
        description="The id of the lab, such as chaos: its path in the labs "
        "shell, and the lab the lessons and their progress belong to."
    )
    lessons: list[L] = Field(min_length=1, description="The lessons.")

    @field_validator("format", mode="before")
    @classmethod
    def _not_the_old_format(cls, value: object) -> object:
        if value == OLD_FORMAT:
            raise ValueError(
                f"{OLD_FORMAT} is the format before lab ids: set format to "
                f"{FORMAT} and add lab, the id of the lab, such as chaos"
            )
        return value

    @field_validator("lessons")
    @classmethod
    def _in_order(cls, lessons: list[Lesson]) -> list[Lesson]:
        _unique("id", [lesson.id for lesson in lessons])
        _unique("order", [lesson.order for lesson in lessons])
        _prerequisites_come_first(lessons)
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
def load_manifest(path: Path, *, targets: Collection[str] = ()) -> Manifest[Lesson]: ...
@overload
def load_manifest[M: Manifest[Any]](
    path: Path, model: type[M], *, targets: Collection[str] = ()
) -> M: ...
def load_manifest(
    path: Path,
    model: type[Manifest[Any]] = Manifest,
    *,
    targets: Collection[str] = (),
) -> Manifest[Any]:
    """Read and check a lesson manifest; a ManifestError names each broken field.

    `model` is `Manifest[ItsLesson]` for a lab that adds lesson fields.
    `targets` names the lab targets a hook may call; a lab with none has no
    hooks.
    """
    data = _read(path)
    try:
        return model.model_validate(
            data, context={"folder": path.parent, "targets": frozenset(targets)}
        )
    except ValidationError as error:
        problems = [_problem(item) for item in error.errors()]
        raise ManifestError(path, problems) from error


def manifest_schema() -> dict[str, Any]:
    """The JSON Schema of the manifest format, as in lesson-manifest.schema.json."""
    schema = Manifest[Lesson].model_json_schema()
    return {"$schema": SCHEMA_DIALECT, **schema, "title": "Tumult lab lesson manifest"}

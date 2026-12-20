"""The resilience lab: lessons that combine the targets of the other labs.

The lab owns no target. Its lessons use the shop of the performance lab, the
orders app and the Postgres pair of the DR lab, the teaching API of the
chaos lab, and Krönika. The first lesson, Payday failover, loads the
checkout of the shop with oha while the primary of the pair crashes and the
standby is promoted. For each checkout the shop calls the orders app (the
downstream mode of the shop), so the windows of the load show the outage
the users saw. The next two, A slow third party and A timeout and a
fallback, load the checkout while the payment provider of the shop, the
teaching API of the chaos lab, gets slow: first on a build that waits for
each payment, then on one with a timeout, a fallback and a breaker.

A failover lesson (kind dr) resets the pair and turns the downstream mode
of the shop on (`before` hooks), runs its experiment with `tumult run --slo`
and the SLO file of the shop, which the lesson names by its target
(`slo: shop`), and is judged on the journal: the RTO and the RPO, the
windows of the load against the outage, what the outage cost the SLO, and
the checks of the lesson (labkit.journal). A lesson of a slow payment
provider (kind chaos) ends any fault of the provider and has the shop pay
there, and is judged on the p95 and the errors of the load and on how the
shop paid. The `after` hooks put the targets back, also after a failure or
a stop, so the performance lab finds the shop alone on build 1.0.0, the DR
lab finds lab-pg-primary as the primary, and the chaos lab finds its target
with no fault. When an `after` hook fails, the lab says to reset the lab.

The lab has no SLO of its own: it uses the one SLO file of the shop, in the
performance lab. Once a run of one experiment ended, the lab checks it
against that SLO with `tumult slo check` (labkit.slo), and the checks of a
lesson may read the result. A GameDay journal holds many runs, and the
command reads the journal of one run, so the run of a GameDay lesson says
where to read what each of its runs cost the SLO instead.

The last lesson, The GameDay, runs a GameDay file (kind gameday): a shared
load on the checkout, and under it the slow third party on build 1.5.0 and
Payday failover, each without a load of its own. Each run first has the
shop call what it tests (a shop-build step), so the GameDay needs no hook
between its runs. The learner's prediction is the forecast of the run
sheet: the lab writes the forecast of the chosen answer into the failover
run as its `estimate` block, and Tumult judges it on the run. The lab runs
`tumult gameday run`, keeps its exit code, and judges the journal of the
GameDay: the score of the day, its load impact and each run
(labkit.journal), and the exit code against the score. The files of the
GameDay read the same for every run with the same forecast, so Krönika
keeps one GameDay for each forecast, with the history of its campaigns.

The fifth lesson, Read the evidence, is a read lesson of the kit: it runs
nothing. It sends the learner to the pages of Krönika that the lessons
before fill, the DR page of the shop, the runs of a slow third party, the
GameDays page and the DORA view of Tumult Learning Lab, and asks questions
in place of a prediction. It has no plan, and the lab starts no run of it.

The sixth lesson, From budget to evidence, is a lesson of the test advice
(`tests`): its question offers tests to pick, each with its experiment and
the bands of the test advice of the SLO of the shop that allow it. A heavy
test slows the payment provider under load (kind chaos); a small test
checks the checkout with no fault (kind performance). When the run starts,
the lab reads the advice of the SLO as its page in Krönika shows it
(labkit.kronika.slo_advice). It starts the test the learner picked only
when the advice allows it, and else says why. The run names the SLO, so
Krönika keeps what it cost, and the DORA view of Tumult Learning Lab lists
it under Art. 25.

The experiments name the checkout of the shop, the shop, the orders app,
the payment provider, the control program of the primary and the ledger of
the markers as `${checkout}`, `${shop}`, `${orders}`, `${payment}`,
`${pg_primary}` and `${ledger}`; the lab fills them in for each run. The
steps run only the tools Tumult provides. The plugin logs in as the
superuser of the pair with the password of the environment of the run. A
step that stops a server, slows the provider or sets the build of the shop
sends the control token as `${secrets.lab.control_token}`, which Tumult
reads from LAB_CONTROL_TOKEN of the run, so the experiment and its journal
hold neither. In the demo stack each run goes to Krönika
(labkit.kronika); alone, it keeps `--no-ingest`.
"""

import asyncio
import json
import os
import re
import time
from collections.abc import Callable, Collection
from pathlib import Path
from typing import Any, Self
from urllib.error import HTTPError, URLError
from urllib.parse import urlsplit
from urllib.request import Request

from pydantic import (
    BaseModel,
    ConfigDict,
    Field,
    StrictBool,
    ValidationInfo,
    field_validator,
    model_validator,
)

from drlab.engine import (
    ORDERS,
    PRIMARY,
    STANDBY,
    fill_values,
    objective_states,
    recovery_numbers,
    timeline,
)
from labkit import journal_reader
from labkit.estimate import Outcome
from labkit.hooks import HookError, Target
from labkit.journal import SCORE_BAR, JournalError, check_results, journal_facts
from labkit.kronika import OPENER, Kronika, Sending, slo_advice
from labkit.manifest import (
    Lesson,
    Manifest,
    Number,
    Problem,
    Question,
    Sentence,
    TargetName,
    gameday_files,
    lab_experiment,
    load_manifest,
)
from labkit.progress import LessonBook
from labkit.runs import EXPERIMENT_NAME, JOURNAL_NAME, RunLifecycle, RunSlot
from labkit.slo import check_facts, did_not_run
from perflab.engine import SHOP, load_numbers
from perflab.engine import SLO_FILE as SHOP_SLO
from reslab.readout import (
    day_readout,
    day_runs,
    day_windows,
    missed_promises,
    outage_windows,
    slo_readout,
)

LESSONS = Path(__file__).with_name("lessons.json")
NAME = "resilience lab"
# The teaching API of the chaos lab: the payment provider of the shop.
PAYMENT = "chaos-target"
# The targets whose control program a hook may call, and the system a
# lesson tests.
TARGETS = (SHOP, PRIMARY, STANDBY, PAYMENT)
SYSTEMS = (SHOP,)
# The kind of a failover lesson and of a lesson of a slow payment provider,
# what the shop calls in each (the downstream mode of a build call), and
# the words when a lesson does not set it.
FAILOVER = "dr"
SLOW_PAYMENTS = "chaos"
# A check of the checkout with no fault, as the small test of the test
# advice: the shop pays at the payment provider, which stays as it is.
CHECK = "performance"
CALLS: dict[str, object] = {FAILOVER: True, SLOW_PAYMENTS: "payment", CHECK: "payment"}
CALLS_WORDS = {
    FAILOVER: "a failover lesson has the shop call the orders app: a build call "
    'before the run with "downstream": true',
    SLOW_PAYMENTS: "a lesson of a slow payment provider has the shop pay at the "
    'payment provider: a build call before the run with "downstream": "payment"',
    CHECK: "a check of the checkout has the shop pay at the payment provider: a "
    'build call before the run with "downstream": "payment"',
}
# The kind of the plan of a lesson that runs a GameDay, and what each run of
# a GameDay has the shop call first (a tumult-http send of the build).
GAMEDAY = "gameday"
SHOP_BUILD_CALLS = {FAILOVER: "orders", SLOW_PAYMENTS: "payment", CHECK: "payment"}
LOOPBACK = frozenset({"localhost", "127.0.0.1", "::1"})
LEDGER_NAME = "orders.ledger"
# The files of a GameDay in the folder of a run: the GameDay, and the
# journal `tumult gameday run` writes next to it. The ledger of the markers
# of a GameDay is one file of the lab, so the files read the same each run.
DAY_NAME = "gameday.toon"
DAY_JOURNAL_NAME = "gameday.journal.toon"
DAY_LEDGER_NAME = "gameday-orders.ledger"
HEALTH_TIMEOUT_S = 3
# How long a run waits for the orders app and the shop before it starts,
# and for the shop to come back after it.
WAIT_S = 30.0
POLL_S = 0.5
# The DR page of Krönika for the shop of the lab, and its GameDays page.
DR_PAGE = "/dr?target=shop&environment=lab"
GAMEDAYS_PAGE = "/gamedays"
# The page of an SLO in Krönika, and the DORA view of Tumult Learning Lab.
SLO_PAGE = "/slos/{slo_id}"
DORA_PAGE = "/scores?view=dora&lei=TMLT00LEARNLAB000165"
# The bands of the test advice a test may fit: the four of Tumult, and none
# for an SLO whose budget cannot be read.
NO_BAND = "none"
ADVICE_BANDS = ("room", "care", "protect", "freeze", NO_BAND)
STATUS_FIELDS = ("state", "takes_writes", "replication", "busy", "last_error")
RESET_HINT = (
    "Press Reset the lab, or run make lab-reset LAB=resilience, then run the "
    "lesson again."
)
# Why a run failed that was cancelled after Tumult ended.
CUT_SHORT = "The lab stopped before it put the targets back."
# What the lab says of a run the learner stopped, and of the targets once
# it put them back, by the kind of the lesson.
STOPPED = {
    FAILOVER: "Stopped by the learner. The lab turns the downstream mode of the "
    "shop off and resets the pair.",
    SLOW_PAYMENTS: "Stopped by the learner. The lab has the shop work alone "
    "again and ends the fault of the payment provider.",
    CHECK: "Stopped by the learner. The lab has the shop work alone again and "
    "ends any fault of the payment provider.",
    GAMEDAY: "Stopped by the learner. Tumult stops the GameDay, and the lab has "
    "the shop work alone again, ends the fault of the payment provider and "
    "resets the pair.",
}
PUT_BACK = {
    FAILOVER: "After the run: the shop works alone again, and the pair is a "
    "primary and a standby.",
    SLOW_PAYMENTS: "After the run: the shop works alone again, and the payment "
    "provider has no fault.",
    CHECK: "After the run: the shop works alone again, and the payment provider "
    "has no fault.",
    GAMEDAY: "After the run: the shop works alone again, the payment provider "
    "has no fault, and the pair is a primary and a standby.",
}
# The lines of an SLO file the lab reads: its id, and its target and window.
SLO_LINE = re.compile(r"^(id|  target|  window_days): *(\S+)", re.M)
# The SLO file of each target of the lab that has one, by the name a lesson
# gives it (`slo`): the one SLO file of the shop, in the performance lab.
TARGET_SLOS = {SHOP: SHOP_SLO}
# What the lab says of the SLO check of a GameDay.
DAY_SLO_CHECK = (
    "tumult slo check reads the journal of one run, and a GameDay journal "
    "holds many. Open each run of the day in Krönika: its panel SLO budget "
    "says what the run cost the SLO."
)


def _experiment(lesson: Lesson) -> dict[str, Any]:
    return journal_reader.read_toon(lesson.experiment_file.read_text())


def _private(path: Path, text: str) -> None:
    """Write `text` to `path`, readable by the lab alone."""
    path.write_text(text)
    path.chmod(0o600)


def _day_status(facts: dict[str, object]) -> str:
    """The status of a GameDay in the words of a run: completed when it
    passed, aborted when it stopped, deviated when its score is below the
    bar."""
    if facts.get("gameday.passed") is True:
        return "completed"
    if facts.get("gameday.stopped") is True:
        return "aborted"
    return "deviated"


def _load_problem(experiment: dict[str, Any]) -> str | None:
    """Why the load of the experiment is not one this lab runs; None when it is."""
    load = experiment.get("load") or {}
    profile = load.get("profile") or {}
    if load.get("tool") != "oha" or load.get("script") != "${checkout}":
        return "loads the checkout of the shop with oha: load.script ${checkout}"
    if profile.get("type") != "soak" or not profile.get("sample_interval_s"):
        return "loads the shop in windows: a soak profile with sample_interval_s"
    return None


def _is_number(value: object) -> bool:
    return isinstance(value, (int, float)) and not isinstance(value, bool)


def _kind_problem(experiment: dict[str, Any]) -> str | None:
    """Why the experiment tests no failover, slow payment provider or check
    with no fault of the shop; None when it does."""
    target = experiment.get("target") or {}
    kind = experiment.get("kind")
    rto = experiment.get("rto_target_s")
    failover = kind == FAILOVER and _is_number(rto)
    pays = kind in (SLOW_PAYMENTS, CHECK) and rto is None
    if target.get("system") not in SYSTEMS or not (failover or pays):
        return (
            f"tests the shop, target.system {SHOP}, through a failover (kind dr "
            "with an rto_target_s), a slow payment provider (kind chaos with "
            "no rto_target_s) or a check with no fault (kind performance with "
            "no rto_target_s)"
        )
    return None


def _resilience_problem(experiment: dict[str, Any]) -> str | None:
    """Why the experiment is not one this lab runs; None when it is."""
    return _kind_problem(experiment) or _load_problem(experiment)


# What the build call of a first step asks the shop to call, by the word
# of SHOP_BUILD_CALLS: the JSON value of `downstream`.
DOWNSTREAM = {"orders": True, "payment": "payment"}


def _first_build(run: dict[str, Any]) -> Any:
    """What the first step of a run asks the shop to call: the `downstream`
    of its JSON body when it is a tumult-http send to /admin/build of the
    shop, else None."""
    method = run.get("method") or [{}]
    provider = method[0].get("provider") if isinstance(method[0], dict) else None
    if not isinstance(provider, dict) or provider.get("plugin") != "tumult-http":
        return None
    arguments = provider.get("arguments")
    if not isinstance(arguments, dict) or provider.get("function") != "send":
        return None
    url, body = arguments.get("url"), arguments.get("json")
    if not isinstance(url, str) or not url.endswith("/admin/build"):
        return None
    return body.get("downstream") if isinstance(body, dict) else None


def _day_run_problem(run: dict[str, Any]) -> str | None:
    """Why a run of a GameDay is not one this lab runs; None when it is. It
    tests the shop as a lesson does, has no load of its own, and first has
    the shop call what it tests."""
    problem = _kind_problem(run)
    if problem:
        return problem
    if run.get("load"):
        return (
            "has a load of its own: a run of a GameDay runs under the shared "
            "load of the GameDay"
        )
    calls = SHOP_BUILD_CALLS[run["kind"]]
    if _first_build(run) != DOWNSTREAM[calls]:
        return (
            "must first have the shop call what it tests: a first step that "
            f"sends the build of the shop with {calls}"
        )
    return None


class Forecast(BaseModel):
    """The forecast of one choice of the question of a GameDay lesson: the
    estimate block the lab writes into the failover run of the GameDay."""

    model_config = ConfigDict(extra="forbid", frozen=True)

    expected_outcome: Outcome = Field(
        description="What the failover run measures: recovered, deviated or "
        "unaffected."
    )
    expected_recovery_s: Number | None = Field(
        None, description="The RTO the learner forecasts, in seconds."
    )
    expected_data_loss: StrictBool | None = Field(
        None, description="Whether the learner forecasts lost orders."
    )
    rationale: Sentence = Field(description="The forecast in words.")

    def block(self) -> str:
        """The `estimate` block of an experiment file, in TOON."""
        lines = ["estimate:", f"  expected_outcome: {self.expected_outcome}"]
        if self.expected_recovery_s is not None:
            lines.append(f"  expected_recovery_s: {self.expected_recovery_s}")
        if self.expected_data_loss is not None:
            lines.append(f"  expected_data_loss: {json.dumps(self.expected_data_loss)}")
        lines.append(f"  rationale: {json.dumps(self.rationale)}")
        return "\n".join(lines) + "\n"


class AdvisedTest(BaseModel):
    """A test the learner may pick in a lesson of the test advice: its
    experiment, and the bands of the advice of the SLO that allow it."""

    model_config = ConfigDict(extra="forbid", frozen=True)

    experiment: Path = Field(
        description="The experiment file, relative to the manifest folder."
    )
    bands: list[str] = Field(
        min_length=1,
        description="The bands of the test advice of the SLO of the lesson that "
        "allow this test: room, care, protect, freeze, and none for an SLO "
        "whose budget cannot be read.",
    )

    @field_validator("experiment")
    @classmethod
    def _a_lab_experiment(cls, experiment: Path, info: ValidationInfo) -> Path:
        return lab_experiment(experiment, info)

    @field_validator("bands")
    @classmethod
    def _bands_of_the_advice(cls, bands: list[str]) -> list[str]:
        for place, band in enumerate(bands):
            if band not in ADVICE_BANDS:
                raise Problem(f"[{place}]", f"use {', '.join(ADVICE_BANDS)}")
            if band in bands[:place]:
                raise Problem(f"[{place}]", f"{band} is already named above")
        return bands

    def allows(self, band: str | None) -> bool:
        """Whether an SLO in `band`, None for no band, allows this test."""
        return (band or NO_BAND) in self.bands


def slo_values(path: Path) -> dict[str, str]:
    """The id, the target and the window of the SLO file at `path`, as text."""
    return {key.strip(): value for key, value in SLO_LINE.findall(path.read_text())}


def _named_slos(experiment: dict[str, Any]) -> set[str]:
    return {
        str(item["slo"])
        for item in experiment.get("nfr") or []
        if isinstance(item, dict) and item.get("slo")
    }


class ResilienceLesson(Lesson):
    """A lesson of the resilience lab. A run lesson runs under load, a
    failover with the SLO it reads the outage against, and asks for a
    prediction first; a read lesson asks its questions, and runs nothing."""

    predict: Question | None = Field(
        None,
        description="What the learner predicts before the run ends, with the "
        "right choice and why. Each run lesson has one.",
    )
    auditor: Sentence | None = Field(
        None,
        description="What an auditor reads from a run of the lesson. The "
        "learner sees it once the journal of the run is read.",
    )
    slo: TargetName | None = Field(
        None,
        description="The target whose SLO file the run gets (tumult run --slo): "
        "shop, the one SLO file of the shop in the performance lab. An "
        "objective of the experiment names its id. A failover lesson has one.",
    )
    forecast: list[Forecast] | None = Field(
        None,
        description="A GameDay lesson only: for each choice of its question, in "
        "order, the forecast the lab writes into the failover run of the "
        "GameDay as its estimate block.",
    )
    tests: list[AdvisedTest] | None = Field(
        None,
        description="A lesson of the test advice only: for each choice of its "
        "question, in order, the test the learner picks. The lab reads the "
        "advice of the SLO of the lesson when the run starts, and starts no "
        "test the advice does not allow. The experiment of the lesson is one "
        "of them.",
    )

    @field_validator("slo")
    @classmethod
    def _a_target_with_an_slo_file(cls, slo: str | None) -> str | None:
        if slo is not None and slo not in TARGET_SLOS:
            raise ValueError(
                f"names no target with an SLO file: use {', '.join(TARGET_SLOS)}"
            )
        return slo

    @property
    def slo_file(self) -> Path | None:
        """The SLO file the run gets, of the target `slo` names; None when
        the lesson names none."""
        return TARGET_SLOS[self.slo] if self.slo else None

    @property
    def shop_build(self) -> dict[str, Any]:
        """The body of the build call to the shop before the run: the build
        the shop runs, and what it calls. Empty when no hook makes one."""
        for hook in self.before:
            if hook.target == SHOP and hook.call == "/admin/build":
                return hook.body
        return {}

    @property
    def runs(self) -> tuple[Path, ...]:
        """The experiment files of the GameDay a lesson runs, in order; ()
        for a lesson that runs one experiment."""
        return gameday_files(self.experiment_file)

    def experiment_of(self, choice: int | None) -> Path:
        """The experiment file a run of the lesson runs: the test of the
        choice in a lesson of the test advice, else the experiment."""
        if self.tests is None or choice is None:
            return self.experiment_file
        return self.tests[choice].experiment

    @model_validator(mode="after")
    def _a_lesson_of_the_lab(self) -> Self:
        if self.kind == "read":
            return self._a_read_lesson()
        if self.predict is None:
            raise Problem(
                "predict", "a run lesson of this lab asks for a prediction first"
            )
        if self.runs:
            return self._a_gameday_of_the_lab()
        if self.forecast is not None:
            raise Problem(
                "forecast",
                "only a GameDay lesson has a forecast: it is the estimate block "
                "of the failover run of its GameDay",
            )
        self._an_experiment_of_the_lab("experiment", _experiment(self))
        if self.tests is not None:
            self._a_lesson_of_the_advice()
        return self

    def _an_experiment_of_the_lab(self, field: str, experiment: dict) -> None:
        """An experiment this lab runs: its kind, the shop called for it, and
        the SLO the lesson reads, named by an objective."""
        problem = _resilience_problem(experiment)
        if problem:
            raise Problem(field, f"a run lesson of this lab {problem}")
        kind = experiment["kind"]
        if self.shop_build.get("downstream") != CALLS[kind]:
            raise Problem("before", CALLS_WORDS[kind])
        if self.slo_file is None:
            if kind == FAILOVER:
                raise Problem(
                    "slo",
                    "a failover lesson reads its outage against an SLO: name the "
                    f"target whose SLO it reads in slo, {SHOP}",
                )
            return
        named = _named_slos(experiment)
        given = slo_values(self.slo_file).get("id")
        if given not in named:
            raise Problem(
                "slo" if field == "experiment" else field,
                f"the SLO file names the SLO {given}, and no objective of the "
                f"experiment names it ({', '.join(sorted(named)) or 'none'})",
            )

    def _a_lesson_of_the_advice(self) -> None:
        """A lesson of the test advice: the advice of an SLO, one test for
        each choice of its question, its experiment one of them, and each
        test one this lab runs."""
        tests = self.tests or []
        if self.slo_file is None:
            raise Problem(
                "slo",
                "a lesson of the test advice reads the advice of an SLO: name "
                f"the target whose SLO it reads in slo, {SHOP}",
            )
        if len(tests) != len(prediction_of(self).choices):
            raise Problem(
                "tests",
                "a lesson of the test advice has one test for each choice of "
                "its question",
            )
        if self.experiment_file not in [test.experiment for test in tests]:
            raise Problem(
                "experiment", "the experiment of the lesson is one of its tests"
            )
        for place, test in enumerate(tests):
            document = journal_reader.read_toon(test.experiment.read_text())
            self._an_experiment_of_the_lab(f"tests[{place}].experiment", document)

    def _a_read_lesson(self) -> Self:
        """A read lesson: its questions, and nothing of a run."""
        if self.predict is not None:
            raise Problem(
                "predict", "a read lesson asks its questions, so it has no predict"
            )
        if self.slo is not None:
            raise Problem("slo", "a read lesson runs nothing, so it reads no SLO")
        if self.forecast is not None:
            raise Problem(
                "forecast",
                "only a GameDay lesson has a forecast: it is the estimate block "
                "of the failover run of its GameDay",
            )
        if self.auditor is not None:
            raise Problem(
                "auditor",
                "a read lesson shows no auditor reading: its questions say it",
            )
        if self.tests is not None:
            raise Problem("tests", "a read lesson runs nothing, so it has no tests")
        return self

    def _a_gameday_of_the_lab(self) -> Self:
        """A GameDay lesson: the shared load on the checkout, runs this lab
        runs, the shop set for the first run, one failover for the forecast,
        a forecast for each choice, and no SLO."""
        problem = _load_problem(_experiment(self))
        if problem:
            raise Problem(
                "experiment", f"the GameDay of a lesson of this lab {problem}"
            )
        runs = [journal_reader.read_toon(path.read_text()) for path in self.runs]
        for place, run in enumerate(runs, start=1):
            problem = _day_run_problem(run)
            if problem:
                raise Problem("experiment", f"run {place} of the GameDay {problem}")
        first = runs[0]["kind"]
        if self.shop_build.get("downstream") != CALLS[first]:
            raise Problem(
                "before", f"for the first run of the GameDay, {CALLS_WORDS[first]}"
            )
        if [run["kind"] for run in runs].count(FAILOVER) != 1:
            raise Problem(
                "experiment",
                "a GameDay of this lab has one failover: the run its forecast is for",
            )
        if self.forecast is None or len(self.forecast) != len(
            prediction_of(self).choices
        ):
            raise Problem(
                "forecast",
                "a GameDay lesson has one forecast for each choice of its question: "
                "the estimate block of its failover run",
            )
        if self.slo is not None:
            raise Problem(
                "slo",
                "a GameDay lesson reads no SLO: its runs have no load of their own",
            )
        if self.tests is not None:
            raise Problem(
                "tests", "a GameDay lesson runs its GameDay, so it has no tests"
            )
        return self


def prediction_of(lesson: ResilienceLesson) -> Question:
    """The question a run lesson asks before its run; a ValueError for a
    lesson that runs nothing."""
    if lesson.predict is None:
        raise ValueError(
            f'The lesson "{lesson.title}" runs nothing: read the pages of Krönika '
            "it names, then answer its questions."
        )
    return lesson.predict


def load_lessons(
    path: Path = LESSONS, targets: Collection[str] = TARGETS
) -> Manifest[ResilienceLesson]:
    """The lessons of the lab; a ManifestError names each broken field."""
    return load_manifest(path, Manifest[ResilienceLesson], targets=targets)


def _slo_plan(path: Path | None) -> dict[str, Any] | None:
    if path is None:
        return None
    slo = slo_values(path)
    return {
        "id": slo.get("id"),
        "target": float(slo.get("target", "nan")),
        "window_days": int(slo.get("window_days", "0")),
    }


def _run_sheet(run: dict[str, Any]) -> dict[str, Any]:
    """What the run sheet says of one run of a GameDay: its hypothesis, its
    blast radius, its abort criteria (the guards that stop it), its steps
    and its targets."""
    hypothesis = run.get("steady_state_hypothesis") or {}
    return {
        "title": run.get("title"),
        "kind": run.get("kind"),
        "hypothesis": hypothesis.get("title"),
        "blast_radius": run.get("blast_radius"),
        "abort": [
            {
                "name": guard.get("name"),
                "probe": (guard.get("probe") or {}).get("name"),
                "times": guard.get("min_breaches", 1),
            }
            for guard in run.get("guards") or []
        ],
        "steps": [step["name"] for step in run.get("method") or []],
        "rto_target_s": run.get("rto_target_s"),
        "rpo_target_s": run.get("rpo_target_s"),
    }


def gameday_plan(lesson: ResilienceLesson) -> dict[str, Any]:
    """What the run of a GameDay lesson does: the shared load, the build of
    the shop for the first run, the targets of the failover run, each run
    with its part of the run sheet, the roles and the agenda of the day,
    and the rules of the score."""
    day = _experiment(lesson)
    load = day["load"]
    runs = [
        _run_sheet(journal_reader.read_toon(path.read_text())) for path in lesson.runs
    ]
    failover = next(run for run in runs if run["kind"] == FAILOVER)
    plan = day.get("plan") or {}
    return {
        "kind": GAMEDAY,
        "system": SHOP,
        "build": lesson.shop_build.get("build"),
        "rto_target_s": failover["rto_target_s"],
        "rpo_target_s": failover["rpo_target_s"],
        "users": load["vus"],
        "seconds": load["duration_s"],
        "window_s": load["profile"]["sample_interval_s"],
        "steps": [run["title"] for run in runs],
        "objectives": [],
        "slo": None,
        "runs": runs,
        "roles": plan.get("roles") or [],
        "agenda": plan.get("agenda") or [],
        "scoring": {
            "pass_threshold": (day.get("scoring") or {}).get("pass_threshold"),
            "bar": SCORE_BAR,
        },
    }


def lesson_plan(lesson: ResilienceLesson) -> dict[str, Any]:
    """What the run of a lesson does: its kind (dr for a failover, chaos for
    a slow payment provider, performance for a check with no fault), the
    build of the shop, the load, the targets, the steps, the promises of the
    load and the SLO it reads the outage against. A GameDay lesson has the
    plan of `gameday_plan`. A lesson of the test advice adds the plan of
    each test (`tests`), with the bands that allow it."""
    if lesson.runs:
        return gameday_plan(lesson)
    plan = experiment_plan(lesson, lesson.experiment_file)
    if lesson.tests is None:
        return plan
    tests = [
        experiment_plan(lesson, test.experiment) | {"bands": test.bands}
        for test in lesson.tests
    ]
    return plan | {"tests": tests}


def experiment_plan(lesson: ResilienceLesson, path: Path) -> dict[str, Any]:
    """What a run of the experiment file at `path` of `lesson` does."""
    experiment = journal_reader.read_toon(path.read_text())
    load = experiment["load"]
    return {
        "kind": experiment["kind"],
        "system": experiment["target"]["system"],
        "build": lesson.shop_build.get("build"),
        "rto_target_s": experiment.get("rto_target_s"),
        "rpo_target_s": experiment.get("rpo_target_s"),
        "users": load["vus"],
        "seconds": load["duration_s"],
        "window_s": load["profile"]["sample_interval_s"],
        "steps": [step["name"] for step in experiment.get("method") or []],
        "objectives": [
            {
                "id": item.get("id"),
                "metric": item.get("metric"),
                "operator": item.get("operator"),
                "threshold": item.get("threshold"),
            }
            for item in experiment.get("nfr") or []
            if str(item.get("metric", "")).startswith("load.")
        ],
        "slo": _slo_plan(lesson.slo_file),
    }


def _target_url(url: str, hosts: Collection[str], setting: str, example: str) -> str:
    parts = urlsplit(url)
    if (
        parts.scheme != "http"
        or parts.hostname not in set(hosts) | LOOPBACK
        or parts.username
        or parts.path not in {"", "/"}
        or parts.query
        or parts.fragment
    ):
        raise ValueError(
            f"{setting} must be the address in the stack, such as {example}, "
            f"not {url!r}"
        )
    return url.rstrip("/")


def _answer(request: Request) -> tuple[int, dict[str, Any]]:
    """The HTTP status and the JSON object of an answer; a ValueError when
    the body is no JSON object."""
    try:
        # The address is a target of the lab, checked at start.
        with OPENER.open(request, timeout=HEALTH_TIMEOUT_S) as response:  # nosec B310
            status, body = int(response.status), response.read()
    except HTTPError as error:
        status, body = error.code, error.read()
    found = json.loads(body or b"{}")
    if not isinstance(found, dict):
        raise ValueError("the answer is not a JSON object")
    return status, found


def _asked(request: Request) -> tuple[int, dict[str, Any]] | str:
    """The answer of a target, or why there is none."""
    try:
        return _answer(request)
    except (URLError, OSError) as error:
        return f"no answer ({getattr(error, 'reason', error)})"
    except ValueError as error:
        return str(error)


def _users(count: int) -> str:
    return f"{count} user" if count == 1 else f"{count} users"


def _joined(words: list[str]) -> str:
    """Words in a sentence: a, b or c."""
    if len(words) == 1:
        return words[0]
    return f"{', '.join(words[:-1])} or {words[-1]}"


def advice_words(advice: dict[str, Any]) -> str:
    """The test advice of an SLO in one sentence, as the learner reads it."""
    if advice["band"]:
        return f"Krönika gives the band {advice['band']}: {advice['reason']}"
    if advice["read"]:
        return f"Krönika gives no band: {advice['reason']}"
    return f"The lab cannot read the advice: {advice['reason']}"


def not_allowed(slo_id: str, advice: dict[str, Any], test: AdvisedTest) -> str:
    """Why the lab does not start a test the advice of the SLO does not
    allow."""
    bands = [band if band != NO_BAND else "no band" for band in test.bands]
    return (
        f"The test advice of the SLO {slo_id} does not allow this test now. "
        f"{advice_words(advice)} This test runs only in {_joined(bands)}. Pick "
        "a test the advice allows."
    )


class ResilienceLab(RunLifecycle):
    """Run the lessons of the resilience lab against the shop, the pair and
    the payment provider, one at a time.

    `password` gives the password of the superuser of the pair when a run
    starts; it raises a RuntimeError that says what to do when there is none.
    """

    def __init__(
        self,
        data_dir: Path,
        shop_url: str,
        orders_url: str,
        primary_url: str,
        standby_url: str,
        payment_url: str,
        control_token: str,
        tumult_bin: str,
        *,
        password: Callable[[], str],
        oha_bin: str = "oha",
        slot: RunSlot | None = None,
        kronika: Kronika | None = None,
        wait_s: float = WAIT_S,
        lessons: Path = LESSONS,
    ) -> None:
        self.shop_url = _target_url(
            shop_url, {SHOP}, "LAB_SHOP_URL", "http://shop:5000"
        )
        self.orders_url = _target_url(
            orders_url, {ORDERS}, "LAB_DR_ORDERS_URL", "http://dr-orders:8080"
        )
        self.payment_url = _target_url(
            payment_url, {PAYMENT}, "LAB_TARGET_URL", "http://chaos-target:5000"
        )
        urls = {
            PAYMENT: self.payment_url,
            SHOP: self.shop_url,
            PRIMARY: _target_url(
                primary_url,
                {PRIMARY},
                "LAB_PG_PRIMARY_URL",
                "http://lab-pg-primary:8008",
            ),
            STANDBY: _target_url(
                standby_url,
                {STANDBY},
                "LAB_PG_STANDBY_URL",
                "http://lab-pg-standby:8008",
            ),
        }
        self.control_token = control_token
        self.password = password
        self.oha_bin = oha_bin
        self.wait_s = wait_s
        super().__init__(
            data_dir,
            tumult_bin,
            slot=slot,
            name=NAME,
            kronika=kronika,
            targets={name: Target(url, control_token) for name, url in urls.items()},
            slo=SHOP_SLO,
        )
        self.book = LessonBook(load_lessons(lessons), self.data_dir)
        # The lessons that run; a read lesson has no plan.
        self.plans = {
            lesson.id: lesson_plan(lesson)
            for lesson in self.book.manifest.lessons
            if lesson.kind == "run"
        }

    def _lesson(self, lesson_id: str) -> ResilienceLesson:
        lesson: ResilienceLesson = self.book.manifest.lesson(lesson_id)
        return lesson

    def scenarios(self) -> list[dict[str, Any]]:
        """Each lesson that runs, with its plan and its question, never its
        answer."""
        return [
            {
                "id": lesson.id,
                "title": lesson.title,
                "description": lesson.description,
                "teaches": lesson.teaches,
                **self.plans[lesson.id],
                "timeout_s": lesson.timeout_s,
                "predict": {
                    "prompt": prediction_of(lesson).prompt,
                    "choices": prediction_of(lesson).choices,
                },
                "dr_url": self._dr_url(lesson.id),
                "gamedays_url": self._gamedays_url(lesson.id),
                **self._advice_urls(lesson),
            }
            for lesson in self.book.manifest.lessons
            if lesson.id in self.plans
        ]

    def _advice_urls(self, lesson: ResilienceLesson) -> dict[str, str | None]:
        """The page of the SLO and the DORA view of Tumult Learning Lab in
        Krönika, for a lesson of the test advice in the stack."""
        if lesson.tests is None:
            return {}
        if self.kronika is None or lesson.slo_file is None:
            return {"slo_url": None, "dora_url": None}
        page = SLO_PAGE.format(slo_id=slo_values(lesson.slo_file).get("id"))
        return {
            "slo_url": self.kronika.public_url + page,
            "dora_url": self.kronika.public_url + DORA_PAGE,
        }

    def _plan_of(self, lesson: ResilienceLesson, choice: int | None) -> dict:
        """The plan of the run: of the test of the choice in a lesson of the
        test advice, else of the lesson."""
        plan: dict[str, Any] = self.plans[lesson.id]
        if lesson.tests is None or choice is None:
            return plan
        return dict(plan["tests"][choice])

    async def _advice_for(
        self, lesson: ResilienceLesson, choice: int | None
    ) -> dict[str, Any] | None:
        """The test advice of the SLO of a lesson of the test advice, read
        from Krönika now; None for another lesson. A ValueError says why the
        lab does not start the test of the choice."""
        if lesson.tests is None or lesson.slo_file is None:
            return None
        if choice is None:
            raise ValueError("Pick a test first: the lesson runs the test you pick.")
        slo_id = str(slo_values(lesson.slo_file).get("id"))
        advice = await asyncio.to_thread(slo_advice, self.kronika, slo_id)
        if not lesson.tests[choice].allows(advice["band"]):
            raise ValueError(not_allowed(slo_id, advice, lesson.tests[choice]))
        return advice

    def _gameday(self, lesson_id: str) -> bool:
        return bool(self.plans[lesson_id]["kind"] == GAMEDAY)

    def _gamedays_url(self, lesson_id: str) -> str | None:
        """The GameDays page of Krönika, for a GameDay lesson in the stack."""
        if self.kronika is None or not self._gameday(lesson_id):
            return None
        return self.kronika.public_url + GAMEDAYS_PAGE

    def journal_path(self, run_id: str) -> Path | None:
        """The journal of a run: of its experiment, or of its GameDay."""
        return super().journal_path(run_id) or self._evidence(run_id, DAY_JOURNAL_NAME)

    def experiment_path(self, run_id: str) -> Path | None:
        """The experiment of a run, or its GameDay file."""
        return super().experiment_path(run_id) or self._evidence(run_id, DAY_NAME)

    def _failover(self, lesson_id: str) -> bool:
        return bool(self.plans[lesson_id]["kind"] == FAILOVER)

    def _dr_url(self, lesson_id: str) -> str | None:
        """The DR page of Krönika, for a failover lesson in the stack."""
        if self.kronika is None or not self._failover(lesson_id):
            return None
        return self.kronika.public_url + DR_PAGE

    async def initialize(self) -> None:
        """Mark runs a restart cut short."""
        self._interrupt_unfinished(
            "The lab restarted before this run ended. No result is inferred.",
            "Interrupted by a restart of the lab. The shop may still call the "
            "orders app or the payment provider, the payment provider may still "
            "be slow, and the standby may be the primary: press Reset the lab or "
            "run make lab-reset LAB=resilience.",
        )

    def _authorized(self, url: str) -> Request:
        request = Request(url)
        request.add_unredirected_header("Authorization", "Bearer " + self.control_token)
        return request

    def _server(self, name: str) -> dict[str, Any]:
        """What the control program of a server of the pair says of it."""
        answer = _asked(self._authorized(self.targets[name].url + "/status"))
        if isinstance(answer, str):
            return {"state": "unknown", "error": answer}
        status, found = answer
        if status != 200:
            return {
                "state": "unknown",
                "error": f"the control program answered HTTP {status}",
            }
        return {field: found.get(field) for field in STATUS_FIELDS}

    def _orders(self) -> dict[str, Any]:
        """Whether the orders app takes orders, and from which server."""
        answer = _asked(Request(self.orders_url + "/health"))
        if isinstance(answer, str):
            return {"takes_orders": False, "error": answer}
        status, found = answer
        return {
            "takes_orders": status == 200,
            "server": found.get("server"),
            "error": found.get("error") if status != 200 else None,
        }

    def _shop(self) -> dict[str, Any]:
        """Whether the shop answers, its build, and whether it calls the
        orders app or the payment provider now."""
        answer = _asked(Request(self.shop_url + "/health"))
        if isinstance(answer, str):
            return {"answers": False, "error": answer}
        status, found = answer
        if status != 200:
            return {"answers": False, "error": f"it answered HTTP {status}"}
        downstream, payment = found.get("downstream"), found.get("payment")
        called = downstream if isinstance(downstream, dict) else payment
        return {
            "answers": True,
            "build": found.get("build"),
            "calls_orders": isinstance(downstream, dict),
            "calls_payment": isinstance(payment, dict),
            "downstream": called.get("url") if isinstance(called, dict) else None,
        }

    def _payment(self) -> dict[str, Any]:
        """Whether the payment provider answers, and the fault it runs now."""
        answer = _asked(Request(self.payment_url + "/health"))
        if isinstance(answer, str):
            return {"answers": False, "error": answer}
        status, found = answer
        if status != 200:
            return {"answers": False, "error": f"it answered HTTP {status}"}
        return {"answers": True, "fault": found.get("fault")}

    async def targets_now(self) -> dict[str, Any]:
        """The shop, the pair, the orders app and the payment provider now,
        and why a lesson cannot run, if so."""
        shop, primary, standby, orders, payment = await asyncio.gather(
            asyncio.to_thread(self._shop),
            asyncio.to_thread(self._server, PRIMARY),
            asyncio.to_thread(self._server, STANDBY),
            asyncio.to_thread(self._orders),
            asyncio.to_thread(self._payment),
        )
        reason = None
        if not shop["answers"]:
            reason = f"The shop does not answer: {shop['error']}."
        elif primary.get("takes_writes") is not True:
            why = primary.get("error") or f"it is {primary.get('state')}"
            reason = f"The primary takes no writes: {why}."
        elif not orders["takes_orders"]:
            reason = f"The orders app takes no orders: {orders['error']}."
        elif not payment["answers"]:
            reason = f"The payment provider does not answer: {payment['error']}."
        return {
            "healthy": reason is None,
            "reason": reason,
            "shop": shop,
            "primary": primary,
            "standby": standby,
            "orders": orders,
            "payment": payment,
        }

    async def health(self) -> dict[str, Any]:
        result: dict[str, Any] = {"active_run_id": self.active_run_id}
        result["tumult"], result["version"] = await self._tumult_ready()
        result["target"] = (await self.targets_now())["healthy"]
        return result

    async def start(self, scenario_id: str, choice: int | None = None) -> dict:
        """Start the run of a lesson, with the prediction of the learner.

        `choice` is the place of the predicted answer in the choices of the
        question, from 0. Raises ValueError for a lesson that runs nothing
        and for a choice the question does not have, LessonLocked for a
        lesson that waits on another, and RuntimeError when the lab has no
        password of the pair.
        """
        question = prediction_of(self._lesson(scenario_id))
        opened = self.book.open_lesson(scenario_id, await self.list_runs())
        lesson = self._lesson(opened.id)
        prediction = None
        if choice is not None:
            if not 0 <= choice < len(question.choices):
                raise ValueError(f"The question has no choice {choice}.")
            prediction = {"choice": choice, "chosen": question.choices[choice]}
        advice = await self._advice_for(lesson, choice)
        password = self.password()
        plan = self._plan_of(lesson, choice)
        message = (
            f"Starting the lesson {lesson.title}: {_users(plan['users'])} on the "
            f"checkout for {plan['seconds']:g} seconds"
        )
        if self._gameday(lesson.id):
            message += f", under {len(plan['runs'])} runs, one after the other."
        elif plan["kind"] == FAILOVER:
            message += (
                f", an RTO target of {plan['rto_target_s']:g} s and an RPO "
                f"target of {plan['rpo_target_s']:g} s."
            )
        elif plan["kind"] == CHECK:
            message += f" on build {plan['build']}, with no fault."
        else:
            message += (
                f" on build {plan['build']}, while the payment provider gets slow."
            )
        if advice is not None:
            message += f" {advice_words(advice)}"
        if prediction:
            message += f" You predicted: {prediction['chosen']}."
        fields = {
            "kind": plan["kind"],
            "build": plan["build"],
            "system": plan["system"],
            "rto_target_s": plan["rto_target_s"],
            "rpo_target_s": plan["rpo_target_s"],
            "users": plan["users"],
            "seconds": plan["seconds"],
            "recovery": None,
            "objectives": None,
            "timeline": None,
            "misses": None,
            "load": None,
            "windows": None,
            "slo": None,
            "slo_check": None,
            "auditor": None,
            "checks": None,
            "prediction": prediction,
        }
        if self._gameday(lesson.id):
            fields |= {"gameday": None, "runs": None, "exit_code": None}
        if advice is not None:
            fields["advice"] = advice
        return await self._begin(
            lesson.id,
            lesson.title,
            fields,
            message,
            lambda record: self._execute(record, lesson, password),
        )

    async def _wait_until(
        self, ready: Callable[[], str | None], what: str, moment: str
    ) -> None:
        """Wait until `ready` gives None; HookError with its last reason when
        the wait is over."""
        deadline = time.monotonic() + self.wait_s
        while True:
            reason = await asyncio.to_thread(ready)
            if reason is None:
                return
            if time.monotonic() >= deadline:
                raise HookError(
                    f"{moment} the run, {what} within {self.wait_s:g} s: {reason}."
                )
            await asyncio.sleep(POLL_S)

    def _shop_calls_orders(self) -> str | None:
        shop = self._shop()
        if not shop["answers"]:
            return f"it does not answer ({shop['error']})"
        if not shop["calls_orders"]:
            return "it does not call the orders app yet"
        return None

    def _shop_calls_payment(self) -> str | None:
        shop = self._shop()
        if not shop["answers"]:
            return f"it does not answer ({shop['error']})"
        if not shop["calls_payment"]:
            return "it does not call the payment provider yet"
        return None

    def _payment_calm(self) -> str | None:
        payment = self._payment()
        if not payment["answers"]:
            return f"it does not answer ({payment['error']})"
        if payment["fault"]:
            return f"it still runs the fault {payment['fault']}"
        return None

    def _shop_alone(self) -> str | None:
        shop = self._shop()
        if not shop["answers"]:
            return f"it does not answer ({shop['error']})"
        if shop["calls_orders"]:
            return "it still calls the orders app"
        if shop["calls_payment"]:
            return "it still calls the payment provider"
        return None

    def _orders_take_orders(self) -> str | None:
        orders = self._orders()
        return None if orders["takes_orders"] else str(orders["error"])

    async def _prepare(self, record: dict, lesson: ResilienceLesson) -> None:
        """Call the `before` hooks, then wait for the orders app and for the
        shop in downstream mode, or for the payment provider with no fault and
        for the shop paying there. A GameDay waits for both, with the shop
        set for its first run. Raises HookError when one is not ready."""
        await self._call_hooks(record, lesson.before, "before")
        if self._gameday(lesson.id):
            await self._prepare_day(record, lesson)
            return
        if not self._failover(lesson.id):
            await self._wait_until(
                self._payment_calm, "the payment provider was not ready", "Before"
            )
            await self._wait_until(
                self._shop_calls_payment,
                "the shop did not call the payment provider",
                "Before",
            )
            self._event(
                record,
                "Before the run: the payment provider answers, and the shop pays "
                "there for each checkout.",
            )
            return
        await self._wait_until(
            self._orders_take_orders, "the orders app took no orders", "Before"
        )
        await self._wait_until(
            self._shop_calls_orders, "the shop did not call the orders app", "Before"
        )
        self._event(
            record,
            "Before the run: the orders app takes orders, and the shop calls it "
            "for each checkout.",
        )

    async def _prepare_day(self, record: dict, lesson: ResilienceLesson) -> None:
        """Wait for the orders app, for the payment provider with no fault and
        for the shop set for the first run of the GameDay."""
        await self._wait_until(
            self._orders_take_orders, "the orders app took no orders", "Before"
        )
        await self._wait_until(
            self._payment_calm, "the payment provider was not ready", "Before"
        )
        if lesson.shop_build.get("downstream") is True:
            ready, words = self._shop_calls_orders, "call the orders app"
        else:
            ready, words = self._shop_calls_payment, "call the payment provider"
        await self._wait_until(ready, f"the shop did not {words}", "Before")
        self._event(
            record,
            "Before the run: the orders app takes orders, the payment provider "
            f"has no fault, and the shop runs build {lesson.shop_build.get('build')} "
            "for the first run of the GameDay.",
        )

    def _environment(
        self, folder: Path, sent: Sending, password: str
    ) -> dict[str, str]:
        environment = {
            # The PATH of the image has the PostgreSQL 16 client first.
            "PATH": os.environ.get("PATH", os.defpath),
            "HOME": str(folder),
            # The ledger of a run and the one of a GameDay are in here.
            "TUMULT_FILES_DIR": str(self.data_dir.resolve()),
            "NO_COLOR": "1",
            "TUMULT_PG_PASSWORD": password,
            "PGPASSWORD": password,
            "TUMULT_OHA_BINARY": self.oha_bin,
            # The step that crashes the primary calls its control program
            # (dr_activity.py stop).
            "LAB_CONTROL_TOKEN": self.control_token,
            "LAB_PG_PRIMARY_URL": self.targets[PRIMARY].url,
            "LAB_PG_STANDBY_URL": self.targets[STANDBY].url,
            **sent.environment,
        }
        return environment

    def _values(self, ledger: Path) -> dict[str, str]:
        """The values the lab fills in, with `ledger` the ledger of markers."""
        return {
            "checkout": self.shop_url + "/checkout",
            "shop": self.shop_url,
            "orders": self.orders_url,
            "payment": self.payment_url,
            "pg_primary": self.targets[PRIMARY].url,
            "ledger": str(ledger.resolve()),
        }

    def _experiment_text(self, path: Path, folder: Path) -> str:
        values = self._values(folder / LEDGER_NAME)
        return fill_values(path.read_text(), values)

    def _write_day(
        self, lesson: ResilienceLesson, folder: Path, prediction: dict | None
    ) -> Path:
        """Write the GameDay of the lesson and each of its runs into the folder
        of the run, with the values of the lab, and the forecast of the
        learner as the estimate block of the failover run; the GameDay file.
        The ledger of the markers is one file of the lab, emptied first."""
        ledger = self.data_dir / DAY_LEDGER_NAME
        ledger.unlink(missing_ok=True)
        values = self._values(ledger)
        forecast = (
            lesson.forecast[prediction["choice"]]
            if prediction and lesson.forecast
            else None
        )
        for path in lesson.runs:
            text = path.read_text()
            if forecast and journal_reader.read_toon(text)["kind"] == FAILOVER:
                text += "\n" + forecast.block()
            _private(folder / path.name, fill_values(text, values))
        day = folder / DAY_NAME
        _private(day, fill_values(lesson.experiment_file.read_text(), values))
        return day

    def _judge(self, record: dict, lesson: ResilienceLesson) -> bool:
        """Read the journal and the SLO check into the record; True when
        every check passed."""
        path = self.journal_path(record["id"])
        facts = journal_facts(path) | check_facts(record.get("slo_check"))
        # journal_facts read it, so the journal is there and readable.
        journal = journal_reader.read_toon(path.read_text()) if path else {}
        record["native_status"] = facts["status"]
        record["recovery"] = recovery_numbers(journal)
        record["objectives"] = objective_states(journal)
        record["timeline"] = timeline(journal)
        record["misses"] = missed_promises(record["objectives"])
        record["load"] = load_numbers(journal)
        record["windows"] = outage_windows(journal)
        record["slo"] = slo_readout(journal)
        record["auditor"] = lesson.auditor
        record["checks"] = check_results(lesson, facts)
        failed = [check for check in record["checks"] if not check["passed"]]
        failover = self._failover(lesson.id)
        if failed:
            read = (
                "Read the RTO, the windows and the SLO"
                if failover
                else "Read the p95 of each window and how the shop paid"
            )
            record["explanation"] = (
                f"{len(failed)} of {len(record['checks'])} checks failed: "
                + ", ".join(check["fact"] for check in failed)
                + f". {read}, then run the lesson again."
            )
            return False
        record["explanation"] = (
            "Every check of the lesson passed. Read the RTO and the RPO, the "
            "windows the outage hit and what it cost the SLO, then open the run "
            "in Krönika."
            if failover
            else "Every check of the lesson passed. Read the p95 of each window "
            "and how the shop paid, then open the run in Krönika."
        )
        if lesson.tests is not None:
            record["explanation"] = (
                "Every check of the lesson passed. Read what the run cost the "
                "SLO and the test advice of its check. Then open the DORA view "
                "of Tumult Learning Lab and find the run under Art. 25."
            )
        return True

    def _judge_prediction(self, record: dict, lesson: ResilienceLesson) -> None:
        """Give the answer with the numbers: a run that read no journal keeps
        it back, so a failed run does not give it away."""
        prediction = record.get("prediction")
        if not prediction or record.get("checks") is None:
            return
        question = prediction_of(lesson)
        right = prediction["chosen"] == question.answer
        if lesson.tests is not None:
            # A pick is right when the advice at the start allowed it.
            advice = record.get("advice") or {}
            right = lesson.tests[prediction["choice"]].allows(advice.get("band"))
        prediction.update(answer=question.answer, right=right, explain=question.explain)

    async def _run_one(
        self,
        record: dict,
        lesson: ResilienceLesson,
        folder: Path,
        sent: Sending,
        password: str,
    ) -> None:
        """Run the experiment of a lesson with `tumult run`: the test the
        learner picked in a lesson of the test advice."""
        choice = (record.get("prediction") or {}).get("choice")
        experiment = folder / EXPERIMENT_NAME
        _private(
            experiment,
            self._experiment_text(lesson.experiment_of(choice), folder),
        )
        record["phase"] = "run"
        self._event(
            record,
            "oha puts the checkout under load, and Tumult runs the "
            f"{len(self._plan_of(lesson, choice)['steps'])} steps of the lesson.",
        )
        await self._run_tumult(
            [
                "run",
                str(experiment.resolve()),
                "--journal-path",
                str((folder / JOURNAL_NAME).resolve()),
                "--rollback-strategy",
                "always",
                *(["--slo", str(lesson.slo_file)] if lesson.slo_file else []),
                *sent.arguments,
            ],
            cwd=folder,
            env=self._environment(folder, sent, password),
            timeout_s=lesson.timeout_s,
        )

    async def _run_day(
        self,
        record: dict,
        lesson: ResilienceLesson,
        folder: Path,
        sent: Sending,
        password: str,
    ) -> None:
        """Run the GameDay of a lesson with `tumult gameday run`, and keep its
        exit code. Tumult writes the journal of the day next to its file."""
        day = self._write_day(lesson, folder, record.get("prediction"))
        record["phase"] = "run"
        self._event(
            record,
            "oha puts the checkout under load for the whole day, and Tumult runs "
            f"the {len(lesson.runs)} runs of the GameDay, one after the other.",
        )
        process = await self._run_tumult(
            ["gameday", "run", str(day.resolve()), *sent.arguments],
            cwd=folder,
            env=self._environment(folder, sent, password),
            timeout_s=lesson.timeout_s,
        )
        record["exit_code"] = process.returncode

    def _judge_day(self, record: dict, lesson: ResilienceLesson) -> bool:
        """Read the journal of the GameDay and the exit code into the record;
        True when every check passed."""
        path = self.journal_path(record["id"])
        facts = journal_facts(path) | {"exit_code": record["exit_code"]}
        # journal_facts read it, so the journal is there and readable.
        journal = journal_reader.read_toon(path.read_text()) if path else {}
        runs = day_runs(journal)
        failover = next((run for run in runs if run["kind"] == FAILOVER), {})
        record["native_status"] = _day_status(facts)
        record["gameday"] = day_readout(journal, facts, record["exit_code"])
        record["runs"] = runs
        record["recovery"] = failover.get("recovery")
        record["load"] = load_numbers(journal)
        record["windows"] = day_windows(journal)
        record["auditor"] = lesson.auditor
        record["checks"] = check_results(lesson, facts)
        failed = [check for check in record["checks"] if not check["passed"]]
        if failed:
            record["explanation"] = (
                f"{len(failed)} of {len(record['checks'])} checks failed: "
                + ", ".join(check["fact"] for check in failed)
                + ". Read the score of the day, each run and the windows of the "
                "shared load, then run the lesson again."
            )
            return False
        record["explanation"] = (
            "Every check of the lesson passed. Read the score of the day and its "
            "load impact, each run with its verdicts and your forecast, then "
            "open the GameDay in Krönika."
        )
        return True

    async def _execute(
        self, record: dict, lesson: ResilienceLesson, password: str
    ) -> None:
        folder = self.data_dir / record["id"]
        outcome = "failed"
        sent: Sending | None = None
        try:
            record["phase"] = "prepare"
            await self._prepare(record, lesson)
            sent = self._sending()
            if self._gameday(lesson.id):
                await self._run_day(record, lesson, folder, sent, password)
                record["phase"] = "judge"
                record["slo_check"] = did_not_run(SHOP_SLO, DAY_SLO_CHECK)
                passed = self._judge_day(record, lesson)
            else:
                await self._run_one(record, lesson, folder, sent, password)
                record["phase"] = "judge"
                await self._check_slo(record)
                passed = self._judge(record, lesson)
            if passed:
                outcome = "completed"
        except asyncio.CancelledError:
            outcome = "stopped"
            await self._terminate()
            record["explanation"] = STOPPED[record["kind"]]
        except (HookError, TimeoutError, JournalError, OSError, ValueError) as error:
            await self._terminate()
            record["explanation"] = str(error)
        finally:
            await self._finish_run(record, lesson, outcome, sent)

    async def _finish_run(
        self,
        record: dict,
        lesson: ResilienceLesson,
        outcome: str,
        sent: Sending | None,
    ) -> None:
        """The after hooks, the answer and Krönika. The run ends whatever
        goes wrong here, so it lets go of the one run of the shell. Tumult
        has ended, so a Stop now waits for this part. A cancel that still
        lands here fails the run and says to reset."""
        record["status"] = "finalizing"
        try:
            if not await self._put_back(record, lesson):
                outcome = "failed"
            self._judge_prediction(record, lesson)
            if sent is not None:
                await self._record_arrival(record, sent)
        except asyncio.CancelledError:
            outcome = "failed"
            record["explanation"] = f"{CUT_SHORT} {RESET_HINT}"
            raise
        finally:
            self._finish(record, outcome)

    async def _put_back(self, record: dict, lesson: ResilienceLesson) -> bool:
        """Call the `after` hooks and wait for the shop alone; False, with the
        explanation, when that fails."""
        try:
            await self._call_hooks(record, lesson.after, "after")
            await self._wait_until(
                self._shop_alone, "the shop did not come back alone", "After"
            )
        except HookError as error:
            record["explanation"] = f"{error} {RESET_HINT}"
            return False
        self._event(record, PUT_BACK[record["kind"]])
        return True

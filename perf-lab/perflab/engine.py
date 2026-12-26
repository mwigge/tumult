"""The performance lab: each lesson puts the shop under load with oha.

A lesson sets the build of the shop (a `before` hook), runs its experiment
with `tumult run`, and is judged on the journal of the run: the numbers of
the load result, the state of each objective, and the checks of the lesson
(labkit.journal). The learner predicts the result when the run starts; the
run keeps the prediction, and once the journal is read, the answer and why.

A new build is a restart of the shop: it answers the build call, stops
listening for a moment, and starts again on the new build. So the lab waits
for the shop before the hooks of a run, and after a hook that sets a build
until the shop runs it. A run ends only once the shop is back, so the next
lesson never meets a shop that is not listening.

The experiments name the shop as `${shop}`; the lab fills it in for each
run. A step that calls the control API of the shop sends the control token
as `${secrets.lab.control_token}`, which Tumult reads from LAB_CONTROL_TOKEN
of the run, so the experiment never holds it. In the demo stack each run
goes to Krönika (labkit.kronika); alone, it keeps `--no-ingest`.

A lesson that compares two builds (`compare`) puts the load of an earlier
lesson on a new build. Once its journal passes the checks, the lab asks
`tumult perf` how the new build compares with the build of that earlier
lesson, on the runs Krönika holds of each, and keeps the two builds side by
side with the verdict. The lesson is done when the verdict is the one it
expects.

The shop has one SLO file, `slos/checkout.slo.yaml`. Once a run ended, the
lab checks it against that SLO with `tumult slo check` (labkit.slo), and the
checks of a lesson may read the result. A lesson whose experiment names the
SLO in an objective gives the run the file (`tumult run --slo`), so its
journal says what the run cost the error budget. That lesson asks the
learner first which journey the SLO is for (`journey`).

A read lesson of the kit runs nothing: the last lesson sends the learner to
the DORA view of the lab in Krönika, and asks questions in place of a
prediction. It has no plan, and the lab starts no run of it.
"""

import asyncio
import json
import logging
import math
import os
import re
import shutil
import time
from collections.abc import Collection, Mapping, Sequence
from pathlib import Path
from typing import Annotated, Any, Literal, Self
from urllib.error import URLError
from urllib.parse import urlsplit

from pydantic import BaseModel, ConfigDict, Field, StringConstraints, model_validator

from labkit import journal_reader
from labkit.hooks import HookError, Target, call_hook
from labkit.journal import JournalError, check_results, journal_facts
from labkit.kronika import OPENER, RESTART, Kronika, Sending
from labkit.manifest import (
    LAB_ENVIRONMENT,
    Hook,
    Id,
    Lesson,
    Manifest,
    ManifestError,
    Problem,
    Question,
    load_manifest,
)
from labkit.progress import LessonBook
from labkit.runs import EXPERIMENT_NAME, JOURNAL_NAME, RunLifecycle, RunSlot
from labkit.slo import check_facts, slo_id

LOGGER = logging.getLogger(__name__)
LESSONS = Path(__file__).with_name("lessons.json")
# A value of the lab in an experiment: `${name}`. A namespaced
# placeholder such as `${secrets.lab.control_token}` is Tumult's.
VALUE = re.compile(r"\$\{(\w+)\}")
NAME = "performance lab"
SHOP = "shop"
# The one SLO file of the shop; the resilience lab uses it too.
SLO_FILE = Path(__file__).with_name("slos") / "checkout.slo.yaml"
SLO_ID = slo_id(SLO_FILE)
# Where the SLO file is in the repository, as the page names it.
SLO_SHOWN = "perf-lab/perflab/slos/checkout.slo.yaml"
# Why the SLO has nothing to judge in a lesson that measures the load only.
# A probe that buys spends a little of the time the load measures, so only
# the SLO lesson has one.
NO_CHECKOUT_PROBE = (
    "This lesson measures the load with oha and has no probe that buys, so it "
    "says nothing of the SLO; the lesson Set an SLO and spend its budget has one."
)
# What the lab says of a journey a user does not take; it keeps the answer.
NOT_A_JOURNEY = (
    "Not this one: a user never takes that journey. Pick the one a user takes."
)
# The call that ends every fault of the shop, when the lab starts.
RESET = Hook.model_validate(
    {"target": SHOP, "call": "/admin/reset"}, context={"targets": {SHOP}}
)
# Why a run failed that was cancelled after Tumult ended, while the lab put
# the shop back.
CUT_SHORT = (
    "The lab stopped while the shop got its build back. The next lesson sets "
    "the build it needs."
)
# The shop of the stack (`shop`), and a loopback one for tests and proofs.
SHOP_HOSTS = frozenset({"shop", "localhost", "127.0.0.1", "::1"})
HEALTH_TIMEOUT_S = 3
# How long the lab waits for the shop to answer, or to run a build it set.
SHOP_WAIT_S = 30.0
SHOP_POLL_S = 0.2
# The page of Krönika that compares the runs of the shop.
PERFORMANCE_PAGE = "/performance?target=shop&env=lab"
# tumult perf asks for 3 runs and 20 windows of each build by default. The
# times of the shop are fixed waits, so one run of 15 windows is steady
# enough: the lab asks for that much, and its page says so.
PERF_MIN_RUNS = 1
PERF_MIN_SAMPLES = 10
# How long tumult perf may take: it asks Krönika once.
PERF_TIMEOUT_S = 60.0
NO_KRONIKA = (
    "tumult perf compares the runs that Krönika holds, and this lab sends its "
    "runs to no Krönika. Open the lab in the demo stack: make demo, then "
    "http://localhost:8088/perf/."
)
# A build of the shop, such as 1.0.0.
Build = Annotated[
    str, StringConstraints(strict=True, pattern=r"^[0-9]{1,4}(?:\.[0-9]{1,4}){2}$")
]
# How the new build compares with the baseline, by verdict: with the
# numbers of p95, and without them.
COMPARED = {
    "regressed": ("is slower than", "is worse than"),
    "improved": ("is faster than", "is better than"),
    "unchanged": ("is as fast as", "is as good as"),
}
# What the exit code of tumult perf means for a pipeline, by verdict.
GATE = {
    "regressed": "in a pipeline, this stops the release",
    "inconclusive": "in a pipeline, this stops the release until it can tell",
    "improved": "the build passes",
    "unchanged": "the build passes",
}


def build_set_by(hooks: Sequence[Hook]) -> str | None:
    """The build these hooks set on the shop, if any."""
    for hook in hooks:
        if hook.target == SHOP and hook.call == "/admin/build":
            build = hook.body.get("build")
            return build if isinstance(build, str) else None
    return None


def build_of(lesson: Lesson) -> str | None:
    """The build the `before` hooks of a lesson set on the shop, if any."""
    return build_set_by(lesson.before)


def _load_problem(experiment: dict[str, Any]) -> str | None:
    """Why the experiment is not one this lab runs; None when it is."""
    target = experiment.get("target") or {}
    load = experiment.get("load") or {}
    profile = load.get("profile") or {}
    if target.get("system") != SHOP or load.get("tool") != "oha":
        return "loads the shop with oha: target.system shop and load.tool oha"
    if load.get("script") != "${shop}/checkout":
        return "loads the shop with oha at ${shop}/checkout"
    if not isinstance(load.get("vus"), int) or not load.get("duration_s"):
        return "loads the shop with oha for a number of users and seconds"
    if profile.get("type") != "soak" or not profile.get("sample_interval_s"):
        return (
            "loads the shop with oha in windows: a soak profile with sample_interval_s"
        )
    return None


class Compare(BaseModel):
    """How a lesson compares its build with the build of an earlier lesson:
    `tumult perf` on the runs Krönika holds of each."""

    model_config = ConfigDict(extra="forbid", frozen=True)

    baseline: Build = Field(description="The build to compare with, such as 1.0.0.")
    lesson: Id = Field(
        description="The earlier lesson whose runs measured the baseline, "
        "under the same load."
    )
    verdict: Literal["improved", "unchanged", "regressed", "inconclusive"] = Field(
        description="The verdict of tumult perf that a good run gets."
    )


def _version_of(experiment: Mapping[str, Any]) -> object:
    """The version the experiment names (`target.version`), if any."""
    return (experiment.get("target") or {}).get("version")


def named_slos(experiment: Mapping[str, Any]) -> set[str]:
    """The SLOs the objectives of the experiment name (`nfr[].slo`)."""
    return {
        str(item["slo"])
        for item in experiment.get("nfr") or []
        if isinstance(item, dict) and item.get("slo")
    }


def _slo_problem(lesson: "PerfLesson", experiment: Mapping[str, Any]) -> None:
    """Raise a Problem unless the objectives name the SLO of the shop, if
    any SLO, and a lesson that asks for the journey names it."""
    other = sorted(named_slos(experiment) - {SLO_ID})
    if other:
        raise Problem(
            "experiment",
            f"an objective names the SLO {other[0]}, and the shop has one SLO, "
            f"{SLO_ID} ({SLO_SHOWN})",
        )
    if lesson.journey is not None and not named_slos(experiment):
        raise Problem(
            "journey",
            "a lesson asks for the journey of the SLO it runs with: an objective "
            f"of its experiment names the SLO of the shop, {SLO_ID}",
        )


class PerfLesson(Lesson):
    """A lesson of the performance lab. A run lesson asks for a prediction
    first; a read lesson asks its questions, and runs nothing."""

    predict: Question | None = Field(
        None,
        description="What the learner predicts before the run ends, with the "
        "right choice and why. Each run lesson has one.",
    )
    compare: Compare | None = Field(
        None,
        description="Compare the build of the lesson with the build of an "
        "earlier lesson, with tumult perf, once the run passes its checks.",
    )
    journey: Question | None = Field(
        None,
        description="Which journey of the shop its SLO is for: the learner "
        "picks it on the page before the prediction, and reads why. A lesson "
        "whose experiment names the SLO of the shop may ask it.",
    )

    @model_validator(mode="after")
    def _a_lesson_of_the_lab(self) -> Self:
        if self.kind == "read":
            if self.predict is not None:
                raise Problem(
                    "predict", "a read lesson asks its questions, so it has no predict"
                )
            if self.compare is not None:
                raise Problem(
                    "compare", "a read lesson runs nothing, so it compares no builds"
                )
            if self.journey is not None:
                raise Problem(
                    "journey", "a read lesson runs nothing, so it sets no SLO"
                )
            return self
        if self.predict is None:
            raise Problem(
                "predict", "a run lesson of this lab asks for a prediction first"
            )
        build = build_of(self)
        if build is None:
            raise Problem(
                "before",
                "a run lesson of this lab sets the build of the shop first: a "
                "before hook to /admin/build",
            )
        experiment = _experiment(self)
        problem = _load_problem(experiment)
        if problem:
            raise Problem("experiment", f"a run lesson of this lab {problem}")
        _slo_problem(self, experiment)
        if self.compare:
            _compares_its_own_build(self.compare, build, experiment)
        return self


def _compares_its_own_build(
    compare: Compare, build: str, experiment: Mapping[str, Any]
) -> None:
    """Raise a Problem unless the lesson compares the build it sets, under
    the version its experiment names, with another build."""
    if compare.baseline == build:
        raise Problem(
            "compare.baseline",
            f"{build} is the build of the lesson itself: compare it with another build",
        )
    declared = _version_of(experiment)
    if declared != build:
        raise Problem(
            "compare",
            f"the lesson compares the build it sets, {build}, so its experiment "
            f"must name target.version {build}, not {declared}",
        )


def _experiment(lesson: Lesson) -> dict[str, Any]:
    return journal_reader.read_toon(lesson.experiment_file.read_text())


def prediction_of(lesson: PerfLesson) -> Question:
    """The question a run lesson asks before its run; a ValueError for a
    lesson that runs nothing."""
    if lesson.predict is None:
        raise ValueError(
            f'The lesson "{lesson.title}" runs nothing: read the page of Krönika '
            "it names, then answer its questions."
        )
    return lesson.predict


def _baseline_problem(earlier: Sequence[PerfLesson], lesson: PerfLesson) -> str | None:
    """Why the lesson that `compare` names did not measure the baseline under
    the same load; None when it did, or when `lesson` compares nothing."""
    compare = lesson.compare
    if compare is None:
        return None
    named = next((item for item in earlier if item.id == compare.lesson), None)
    if named is None:
        return (
            f"{compare.lesson} names no earlier lesson: name the lesson that "
            f"ran build {compare.baseline}"
        )
    if build_of(named) != compare.baseline:
        return (
            f"{named.id} runs build {build_of(named)}, not the baseline "
            f"{compare.baseline}"
        )
    experiment = _experiment(named)
    if _version_of(experiment) != compare.baseline:
        return (
            f"the experiment of {named.id} names no version {compare.baseline}, "
            "so tumult perf cannot find its runs"
        )
    if experiment.get("load") != _experiment(lesson).get("load"):
        return (
            f"{named.id} puts another load on the shop: a regression compares "
            "builds under the same load"
        )
    return None


def load_lessons(
    path: Path = LESSONS, targets: Collection[str] = (SHOP,)
) -> Manifest[PerfLesson]:
    """The lessons of the lab; a ManifestError names each broken field."""
    manifest = load_manifest(path, Manifest[PerfLesson], targets=targets)
    problems = []
    for place, lesson in enumerate(manifest.lessons):
        reason = _baseline_problem(manifest.lessons[:place], lesson)
        if reason:
            problems.append((f"lessons[{place}].compare.lesson", reason))
    if problems:
        raise ManifestError(path, problems)
    return manifest


def lesson_plan(lesson: PerfLesson) -> dict[str, Any]:
    """What the run of a lesson does: the build, the load and the objectives,
    the builds it compares, if any, and the SLO file it runs with and the
    journey question, if it names the SLO of the shop."""
    experiment = _experiment(lesson)
    load = experiment["load"]
    slo = (
        {"id": SLO_ID, "file": SLO_SHOWN, "text": SLO_FILE.read_text()}
        if named_slos(experiment)
        else None
    )
    journey = lesson.journey
    return {
        "slo": slo,
        "journey": (
            {"prompt": journey.prompt, "choices": journey.choices} if journey else None
        ),
        "build": build_of(lesson),
        "users": load["vus"],
        "seconds": load["duration_s"],
        "window_s": load["profile"]["sample_interval_s"],
        "objectives": [
            {
                "id": item["id"],
                "metric": item["metric"],
                "operator": item["operator"],
                "threshold": item["threshold"],
                "criticality": item.get("criticality", "major"),
            }
            for item in experiment.get("nfr") or []
        ],
        "compare": (
            {"baseline": lesson.compare.baseline, "candidate": build_of(lesson)}
            if lesson.compare
            else None
        ),
    }


def perf_arguments(compare: Compare, build: str) -> list[str]:
    """The arguments of `tumult perf` that compare `build` with the baseline
    of `compare`, in the environment of the lab runs."""
    return [
        "perf",
        SHOP,
        "--env",
        LAB_ENVIRONMENT,
        "--baseline",
        compare.baseline,
        "--candidate",
        build,
        "--min-runs",
        str(PERF_MIN_RUNS),
        "--min-samples",
        str(PERF_MIN_SAMPLES),
        "--json",
    ]


def _side(side: object) -> dict[str, Any] | None:
    """One build of an answer of tumult perf: its p95 and what it rests on,
    the windows and the number of runs (the answer lists the runs)."""
    if not isinstance(side, dict):
        return None
    runs = side.get("runs")
    return {
        "version": side.get("version"),
        "p95_ms": side.get("p95"),
        "samples": side.get("samples"),
        "runs": len(runs) if isinstance(runs, list) else None,
    }


def perf_answer(output: str) -> dict[str, Any] | None:
    """The answer `tumult perf --json` printed, when it holds a verdict."""
    try:
        answer = json.loads(output)
    except ValueError:
        return None
    if not isinstance(answer, dict) or not isinstance(answer.get("verdict"), str):
        return None
    return answer if answer["verdict"] in GATE else None


def read_comparison(answer: Mapping[str, Any]) -> dict[str, Any]:
    """The verdict of an answer of tumult perf (`--json`), with the two
    builds side by side and the numbers it rests on."""
    numbers = answer.get("comparison") or {}
    low, high = numbers.get("ci_low"), numbers.get("ci_high")
    return {
        "verdict": answer.get("verdict"),
        "reasons": [
            item for item in answer.get("reasons") or [] if isinstance(item, str)
        ],
        "baseline": _side(answer.get("baseline")),
        "candidate": _side(answer.get("candidate")),
        "delta_ms": numbers.get("delta"),
        "delta_pct": numbers.get("delta_pct"),
        "ci_ms": [low, high] if low is not None and high is not None else None,
        "margin_ms": numbers.get("margin"),
    }


def _finite(value: object) -> bool:
    return (
        isinstance(value, (int, float))
        and not isinstance(value, bool)
        and math.isfinite(value)
    )


def _floats(*values: Any) -> list[float] | None:
    """The values as floats; None when one of them is not a finite number."""
    if not all(_finite(value) for value in values):
        return None
    return [float(value) for value in values]


def _first_reason(comparison: Mapping[str, Any], otherwise: str) -> str:
    reasons = comparison.get("reasons") or []
    return reasons[0].rstrip(".") if reasons else otherwise


def verdict_words(comparison: Mapping[str, Any]) -> str:
    """The verdict of tumult perf in plain words, with the numbers it rests on
    and what its exit code does in a pipeline."""
    verdict = str(comparison.get("verdict"))
    gate = f"tumult perf exits {comparison.get('exit_code')}: {GATE[verdict]}."
    if verdict == "inconclusive":
        missing = (
            "too few runs"
            if comparison.get("baseline")
            else "it found no run of the baseline"
        )
        why = _first_reason(comparison, missing)
        return f"Inconclusive. tumult perf cannot tell: {why}. {gate}"
    base = comparison.get("baseline") or {}
    new = comparison.get("candidate") or {}
    head = f"{verdict.capitalize()}. Build {new.get('version')}"
    numbers = _floats(
        new.get("p95_ms"),
        base.get("p95_ms"),
        comparison.get("delta_ms"),
        comparison.get("margin_ms"),
    )
    if numbers is None:
        why = _first_reason(comparison, "see the answer of tumult perf")
        return (
            f"{head} {COMPARED[verdict][1]} build {base.get('version')}: {why}. {gate}"
        )
    p95, before, delta, margin = numbers
    said = (
        f"{head} {COMPARED[verdict][0]} build {base.get('version')}: its p95 is "
        f"{p95:.1f} ms, where build {base.get('version')} had {before:.1f} ms."
    )
    if verdict == "unchanged":
        return f"{said} That is inside the noise margin of {margin:.1f} ms. {gate}"
    share = comparison.get("delta_pct")
    share_text = f" ({share:+.1f} %)" if _finite(share) else ""
    return (
        f"{said} That is {abs(delta):.1f} ms {'more' if delta > 0 else 'less'}"
        f"{share_text}, past the noise margin of {margin:.1f} ms. {gate}"
    )


def _shop_url(url: str) -> str:
    parts = urlsplit(url)
    if (
        parts.scheme != "http"
        or parts.hostname not in SHOP_HOSTS
        or parts.username
        or parts.path not in {"", "/"}
        or parts.query
        or parts.fragment
    ):
        raise ValueError(
            f"LAB_SHOP_URL must be the shop of the lab, such as http://shop:5000, "
            f"not {url!r}"
        )
    return url.rstrip("/")


def load_numbers(journal: dict[str, Any]) -> dict[str, Any] | None:
    """The numbers of the load result of a journal, and those of each window."""
    load = journal.get("load_result")
    if not isinstance(load, dict):
        return None
    return {
        "rps": load.get("throughput_rps"),
        "p50_ms": load.get("latency_p50_ms"),
        "p95_ms": load.get("latency_p95_ms"),
        "p99_ms": load.get("latency_p99_ms"),
        "error_rate": load.get("error_rate"),
        "requests": load.get("total_requests"),
        "seconds": load.get("duration_s"),
        "windows": [
            {
                "p95_ms": window.get("latency_p95_ms"),
                "rps": window.get("throughput_rps"),
                "error_rate": window.get("error_rate"),
                "users": window.get("vus"),
            }
            for window in load.get("samples") or []
        ],
    }


def _say_why_nothing_to_judge(check: dict[str, Any] | None) -> None:
    """Add to the words of an SLO check with nothing to judge why a lesson
    of this lab has no sample of the checkout."""
    if check and check["result"] == "nothing_to_judge":
        check["words"] += " " + NO_CHECKOUT_PROBE


def objective_states(journal: dict[str, Any]) -> list[dict[str, Any]]:
    """Each objective the journal judged, with what the run measured."""
    verdicts = (journal.get("objectives") or {}).get("verdicts") or []
    return [
        {
            "id": row.get("nfr_id"),
            "metric": row.get("metric"),
            "operator": row.get("operator"),
            "threshold": row.get("threshold"),
            "observed": row.get("observed"),
            "state": row.get("state"),
            "criticality": row.get("criticality"),
        }
        for row in verdicts
    ]


class PerfLab(RunLifecycle):
    """Run the lessons of the performance lab against the shop, one at a time."""

    def __init__(
        self,
        data_dir: Path,
        shop_url: str,
        control_token: str,
        tumult_bin: str,
        *,
        oha_bin: str = "oha",
        slot: RunSlot | None = None,
        kronika: Kronika | None = None,
        shop_wait_s: float = SHOP_WAIT_S,
        perf_timeout_s: float = PERF_TIMEOUT_S,
    ) -> None:
        self.shop_url = _shop_url(shop_url)
        self.control_token = control_token
        self.shop_wait_s = shop_wait_s
        self.perf_timeout_s = perf_timeout_s
        resolved = shutil.which(oha_bin)
        self.oha_bin = str(Path(resolved).resolve()) if resolved else oha_bin
        super().__init__(
            data_dir,
            tumult_bin,
            slot=slot,
            name=NAME,
            kronika=kronika,
            targets={SHOP: Target(self.shop_url, control_token)},
            slo=SLO_FILE,
        )
        self.book = LessonBook(load_lessons(), self.data_dir)
        # The lessons that run; a read lesson has no plan.
        self.plans = {
            lesson.id: lesson_plan(lesson)
            for lesson in self.book.manifest.lessons
            if lesson.kind == "run"
        }

    def _lesson(self, lesson_id: str) -> PerfLesson:
        lesson: PerfLesson = self.book.manifest.lesson(lesson_id)
        return lesson

    def scenarios(self) -> list[dict[str, Any]]:
        """Each lesson that runs, with its plan and its question, never its answer."""
        return [
            {
                "id": lesson.id,
                "title": lesson.title,
                "description": lesson.description,
                "teaches": lesson.teaches,
                **self.plans[lesson.id],
                "timeout_s": lesson.timeout_s,
                "phases": [
                    {"id": phase.id, "title": phase.title} for phase in lesson.phases
                ],
                "predict": {
                    "prompt": prediction_of(lesson).prompt,
                    "choices": prediction_of(lesson).choices,
                },
                "performance_url": (
                    self.kronika.public_url + PERFORMANCE_PAGE if self.kronika else None
                ),
            }
            for lesson in self.book.manifest.lessons
            if lesson.id in self.plans
        ]

    def journey(self, lesson_id: str, choice: int) -> dict[str, Any]:
        """Whether `choice` is the journey the SLO of the lesson is for, and
        why. A wrong choice keeps the answer back. Raises ValueError for a
        lesson that asks for no journey and for a choice it does not have."""
        lesson = self._lesson(lesson_id)
        question = lesson.journey
        if question is None:
            raise ValueError(f'The lesson "{lesson.title}" asks for no journey.')
        if not 0 <= choice < len(question.choices):
            raise ValueError(f"The question has no choice {choice}.")
        right = question.choices[choice] == question.answer
        return {"right": right, "explain": question.explain if right else NOT_A_JOURNEY}

    async def initialize(self) -> None:
        """Mark runs a restart cut short, and end any fault they left on the shop."""
        self._interrupt_unfinished(
            "The lab restarted before this run ended. No result is inferred.",
            "Interrupted by a restart of the lab; the shop ends its faults "
            "within 30 seconds by itself.",
        )
        try:
            await asyncio.to_thread(call_hook, self.targets[SHOP], RESET)
        except HookError as error:
            LOGGER.warning("The shop did not take its reset at start: %s", error)

    async def _shop_health(self) -> dict[str, Any]:
        def ask() -> dict[str, Any]:
            # The address is the shop of the lab, checked at start.
            with OPENER.open(  # nosec B310
                self.shop_url + "/health", timeout=HEALTH_TIMEOUT_S
            ) as response:
                state = json.loads(response.read())
            if not isinstance(state, dict):
                raise ValueError("the answer is not a JSON object")
            return state

        return await asyncio.to_thread(ask)

    async def shop(self) -> dict[str, Any]:
        """What the shop runs now: its build, its workers and its faults."""
        try:
            state = await self._shop_health()
        except (OSError, URLError, ValueError) as error:
            return {
                "healthy": False,
                "reason": f"The shop did not answer at {self.shop_url}: {error}",
            }
        return {
            "healthy": True,
            "build": state.get("build"),
            "workers": state.get("workers"),
            "workers_available": state.get("workers_available"),
            "faults": state.get("faults", []),
        }

    async def health(self) -> dict[str, Any]:
        result: dict[str, Any] = {"active_run_id": self.active_run_id}
        result["tumult"], result["version"] = await self._tumult_ready()
        result["target"] = (await self.shop())["healthy"]
        return result

    async def start(self, scenario_id: str, choice: int | None = None) -> dict:
        """Start the run of a lesson, with the prediction of the learner.

        `choice` is the place of the predicted answer in the choices of the
        question, from 0; the run holds it from its first moment. Raises
        ValueError for a lesson that runs nothing and for a choice the
        question does not have, and LessonLocked for a lesson that waits on
        another.
        """
        question = prediction_of(self._lesson(scenario_id))
        opened = self.book.open_lesson(scenario_id, await self.list_runs())
        lesson = self._lesson(opened.id)
        plan = self.plans[lesson.id]
        message = (
            f"Starting the lesson: {plan['users']} users on build "
            f"{plan['build']} for {plan['seconds']:g} seconds."
        )
        if plan["compare"]:
            message += (
                f" Then tumult perf compares it with build "
                f"{plan['compare']['baseline']}."
            )
        prediction = None
        if choice is not None:
            if not 0 <= choice < len(question.choices):
                raise ValueError(f"The question has no choice {choice}.")
            prediction = {"choice": choice, "chosen": question.choices[choice]}
            message += f" You predicted: {prediction['chosen']}."
        return await self._begin(
            lesson.id,
            lesson.title,
            {
                "build": plan["build"],
                "users": plan["users"],
                "seconds": plan["seconds"],
                "load": None,
                "objectives": None,
                "checks": None,
                "comparison": None,
                "slo_check": None,
                "prediction": prediction,
            },
            message,
            lambda record: self._execute(record, lesson),
        )

    async def _wait_for_shop(self, build: str | None) -> str | None:
        """Wait until the shop answers, on `build` when one is given.

        None once it does; the reason it did not when the wait is over.
        """
        deadline = time.monotonic() + self.shop_wait_s
        while True:
            try:
                seen = (await self._shop_health()).get("build")
            except (OSError, URLError, ValueError) as error:
                reason = f"it does not answer ({error})"
            else:
                if build is None or seen == build:
                    return None
                reason = f"it runs build {seen}"
            if time.monotonic() >= deadline:
                return reason
            await asyncio.sleep(SHOP_POLL_S)

    async def _shop_hooks(
        self, record: dict, hooks: Sequence[Hook], when: Literal["before", "after"]
    ) -> None:
        """Call the hooks of a run, with the shop listening before and after.

        A hook that sets a build restarts the shop, so the lab waits until
        the shop runs that build. Raises HookError when it does not.
        """
        if not hooks:
            return
        moment = "Before" if when == "before" else "After"
        reason = await self._wait_for_shop(None)
        if reason:
            raise HookError(
                f"{moment} the run, the shop did not answer within "
                f"{self.shop_wait_s:g} s: {reason}."
            )
        await self._call_hooks(record, hooks, when)
        build = build_set_by(hooks)
        if build is None:
            return
        reason = await self._wait_for_shop(build)
        if reason:
            raise HookError(
                f"{moment} the run, the shop did not come back on build {build} "
                f"within {self.shop_wait_s:g} s: {reason}."
            )
        self._event(record, f"{moment} the run: the shop runs build {build}.")

    def _environment(self, folder: Path, sent: Sending) -> dict[str, str]:
        return {
            "PATH": os.defpath,
            "HOME": str(folder),
            "NO_COLOR": "1",
            "LAB_SHOP_URL": self.shop_url,
            "LAB_CONTROL_TOKEN": self.control_token,
            "TUMULT_OHA_BINARY": self.oha_bin,
            **sent.environment,
        }

    def _experiment_text(self, lesson: PerfLesson) -> str:
        values = {"shop": self.shop_url}

        def value(found: re.Match[str]) -> str:
            if found[1] not in values:
                raise ValueError(
                    f"The experiment names ${{{found[1]}}}, a value the "
                    "performance lab does not fill in."
                )
            return values[found[1]]

        return VALUE.sub(value, lesson.experiment_file.read_text())

    def _judge(self, record: dict, lesson: PerfLesson) -> bool:
        """Read the journal and the SLO check into the record; True when
        every check passed."""
        path = self.journal_path(record["id"])
        facts = journal_facts(path) | check_facts(record.get("slo_check"))
        # journal_facts read it, so the journal is there and readable.
        journal = journal_reader.read_toon(path.read_text()) if path else {}
        record["native_status"] = facts["status"]
        record["load"] = load_numbers(journal)
        record["objectives"] = objective_states(journal)
        record["checks"] = check_results(lesson, facts)
        failed = [check for check in record["checks"] if not check["passed"]]
        if failed:
            record["explanation"] = (
                f"{len(failed)} of {len(record['checks'])} checks failed: "
                + ", ".join(check["fact"] for check in failed)
                + ". Read the numbers, then run the lesson again."
            )
            return False
        record["explanation"] = (
            "Every check of the lesson passed. Read the numbers and the "
            "windows, then open the run in Krönika."
        )
        return True

    def _judge_prediction(self, record: dict, lesson: PerfLesson) -> None:
        """Give the answer with the numbers: a run that read no journal keeps
        it back, so a failed run does not give it away. A lesson that
        compares builds keeps it back until tumult perf gave a verdict."""
        prediction = record.get("prediction")
        if not prediction or record.get("checks") is None:
            return
        if lesson.compare and not (record.get("comparison") or {}).get("verdict"):
            return
        question = prediction_of(lesson)
        prediction.update(
            answer=question.answer,
            right=prediction["chosen"] == question.answer,
            explain=question.explain,
        )

    async def _run_perf(
        self, arguments: list[str], folder: Path, sent: Sending
    ) -> tuple[int, str, str]:
        """Run `tumult perf` with the Krönika settings of the run, in its own
        process group; its exit code, its output and its errors.

        Raises TimeoutError after `perf_timeout_s`; the caller then
        terminates it.
        """
        self._process = await asyncio.create_subprocess_exec(
            self.tumult_bin,
            *arguments,
            stdout=asyncio.subprocess.PIPE,
            stderr=asyncio.subprocess.PIPE,
            cwd=folder,
            env={"PATH": os.defpath, "HOME": str(folder), "NO_COLOR": "1"}
            | sent.environment,
            start_new_session=True,
        )
        try:
            out, err = await asyncio.wait_for(
                self._process.communicate(), self.perf_timeout_s
            )
        except TimeoutError as error:
            raise TimeoutError(
                f"tumult perf did not answer within {self.perf_timeout_s:g} s, "
                "so the lab stopped it."
            ) from error
        code = self._process.returncode
        return (
            -1 if code is None else code,
            out.decode(errors="replace"),
            err.decode(errors="replace"),
        )

    def _unexpected(self, comparison: dict, compare: Compare, build: str) -> str:
        """Why a verdict the lesson does not expect fails it, and what to run."""
        reason = _first_reason(comparison, comparison["words"])
        baseline = self._lesson(compare.lesson).title
        return (
            f"tumult perf says {comparison['verdict']}, not {compare.verdict}: "
            f"{reason}. It compares the runs Krönika holds of build "
            f'{compare.baseline}, from the lesson "{baseline}", with those of '
            f"build {build}, from this lesson. "
            f"Other work on this machine can hide the difference: let it end, run "
            f'"{baseline}" again, then this lesson.'
        )

    async def _compare(
        self, record: dict, lesson: PerfLesson, sent: Sending, folder: Path
    ) -> bool:
        """Ask tumult perf how the build of the lesson compares with its
        baseline, and keep the answer on the record. True when the lesson
        compares nothing, or tumult perf gives the verdict it expects."""
        compare = lesson.compare
        if compare is None:
            return True
        build = str(build_of(lesson))
        record["phase"] = "compare"
        arguments = perf_arguments(compare, build)
        comparison: dict[str, Any] = {
            "command": "tumult " + " ".join(arguments[:-1]),
            "verdict": None,
            "exit_code": None,
        }
        record["comparison"] = comparison
        self._event(
            record, f"tumult perf compares build {build} with build {compare.baseline}."
        )
        if not sent.environment:
            record["explanation"] = (
                NO_KRONIKA
                if sent.refusal is None
                else f"tumult perf cannot ask Krönika: {sent.refusal}. {RESTART}"
            )
            return False
        code, out, err = await self._run_perf(arguments, folder, sent)
        comparison["exit_code"] = code
        answer = perf_answer(out)
        if answer is None:
            lines = err.strip().splitlines() or ["it printed nothing"]
            record["explanation"] = (
                f"tumult perf gave no verdict (exit {code}): {lines[-1]}"
            )
            return False
        comparison.update(read_comparison(answer))
        comparison["words"] = verdict_words(comparison)
        self._event(record, f"tumult perf says {comparison['verdict']} (exit {code}).")
        if comparison["verdict"] != compare.verdict:
            record["explanation"] = self._unexpected(comparison, compare, build)
            return False
        record["explanation"] = (
            f"Every check of the lesson passed, and tumult perf says "
            f"{comparison['verdict']}. Read the two builds side by side, then "
            "open the Performance page of Krönika."
        )
        return True

    async def _execute(self, record: dict, lesson: PerfLesson) -> None:
        folder = self.data_dir / record["id"]
        outcome = "failed"
        sent: Sending | None = None
        try:
            record["phase"] = "prepare"
            await self._shop_hooks(record, lesson.before, "before")
            experiment = folder / EXPERIMENT_NAME
            experiment.write_text(self._experiment_text(lesson))
            experiment.chmod(0o600)
            sent = self._sending()
            record["phase"] = "load"
            self._event(record, "oha puts the shop under load.")
            await self._run_tumult(
                [
                    "run",
                    str(experiment.resolve()),
                    "--journal-path",
                    str((folder / JOURNAL_NAME).resolve()),
                    "--rollback-strategy",
                    "always",
                    *sent.arguments,
                    *(["--slo", str(SLO_FILE)] if self.plans[lesson.id]["slo"] else []),
                ],
                cwd=folder,
                env=self._environment(folder, sent),
                timeout_s=lesson.timeout_s,
            )
            record["phase"] = "judge"
            await self._check_slo(record)
            _say_why_nothing_to_judge(record.get("slo_check"))
            if self._judge(record, lesson) and await self._compare(
                record, lesson, sent, folder
            ):
                outcome = "completed"
        except asyncio.CancelledError:
            outcome = "stopped"
            await self._terminate()
            record["explanation"] = (
                "Stopped by the learner. The shop gets its build and its "
                "workers back."
            )
        except (HookError, TimeoutError, JournalError, OSError, ValueError) as error:
            await self._terminate()
            record["explanation"] = str(error)
        finally:
            # Tumult ended: a Stop now waits for the shop to be put back.
            record["status"] = "finalizing"
            try:
                outcome = await self._wrap_up(record, lesson, sent, outcome)
            except asyncio.CancelledError:
                outcome = "failed"
                record["explanation"] = CUT_SHORT
                raise
            finally:
                self._finish(record, outcome)

    async def _wrap_up(
        self, record: dict, lesson: PerfLesson, sent: Sending | None, outcome: str
    ) -> str:
        """Put the shop back with the after hooks, give the answer and ask
        Krönika for the run; the outcome of the run."""
        try:
            await self._shop_hooks(record, lesson.after, "after")
        except HookError as error:
            outcome = "failed"
            record["explanation"] = str(error)
        self._judge_prediction(record, lesson)
        if sent is not None:
            await self._record_arrival(record, sent)
        return outcome

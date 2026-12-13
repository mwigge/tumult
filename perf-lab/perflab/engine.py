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

The experiments name the shop, Python and the step program as `${shop}`,
`${python}` and `${helper}`; the lab fills them in for each run. In the demo
stack each run goes to Krönika (labkit.kronika); alone, it keeps
`--no-ingest`.
"""

import asyncio
import json
import logging
import os
import shutil
import sys
import time
from collections.abc import Collection, Sequence
from pathlib import Path
from string import Template
from typing import Any, Literal, Self
from urllib.error import URLError
from urllib.parse import urlsplit

from pydantic import Field, model_validator

from labkit import journal_reader
from labkit.hooks import HookError, Target, call_hook
from labkit.journal import JournalError, check_results, journal_facts
from labkit.kronika import OPENER, Kronika, Sending
from labkit.manifest import (
    Hook,
    Lesson,
    Manifest,
    Problem,
    Question,
    load_manifest,
)
from labkit.progress import LessonBook
from labkit.runs import EXPERIMENT_NAME, JOURNAL_NAME, RunLifecycle, RunSlot

LOGGER = logging.getLogger(__name__)
LESSONS = Path(__file__).with_name("lessons.json")
HELPER = Path(__file__).with_name("shop_activity.py")
NAME = "performance lab"
SHOP = "shop"
# The call that ends every fault of the shop, when the lab starts.
RESET = Hook.model_validate(
    {"target": SHOP, "call": "/admin/reset"}, context={"targets": {SHOP}}
)
# The shop of the stack (`shop`), and a loopback one for tests and proofs.
SHOP_HOSTS = frozenset({"shop", "localhost", "127.0.0.1", "::1"})
HEALTH_TIMEOUT_S = 3
# How long the lab waits for the shop to answer, or to run a build it set.
SHOP_WAIT_S = 30.0
SHOP_POLL_S = 0.2
# The page of Krönika that compares the runs of the shop.
PERFORMANCE_PAGE = "/performance?target=shop&env=lab"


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


class PerfLesson(Lesson):
    """A lesson of the performance lab: it runs, and asks for a prediction first."""

    predict: Question = Field(
        description="What the learner predicts before the run ends, with the "
        "right choice and why."
    )

    @model_validator(mode="after")
    def _a_lesson_of_the_lab(self) -> Self:
        if self.kind == "read":
            raise Problem("kind", "the performance lab has lessons that run only")
        if build_of(self) is None:
            raise Problem(
                "before",
                "a run lesson of this lab sets the build of the shop first: a "
                "before hook to /admin/build",
            )
        problem = _load_problem(_experiment(self))
        if problem:
            raise Problem("experiment", f"a run lesson of this lab {problem}")
        return self


def _experiment(lesson: Lesson) -> dict[str, Any]:
    return journal_reader.read_toon(lesson.experiment_file.read_text())


def load_lessons(
    path: Path = LESSONS, targets: Collection[str] = (SHOP,)
) -> Manifest[PerfLesson]:
    """The lessons of the lab; a ManifestError names each broken field."""
    return load_manifest(path, Manifest[PerfLesson], targets=targets)


def lesson_plan(lesson: PerfLesson) -> dict[str, Any]:
    """What the run of a lesson does: the build, the load and the objectives."""
    experiment = _experiment(lesson)
    load = experiment["load"]
    return {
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
    }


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
    ) -> None:
        self.shop_url = _shop_url(shop_url)
        self.control_token = control_token
        self.shop_wait_s = shop_wait_s
        resolved = shutil.which(oha_bin)
        self.oha_bin = str(Path(resolved).resolve()) if resolved else oha_bin
        super().__init__(
            data_dir,
            tumult_bin,
            slot=slot,
            name=NAME,
            kronika=kronika,
            targets={SHOP: Target(self.shop_url, control_token)},
        )
        self.book = LessonBook(load_lessons(), self.data_dir)
        self.plans = {
            lesson.id: lesson_plan(lesson) for lesson in self.book.manifest.lessons
        }

    def _lesson(self, lesson_id: str) -> PerfLesson:
        lesson: PerfLesson = self.book.manifest.lesson(lesson_id)
        return lesson

    def scenarios(self) -> list[dict[str, Any]]:
        """Each lesson with its plan and its question, never its answer."""
        return [
            {
                "id": lesson.id,
                "title": lesson.title,
                "description": lesson.description,
                "teaches": lesson.teaches,
                **self.plans[lesson.id],
                "timeout_s": lesson.timeout_s,
                "predict": {
                    "prompt": lesson.predict.prompt,
                    "choices": lesson.predict.choices,
                },
                "performance_url": (
                    self.kronika.public_url + PERFORMANCE_PAGE if self.kronika else None
                ),
            }
            for lesson in self.book.manifest.lessons
        ]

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
        ValueError for a choice the question does not have, and LessonLocked
        for a lesson that waits on another.
        """
        opened = self.book.open_lesson(scenario_id, await self.list_runs())
        lesson = self._lesson(opened.id)
        plan = self.plans[lesson.id]
        message = (
            f"Starting the lesson: {plan['users']} users on build "
            f"{plan['build']} for {plan['seconds']:g} seconds."
        )
        prediction = None
        if choice is not None:
            if not 0 <= choice < len(lesson.predict.choices):
                raise ValueError(f"The question has no choice {choice}.")
            prediction = {"choice": choice, "chosen": lesson.predict.choices[choice]}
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
        return Template(lesson.experiment_file.read_text()).substitute(
            python=json.dumps(sys.executable),
            helper=json.dumps(str(HELPER.resolve())),
            shop=self.shop_url,
        )

    def _judge(self, record: dict, lesson: PerfLesson) -> bool:
        """Read the journal into the record; True when every check passed."""
        path = self.journal_path(record["id"])
        facts = journal_facts(path)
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
        it back, so a failed run does not give it away."""
        prediction = record.get("prediction")
        if not prediction or record.get("checks") is None:
            return
        prediction.update(
            answer=lesson.predict.answer,
            right=prediction["chosen"] == lesson.predict.answer,
            explain=lesson.predict.explain,
        )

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
                ],
                cwd=folder,
                env=self._environment(folder, sent),
                timeout_s=lesson.timeout_s,
            )
            record["phase"] = "judge"
            if self._judge(record, lesson):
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
            try:
                await self._shop_hooks(record, lesson.after, "after")
            except HookError as error:
                outcome = "failed"
                record["explanation"] = str(error)
            self._judge_prediction(record, lesson)
            if sent is not None:
                await self._record_arrival(record, sent)
            self._finish(record, outcome)

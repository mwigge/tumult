"""Lesson 7 of the DR lab, read it like an auditor: the plan of a fix.

A test that missed its target is evidence too. An auditor reads the miss,
and asks for its fix with an owner and a due date, then for a test that
proves it (DORA Art. 24(5)). Krönika keeps such a plan as a planned
manual exercise: what it will test, the function, the owner, the due date
and the targets. The DR page shows it as the plan that covers the target,
and once its due date passes with no verified record that fulfils it,
Krönika marks it overdue.

The lesson names the lesson whose run missed its target (`fixes`). The
learner picks the days to the due date, and the lab enters the plan in
Krönika as the user learner, with the token of learner, so the plan
names the one who made it. Then the learner reads the evidence in
Krönika and answers the questions of the lesson.

The lesson keeps its plan in plan.json in the data folder of the lab.
"""

import asyncio
import json
import logging
import time
from collections.abc import Mapping
from pathlib import Path
from typing import Annotated, Any, Literal
from urllib.parse import quote

from pydantic import (
    BaseModel,
    ConfigDict,
    Field,
    StrictInt,
    StringConstraints,
    field_validator,
)

from drlab.drill import (
    DR_TESTS,
    ENVIRONMENT,
    LEARNER,
    TARGET_SYSTEM,
    DrillError,
    KronikaError,
    LearnerKronika,
    refusal,
)
from labkit.access import Payload
from labkit.manifest import Id, Lesson, Parameter, Problem
from labkit.progress import Runs
from labkit.runs import atomic_json

LOGGER = logging.getLogger(__name__)
STATE_NAME = "plan.json"
DAY_NS = 86_400 * 1_000_000_000
PLANS = "/api/manual/plans"
# The plans of the orders app on the page Manual evidence of Krönika.
PLANS_PAGE = f"/manual?tab=plans&target={TARGET_SYSTEM}&environment={ENVIRONMENT}"
NAME = "lab dr fix: restore the orders database within its RPO"
# The status the lab gives a plan Krönika no longer has. A plan lost or
# cancelled holds nothing: the learner plans again.
LOST = "lost"
GONE = (LOST, "cancelled")
PLAN_FIRST = "Plan the fix of the missed target first, then answer."

# The exercise types Krönika counts as DR by default.
DrExercise = Literal["backup", "drill", "failover", "restore"]
FunctionId = Annotated[
    str, StringConstraints(strict=True, pattern=r"^[A-Za-z0-9][A-Za-z0-9_.-]{0,63}$")
]


class FixPlan(BaseModel):
    """The plan of a fix that a lesson with no run asks the learner to make:
    a new test of what an earlier lesson missed, by a due date."""

    model_config = ConfigDict(extra="forbid", frozen=True)

    fixes: Id = Field(
        description="The lesson before this one whose run missed the target "
        "the plan fixes, such as missed-target."
    )
    exercise_type: DrExercise = Field(
        description="The manual exercise that tests the fix, a type Krönika "
        "counts as DR."
    )
    function: FunctionId = Field(
        description="The function of the register the exercise tests, by its "
        "id in the org file of Krönika."
    )
    rto_target_s: StrictInt = Field(
        ge=1, le=3600, description="The RTO the new test is held to, in seconds."
    )
    rpo_target_s: StrictInt = Field(
        ge=0, le=3600, description="The RPO the new test is held to, in seconds."
    )
    due_in_days: Parameter = Field(
        description="The days from now to the due date that the learner may pick."
    )

    @field_validator("due_in_days")
    @classmethod
    def _due_after_today(cls, days: Parameter) -> Parameter:
        if days.min < 1:
            raise Problem("min", "a plan is due one day from now or later")
        return days


class PlanForm(Payload):
    """What the learner sets in the plan of a fix: the days to its due date.
    The rest comes from the lesson."""

    due_in_days: StrictInt


def missed_run(runs: Runs, lesson: Lesson) -> dict[str, Any] | None:
    """The newest run of `lesson` that is done and missed a target, as the
    page shows it; None when there is none. `runs` come newest first."""
    for run in runs:
        if (
            run.get("scenario_id") == lesson.id
            and run.get("status") == "completed"
            and run.get("misses")
        ):
            kronika = run.get("kronika") or {}
            return {
                "lesson": lesson.id,
                "title": lesson.title,
                "finished_at": run.get("finished_at"),
                "misses": list(run["misses"]),
                "url": kronika.get("url") if kronika.get("saved") else None,
            }
    return None


def plan_payload(plan: FixPlan, missed: Mapping[str, Any], due_at_ns: int) -> dict:
    """The plan of the fix, as the plan API of Krönika takes it."""
    day = str(missed.get("finished_at") or "")[:10]
    return {
        "name": NAME,
        "exercise_type": plan.exercise_type,
        "target_system": TARGET_SYSTEM,
        "target_environment": ENVIRONMENT,
        "function_id": plan.function,
        "scope": (
            "Back up the orders database more often, then restore it again and "
            "check that the restore loses no more than "
            f"{plan.rpo_target_s} s of orders. The run of {missed['title']} on "
            f"{day} missed its target. " + " ".join(missed["misses"])
        ),
        "owner": LEARNER,
        "due_at_ns": due_at_ns,
        "rto_target_s": plan.rto_target_s,
        "rpo_target_s": plan.rpo_target_s,
    }


class PlannedFix:
    """The plan of a fix of a lesson: its state on the data volume, the plan
    in Krönika, and the next step of the learner."""

    # What a lesson with a plan says while the plan is not made.
    waits = PLAN_FIRST

    def __init__(
        self,
        lesson: Lesson,
        plan: FixPlan,
        fixes: Lesson,
        data_dir: Path,
        learner: LearnerKronika | None,
        auditor: str | None = None,
    ) -> None:
        self.lesson = lesson
        self.plan = plan
        self.fixes = fixes
        self.learner = learner
        self.auditor = auditor
        self.path = Path(data_dir) / STATE_NAME
        self._plan = self._load()

    def _load(self) -> dict[str, Any] | None:
        try:
            saved = json.loads(self.path.read_text(encoding="utf-8"))
        except FileNotFoundError:
            return None
        except (OSError, ValueError) as error:
            LOGGER.warning("The plan of the fix the lab cannot use: %s", error)
            return None
        if not isinstance(saved, dict) or not isinstance(saved.get("plan"), dict):
            LOGGER.warning(
                "The plan of the fix the lab cannot use: %s holds no plan",
                self.path.name,
            )
            return None
        plan: dict[str, Any] = saved["plan"]
        return plan

    def _save(self) -> None:
        atomic_json(self.path, {"plan": self._plan})

    @property
    def tried(self) -> bool:
        """Whether the learner made a plan of the fix."""
        return self._plan is not None

    @property
    def ready(self) -> bool:
        """Whether Krönika has the plan: the questions open."""
        return self._plan is not None and self._plan["status"] not in GONE

    def _learner(self) -> LearnerKronika:
        if self.learner is None:
            raise DrillError(
                "The plan goes to Krönika. Start the demo stack with make demo, "
                "then plan the fix."
            )
        return self.learner

    async def make(self, days: int, runs: Runs) -> None:
        """Enter the plan of the fix in Krönika as learner, due in `days`.

        Raises ValueError for days the lesson does not allow, DrillError
        when the lab cannot plan now, and KronikaError when Krönika refuses.
        """
        days = int(self.plan.due_in_days.value("due_in_days", days))
        learner = self._learner()
        if self.ready:
            raise DrillError(
                f"Krönika has your plan of the fix already: {self._plan_id()}. "
                "Open it in Krönika to read or change it."
            )
        missed = missed_run(runs, self.fixes)
        if missed is None:
            raise DrillError(
                f'Run the lesson "{self.fixes.title}" again: the plan fixes the '
                "target its run missed."
            )
        due_at_ns = time.time_ns() + days * DAY_NS
        payload = plan_payload(self.plan, missed, due_at_ns)
        status, answer = await asyncio.to_thread(learner.call, "POST", PLANS, payload)
        if status != 201 or not isinstance(answer.get("id"), str):
            raise KronikaError(refusal("enter the plan", status, answer))
        self._plan = {
            "id": answer["id"],
            "name": NAME,
            "owner": LEARNER,
            "due_at_ns": due_at_ns,
            "status": "planned",
            "listed": False,
        }
        self._save()

    def _plan_id(self) -> str:
        return str((self._plan or {}).get("id"))

    async def view(self, runs: Runs) -> dict[str, Any]:
        """The lesson as the page shows it. A plan Krönika has is read again
        first: its status, its due date, and whether the DR page shows it."""
        problem = None
        try:
            await self._refresh()
        except KronikaError as error:
            LOGGER.warning("The lesson could not read its plan: %s", error)
            problem = str(error)
        public = self.learner.public_url if self.learner else None
        shown = None
        if self._plan is not None:
            shown = dict(self._plan)
            shown["overdue"] = (
                shown["status"] == "planned" and shown["due_at_ns"] < time.time_ns()
            )
        return {
            "lesson": self.lesson.id,
            "kronika": self.learner is not None,
            "missed": missed_run(runs, self.fixes),
            "due_in_days": self.plan.due_in_days.model_dump(),
            "plan": shown,
            "plans_url": public + PLANS_PAGE if public else None,
            "step": "answer" if self.ready else "plan",
            "auditor": self.auditor if self.ready else None,
            "problem": problem,
        }

    async def _refresh(self) -> None:
        """Read the plan again in Krönika, and whether the DR page shows it
        as the plan that covers the orders app."""
        plan = self._plan
        if plan is None or self.learner is None or plan["status"] in GONE:
            return
        learner = self.learner
        path = f"{PLANS}/{quote(plan['id'], safe='')}"
        status, detail = await asyncio.to_thread(learner.call, "GET", path)
        if status == 404:
            plan.update(status=LOST, listed=False)
            self._save()
            return
        if status != 200:
            raise KronikaError(refusal("read the plan", status, detail))
        stored = detail.get("plan") or {}
        plan["status"] = stored.get("status", plan["status"])
        plan["due_at_ns"] = stored.get("due_at_ns", plan["due_at_ns"])
        status, view = await asyncio.to_thread(learner.call, "GET", DR_TESTS)
        targets = view.get("targets") if status == 200 else None
        plan["listed"] = any(
            isinstance(target, dict)
            and (target.get("plan") or {}).get("id") == plan["id"]
            for target in targets or []
        )
        self._save()

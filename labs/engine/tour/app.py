"""The Tour lab: Tumult through tumult-mcp, one lesson at a time.

A lesson calls the tools of tumult-mcp in turn, as an AI agent does. The
last call asks the daemon of Krönika for a run. The daemon judges it, and a
person who did not ask approves it in Krönika: the Tour never does. Then the
daemon runs it, and the page follows the run with `tour.follow`.

A lesson holds the one run slot of the labs shell while it asks, which takes
seconds, and never while the request waits for a person. The runs of the
Tour break the demo app, which no other lab uses. The daemon runs two runs at
a time and locks no target, so the Tour asks for no run on a system while
another run of its own waits, goes on or left a failed rollback there.

The settings come from the environment: tumult-mcp as tour.mcp reads it, and
Krönika as labkit.kronika reads it.
"""

import asyncio
import uuid
from collections.abc import AsyncIterator
from contextlib import asynccontextmanager
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

from fastapi import FastAPI, HTTPException
from pydantic import Field, StrictBool

from labkit.access import Payload, install_local_boundary
from labkit.kronika import Kronika
from labkit.runs import LabBusy, RunSlot
from labkit.sessions import SessionStore
from labkit.shell import mount_shell
from tour.advice import read_advice
from tour.follow import ROLLBACK_PENDING, RUN_ID, NotOurs, follow, on_its_way, status_of
from tour.lessons import (
    DISCOVER,
    DRY_RUN,
    ENVIRONMENT,
    LESSONS,
    STEP_TITLES,
    SUBMIT,
    VALIDATE,
    Experiment,
    Lesson,
)
from tour.mcp import McpError, TumultMcp, facts

COOKIE = "tour_session"
NAME = "tour"
WEB_DIR = Path(__file__).resolve().parent / "web"
NO_MCP = "The Tour needs tumult-mcp of the demo stack. Start it with make demo."
NOT_OPERATOR = (
    "The labs have a {role} token of tumult-mcp, and a request for a run needs an "
    "operator token. Run make demo again: it makes the user demo-tour an operator again."
)


class RunRequest(Payload):
    experiment: str = Field(min_length=1, max_length=40, pattern=r"^[a-z0-9-]+$")
    armed: StrictBool = False


@dataclass
class Asking:
    """What the calls of a lesson learn on the way to its request."""

    experiment: Experiment
    # The same name asks once, so a call with no clear answer is made again.
    key: str = field(default_factory=lambda: f"tour-{uuid.uuid4()}")
    execution_hash: str = ""
    request: dict | None = None

    def arguments(self, tool: str) -> dict[str, Any]:
        if tool == DISCOVER:
            return {}
        arguments: dict[str, Any] = {"experiment_path": self.experiment.path}
        if tool == VALIDATE:
            return arguments
        arguments["environment"] = ENVIRONMENT
        if tool == SUBMIT:
            arguments["execution_hash"] = self.execution_hash
            arguments["request_key"] = self.key
        return arguments


def _text(result: dict) -> str:
    blocks = result.get("content") or []
    return "\n".join(
        block["text"] for block in blocks if isinstance(block.get("text"), str)
    ).strip()


def _count(text: str, label: str) -> str | None:
    for line in text.splitlines():
        value = line.strip().removeprefix(label).strip()
        if line.strip().startswith(label) and value.isdigit():
            return value
    return None


def _said(tool: str, result: dict) -> str:
    """What a step of discover or validate said, in one line."""
    text = _text(result)
    plugins, actions = _count(text, "Plugins:"), _count(text, "Actions:")
    if tool == DISCOVER and plugins and actions:
        return f"{plugins} plugins, {actions} actions"
    return text.splitlines()[0] if text else "Done."


def _judged(asking: Asking, result: dict) -> str:
    """What the dry run said: the tier of the run and who approves it.

    Raises McpError with the reason when the daemon would not run it, or
    when no one could approve it now.
    """
    told = facts(DRY_RUN, result)
    reasons = " ".join(
        str(refusal.get("reason"))
        for refusal in told.get("refusals") or []
        if isinstance(refusal, dict)
    )
    if told.get("allowed") is not True:
        raise McpError(f"The daemon refuses this run: {reasons or 'no reason given'}")
    if reasons:
        raise McpError(f"The daemon holds this run now: {reasons}")
    blocked = told.get("cannot_approve")
    if isinstance(blocked, dict):
        raise McpError(f"No one can approve this run now. {blocked.get('hint')}")
    asking.execution_hash = str(told.get("execution_hash") or "")
    tier = told.get("tier")
    if told.get("needs_approval") is False:
        return f"Tier {tier}. It needs no approval"
    role = told.get("approver_role")
    return f"Tier {tier}. One person with the role {role} approves it"


def _asked(asking: Asking, result: dict, kronika: str | None) -> str:
    """Keep the request the daemon took; what it said, in one line."""
    told = facts(SUBMIT, result)
    run_id = told.get("run_id")
    if not isinstance(run_id, str) or not RUN_ID.fullmatch(run_id):
        raise McpError(f"{SUBMIT} gave no run.")
    approval = told.get("approval") or {}
    waits = told.get("state") == "pending_approval"
    asking.request = {
        "run_id": run_id,
        "state": told.get("state"),
        "waits": waits,
        "tier": approval.get("tier"),
        "approver_role": approval.get("approver_role"),
        "asked_by": told.get("requested_by"),
        "expires_at_ns": approval.get("expires_at_ns"),
        "url": f"{kronika}/runs/{run_id}" if kronika else None,
    }
    if waits:
        return "The daemon took the request. It waits for a person"
    return "The daemon took the request"


class Tour:
    """The lessons, asked for through `mcp`, with links to `kronika`."""

    def __init__(
        self, mcp: TumultMcp | None, kronika: Kronika | None, slot: RunSlot
    ) -> None:
        self.mcp = mcp
        self.kronika = kronika
        self.slot = slot
        # The runs this process asked for that had not ended at the last look.
        self.asked: dict[str, Experiment] = {}

    def kronika_url(self) -> str | None:
        return self.kronika.public_url if self.kronika else None

    async def status(self) -> dict:
        return {
            "mcp": await self._mcp_status(),
            "kronika": self.kronika_url(),
            "running": self.slot.holder,
        }

    async def _mcp_status(self) -> dict:
        if self.mcp is None:
            return {"ready": False, "role": None, "reason": NO_MCP}
        try:
            result = await self.mcp.call("tumult_whoami", {})
        except McpError as error:
            return {"ready": False, "role": None, "reason": str(error)}
        structured = result.get("structuredContent") or {}
        role = structured.get("role")
        if role != "operator":
            return {
                "ready": False,
                "role": role,
                "reason": NOT_OPERATOR.format(role=role),
            }
        return {"ready": True, "role": role, "reason": None}

    def lessons(self) -> dict:
        base = self.kronika_url()
        return {
            "lessons": [
                {
                    "id": lesson.id,
                    "title": lesson.title,
                    "summary": lesson.summary,
                    "learn": list(lesson.learn),
                    "steps": list(lesson.steps),
                    "advice": list(lesson.advice),
                    "why": lesson.why,
                    "experiments": [
                        {
                            "id": item.id,
                            "title": item.title,
                            "summary": item.summary,
                            "expect": item.expect,
                        }
                        for item in lesson.experiments
                    ],
                    "links": [
                        {
                            "title": link.title,
                            "summary": link.summary,
                            "url": f"{base}{link.path}" if base else None,
                        }
                        for link in lesson.links
                    ],
                }
                for lesson in LESSONS
            ],
            "kronika": base,
        }

    async def run(self, lesson: Lesson, experiment: Experiment) -> dict:
        """Call the steps of `lesson` for `experiment`, holding the run slot
        until the daemon has the request."""
        if self.mcp is None:
            raise HTTPException(503, NO_MCP)
        try:
            # A lesson of the tour is one request: its page has no Stop.
            self.slot.take(NAME, lesson.title, stoppable=False)
        except LabBusy as busy:
            raise HTTPException(409, str(busy)) from None
        try:
            await self._refuse_a_second_run(self.mcp, experiment)
            answer = await self._steps(self.mcp, lesson, experiment)
            if answer["request"]:
                self.asked[answer["request"]["run_id"]] = experiment
            return answer
        finally:
            self.slot.release()

    async def _refuse_a_second_run(
        self, mcp: TumultMcp, experiment: Experiment
    ) -> None:
        """Raise a 409 while a run of the Tour that shares a system with
        `experiment` has not ended. One that waits counts: a person may
        approve both. So does one whose rollback failed: its fault may still
        be active until an admin settles it."""
        for run_id, other in list(self.asked.items()):
            shared = sorted(other.systems & experiment.systems)
            if not shared:
                continue
            try:
                told = await status_of(mcp, run_id)
            except NotOurs:
                del self.asked[run_id]
                continue
            except McpError as error:
                raise HTTPException(502, str(error)) from None
            unsettled = told.get("state") == ROLLBACK_PENDING
            if not unsettled and not on_its_way(told):
                del self.asked[run_id]
                continue
            base = self.kronika_url()
            where = f"{base}/runs/{run_id}" if base else "its page in Krönika"
            if unsettled:
                raise HTTPException(
                    409,
                    f"The rollback of a run that needs {shared[0]} failed: {other.title}. "
                    "Its fault may still be active, so an admin must settle the "
                    f"rollback first: {where}",
                )
            waits = told.get("state") == "pending_approval"
            how = "approve or reject it" if waits else "wait until it ends"
            raise HTTPException(
                409,
                f"The tour already has a run that needs {shared[0]}: {other.title}. Two "
                f"runs there would spoil each other, so {how} first: {where}",
            )

    async def _steps(
        self, mcp: TumultMcp, lesson: Lesson, experiment: Experiment
    ) -> dict:
        steps: list[dict] = []
        asking = Asking(experiment)
        for tool in lesson.steps:
            step = {"tool": tool, "title": STEP_TITLES[tool], "ok": False, "said": ""}
            steps.append(step)
            try:
                result = await self._call(mcp, tool, asking)
                if tool == DRY_RUN:
                    step["said"] = _judged(asking, result)
                elif tool == SUBMIT:
                    step["said"] = _asked(asking, result, self.kronika_url())
                else:
                    step["said"] = _said(tool, result)
            except McpError as error:
                step["said"] = str(error)
                return {"steps": steps, "request": None}
            step["ok"] = True
        return {"steps": steps, "request": asking.request}

    @staticmethod
    async def _call(mcp: TumultMcp, tool: str, asking: Asking) -> dict:
        """The result of one call. A request that failed is made once more
        under the same name: the daemon may have taken it, and takes it once."""
        arguments = asking.arguments(tool)
        try:
            return await mcp.call(tool, arguments)
        except McpError:
            if tool != SUBMIT:
                raise
        return await mcp.call(tool, arguments)

    async def follow(self, experiment: Experiment, run_id: str) -> dict:
        """Where the run `run_id` that the Tour asked for stands."""
        if self.mcp is None:
            raise HTTPException(503, NO_MCP)
        try:
            return await follow(self.mcp, self.kronika, experiment, run_id)
        except NotOurs as error:
            raise HTTPException(404, str(error)) from None
        except McpError as error:
            raise HTTPException(502, str(error)) from None

    async def advice(self, lesson: Lesson) -> dict:
        """The test advice of the SLOs of `lesson`, read from Krönika."""
        return await asyncio.to_thread(read_advice, self.kronika, lesson.advice)


def _lesson(lesson_id: str) -> Lesson:
    """The lesson `lesson_id`; a 404 when there is none."""
    lesson = next((item for item in LESSONS if item.id == lesson_id), None)
    if lesson is None:
        raise HTTPException(404, "There is no such lesson.")
    return lesson


def _experiment(lesson: Lesson, experiment_id: str) -> Experiment:
    """The experiment of `lesson`; a 400 when it has no such one."""
    if not lesson.steps:
        raise HTTPException(400, "This lesson runs nothing: open its links.")
    experiment = lesson.experiment(experiment_id)
    if experiment is None:
        raise HTTPException(400, "Choose an experiment of this lesson.")
    return experiment


def create_app(*, slot: RunSlot | None = None, web_dir: Path | None = None) -> FastAPI:
    """The Tour lab, with tumult-mcp and Krönika of the environment.

    The labs shell passes its `slot`, so a lesson asks for no run while
    another lab of the shell runs an experiment. The lab reads its settings
    when it starts.
    """
    run_slot = slot or RunSlot()

    @asynccontextmanager
    async def lifespan(app: FastAPI) -> AsyncIterator[None]:
        app.state.tour = Tour(TumultMcp.from_env(), Kronika.from_env(), run_slot)
        yield

    app = FastAPI(title="Tumult Tour", lifespan=lifespan, docs_url=None, redoc_url=None)
    install_local_boundary(app, SessionStore(COOKIE))

    @app.get("/api/status")
    async def status():
        return await app.state.tour.status()

    @app.get("/api/lessons")
    async def lessons():
        return app.state.tour.lessons()

    @app.get("/api/lessons/{lesson_id}/advice")
    async def advice(lesson_id: str):
        return await app.state.tour.advice(_lesson(lesson_id))

    @app.post("/api/lessons/{lesson_id}/runs")
    async def run(lesson_id: str, body: RunRequest):
        lesson = _lesson(lesson_id)
        experiment = _experiment(lesson, body.experiment)
        if not body.armed:
            raise HTTPException(403, "Arm the lesson to run its experiment.")
        return await app.state.tour.run(lesson, experiment)

    @app.get("/api/lessons/{lesson_id}/runs/{run_id}")
    async def followed(lesson_id: str, run_id: str, experiment: str):
        chosen = _experiment(_lesson(lesson_id), experiment)
        return await app.state.tour.follow(chosen, run_id)

    mount_shell(app, web_dir or WEB_DIR)
    return app

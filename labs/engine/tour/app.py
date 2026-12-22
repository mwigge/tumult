"""The Tour lab: Tumult through tumult-mcp, one lesson at a time.

A lesson calls the tools of tumult-mcp in turn, as an AI agent does. A
lesson with steps holds the one run slot of the labs shell while it runs.
tumult-mcp sends the journal of each run to Krönika itself (TUMULT_DAEMON_URL
of its container). The Tour then asks Krönika for the run, with the token of
the labs (labkit.kronika), and links to it.

The settings come from the environment: tumult-mcp as tour.mcp reads it, and
Krönika as labkit.kronika reads it.
"""

import asyncio
from collections.abc import AsyncIterator
from contextlib import asynccontextmanager
from pathlib import Path
from typing import Any

from fastapi import FastAPI, HTTPException
from pydantic import Field, StrictBool

from labkit.access import Payload, install_local_boundary
from labkit.kronika import Kronika, look_up
from labkit.runs import LabBusy, RunSlot
from labkit.sessions import SessionStore
from labkit.shell import mount_shell
from tour.advice import read_advice
from tour.lessons import (
    DISCOVER,
    LESSONS,
    RUN,
    STEP_TITLES,
    VALIDATE,
    Experiment,
    Lesson,
)
from tour.mcp import McpError, TumultMcp

COOKIE = "tour_session"
NAME = "tour"
WEB_DIR = Path(__file__).resolve().parent / "web"
NO_MCP = "The Tour needs tumult-mcp of the demo stack. Start it with make demo."
STORED = frozenset({"ingested", "duplicate"})
STORED_ELSEWHERE = (
    "Krönika has no record of this run. tumult-mcp stored it elsewhere: run "
    "make demo again, which sends the runs of tumult-mcp to Krönika."
)
NOT_OPERATOR = (
    "The labs have a {role} token of tumult-mcp, and a run needs an operator "
    "token. Run make demo again: it makes the user demo-tour an operator again."
)


class RunRequest(Payload):
    experiment: str = Field(min_length=1, max_length=40, pattern=r"^[a-z0-9-]+$")
    armed: StrictBool = False


def _arguments(tool: str, experiment: Experiment) -> dict[str, Any]:
    if tool == DISCOVER:
        return {}
    if tool == VALIDATE:
        return {"experiment_path": experiment.path}
    # Every run writes the journal file of the server, so it replaces the last.
    arguments: dict[str, Any] = {"experiment_path": experiment.path, "force": True}
    if experiment.slos:
        # An objective that names an SLO needs the file of that SLO.
        arguments["slo_paths"] = list(experiment.slos)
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


def _journal(result: dict) -> tuple[dict, Any]:
    """The journal of a run and what tumult-mcp said about storing it."""
    missing = McpError(f"{RUN} gave no journal of the run.")
    structured = result.get("structuredContent")
    if not isinstance(structured, dict):
        raise missing
    journal = structured.get("journal")
    if not isinstance(journal, dict) or not all(
        isinstance(journal.get(key), str) for key in ("experiment_id", "status")
    ):
        raise missing
    return journal, structured.get("ingestion")


def _slos(journal: dict) -> list[dict]:
    """What the run did to each SLO it named: the band of the SLO at its
    start (None when the run could not read it) and the budget it burned."""
    impacts = journal.get("slo_impacts")
    if not isinstance(impacts, list):
        return []
    return [
        {
            "id": impact.get("slo_id"),
            "band_at_start": (impact.get("advice_at_start") or {}).get("band"),
            "budget_burned": impact.get("budget_burned"),
            "bad_events": impact.get("bad_events"),
            "valid_events": impact.get("valid_events"),
        }
        for impact in impacts
        if isinstance(impact, dict)
    ]


def _ran(journal: dict) -> str:
    duration = journal.get("duration_ms")
    if isinstance(duration, int):
        return f"{journal['status']} in {duration / 1000:.1f} seconds"
    return journal["status"]


class Tour:
    """The lessons, run through `mcp`, with each run looked up in `kronika`."""

    def __init__(
        self, mcp: TumultMcp | None, kronika: Kronika | None, slot: RunSlot
    ) -> None:
        self.mcp = mcp
        self.kronika = kronika
        self.slot = slot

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
        """Run the steps of `lesson` on `experiment`, holding the run slot."""
        if self.mcp is None:
            raise HTTPException(503, NO_MCP)
        try:
            # A lesson of the tour is one request: its page has no Stop.
            self.slot.take(NAME, lesson.title, stoppable=False)
        except LabBusy as busy:
            raise HTTPException(409, str(busy)) from None
        try:
            return await self._steps(self.mcp, lesson, experiment)
        finally:
            self.slot.release()

    async def _steps(
        self, mcp: TumultMcp, lesson: Lesson, experiment: Experiment
    ) -> dict:
        steps: list[dict] = []
        journal, ingestion = None, None
        for tool in lesson.steps:
            step = {"tool": tool, "title": STEP_TITLES[tool], "ok": False, "said": ""}
            steps.append(step)
            try:
                result = await mcp.call(tool, _arguments(tool, experiment))
                if tool == RUN:
                    journal, ingestion = _journal(result)
                step["said"] = _ran(journal) if journal else _said(tool, result)
            except McpError as error:
                step["said"] = str(error)
                return {"steps": steps, "run": None, "kronika": None}
            step["ok"] = True
        return {
            "steps": steps,
            "run": self._run(journal, experiment),
            "kronika": await self._saved(journal, ingestion),
        }

    @staticmethod
    def _run(journal: dict | None, experiment: Experiment) -> dict | None:
        if journal is None:
            return None
        return {
            "id": journal["experiment_id"],
            "title": journal.get("experiment_title") or experiment.title,
            "status": journal["status"],
            "expected": experiment.expect,
            "as_planned": journal["status"] == experiment.expect,
            "slos": _slos(journal),
        }

    async def advice(self, lesson: Lesson) -> dict:
        """The test advice of the SLOs of `lesson`, read from Krönika."""
        return await asyncio.to_thread(read_advice, self.kronika, lesson.advice)

    async def _saved(self, journal: dict | None, ingestion: Any) -> dict | None:
        """Whether Krönika holds the run: a link to it, or why not."""
        if journal is None or self.kronika is None:
            return None
        if ingestion not in STORED:
            return {
                "saved": False,
                "reason": f"tumult-mcp did not store the run: {ingestion}",
            }
        return await asyncio.to_thread(
            look_up, self.kronika, journal["experiment_id"], STORED_ELSEWHERE
        )


def _lesson(lesson_id: str) -> Lesson:
    """The lesson `lesson_id`; a 404 when there is none."""
    lesson = next((item for item in LESSONS if item.id == lesson_id), None)
    if lesson is None:
        raise HTTPException(404, "There is no such lesson.")
    return lesson


def create_app(*, slot: RunSlot | None = None, web_dir: Path | None = None) -> FastAPI:
    """The Tour lab, with tumult-mcp and Krönika of the environment.

    The labs shell passes its `slot`, so a lesson runs one experiment at a
    time with the other labs of the shell. The lab reads its settings when
    it starts.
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
        if not lesson.steps:
            raise HTTPException(400, "This lesson runs nothing: open its links.")
        experiment = lesson.experiment(body.experiment)
        if experiment is None:
            raise HTTPException(400, "Choose an experiment of this lesson.")
        if not body.armed:
            raise HTTPException(403, "Arm the lesson to run its experiment.")
        return await app.state.tour.run(lesson, experiment)

    mount_shell(app, web_dir or WEB_DIR)
    return app

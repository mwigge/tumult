"""The app of the performance lab, which the labs shell serves at /perf/.

The settings come from the environment when the app starts:

    LAB_SHOP_URL       the shop the lessons load (default http://shop:5000)
    LAB_PERF_DATA_DIR  where the runs of the lab are kept (default /data/perf)
    LAB_CONTROL_TOKEN_FILE, LAB_CONTROL_TOKEN
                       the control token of the shop, from chaos-setup
    TUMULT_BIN         Tumult (default tumult on the PATH)
    LAB_OHA_BIN        oha (default oha on the PATH)

and Krönika as labkit.kronika reads it. Besides the run and lesson routes of
the kit, the lab answers `GET api/shop` (the build and the workers of the
shop now), `POST api/lessons/<id>/runs` (`{"choice": 1}`: start the run
of a lesson with the prediction of the learner, in one call) and
`POST api/lessons/<id>/journey` (`{"choice": 0}`: whether that is the
journey the SLO of the lesson is for, and why). A lesson that runs nothing
answers 400 there; its answers go to the lesson routes of the kit.
"""

import os
from collections.abc import AsyncIterator
from contextlib import asynccontextmanager
from pathlib import Path

from fastapi import FastAPI, HTTPException
from pydantic import StrictInt

from labkit.access import Payload, install_local_boundary
from labkit.kronika import Kronika
from labkit.lesson_api import add_lesson_routes
from labkit.run_api import add_run_routes
from labkit.runs import RunSlot, control_token
from labkit.sessions import SessionStore
from labkit.shell import mount_shell
from perflab.engine import PerfLab

COOKIE = "perf_lab_session"
WEB_DIR = Path(__file__).resolve().parent / "web"


class StartRequest(Payload):
    choice: StrictInt


def create_app(*, slot: RunSlot | None = None, web_dir: Path | None = None) -> FastAPI:
    """The performance lab, with the shop and Krönika of the environment.

    The labs shell passes its `slot`, so the lab runs one experiment at a
    time with the other labs of the shell.
    """

    @asynccontextmanager
    async def lifespan(app: FastAPI) -> AsyncIterator[None]:
        app.state.engine = PerfLab(
            data_dir=Path(os.environ.get("LAB_PERF_DATA_DIR", "/data/perf")),
            shop_url=os.environ.get("LAB_SHOP_URL", "http://shop:5000"),
            control_token=control_token(),
            tumult_bin=os.environ.get("TUMULT_BIN", "tumult"),
            oha_bin=os.environ.get("LAB_OHA_BIN", "oha"),
            slot=slot,
            kronika=Kronika.from_env(),
        )
        await app.state.engine.initialize()
        try:
            yield
        finally:
            await app.state.engine.close()
            app.state.sessions.clear()

    app = FastAPI(
        title="Tumult performance lab",
        lifespan=lifespan,
        docs_url=None,
        redoc_url=None,
    )
    install_local_boundary(app, SessionStore(COOKIE))
    # A lesson starts at /api/lessons/<id>/runs, with the choice of its question.
    add_run_routes(
        app, export_format="tumult-perf-lab/v1", export_name="perf-lab", start=False
    )
    add_lesson_routes(app)

    @app.get("/api/shop")
    async def shop():
        return await app.state.engine.shop()

    @app.post("/api/lessons/{lesson_id}/journey")
    async def pick_journey(lesson_id: str, body: StartRequest):
        engine = app.state.engine
        if lesson_id not in {lesson.id for lesson in engine.book.manifest.lessons}:
            raise HTTPException(404, "Lesson not found.")
        try:
            return engine.journey(lesson_id, body.choice)
        except ValueError as wrong:
            raise HTTPException(400, str(wrong)) from None

    @app.post("/api/lessons/{lesson_id}/runs", status_code=202)
    async def start_lesson(lesson_id: str, body: StartRequest):
        engine = app.state.engine
        if lesson_id not in {lesson.id for lesson in engine.book.manifest.lessons}:
            raise HTTPException(404, "Lesson not found.")
        try:
            return await engine.start(lesson_id, choice=body.choice)
        except RuntimeError as refused:
            # Another lab runs (LabBusy), a lesson to finish first
            # (LessonLocked), a run of this lab, or a full history.
            raise HTTPException(409, str(refused)) from None
        except ValueError as wrong:
            raise HTTPException(400, str(wrong)) from None

    mount_shell(app, web_dir or WEB_DIR)
    return app

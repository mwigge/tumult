"""The app of the DR lab, which the labs shell serves at /dr/.

The settings come from the environment when the app starts:

    LAB_DR_ORDERS_URL   the orders app (default http://dr-orders:8080)
    LAB_PG_PRIMARY_URL, LAB_PG_STANDBY_URL
                        the control programs of the pair (default
                        http://lab-pg-primary:8008, http://lab-pg-standby:8008)
    LAB_DR_PG_PASSWORD_FILE
                        the password of the superuser of the pair, from
                        dr-setup (default /dr-secrets/postgres-password),
                        read when a run starts
    LAB_DR_DATA_DIR     where the runs and the backup of the lab are kept
                        (default /data/dr)
    LAB_CONTROL_TOKEN_FILE, LAB_CONTROL_TOKEN
                        the control token of the pair, from chaos-setup
    TUMULT_BIN          Tumult (default tumult on the PATH)

    LAB_LEARNER_TOKEN_FILE  the token of learner, for the drill by hand and
                            the plan of a fix

and Krönika as labkit.kronika reads it. Besides the run and lesson routes of
the kit, the lab answers `GET api/pair` (the servers of the pair and the
orders app now) and `POST api/lessons/<id>/runs` (`{"choice": 1}`: start the
run of a lesson with the prediction of the learner, in one call).
`GET api/read-lessons` names each lesson with no run: a drill or a plan.

The drill by hand of lesson 6 (drlab.drill) has three routes: `GET
api/drill` (the drill and its next step), `POST api/drill/restore` (restore
the last backup into the check database, the one step the lab runs for the
learner) and `POST api/drill/record` (enter the record in Krönika as
learner and submit it for the reviewer).

Lesson 7 (drlab.plan) has two: `GET api/plan` (the run that missed its
target, the plan of its fix and the next step) and `POST api/plan`
(`{"due_in_days": 30}`: enter the plan in Krönika as learner).
"""

import os
from collections.abc import AsyncIterator
from contextlib import asynccontextmanager
from pathlib import Path

from fastapi import FastAPI, HTTPException
from pydantic import StrictInt

from drlab.drill import DrillError, KronikaError, LearnerKronika, RecordForm
from drlab.engine import DrLab, pair_password
from drlab.plan import PlanForm
from labkit.access import Payload, install_local_boundary
from labkit.kronika import Kronika
from labkit.lesson_api import add_lesson_routes
from labkit.run_api import add_run_routes
from labkit.runs import RunSlot, control_token
from labkit.sessions import SessionStore
from labkit.shell import mount_shell

COOKIE = "dr_lab_session"
WEB_DIR = Path(__file__).resolve().parent / "web"


class StartRequest(Payload):
    choice: StrictInt


def create_app(*, slot: RunSlot | None = None, web_dir: Path | None = None) -> FastAPI:
    """The DR lab, with the pair, the orders app and Krönika of the environment.

    The labs shell passes its `slot`, so the lab runs one experiment at a
    time with the other labs of the shell.
    """

    @asynccontextmanager
    async def lifespan(app: FastAPI) -> AsyncIterator[None]:
        kronika = Kronika.from_env()
        app.state.engine = DrLab(
            data_dir=Path(os.environ.get("LAB_DR_DATA_DIR", "/data/dr")),
            orders_url=os.environ.get("LAB_DR_ORDERS_URL", "http://dr-orders:8080"),
            primary_url=os.environ.get(
                "LAB_PG_PRIMARY_URL", "http://lab-pg-primary:8008"
            ),
            standby_url=os.environ.get(
                "LAB_PG_STANDBY_URL", "http://lab-pg-standby:8008"
            ),
            control_token=control_token(),
            tumult_bin=os.environ.get("TUMULT_BIN", "tumult"),
            password=lambda: pair_password(os.environ),
            slot=slot,
            kronika=kronika,
            learner=LearnerKronika.from_env(kronika),
        )
        await app.state.engine.initialize()
        try:
            yield
        finally:
            await app.state.engine.close()
            app.state.sessions.clear()

    app = FastAPI(
        title="Tumult DR lab",
        lifespan=lifespan,
        docs_url=None,
        redoc_url=None,
    )
    install_local_boundary(app, SessionStore(COOKIE))
    # A lesson starts at /api/lessons/<id>/runs, with the choice of its question.
    add_run_routes(
        app, export_format="tumult-dr-lab/v1", export_name="dr-lab", start=False
    )
    add_lesson_routes(app)

    @app.get("/api/pair")
    async def pair():
        return await app.state.engine.pair()

    @app.post("/api/lessons/{lesson_id}/runs", status_code=202)
    async def start_lesson(lesson_id: str, body: StartRequest):
        engine = app.state.engine
        if lesson_id not in engine.plans:
            raise HTTPException(404, "Lesson not found.")
        try:
            return await engine.start(lesson_id, choice=body.choice)
        except RuntimeError as refused:
            # Another lab runs (LabBusy), a lesson to finish first
            # (LessonLocked), a run of this lab, a full history, or no
            # password of the pair.
            raise HTTPException(409, str(refused)) from None
        except ValueError as wrong:
            raise HTTPException(400, str(wrong)) from None

    @app.get("/api/drill")
    async def drill():
        try:
            return await app.state.engine.drill_view()
        except ValueError:
            raise HTTPException(404, "This lab has no drill by hand.") from None

    @app.post("/api/drill/restore")
    async def drill_restore():
        try:
            return await app.state.engine.drill_restore()
        except RuntimeError as refused:
            # A lesson to finish first (LessonLocked), the run of another
            # lab (LabBusy), no backup, a restore that failed, or no
            # password of the pair.
            raise HTTPException(409, str(refused)) from None

    @app.post("/api/drill/record")
    async def drill_record(body: RecordForm):
        try:
            return await app.state.engine.drill_record(body)
        except KronikaError as refused:
            raise HTTPException(502, str(refused)) from None
        except (DrillError, RuntimeError) as refused:
            raise HTTPException(409, str(refused)) from None

    @app.get("/api/read-lessons")
    async def read_lessons():
        return app.state.engine.read_lessons()

    @app.get("/api/plan")
    async def plan():
        try:
            return await app.state.engine.plan_view()
        except ValueError:
            raise HTTPException(404, "This lab has no plan of a fix.") from None

    @app.post("/api/plan")
    async def plan_make(body: PlanForm):
        try:
            return await app.state.engine.plan_make(body)
        except KronikaError as refused:
            raise HTTPException(502, str(refused)) from None
        except RuntimeError as refused:
            # A lesson to finish first (LessonLocked), no Krönika, a plan
            # there already, or no run that missed its target.
            raise HTTPException(409, str(refused)) from None
        except ValueError as wrong:
            raise HTTPException(400, str(wrong)) from None

    mount_shell(app, web_dir or WEB_DIR)
    return app

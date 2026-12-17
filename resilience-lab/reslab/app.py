"""The app of the resilience lab, which the labs shell serves at /resilience/.

The lab owns no target: it uses the shop of the performance lab, the pair
and the orders app of the DR lab, and the teaching API of the chaos lab as
the payment provider of the shop. The settings come from the environment
when the app starts:

    LAB_SHOP_URL         the shop (default http://shop:5000)
    LAB_DR_ORDERS_URL    the orders app (default http://dr-orders:8080)
    LAB_PG_PRIMARY_URL, LAB_PG_STANDBY_URL
                         the control programs of the pair (default
                         http://lab-pg-primary:8008, http://lab-pg-standby:8008)
    LAB_TARGET_URL       the teaching API of the chaos lab, the payment
                         provider (default http://chaos-target:5000)
    LAB_DR_PG_PASSWORD_FILE
                         the password of the superuser of the pair, from
                         dr-setup (default /dr-secrets/postgres-password),
                         read when a run starts
    LAB_RESILIENCE_DATA_DIR
                         where the runs of the lab are kept (default
                         /data/resilience)
    LAB_CONTROL_TOKEN_FILE, LAB_CONTROL_TOKEN
                         the control token of the targets, from chaos-setup
    TUMULT_BIN           Tumult (default tumult on the PATH)
    LAB_OHA_BIN          oha (default oha on the PATH)

and Krönika as labkit.kronika reads it. Besides the run and lesson routes of
the kit, the lab answers `GET api/targets` (the shop, the pair, the orders
app and the payment provider now) and `POST api/lessons/<id>/runs`
(`{"choice": 1}`: start the run of a lesson with the prediction of the
learner, in one call). A lesson that runs nothing answers 400 there; its
answers go to the lesson routes of the kit.
"""

import os
import shutil
from collections.abc import AsyncIterator
from contextlib import asynccontextmanager
from pathlib import Path

from fastapi import FastAPI, HTTPException
from pydantic import StrictInt

from drlab.engine import pair_password
from labkit.access import Payload, install_local_boundary
from labkit.kronika import Kronika
from labkit.lesson_api import add_lesson_routes
from labkit.run_api import add_run_routes
from labkit.runs import RunSlot, control_token
from labkit.sessions import SessionStore
from labkit.shell import mount_shell
from reslab.engine import ResilienceLab

COOKIE = "resilience_lab_session"
WEB_DIR = Path(__file__).resolve().parent / "web"


class StartRequest(Payload):
    choice: StrictInt


def _oha(name: str) -> str:
    """The path of oha, so Tumult finds it with the PATH of a run."""
    found = shutil.which(name)
    return str(Path(found).resolve()) if found else name


def create_app(*, slot: RunSlot | None = None, web_dir: Path | None = None) -> FastAPI:
    """The resilience lab, with the targets and Krönika of the environment.

    The labs shell passes its `slot`, so the lab runs one experiment at a
    time with the other labs of the shell.
    """

    @asynccontextmanager
    async def lifespan(app: FastAPI) -> AsyncIterator[None]:
        app.state.engine = ResilienceLab(
            data_dir=Path(
                os.environ.get("LAB_RESILIENCE_DATA_DIR", "/data/resilience")
            ),
            shop_url=os.environ.get("LAB_SHOP_URL", "http://shop:5000"),
            orders_url=os.environ.get("LAB_DR_ORDERS_URL", "http://dr-orders:8080"),
            primary_url=os.environ.get(
                "LAB_PG_PRIMARY_URL", "http://lab-pg-primary:8008"
            ),
            payment_url=os.environ.get("LAB_TARGET_URL", "http://chaos-target:5000"),
            standby_url=os.environ.get(
                "LAB_PG_STANDBY_URL", "http://lab-pg-standby:8008"
            ),
            control_token=control_token(),
            tumult_bin=os.environ.get("TUMULT_BIN", "tumult"),
            oha_bin=_oha(os.environ.get("LAB_OHA_BIN", "oha")),
            password=lambda: pair_password(os.environ),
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
        title="Tumult resilience lab",
        lifespan=lifespan,
        docs_url=None,
        redoc_url=None,
    )
    install_local_boundary(app, SessionStore(COOKIE))
    add_run_routes(
        app,
        export_format="tumult-resilience-lab/v1",
        export_name="resilience-lab",
        start=False,
    )
    add_lesson_routes(app)

    @app.get("/api/targets")
    async def targets():
        return await app.state.engine.targets_now()

    @app.post("/api/lessons/{lesson_id}/runs", status_code=202)
    async def start_lesson(lesson_id: str, body: StartRequest):
        engine = app.state.engine
        if lesson_id not in {lesson.id for lesson in engine.book.manifest.lessons}:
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

    mount_shell(app, web_dir or WEB_DIR)
    return app

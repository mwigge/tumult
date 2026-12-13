"""Local learning API: fixed experiments and a separately configured read-only tutor."""

import os
from contextlib import asynccontextmanager
from pathlib import Path
from typing import Any

from fastapi import FastAPI

from agent.tutor import TUTOR_PROMPT
from labkit.access import install_local_boundary
from labkit.kronika import Kronika
from labkit.lesson_api import add_lesson_routes
from labkit.run_api import add_run_routes, find_run
from labkit.runs import RunSlot, control_token
from labkit.sessions import SessionStore
from labkit.shell import mount_shell
from labkit.tutor import add_tutor_routes

COOKIE = "chaos_lab_session"


def create_app(
    *, engine: Any = None, web_dir: Path | None = None, slot: RunSlot | None = None
) -> FastAPI:
    """Create an isolated app instance for the desktop lab or contract tests.

    The labs shell passes its `slot`, so the lab runs one experiment at a
    time with the other labs of the shell. In the demo stack the environment
    names Krönika (`LAB_DAEMON_URL`), and each run goes there.
    """
    sessions = SessionStore(COOKIE)

    @asynccontextmanager
    async def lifespan(app: FastAPI):
        if engine is None:
            from agent.engine import LabEngine

            app.state.engine = LabEngine(
                data_dir=Path(os.environ.get("LAB_DATA_DIR", "/data")),
                target_url=os.environ.get("LAB_TARGET_URL", "http://target:5000"),
                control_token=control_token(),
                tumult_bin=os.environ.get("TUMULT_BIN", "tumult"),
                slot=slot,
                kronika=Kronika.from_env(),
            )
        else:
            app.state.engine = engine
        await app.state.engine.initialize()
        try:
            yield
        finally:
            await app.state.engine.close()
            sessions.clear()

    app = FastAPI(
        title="Tumult Chaos Lab", lifespan=lifespan, docs_url=None, redoc_url=None
    )

    async def tutor_context(run_id: str | None) -> dict[str, Any]:
        context: dict[str, Any] = {
            "mode": "isolated application-level fault simulation",
            "scenarios": app.state.engine.scenarios(),
        }
        if run_id:
            context["run"] = await find_run(app.state.engine, run_id)
        return context

    install_local_boundary(app, sessions)
    add_run_routes(app, export_format="tumult-chaos-lab/v1", export_name="chaos-lab")
    # Each lesson with its progress: done, tried, new or locked.
    add_lesson_routes(app)
    add_tutor_routes(app, prompt=TUTOR_PROMPT, context=tutor_context)
    mount_shell(app, web_dir or Path(__file__).resolve().parent.parent / "web")
    return app


app = create_app()

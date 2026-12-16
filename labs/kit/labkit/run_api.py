"""Run routes: lab status, lessons, and a run to start, follow, stop and download.

The routes call the lab engine on `app.state.engine`. An engine has
`health()`, `scenarios()`, `list_runs()`, `start(scenario_id, estimate)`,
`get(run_id)`, `stop(run_id)`, `journal_path(run_id)` and
`experiment_path(run_id)`, as
`RunLifecycle` and a lab subclass of it give. A start of a lesson that is
locked (`LessonLocked`), or that the lab refuses (`RunRefused`: a run that
goes on, a full history), answers 409 with what to do. `estimate` is the
prediction of the learner (labkit.estimate), or None when the start names
none.
"""

import re
from typing import Any

from fastapi import FastAPI, HTTPException, Request
from fastapi.responses import FileResponse, JSONResponse
from pydantic import Field, StrictBool

from labkit.access import Payload
from labkit.estimate import Estimate
from labkit.progress import LessonLocked
from labkit.runs import RunRefused
from labkit.tutor import public_provider

RUN_PATH_ID = re.compile(r"[A-Za-z0-9-]{1,80}")
# A refusal the lab did not word for a learner: what to check, then retry.
NOT_STARTED = (
    "The lab could not start the run. Check that Tumult and the target are "
    "ready at the top of the page, then try again."
)
# What `POST /api/runs` answers in a lab that starts a lesson at a route of
# its own, with the choice of its question.
OWN_START = (
    "Start a lesson of this lab at /api/lessons/<lesson>/runs, with your "
    "prediction."
)


class RunRequest(Payload):
    scenario_id: str = Field(min_length=1, max_length=80, pattern=r"^[a-z0-9-]+$")
    armed: StrictBool = False
    # The prediction of the learner, saved as the estimate block of the run.
    estimate: Estimate | None = None


async def find_run(engine: Any, run_id: str) -> dict:
    """Return a saved run, or answer 404 without saying why."""
    if not RUN_PATH_ID.fullmatch(run_id):
        raise HTTPException(404, "Run not found.")
    try:
        run = await engine.get(run_id)
    except (ValueError, KeyError):
        raise HTTPException(404, "Run not found.") from None
    if run is None:
        raise HTTPException(404, "Run not found.")
    return run


def add_run_routes(
    app: FastAPI, *, export_format: str, export_name: str, start: bool = True
) -> None:
    """Add the status, lesson and run routes.

    `export_format` names the evidence export, such as `tumult-chaos-lab/v1`.
    `export_name` starts the file name of that export. A lab whose engine
    starts a lesson with the choice of its question, not an estimate, has
    a start route of its own: it passes `start=False`, and
    `POST /api/runs` then answers 404 with where to start.
    """

    @app.get("/api/status")
    async def status(request: Request):
        state = await app.state.engine.health()
        return {
            "engine": {
                "available": state.get("tumult", state.get("available", False)),
                "version": state.get("version"),
            },
            "target": {"healthy": bool(state.get("target", False))},
            "active_run_id": state.get("active_run_id"),
            "provider": public_provider(request.state.session),
            "mode": "local-lab",
        }

    @app.get("/api/scenarios")
    async def scenarios():
        return app.state.engine.scenarios()

    @app.get("/api/runs")
    async def runs():
        return await app.state.engine.list_runs()

    @app.post("/api/runs", status_code=202)
    async def start_run(body: RunRequest):
        if not start:
            raise HTTPException(404, OWN_START)
        if not body.armed:
            raise HTTPException(403, "Arm the lab to run the selected experiment.")
        try:
            return await app.state.engine.start(body.scenario_id, body.estimate)
        except ValueError:
            raise HTTPException(
                400, "Choose a scenario from the lesson catalog."
            ) from None
        except (RunRefused, LessonLocked) as refused:
            raise HTTPException(409, str(refused)) from None
        except RuntimeError:
            raise HTTPException(409, NOT_STARTED) from None

    @app.get("/api/runs/{run_id}")
    async def run_detail(run_id: str):
        return await find_run(app.state.engine, run_id)

    @app.post("/api/runs/{run_id}/stop")
    async def stop_run(run_id: str):
        await find_run(app.state.engine, run_id)
        return await app.state.engine.stop(run_id)

    @app.get("/api/runs/{run_id}/export")
    async def export_run(run_id: str):
        run = await find_run(app.state.engine, run_id)
        return JSONResponse(
            {"format": export_format, "run": run},
            headers={
                "Content-Disposition": f'attachment; filename="{export_name}-{run_id}.json"'
            },
        )

    @app.get("/api/runs/{run_id}/journal")
    async def journal(run_id: str):
        await find_run(app.state.engine, run_id)
        path = app.state.engine.journal_path(run_id)
        if path is None or not path.is_file():
            raise HTTPException(404, "The Tumult journal is not available yet.")
        return FileResponse(
            path, filename=f"tumult-{run_id}.toon", media_type="text/plain"
        )

    @app.get("/api/runs/{run_id}/experiment")
    async def experiment(run_id: str):
        await find_run(app.state.engine, run_id)
        path = app.state.engine.experiment_path(run_id)
        if path is None or not path.is_file():
            raise HTTPException(404, "The experiment definition is not available yet.")
        return FileResponse(
            path, filename=f"experiment-{run_id}.toon", media_type="text/plain"
        )

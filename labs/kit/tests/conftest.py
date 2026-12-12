"""A tiny lab built on the kit, so the kit tests drive real code and real files.

The fake Tumult is a real program. The experiment file holds the name of the
lesson, and the fake acts it out: finish at once, hang, or ignore a stop.
"""

import asyncio
import os
import sys
from contextlib import asynccontextmanager
from pathlib import Path

import pytest
from fastapi import FastAPI

from labkit.access import install_local_boundary
from labkit.run_api import add_run_routes, find_run
from labkit.runs import RunLifecycle
from labkit.sessions import SessionStore
from labkit.shell import mount_shell
from labkit.tutor import add_tutor_routes

FAKE_TUMULT = """#!{python}
import json, os, pathlib, signal, sys, time
if sys.argv[1:] == ["--version"]:
    print("tumult 9.9.9")
    raise SystemExit(0)
lesson = pathlib.Path(sys.argv[2]).read_text().strip()
folder = pathlib.Path.cwd()
(folder / "args").write_text(json.dumps(sys.argv[1:]))
daemon = [os.environ.get("TUMULT_DAEMON_URL"), os.environ.get("TUMULT_DAEMON_TOKEN")]
(folder / "daemon").write_text(json.dumps(daemon))
if lesson == "ignore-stop":
    signal.signal(signal.SIGINT, signal.SIG_IGN)
(folder / "pid").write_text(str(os.getpid()))
if lesson in {{"hang", "ignore-stop"}}:
    time.sleep(60)
journal = "status: completed\\nexperiment_id: run-of-" + lesson + "\\n"
pathlib.Path(sys.argv[4]).write_text(journal)
"""
LESSONS = {"steady": "Steady service", "hang": "Hanging run", "ignore-stop": "Stubborn"}
PROMPT = "You are the demo lab tutor. Explain measured results only."


@pytest.fixture
def fake_tumult(tmp_path: Path) -> str:
    binary = tmp_path / "bin" / "tumult"
    binary.parent.mkdir()
    binary.write_text(FAKE_TUMULT.format(python=sys.executable))
    binary.chmod(0o700)
    return str(binary)


class DemoLab(RunLifecycle):
    """The smallest lab a new lab can copy: lessons, a run and a verdict."""

    timeout_s = 30.0

    def scenarios(self) -> list[dict]:
        return [{"id": key, "title": title} for key, title in LESSONS.items()]

    async def initialize(self) -> None:
        self._interrupt_unfinished(
            "The lab restarted before this run finished.",
            "Interrupted by a restart.",
        )

    async def health(self) -> dict:
        result = {"tumult": False, "active_run_id": self.active_run_id}
        result["tumult"], result["version"] = await self._tumult_ready()
        result["target"] = True
        return result

    async def start(self, scenario_id: str) -> dict:
        if scenario_id not in LESSONS:
            raise ValueError("Unknown scenario")
        return await self._begin(
            scenario_id,
            LESSONS[scenario_id],
            {"measure": None},
            "Starting a demo run.",
            lambda record: self._execute(record, scenario_id),
        )

    async def _execute(self, record: dict, scenario_id: str) -> None:
        folder = self.data_dir / record["id"]
        outcome = "failed"
        # In the demo stack the run goes to Krönika; alone, --no-ingest.
        sent = self._sending()
        try:
            experiment = folder / "experiment.toon"
            experiment.write_text(scenario_id)
            process = await self._run_tumult(
                [
                    "run",
                    str(experiment),
                    "--journal-path",
                    str(folder / "journal.toon"),
                    *sent.arguments,
                ],
                cwd=folder,
                env={"PATH": os.defpath, **sent.environment},
                timeout_s=self.timeout_s,
            )
            outcome = "completed" if process.returncode == 0 else "failed"
        except asyncio.CancelledError:
            outcome = "stopped"
            await self._terminate()
        except TimeoutError:
            await self._terminate()
        finally:
            await self._record_arrival(record, sent)
            self._finish(record, outcome)


def make_app(engine: DemoLab, web_dir: Path) -> FastAPI:
    """Wire the demo lab the way a real lab wires itself."""

    @asynccontextmanager
    async def lifespan(app: FastAPI):
        app.state.engine = engine
        await engine.initialize()
        try:
            yield
        finally:
            await engine.close()
            app.state.sessions.clear()

    app = FastAPI(lifespan=lifespan)

    async def context(run_id: str | None) -> dict:
        evidence: dict = {"lessons": engine.scenarios()}
        if run_id:
            evidence["run"] = await find_run(engine, run_id)
        return evidence

    install_local_boundary(app, SessionStore("demo_session"))
    add_run_routes(app, export_format="demo-lab/v1", export_name="demo-lab")
    add_tutor_routes(app, prompt=PROMPT, context=context)
    mount_shell(app, web_dir)
    return app

"""A tiny lab built on the kit, so the kit tests drive real code and real files.

The fake Tumult is a real program. The experiment file holds the name of the
lesson, or is a lab experiment whose description names it, and the fake acts
it out: finish at once, sleep some seconds, hang, or ignore a stop.
"""

import asyncio
import json
import os
import sys
from contextlib import asynccontextmanager
from pathlib import Path

import pytest
from fastapi import FastAPI

from labkit.access import install_local_boundary
from labkit.estimate import Estimate, estimate_block
from labkit.hooks import HookError
from labkit.lesson_api import add_lesson_routes
from labkit.manifest import Lesson, load_manifest
from labkit.progress import LessonBook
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
text = pathlib.Path(sys.argv[2]).read_text()
acts = [line[13:] for line in text.splitlines() if line.startswith("description: ")]
lesson = acts[0] if acts else text.strip().splitlines()[0]
expected = [line[20:] for line in text.splitlines() if line.startswith("  expected_outcome: ")]
folder = pathlib.Path.cwd()
(folder / "args").write_text(json.dumps(sys.argv[1:]))
daemon = [os.environ.get("TUMULT_DAEMON_URL"), os.environ.get("TUMULT_DAEMON_TOKEN")]
(folder / "daemon").write_text(json.dumps(daemon))
if lesson == "ignore-stop":
    signal.signal(signal.SIGINT, signal.SIG_IGN)
(folder / "pid").write_text(str(os.getpid()))
if lesson in {{"hang", "ignore-stop"}}:
    time.sleep(60)
if lesson.startswith("sleep "):
    time.sleep(float(lesson.split()[1]))
journal = "status: completed\\nexperiment_id: run-of-" + lesson + "\\n"
if expected:
    # A run with an estimate. Nothing broke, so Tumult measures unaffected.
    right = 1 if expected[0] == "unaffected" else 0
    journal += "estimate:\\n  expected_outcome: " + expected[0] + "\\n"
    journal += "analysis:\\n  estimate_accuracy: " + str(right) + "\\n"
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

    async def start(self, scenario_id: str, estimate: Estimate | None = None) -> dict:
        if scenario_id not in LESSONS:
            raise ValueError("Unknown scenario")
        return await self._begin(
            scenario_id,
            LESSONS[scenario_id],
            {"measure": None},
            "Starting a demo run.",
            lambda record: self._execute(record, scenario_id, estimate),
            estimate=estimate,
        )

    async def _execute(
        self, record: dict, scenario_id: str, estimate: Estimate | None = None
    ) -> None:
        folder = self.data_dir / record["id"]
        outcome = "failed"
        # In the demo stack the run goes to Krönika; alone, --no-ingest.
        sent = self._sending()
        try:
            experiment = folder / "experiment.toon"
            # The prediction of the learner goes into the experiment.
            block = "\n" + estimate_block(estimate) if estimate else ""
            experiment.write_text(scenario_id + block)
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


# A lab experiment for each act of the fake Tumult that a lesson may run.
ACTS = {"steady": "steady", "slow": "sleep 2", "hang": "hang"}
LAB_LESSONS = {
    "format": "tumult-lab-lessons/v2",
    "lab": "demo",
    "lessons": [
        {
            "id": "backup",
            "order": 1,
            "title": "Back up, then prove it",
            "description": "Back up the orders, then restore them into a copy.",
            "teaches": "A backup is proven only by a restore.",
            "experiment": "experiments/steady.toon",
            "phases": [{"id": "run", "title": "Run"}],
            "checks": [{"fact": "status", "op": "equals", "value": "completed"}],
        },
        {
            "id": "switchover",
            "order": 2,
            "title": "Planned switchover",
            "description": "Promote the standby while the orders app writes.",
            "teaches": "A planned switchover loses no data.",
            "requires": ["backup"],
            "experiment": "experiments/steady.toon",
            "phases": [{"id": "run", "title": "Run"}],
            "checks": [{"fact": "status", "op": "equals", "value": "completed"}],
        },
        {
            "id": "auditor",
            "order": 3,
            "kind": "read",
            "title": "Read it like an auditor",
            "description": "Find your runs where an auditor looks for them.",
            "teaches": "A test is evidence once Krönika holds its run.",
            "requires": ["backup", "switchover"],
            "reading": [
                {
                    "title": "DR register",
                    "summary": "Every DR run and record, by target.",
                    "kronika": "/dr",
                },
                {
                    "title": "Run sheet",
                    "summary": "The plan of the day and its roles.",
                },
            ],
            "questions": [
                {
                    "id": "counts",
                    "prompt": "Which run counts for the restore row?",
                    "choices": ["Any run of the day", "A run with a restore step"],
                    "answer": "A run with a restore step",
                    "explain": "The row reads the restore step of the run.",
                },
                {
                    "id": "where",
                    "prompt": "Where does an auditor find your run?",
                    "choices": ["In Krönika", "In the lab only"],
                    "answer": "In Krönika",
                    "explain": "Each lab run lands in Krönika, in the environment lab.",
                },
            ],
        },
    ],
}


def write_lessons(folder: Path, manifest: dict) -> Path:
    """Write `manifest` and the lab experiment of each act into `folder`."""
    experiments = folder / "experiments"
    experiments.mkdir(parents=True, exist_ok=True)
    for name, act in ACTS.items():
        (experiments / f"{name}.toon").write_text(
            f"title: lab demo {name}\ndescription: {act}\n"
            "target:\n  system: demo\n  environment: lab\n"
        )
    path = folder / "lessons.json"
    path.write_text(json.dumps(manifest))
    return path


class LessonLab(DemoLab):
    """A lab that reads its lessons from a manifest, as a new lab does.

    It refuses a lesson whose prerequisites are not done, calls the hooks of
    a lesson before and after its run, and keeps to the time limit of the
    lesson.
    """

    def __init__(self, data_dir: Path, tumult_bin: str, manifest: Path, **options):
        super().__init__(data_dir, tumult_bin, **options)
        lessons = load_manifest(manifest, targets=self.targets)
        self.book = LessonBook(lessons, self.data_dir)

    def scenarios(self) -> list[dict]:
        return [
            {"id": lesson.id, "title": lesson.title}
            for lesson in self.book.manifest.lessons
            if lesson.kind == "run"
        ]

    async def start(self, scenario_id: str, estimate: Estimate | None = None) -> dict:
        lesson = self.book.open_lesson(scenario_id, await self.list_runs())
        if lesson.kind != "run":
            raise ValueError("A read lesson has no run")
        return await self._begin(
            lesson.id,
            lesson.title,
            {},
            "Starting a lesson run.",
            lambda record: self._run_lesson(record, lesson),
            estimate=estimate,
        )

    async def _run_lesson(self, record: dict, lesson: Lesson) -> None:
        folder = self.data_dir / record["id"]
        outcome = "failed"
        sent = self._sending()
        try:
            await self._call_hooks(record, lesson.before, "before")
            experiment = folder / "experiment.toon"
            experiment.write_text(lesson.experiment_file.read_text())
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
                timeout_s=lesson.timeout_s,
            )
            outcome = "completed" if process.returncode == 0 else "failed"
        except asyncio.CancelledError:
            outcome = "stopped"
            await self._terminate()
        except (HookError, TimeoutError) as error:
            await self._terminate()
            record["explanation"] = str(error)
        finally:
            try:
                await self._call_hooks(record, lesson.after, "after")
            except HookError as error:
                outcome = "failed"
                record["explanation"] = str(error)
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
    if isinstance(engine, LessonLab):
        add_lesson_routes(app)
    add_tutor_routes(app, prompt=PROMPT, context=context)
    mount_shell(app, web_dir)
    return app

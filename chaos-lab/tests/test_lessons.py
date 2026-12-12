"""The chaos lab lists and runs its lessons from data, and a learner sees the same lab."""

import asyncio
import json
import sys
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import AsyncMock

import pytest

from agent import engine as module
from agent.engine import LabEngine

ROOT = Path(__file__).parents[1]
HELPER = ROOT / "agent" / "lab_activity.py"
HYPOTHESIS = "All responses succeed and measured p95 stays at or below 200 ms."
TARGET = "Isolated teaching API; dependencies are simulated"
LESSONS = [
    (
        "latency",
        "Slow responses",
        "Add 400 ms of real response delay to the isolated teaching API.",
        "A service can return HTTP 200 while breaking a latency objective.",
    ),
    (
        "http-errors",
        "HTTP failures",
        "Make the teaching API return HTTP 503 during the fault window.",
        "Compare availability with latency: fast failures are still failures.",
    ),
    (
        "cache-outage",
        "Unavailable cache",
        "Simulate an unavailable cache dependency inside the teaching API.",
        "Explore dependency coupling and when graceful degradation could help.",
    ),
    (
        "db-timeout",
        "Database timeout",
        "Simulate a database timeout: 600 ms delay followed by HTTP 503.",
        "A slow dependency consumes time before failure; discuss timeout budgets and isolation.",
    ),
]
EXPERIMENT = r"""title: Tumult Chaos Lab bounded experiment
description: Fixed process activities against an isolated educational HTTP target
tags[2]: lab, simulation
steady_state_hypothesis:
  title: All responses succeed and p95 is at most 200 ms
  probes[1]:
    - name: steady
      activity_type: probe
      provider:
        type: process
        path: {python}
        arguments[2]: {helper}, "steady"
        timeout_s: 20.0
      tolerance:
        type: regex
        pattern: "\"healthy\":\\s*true"
method[2]:
  - name: inject
    activity_type: action
    provider:
      type: process
      path: {python}
      arguments[2]: {helper}, "inject"
      timeout_s: 20.0
  - name: during
    activity_type: probe
    provider:
      type: process
      path: {python}
      arguments[2]: {helper}, "during"
      timeout_s: 20.0
    tolerance:
      type: regex
      pattern: "\"healthy\":\\s*true"
rollbacks[2]:
  - name: reset
    activity_type: action
    provider:
      type: process
      path: {python}
      arguments[2]: {helper}, "reset"
      timeout_s: 20.0
  - name: recovery
    activity_type: probe
    provider:
      type: process
      path: {python}
      arguments[2]: {helper}, "recovery"
      timeout_s: 20.0
    tolerance:
      type: regex
      pattern: "\"healthy\":\\s*true"
"""
METRICS = {
    "healthy": True,
    "requests": 8,
    "errors": 0,
    "error_rate": 0,
    "p95_ms": 1,
    "mean_ms": 1,
}


def engine_at(folder: Path) -> LabEngine:
    return LabEngine(folder, "http://127.0.0.1:1", "private-token", "/missing/tumult")


def fake_tumult(monkeypatch, native_status: str = "completed") -> list[dict]:
    """Act out a Tumult run that writes all evidence; return each run's environment."""
    environments: list[dict] = []

    async def launch(*args, **kwargs):
        folder = kwargs["cwd"]
        environments.append(kwargs["env"])
        for stage in ("baseline", "during", "recovery"):
            (folder / (stage + ".json")).write_text(json.dumps(METRICS))
        (folder / "journal.toon").write_text("status: " + native_status)
        return SimpleNamespace(returncode=0, wait=AsyncMock(return_value=0))

    monkeypatch.setattr(module.asyncio, "create_subprocess_exec", launch)
    monkeypatch.setattr(module, "request", lambda *args: (200, {}))
    return environments


async def finished_run(engine: LabEngine, lesson_id: str) -> dict:
    run = await engine.start(lesson_id)
    await engine._task
    return await engine.get(run["id"])


def test_the_lesson_list_reads_as_before(tmp_path):
    scenarios = engine_at(tmp_path).scenarios()
    assert scenarios == [
        {
            "id": lesson_id,
            "title": title,
            "description": description,
            "learning": learning,
            "fault": lesson_id,
            "hypothesis": HYPOTHESIS,
            "target": TARGET,
            "duration_s": 12,
            "threshold_ms": 200,
        }
        for lesson_id, title, description, learning in LESSONS
    ]
    assert [list(item) for item in scenarios] == [
        [
            "id",
            "title",
            "description",
            "learning",
            "fault",
            "hypothesis",
            "target",
            "duration_s",
            "threshold_ms",
        ]
    ] * len(LESSONS)


@pytest.mark.parametrize("lesson_id", [lesson[0] for lesson in LESSONS])
def test_each_lesson_runs_the_same_experiment_with_its_own_fault(
    tmp_path, monkeypatch, lesson_id
):
    environments = fake_tumult(monkeypatch)
    engine = engine_at(tmp_path)
    run = asyncio.run(finished_run(engine, lesson_id))
    assert run["verdict"] == "held"
    assert run["title"] == dict((item[0], item[1]) for item in LESSONS)[lesson_id]
    assert environments[0]["LAB_FAULT"] == lesson_id
    experiment = engine.experiment_path(run["id"])
    assert experiment is not None
    assert experiment.read_text() == EXPERIMENT.format(
        python=json.dumps(sys.executable), helper=json.dumps(str(HELPER.resolve()))
    )

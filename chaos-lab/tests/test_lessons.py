"""The chaos lab lists and runs its lessons from data, and a learner sees the same lab."""

import asyncio
import importlib.util
import json
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path
from types import SimpleNamespace
from typing import get_args
from unittest.mock import AsyncMock

import pytest
import yaml
from conftest import ALLOWED, SLO_CHECKS, slo_aware
from fastapi.testclient import TestClient

from agent import engine as module
from agent.app import create_app
from agent.engine import SLO_FILE, ChaosLesson, LabEngine
from labkit.journal import journal_facts
from labkit.manifest import Manifest, ManifestError, load_manifest

ROOT = Path(__file__).parents[1]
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
EXPERIMENT = r"""title: lab chaos {fault} on the teaching API
description: Fixed activities against an isolated educational HTTP target
tags[2]: lab, simulation
target:
  system: chaos-target
  environment: lab
secrets:
  lab:
    control_token:
      type: env
      key: LAB_CONTROL_TOKEN

steady_state_hypothesis:
  title: All responses succeed and p95 is at most 200 ms
  probes[1]:
    - name: steady
      activity_type: probe
      provider:
        type: native
        plugin: tumult-http
        function: sample
        arguments:
          url: "{target}/work"
          count: 8
          gap_ms: 80
          timeout_s: 2
      tolerance:
        type: regex
        pattern: "\"expected\":8,.*\"p95_ms\":(1?[0-9]{{1,2}}(\\.[0-9]+)?|200(\\.0+)?),"
method[2]:
  - name: inject
    activity_type: action
    provider:
      type: native
      plugin: tumult-http
      function: send
      arguments:
        url: "{target}/fault"
        headers:
          authorization: "Bearer ${{secrets.lab.control_token}}"
        json:
          fault: {fault}
          duration_s: 12
        expect_status: 200
        timeout_s: 2
  - name: during
    activity_type: probe
    provider:
      type: native
      plugin: tumult-http
      function: sample
      arguments:
        url: "{target}/work"
        count: 8
        gap_ms: 80
        timeout_s: 2
    tolerance:
      type: regex
      pattern: "\"expected\":8,.*\"p95_ms\":(1?[0-9]{{1,2}}(\\.[0-9]+)?|200(\\.0+)?),"
rollbacks[2]:
  - name: reset
    activity_type: action
    provider:
      type: native
      plugin: tumult-http
      function: send
      arguments:
        url: "{target}/reset"
        headers:
          authorization: "Bearer ${{secrets.lab.control_token}}"
        json:
        expect_status: 200
        timeout_s: 2
  - name: recovery
    activity_type: probe
    provider:
      type: native
      plugin: tumult-http
      function: sample
      arguments:
        url: "{target}/work"
        count: 8
        gap_ms: 80
        timeout_s: 2
    tolerance:
      type: regex
      pattern: "\"expected\":8,.*\"p95_ms\":(1?[0-9]{{1,2}}(\\.[0-9]+)?|200(\\.0+)?),"
"""
METRICS = {
    "healthy": True,
    "requests": 8,
    "errors": 0,
    "error_rate": 0,
    "p95_ms": 1,
    "mean_ms": 1,
}


# A journal the chaos lab wrote with Tumult 2.22.0 for the latency lesson.
JOURNAL_FILE = Path(__file__).with_name("journals") / "latency.journal.toon"
CHECKS = [
    {"fact": "status", "op": "in", "value": ["completed", "deviated"]},
    {"fact": "hypothesis_before", "op": "equals", "value": True},
    {"fact": "rollbacks", "op": "equals", "value": 2},
    {"fact": "rollback_failures", "op": "equals", "value": 0},
]


def journal(status: str = "completed", rollback_failures: int = 0) -> str:
    """The real journal of the lab, with another status or failed rollbacks."""
    return (
        JOURNAL_FILE.read_text()
        .replace("\nstatus: completed\n", f"\nstatus: {status}\n", 1)
        .replace(
            "\nrollback_failures: 0\n", f"\nrollback_failures: {rollback_failures}\n", 1
        )
    )


def engine_at(folder: Path) -> LabEngine:
    return LabEngine(folder, "http://127.0.0.1:1", "private-token", "/missing/tumult")


def fake_tumult(monkeypatch, journal_text: str | None = None) -> list[dict]:
    """Act out a Tumult run that writes all evidence; return each run's environment."""
    environments: list[dict] = []

    async def launch(*args, **kwargs):
        folder = kwargs["cwd"]
        environments.append(kwargs["env"])
        for stage in ("baseline", "during", "recovery"):
            (folder / (stage + ".json")).write_text(json.dumps(METRICS))
        (folder / "journal.toon").write_text(
            journal() if journal_text is None else journal_text
        )
        return SimpleNamespace(returncode=0, wait=AsyncMock(return_value=0))

    monkeypatch.setattr(module.asyncio, "create_subprocess_exec", slo_aware(launch))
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
    assert environments[0]["LAB_CONTROL_TOKEN"] == "private-token"
    experiment = engine.experiment_path(run["id"])
    assert experiment is not None
    assert experiment.read_text() == EXPERIMENT.format(
        fault=lesson_id,
        target="http://127.0.0.1:1",
    )
    # The run may send the control token to the teaching API alone.
    [(args, options)] = ALLOWED
    folder = tmp_path / run["id"]
    assert args[1:] == (
        "tools",
        "allow-host",
        "127.0.0.1:1",
        "--policy",
        str(folder / ".tumult" / "tools.toon"),
    )
    assert options["env"]["HOME"] == str(folder)


def test_each_run_is_checked_against_the_slo_of_the_teaching_api(tmp_path, monkeypatch):
    fake_tumult(monkeypatch)
    engine = engine_at(tmp_path)
    run = asyncio.run(finished_run(engine, "latency"))
    folder = tmp_path / run["id"]
    assert SLO_CHECKS == [
        (
            "/missing/tumult",
            "slo",
            "check",
            str(SLO_FILE),
            "--journal",
            str(folder / "journal.toon"),
        )
    ]
    check = run["slo_check"]
    assert (check["slo"], check["result"]) == (
        "lab-teaching-api-availability",
        "missed",
    )
    assert check["words"].startswith("Missed by this run: 1 of 4 samples of steady")
    # The fault breaks the SLO on purpose: the checks of the lesson decide.
    assert run["status"] == "completed"
    assert all(item["passed"] for item in run["checks"])


def test_a_check_of_the_slo_that_does_not_run_does_not_fail_the_lesson(
    tmp_path, monkeypatch
):
    fake_tumult(monkeypatch)
    either = module.asyncio.create_subprocess_exec

    async def no_check(*args, **kwargs):
        if args[1:3] == ("slo", "check"):
            raise FileNotFoundError("no tumult here")
        return await either(*args, **kwargs)

    monkeypatch.setattr(module.asyncio, "create_subprocess_exec", no_check)
    run = asyncio.run(finished_run(engine_at(tmp_path), "latency"))
    assert run["status"] == "completed"
    assert run["slo_check"]["result"] is None
    assert run["slo_check"]["words"] == (
        "The check did not run: tumult did not start (no tumult here)."
    )


def test_the_teaching_api_has_one_slo_file_for_the_probe_of_the_lab():
    slo = yaml.safe_load(SLO_FILE.read_text())
    assert sorted(path.name for path in SLO_FILE.parent.iterdir()) == [SLO_FILE.name]
    assert slo["id"] == "lab-teaching-api-availability"
    assert (slo["service"], slo["environment"]) == ("chaos-target", "lab")
    # Each sample of the probe steady of the experiment is one event.
    assert slo["sli"]["operations"] == ["steady"]
    assert (
        "    - name: steady\n" in (ROOT / "agent/experiments/bounded.toon").read_text()
    )
    org = yaml.safe_load((ROOT.parent / "demo/kronika/org.yaml").read_text())
    [function] = [item for item in org["functions"] if item["id"] == slo["function"]]
    assert function["services"] == ["chaos-target"]
    assert function["lei"] == "TMLT00LEARNLAB000165"


def lab_copy(folder: Path, monkeypatch, change) -> Path:
    """Run the lab on a changed copy of its lesson manifest."""
    shutil.copytree(ROOT / "agent" / "experiments", folder / "experiments")
    manifest = json.loads((ROOT / "agent" / "lessons.json").read_text())
    change(manifest)
    path = folder / "lessons.json"
    path.write_text(json.dumps(manifest))
    monkeypatch.setattr(module, "LESSONS", path)
    return path


def facts_of(folder: Path, text: str) -> dict[str, object]:
    path = folder / "journal.toon"
    path.write_text(text)
    return journal_facts(path)


def test_the_lessons_come_from_the_lesson_manifest(tmp_path):
    manifest = load_manifest(module.LESSONS, Manifest[ChaosLesson])
    assert module.LESSONS == ROOT / "agent" / "lessons.json"
    assert manifest.lab == "chaos"
    assert [lesson.id for lesson in manifest.lessons] == [item[0] for item in LESSONS]
    for lesson in manifest.lessons:
        # Each lesson runs as before: no prerequisite, no hook, 45 s at most.
        assert (lesson.kind, lesson.requires, lesson.timeout_s) == ("run", [], 45)
        assert lesson.before == lesson.after == []
        assert lesson.experiment == ROOT / "agent" / "experiments" / "bounded.toon"
        assert [phase.id for phase in lesson.phases] == [
            "baseline",
            "during",
            "recovery",
        ]
        assert [check.model_dump() for check in lesson.checks] == CHECKS
        for status in ("completed", "deviated"):
            assert lesson.failed_checks(facts_of(tmp_path, journal(status))) == ()
        for broken in (journal("aborted"), journal(rollback_failures=1)):
            assert lesson.failed_checks(facts_of(tmp_path, broken))


def test_lessons_are_listed_in_their_order_not_their_place_in_the_file(
    tmp_path, monkeypatch
):
    def swap(manifest):
        lessons = manifest["lessons"]
        lessons[0]["order"], lessons[3]["order"] = 4, 1

    lab_copy(tmp_path, monkeypatch, swap)
    ids = [item["id"] for item in engine_at(tmp_path / "evidence").scenarios()]
    assert ids == ["db-timeout", "http-errors", "cache-outage", "latency"]


def test_a_broken_lesson_manifest_stops_the_lab_at_start(tmp_path, monkeypatch):
    lab_copy(tmp_path, monkeypatch, lambda m: m["lessons"][0].update(order=0))
    monkeypatch.setenv("LAB_DATA_DIR", str(tmp_path / "evidence"))
    monkeypatch.setenv("LAB_CONTROL_TOKEN", "c" * 40)
    with pytest.raises(ManifestError) as refused, TestClient(create_app()):
        pytest.fail("The lab started with a broken lesson manifest")
    assert refused.value.fields == ("lessons[0].order",)
    assert "- lessons[0].order: " in str(refused.value)
    assert not (tmp_path / "evidence").exists()


def test_a_fault_the_target_does_not_have_is_refused_at_start(tmp_path, monkeypatch):
    lab_copy(tmp_path, monkeypatch, lambda m: m["lessons"][1].update(fault="disk"))
    with pytest.raises(ManifestError) as refused:
        engine_at(tmp_path / "evidence")
    assert refused.value.fields == ("lessons[1].fault",)


def test_the_lesson_faults_are_the_faults_of_the_target():
    spec = importlib.util.spec_from_file_location(
        "lesson_target", ROOT / "targets" / "api" / "app.py"
    )
    target = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(target)
    fault = ChaosLesson.model_fields["fault"].annotation
    assert set(get_args(fault)) == target.FAULTS


def test_a_lesson_must_list_the_phases_the_lab_measures(tmp_path, monkeypatch):
    lab_copy(tmp_path, monkeypatch, lambda m: m["lessons"][2]["phases"].pop())
    with pytest.raises(ManifestError) as refused:
        engine_at(tmp_path / "evidence")
    assert refused.value.fields == ("lessons[2].phases",)
    assert "baseline, during and recovery" in str(refused.value)


def slow_tumult(monkeypatch, seconds: float) -> None:
    """Act out a Tumult run that writes all evidence, then takes `seconds` to end."""
    fake_tumult(monkeypatch)
    launch = module.asyncio.create_subprocess_exec

    async def slow_launch(*args, **kwargs):
        process = await launch(*args, **kwargs)

        async def wait():
            await asyncio.sleep(seconds)
            return 0

        process.wait = wait
        return process

    monkeypatch.setattr(module.asyncio, "create_subprocess_exec", slow_launch)


@pytest.mark.parametrize("limit,status", [(1, "failed"), (3, "completed")])
def test_a_run_keeps_to_the_time_limit_of_its_lesson(
    tmp_path, monkeypatch, limit, status
):
    lab_copy(tmp_path, monkeypatch, lambda m: m["lessons"][0].update(timeout_s=limit))
    slow_tumult(monkeypatch, 1.5)
    run = asyncio.run(finished_run(engine_at(tmp_path / "evidence"), "latency"))
    assert run["status"] == status
    if status == "failed":
        assert run["explanation"] == (
            "The run took longer than the 1 s its lesson allows, so the lab "
            "stopped Tumult."
        )


@pytest.mark.parametrize(
    "allowed,native_status,status",
    [
        (["completed", "deviated"], "deviated", "completed"),
        (["completed"], "deviated", "failed"),
        (["deviated"], "deviated", "completed"),
        (["deviated"], "completed", "failed"),
    ],
)
def test_a_run_passes_the_journal_checks_of_its_lesson(
    tmp_path, monkeypatch, allowed, native_status, status
):
    check = {"fact": "status", "op": "in", "value": allowed}
    lab_copy(tmp_path, monkeypatch, lambda m: m["lessons"][0].update(checks=[check]))
    fake_tumult(monkeypatch, journal(native_status))
    run = asyncio.run(finished_run(engine_at(tmp_path / "evidence"), "latency"))
    assert run["native_status"] == native_status
    assert run["status"] == status
    if status == "failed":
        assert run["verdict"] == "inconclusive"
        assert "unsuccessful native experiment outcome" in run["explanation"]


def test_the_journal_the_lab_writes_gives_every_fact():
    facts = journal_facts(JOURNAL_FILE)
    # One fact per step of the method: the text the step printed.
    steps = {name for name in facts if name.startswith("step.")}
    assert steps == {"step.during", "step.inject"}
    assert all(isinstance(facts[name], str) for name in steps)
    assert {name: facts[name] for name in facts if name not in steps} == {
        "status": "completed",
        "hypothesis_before": True,
        "hypothesis_after": True,
        "rollbacks": 2,
        "rollback_failures": 0,
        "load_result": False,
        "load.throughput_rps": None,
        "load.latency_p50_ms": None,
        "load.latency_p95_ms": None,
        "load.latency_p99_ms": None,
        "load.error_rate": None,
        "load.total_requests": None,
        "rto_measured_s": None,
        "rpo_measured_s": None,
    }


def test_a_run_is_judged_on_the_facts_of_its_journal(tmp_path, monkeypatch):
    fake_tumult(monkeypatch)
    run = asyncio.run(finished_run(engine_at(tmp_path), "latency"))
    assert run["status"] == "completed"
    assert run["verdict"] == "held"
    assert run["native_status"] == "completed"
    assert run["checks"] == [
        dict(check, seen=seen, passed=True)
        for check, seen in zip(CHECKS, ["completed", True, 2, 0], strict=True)
    ]


def test_a_failed_check_fails_the_run_and_shows_the_journal_value(
    tmp_path, monkeypatch
):
    fake_tumult(monkeypatch, journal(rollback_failures=1))
    run = asyncio.run(finished_run(engine_at(tmp_path), "latency"))
    assert run["native_status"] == "completed"
    assert run["status"] == "failed"
    assert run["verdict"] == "inconclusive"
    assert "unsuccessful native experiment outcome" in run["explanation"]
    assert [(item["fact"], item["seen"], item["passed"]) for item in run["checks"]] == [
        ("status", "completed", True),
        ("hypothesis_before", True, True),
        ("rollbacks", 2, True),
        ("rollback_failures", 1, False),
    ]


@pytest.mark.parametrize(
    "text,reason",
    [
        ("status: completed\n    rollbacks: 2\n", "cannot be read: line 2"),
        ("experiment_title: lesson\n", "it has no status"),
    ],
)
def test_an_unreadable_journal_fails_the_run_and_no_check_passes(
    tmp_path, monkeypatch, text, reason
):
    fake_tumult(monkeypatch, text)
    run = asyncio.run(finished_run(engine_at(tmp_path), "latency"))
    assert run["status"] == "failed"
    assert run["verdict"] == "inconclusive"
    assert run["explanation"].startswith("The Tumult journal of the run ")
    assert reason in run["explanation"]
    assert run["native_status"] is None
    assert "checks" not in run


# Start the lab in a copy laid out as its image is, then read a journal there.
IN_THE_IMAGE_LAYOUT = """
import json
from pathlib import Path
from fastapi.testclient import TestClient
import labkit.journal
from agent.app import create_app
with TestClient(create_app(), base_url="http://localhost:8089") as client:
    lessons = [item["id"] for item in client.get("/api/scenarios").json()]
facts = labkit.journal.journal_facts(Path("journal.toon"))
print(json.dumps({"kit": labkit.journal.__file__, "lessons": lessons, "facts": facts}))
"""


def test_the_lab_starts_and_reads_a_journal_in_the_layout_of_its_image(tmp_path):
    """The image holds /app/agent, /app/labkit and /app/web, and no repository."""
    image = (ROOT / "agent" / "Dockerfile").read_text().splitlines()
    for line in (
        "WORKDIR /app",
        "COPY agent/ /app/agent/",
        "COPY --from=kit labkit/ /app/labkit/",
        "COPY web/ /app/web/",
    ):
        assert line in image
    app = tmp_path / "app"
    skip = shutil.ignore_patterns("__pycache__")
    shutil.copytree(ROOT / "agent", app / "agent", ignore=skip)
    shutil.copytree(ROOT.parent / "labs/kit/labkit", app / "labkit", ignore=skip)
    shutil.copytree(ROOT / "web", app / "web", ignore=skip)
    shutil.copy(JOURNAL_FILE, app / "journal.toon")
    environment = {
        "PATH": os.defpath,
        "HOME": str(tmp_path),
        "LAB_CONTROL_TOKEN": "c" * 40,
        "LAB_DATA_DIR": str(tmp_path / "data"),
        "LAB_TARGET_URL": "http://127.0.0.1:1",
    }
    done = subprocess.run(
        [sys.executable, "-c", IN_THE_IMAGE_LAYOUT],
        cwd=app,
        env=environment,
        capture_output=True,
        text=True,
        check=False,
    )
    assert done.returncode == 0, done.stderr
    result = json.loads(done.stdout.splitlines()[-1])
    assert Path(result["kit"]).parent == app / "labkit"
    assert result["lessons"] == [lesson[0] for lesson in LESSONS]
    assert result["facts"]["status"] == "completed"


def sampled(expected: int, p95: float) -> str:
    """The line tumult-http sample prints for 8 requests."""
    return json.dumps(
        {
            "count": 8,
            "expected": expected,
            "host": "chaos-target",
            "last_status": 200,
            "max_ms": p95,
            "min_ms": 1.0,
            "p50_ms": 1.0,
            "p95_ms": p95,
            "port": 5000,
        },
        separators=(",", ":"),
    )


def test_each_measure_step_holds_when_the_helper_said_healthy():
    """All 8 answers expected and p95 at most the threshold, as before."""
    text = (ROOT / "agent" / "experiments" / "bounded.toon").read_text()
    quoted = re.findall(r"^\s*pattern: (\".*\")$", text, re.MULTILINE)
    assert len(quoted) == 3 and len(set(quoted)) == 1
    pattern = re.compile(json.loads(quoted[0]))
    assert "type: process" not in text
    for expected, p95, healthy in [
        (8, 1.18, True),
        (8, 0.5, True),
        (8, 199.99, True),
        (8, 200.0, True),
        (8, 200, True),
        (8, 200.01, False),
        (8, 201.0, False),
        (8, 402.48, False),
        (8, 1200.0, False),
        (7, 1.0, False),
        (0, 1.0, False),
    ]:
        assert bool(pattern.search(sampled(expected, p95))) is healthy, (expected, p95)

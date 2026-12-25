import asyncio
import json
import re
from pathlib import Path

import httpx
import pytest
from conftest import slo_aware

from agent.engine import LabEngine
from labkit.estimate import Estimate
from labkit.runs import LabBusy, RunSlot

# A journal the chaos lab wrote with Tumult 2.22.0 for the latency lesson.
JOURNAL = (Path(__file__).with_name("journals") / "latency.journal.toon").read_text()
# The journal Tumult 3.0.10 wrote for the latency lesson, for a learner who
# predicted that the objective breaks: estimate deviated, judged right.
JUDGED = (
    Path(__file__).with_name("journals") / "latency-estimate.journal.toon"
).read_text()


def journal(status: str) -> str:
    """The real journal of the lab, with another native status."""
    return JOURNAL.replace("\nstatus: completed\n", f"\nstatus: {status}\n", 1)


def test_the_prediction_is_the_estimate_block_and_the_journal_judges_it(
    tmp_path, monkeypatch
):
    from types import SimpleNamespace
    from unittest.mock import AsyncMock

    from agent import engine as module

    experiments = []

    async def launch(*args, **kwargs):
        folder = kwargs["cwd"]
        experiments.append((folder / "experiment.toon").read_text())
        for stage in ("baseline", "during", "recovery"):
            healthy = stage != "during"
            metrics = {
                "healthy": healthy,
                "requests": 8,
                "errors": 0,
                "error_rate": 0,
                "p95_ms": 2 if healthy else 402,
                "mean_ms": 2 if healthy else 401,
            }
            (folder / (stage + ".json")).write_text(json.dumps(metrics))
        (folder / "journal.toon").write_text(JUDGED)
        return SimpleNamespace(returncode=1, wait=AsyncMock(return_value=1))

    monkeypatch.setattr(module.asyncio, "create_subprocess_exec", slo_aware(launch))
    monkeypatch.setattr(module, "request", lambda *args: (200, {}))
    engine = LabEngine(
        tmp_path, "http://127.0.0.1:1", "private-token", "/missing/tumult"
    )

    async def finished():
        run = await engine.start("latency", Estimate(expected_outcome="deviated"))
        assert run["estimate"] == {"expected_outcome": "deviated", "accuracy": None}
        await engine._task
        return await engine.get(run["id"])

    result = asyncio.run(finished())
    (experiment,) = experiments
    assert experiment.startswith("title: lab chaos latency on the teaching API\n")
    assert experiment.endswith("\nestimate:\n  expected_outcome: deviated\n")
    assert result["status"] == "completed"
    assert result["native_status"] == "deviated"
    assert result["estimate"] == {"expected_outcome": "deviated", "accuracy": 1.0}


def test_catalogue_is_bounded_and_has_no_arbitrary_commands(tmp_path):
    engine = LabEngine(
        tmp_path, "http://127.0.0.1:5000", "test-token", "/missing/tumult"
    )
    scenarios = engine.scenarios()
    assert len(scenarios) >= 4
    assert all(0 < item["duration_s"] <= 15 for item in scenarios)
    with pytest.raises(ValueError):
        asyncio.run(engine.start("../../etc/passwd"))
    assert engine.journal_path("../../etc/passwd") is None


class StandInDaemon:
    """tumultd as the arrival check sees it: 200 for the one run it holds."""

    def __init__(self, run_id: str) -> None:
        import threading
        from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

        self.seen: list[tuple[str, str | None]] = []
        seen = self.seen

        class Handler(BaseHTTPRequestHandler):
            def do_GET(self) -> None:
                seen.append((self.path, self.headers.get("Authorization")))
                held = self.path == f"/api/experiments/{run_id}"
                self.send_response(200 if held else 404)
                self.send_header("Content-Length", "2")
                self.end_headers()
                self.wfile.write(b"{}")

            def log_message(self, *args) -> None:
                return

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.url = f"http://127.0.0.1:{self.server.server_port}"
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()

    def close(self) -> None:
        self.server.shutdown()
        self.server.server_close()
        self.thread.join()


@pytest.mark.parametrize("in_the_stack", [False, True], ids=["alone", "in-the-stack"])
def test_a_run_goes_to_krönika_in_the_stack_and_alone_keeps_no_ingest(
    tmp_path, monkeypatch, in_the_stack
):
    from types import SimpleNamespace
    from unittest.mock import AsyncMock

    from agent import engine as module
    from labkit.kronika import Kronika

    run_id = "546259bf-d7c8-4f4f-9e57-5d6c396d14d4"
    token = "kro_lab_runner_token_for_the_tests_0001"
    metrics = {
        "healthy": True,
        "requests": 8,
        "errors": 0,
        "error_rate": 0,
        "p95_ms": 1,
        "mean_ms": 1,
    }
    launches = []

    async def launch(*args, **kwargs):
        launches.append((args, kwargs["env"]))
        folder = kwargs["cwd"]
        for stage in ("baseline", "during", "recovery"):
            (folder / (stage + ".json")).write_text(json.dumps(metrics))
        (folder / "journal.toon").write_text(JOURNAL)
        return SimpleNamespace(returncode=0, wait=AsyncMock(return_value=0))

    monkeypatch.setattr(module.asyncio, "create_subprocess_exec", slo_aware(launch))
    monkeypatch.setattr(module, "request", lambda *args: (200, {}))
    daemon = StandInDaemon(run_id)
    (tmp_path / "lab-runner.token").write_text(token + "\n")
    kronika = Kronika(
        url=daemon.url,
        token_file=tmp_path / "lab-runner.token",
        public_url="http://localhost:14318",
        otlp_endpoint="http://tumult-collector:4317",
    )
    engine = LabEngine(
        tmp_path / "data",
        "http://127.0.0.1:1",
        "private-token",
        "/missing/tumult",
        kronika=kronika if in_the_stack else None,
    )

    async def finished():
        run = await engine.start("latency")
        await engine._task
        return await engine.get(run["id"])

    try:
        result = asyncio.run(finished())
    finally:
        daemon.close()
    (arguments, environment), *_ = launches
    assert result["verdict"] == "held"
    if not in_the_stack:
        assert arguments[-1] == "--no-ingest"
        assert "TUMULT_DAEMON_URL" not in environment
        assert "kronika" not in result
        assert daemon.seen == []
        return
    assert "--no-ingest" not in arguments
    assert environment["TUMULT_DAEMON_URL"] == daemon.url
    assert environment["TUMULT_DAEMON_TOKEN"] == token
    assert environment["OTEL_EXPORTER_OTLP_ENDPOINT"] == "http://tumult-collector:4317"
    assert result["kronika"] == {
        "saved": True,
        "url": f"http://localhost:14318/experiments/{run_id}",
        "message": "Saved in Krönika.",
    }
    assert daemon.seen == [(f"/api/experiments/{run_id}", f"Bearer {token}")]


def test_each_lesson_runs_in_the_lab_environment_under_a_title_with_its_fault(
    tmp_path,
):
    engine = LabEngine(
        tmp_path, "http://127.0.0.1:5000", "test-token", "/missing/tumult"
    )
    for lesson in engine.manifest.lessons:
        text = engine._experiment(lesson)
        assert f"title: lab chaos {lesson.fault} on the teaching API\n" in text
        assert "target:\n  system: chaos-target\n  environment: lab\n" in text


def test_saved_interrupted_run_is_marked_without_inventing_metrics(tmp_path):
    run_id = "a" * 32
    folder = tmp_path / run_id
    folder.mkdir()
    (folder / "run.json").write_text(
        json.dumps({"id": run_id, "status": "running", "events": []})
    )
    engine = LabEngine(tmp_path, "http://127.0.0.1:1", "test-token", "/missing/tumult")

    async def check():
        await engine.initialize()
        result = await engine.get(run_id)
        assert result["status"] == "interrupted"
        assert not result.get("recovery")
        assert result["events"]

    asyncio.run(check())


@pytest.mark.parametrize(
    "scenario_id", ["latency", "http-errors", "cache-outage", "db-timeout"]
)
def test_real_tumult_execution_and_early_cancellation(tmp_path, scenario_id):
    import importlib.util
    import os
    import threading

    binary = os.environ.get("TUMULT_TEST_BIN")
    if not binary:
        pytest.skip("Set TUMULT_TEST_BIN to exercise the actual Tumult release binary")
    spec = importlib.util.spec_from_file_location(
        "integration_target", Path(__file__).parents[1] / "targets/api/app.py"
    )
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    token = "private-integration-control-token"
    server = module.make_server("127.0.0.1", 0, token)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    engine = LabEngine(
        tmp_path, f"http://127.0.0.1:{server.server_port}", token, binary
    )

    # The learner predicts the objective breaks; for one lesson, that it holds.
    predicted = "unaffected" if scenario_id == "db-timeout" else "deviated"

    async def check():
        await engine.initialize()
        assert (await engine.health())["tumult"]
        run = await engine.start(scenario_id, Estimate(expected_outcome=predicted))
        with pytest.raises(RuntimeError):
            await engine.start("cache-outage")
        for _ in range(300):
            result = await engine.get(run["id"])
            if not engine.active_run_id:
                break
            await asyncio.sleep(0.1)
        assert result["status"] == "completed", result
        assert result["verdict"] == "deviated"
        assert result["baseline"]["healthy"]
        if scenario_id == "latency":
            assert result["during"]["p95_ms"] >= 350
        else:
            assert result["during"]["errors"] == result["during"]["requests"]
        if scenario_id == "db-timeout":
            assert result["during"]["p95_ms"] >= 550
        assert result["recovery"]["healthy"]
        assert result["journal_available"]
        # Tumult 3 judges the probe of the method: the fault broke it, so the
        # run deviated, as the lab verdict says.
        written = engine.journal_path(run["id"]).read_text()
        assert "\nstatus: deviated\n" in written
        assert result["native_status"] == "deviated"
        # The journal keeps the prediction, and Tumult judged it: right for
        # deviated, wrong for unaffected.
        assert f"\nestimate:\n  expected_outcome: {predicted}\n" in written
        assert result["estimate"] == {
            "expected_outcome": predicted,
            "accuracy": 1.0 if predicted == "deviated" else 0.0,
        }
        assert [(c["fact"], c["seen"], c["passed"]) for c in result["checks"]] == [
            ("status", "deviated", True),
            ("hypothesis_before", True, True),
            ("rollbacks", 2, True),
            ("rollback_failures", 0, True),
        ]
        assert token not in engine.journal_path(run["id"]).read_text()
        assert token not in engine.experiment_path(run["id"]).read_text()
        stopped = await engine.start("db-timeout")
        result = await engine.stop(stopped["id"])
        assert result["status"] == "stopped"
        assert engine.active_run_id is None
        assert result["recovery"]["healthy"]
        if scenario_id == "latency":
            active = await engine.start("db-timeout")
            # The target says it: the lab knows no more than that Tumult runs.
            for _ in range(500):
                health = await asyncio.to_thread(
                    httpx.get, f"{engine.target_url}/health", trust_env=False
                )
                if health.json()["fault"] == "db-timeout":
                    break
                await asyncio.sleep(0.02)
            else:
                pytest.fail("The injected fault never became active")
            result = await engine.stop(active["id"])
            assert result["status"] == "stopped"
            assert result["recovery"]["healthy"]
            assert result["during"] is None
            assert not engine.active_run_id
            broken = LabEngine(
                tmp_path / "unavailable", engine.target_url, token, "/missing/tumult"
            )
            assert not (await broken.health())["tumult"]
            failed = await broken.start("latency")
            for _ in range(100):
                if not broken.active_run_id:
                    break
                await asyncio.sleep(0.02)
            failure = await broken.get(failed["id"])
            assert failure["status"] == "failed"
            assert failure["recovery"]["healthy"]
            assert failure["baseline"] is None
            restored = LabEngine(tmp_path, engine.target_url, token, binary)
            assert (await restored.get(run["id"]))["verdict"] == "deviated"
        await engine.close()

    try:
        asyncio.run(check())
    finally:
        server.shutdown()
        server.server_close()
        thread.join()


@pytest.mark.parametrize(
    "url",
    [
        "https://example.com",
        "http://169.254.169.254",
        "http://api/work",
        "http://user:pass@api",
        "http://api?target=x",
    ],
)
def test_engine_rejects_arbitrary_targets(tmp_path, url):
    with pytest.raises(ValueError):
        LabEngine(tmp_path, url, "private-token", "/missing/tumult")


def test_engine_accepts_the_teaching_target_of_the_demo_stack(tmp_path):
    # In the one stack the target has a name of its own on the stack network.
    engine = LabEngine(
        tmp_path, "http://chaos-target:5000/", "private-token", "/missing/tumult"
    )
    assert engine.target_url == "http://chaos-target:5000"


def test_the_chaos_lab_runs_in_the_slot_it_is_given(tmp_path):
    slot = RunSlot()
    engine = LabEngine(
        tmp_path, "http://127.0.0.1:1", "private-token", "/missing/tumult", slot=slot
    )
    slot.take("DR lab")
    with pytest.raises(LabBusy, match="The DR lab is running an experiment"):
        asyncio.run(engine.start("latency"))
    assert not list(tmp_path.iterdir())
    # Other labs of the shell name it so while it runs.
    assert engine.name == "chaos lab"


def test_engine_storage_limit_preserves_existing_evidence(tmp_path):
    from labkit.runs import MAX_RUNS

    engine = LabEngine(
        tmp_path, "http://127.0.0.1:1", "private-token", "/missing/tumult"
    )
    engine._records = {str(index): {} for index in range(MAX_RUNS)}
    with pytest.raises(RuntimeError, match="History limit"):
        asyncio.run(engine.start("latency"))
    assert not list(tmp_path.iterdir())


def test_target_requests_do_not_follow_redirects():
    from urllib.error import HTTPError

    from agent.lab_activity import NoRedirect

    with pytest.raises(HTTPError):
        NoRedirect().redirect_request(
            None, None, 302, "Found", {}, "http://example.com"
        )


def test_corrupt_stage_is_reported_as_failed_evidence(tmp_path):
    run_id = "b" * 32
    folder = tmp_path / run_id
    folder.mkdir()
    (folder / "run.json").write_text(
        json.dumps({"id": run_id, "status": "completed", "events": []})
    )
    (folder / "during.json").write_text("{broken")
    engine = LabEngine(
        tmp_path, "http://127.0.0.1:1", "private-token", "/missing/tumult"
    )
    result = asyncio.run(engine.get(run_id))
    assert result["status"] == "failed"
    assert result["verdict"] == "inconclusive"
    assert result["during"] is None


def test_unavailable_target_releases_active_run_and_preserves_failure(tmp_path):
    engine = LabEngine(
        tmp_path, "http://127.0.0.1:1", "private-token", "/missing/tumult"
    )

    async def check():
        run = await engine.start("latency")
        for _ in range(100):
            if not engine.active_run_id:
                break
            await asyncio.sleep(0.01)
        result = await engine.get(run["id"])
        assert result["status"] == "failed"
        assert result["verdict"] == "inconclusive"
        assert result["recovery"] is None
        assert "expires automatically" in result["explanation"]
        assert engine.active_run_id is None

    asyncio.run(check())


def test_load_skips_invalid_folders_and_corrupt_records(tmp_path):
    for name in ["not-an-id", "c" * 32]:
        folder = tmp_path / name
        folder.mkdir()
        (folder / "run.json").write_text("{broken")
    engine = LabEngine(
        tmp_path, "http://127.0.0.1:1", "private-token", "/missing/tumult"
    )
    assert asyncio.run(engine.list_runs()) == []
    assert asyncio.run(engine.get("missing")) is None
    assert asyncio.run(engine.stop("missing")) is None


def test_invalid_metrics_shape_fails_closed(tmp_path):
    run_id = "e" * 32
    folder = tmp_path / run_id
    folder.mkdir()
    (folder / "run.json").write_text(
        json.dumps({"id": run_id, "status": "completed", "events": []})
    )
    (folder / "during.json").write_text('{"healthy": true, "p95_ms": -1}')
    engine = LabEngine(
        tmp_path, "http://127.0.0.1:1", "private-token", "/missing/tumult"
    )
    assert asyncio.run(engine.get(run_id))["verdict"] == "inconclusive"


def test_health_timeout_reaps_process_and_reports_target_failure(tmp_path, monkeypatch):
    from types import SimpleNamespace
    from unittest.mock import AsyncMock, Mock

    from agent import engine as module

    process = SimpleNamespace(
        communicate=AsyncMock(side_effect=TimeoutError),
        wait=AsyncMock(return_value=0),
        kill=Mock(),
    )
    monkeypatch.setattr(
        module.asyncio, "create_subprocess_exec", AsyncMock(return_value=process)
    )
    monkeypatch.setattr(module, "request", Mock(side_effect=OSError("offline")))
    engine = LabEngine(
        tmp_path, "http://127.0.0.1:1", "private-token", "/missing/tumult"
    )
    result = asyncio.run(engine.health())
    assert result["tumult"] is False and result["target"] is False
    process.kill.assert_called_once()
    process.wait.assert_awaited_once()


@pytest.mark.parametrize("disappears", ["first-signal", "kill-signal", "never"])
def test_termination_handles_exit_races_and_escalates_only_after_timeout(
    tmp_path, monkeypatch, disappears
):
    import signal
    from types import SimpleNamespace
    from unittest.mock import AsyncMock, Mock

    from agent import engine as module

    wait = AsyncMock(side_effect=[TimeoutError(), 0])
    process = SimpleNamespace(pid=123456, returncode=None, wait=wait)
    signals = Mock(
        side_effect=(
            [ProcessLookupError()]
            if disappears == "first-signal"
            else [None, ProcessLookupError()] if disappears == "kill-signal" else None
        )
    )
    monkeypatch.setattr(module.os, "killpg", signals)
    engine = LabEngine(
        tmp_path, "http://127.0.0.1:1", "private-token", "/missing/tumult"
    )
    engine._process = process
    asyncio.run(engine._terminate())
    assert signals.call_args_list[0].args == (123456, signal.SIGINT)
    if disappears == "first-signal":
        wait.assert_not_called()
    else:
        assert signals.call_args_list[1].args == (123456, signal.SIGKILL)
        assert wait.await_count == 2


@pytest.mark.parametrize(
    "native_status,returncode,recovery_healthy,missing,expected",
    [
        ("failed", 1, True, False, "failed"),
        ("completed", 8, True, False, "failed"),
        ("completed", 0, True, True, "failed"),
        ("completed", 0, False, False, "inconclusive"),
        ("completed", 0, True, False, "held"),
    ],
)
def test_native_outcome_and_required_evidence_gate_verdict(
    tmp_path,
    monkeypatch,
    native_status,
    returncode,
    recovery_healthy,
    missing,
    expected,
):
    from types import SimpleNamespace
    from unittest.mock import AsyncMock

    from agent import engine as module

    metrics = {
        "healthy": True,
        "requests": 8,
        "errors": 0,
        "error_rate": 0,
        "p95_ms": 1,
        "mean_ms": 1,
    }
    process = SimpleNamespace(
        returncode=returncode, wait=AsyncMock(return_value=returncode)
    )

    async def launch(*args, **kwargs):
        folder = kwargs["cwd"]
        for stage in ("baseline", "during", "recovery"):
            if missing and stage == "during":
                continue
            value = dict(
                metrics, healthy=recovery_healthy if stage == "recovery" else True
            )
            (folder / (stage + ".json")).write_text(json.dumps(value))
        text = journal(native_status)
        if missing:
            # Tumult ran no during step: neither a file nor the journal has it.
            text = re.sub(r"\n  during,probe,[^\n]*", "", text).replace(
                "method_results[2]", "method_results[1]"
            )
        (folder / "journal.toon").write_text(text)
        return process

    monkeypatch.setattr(module.asyncio, "create_subprocess_exec", slo_aware(launch))
    monkeypatch.setattr(module, "request", lambda *args: (200, {}))
    engine = LabEngine(
        tmp_path, "http://127.0.0.1:1", "private-token", "/missing/tumult"
    )

    async def check():
        run = await engine.start("latency")
        await engine._task
        result = await engine.get(run["id"])
        assert result["status"] == ("failed" if expected == "failed" else "completed")
        assert result["verdict"] == (
            "inconclusive" if expected == "failed" else expected
        )
        assert engine.active_run_id is None
        history = await engine.list_runs()
        history[0]["title"] = "altered"
        assert (await engine.get(run["id"]))["title"] != "altered"

    asyncio.run(check())


def test_reset_rejection_aborts_start_and_cannot_claim_cleanup(tmp_path, monkeypatch):
    from agent import engine as module

    monkeypatch.setattr(module, "request", lambda *args: (401, {}))
    engine = LabEngine(
        tmp_path, "http://127.0.0.1:1", "private-token", "/missing/tumult"
    )

    async def check():
        run = await engine.start("latency")
        await engine._task
        result = await engine.get(run["id"])
        assert result["status"] == "failed"
        assert not result["baseline"] and not result["recovery"]
        assert any("Reset failed" in event["message"] for event in result["events"])

    asyncio.run(check())


def test_cancellation_during_process_launch_waits_for_handle_then_reaps(
    tmp_path, monkeypatch
):
    from types import SimpleNamespace
    from unittest.mock import AsyncMock, Mock

    from agent import engine as module

    metrics = {
        "healthy": True,
        "requests": 8,
        "errors": 0,
        "error_rate": 0,
        "p95_ms": 1,
        "mean_ms": 1,
    }

    async def check():
        entered, release = asyncio.Event(), asyncio.Event()
        process = SimpleNamespace(
            pid=123456, returncode=None, wait=AsyncMock(return_value=0)
        )

        async def launch(*args, **kwargs):
            entered.set()
            await release.wait()
            return process

        signals = Mock()
        monkeypatch.setattr(module.asyncio, "create_subprocess_exec", slo_aware(launch))
        monkeypatch.setattr(module.os, "killpg", signals)
        monkeypatch.setattr(module, "request", lambda *args: (200, {}))
        monkeypatch.setattr(module, "sample", lambda *args: metrics)
        engine = LabEngine(
            tmp_path, "http://127.0.0.1:1", "private-token", "/missing/tumult"
        )
        run = await engine.start("latency")
        await entered.wait()
        closing = asyncio.create_task(engine.close())
        await asyncio.sleep(0)
        release.set()
        await closing
        assert signals.call_count == 1
        assert (await engine.get(run["id"]))["status"] == "stopped"
        assert engine.active_run_id is None

    asyncio.run(check())


def test_custom_path_binary_remains_executable_with_sanitized_environment(
    tmp_path, monkeypatch
):
    import os
    import sys

    from agent import engine as module

    binary_dir = tmp_path / "custom-bin"
    binary_dir.mkdir()
    binary = binary_dir / "test-tumult"
    binary.write_text(
        "#!"
        + sys.executable
        + '\nimport os, sys\nassert "OPENAI_API_KEY" not in os.environ or "--version" in sys.argv\nprint("custom-location-executed")\n'
    )
    binary.chmod(0o700)
    monkeypatch.setenv("PATH", str(binary_dir) + os.pathsep + os.environ["PATH"])
    monkeypatch.setenv("OPENAI_API_KEY", "test-key-must-not-reach-runner")
    monkeypatch.setattr(module, "request", lambda *args: (200, {}))
    monkeypatch.setattr(
        module,
        "sample",
        lambda *args: {
            "healthy": True,
            "requests": 8,
            "errors": 0,
            "error_rate": 0,
            "p95_ms": 1,
            "mean_ms": 1,
        },
    )
    engine = LabEngine(
        tmp_path / "evidence", "http://127.0.0.1:1", "private-token", "test-tumult"
    )

    async def check():
        assert (await engine.health())["tumult"]
        run = await engine.start("latency")
        await engine._task
        result = await engine.get(run["id"])
        assert (
            "custom-location-executed"
            in (engine.data_dir / run["id"] / "tumult.log").read_text()
        )
        assert "did not produce a complete experiment" in result["explanation"]

    asyncio.run(check())


@pytest.mark.parametrize("outcome", ["completed", "stopped"])
def test_terminal_status_waits_for_cleanup_and_final_evidence(
    tmp_path, monkeypatch, outcome
):
    from types import SimpleNamespace
    from unittest.mock import AsyncMock

    from agent import engine as module

    metrics = {
        "healthy": True,
        "requests": 8,
        "errors": 0,
        "error_rate": 0,
        "p95_ms": 1,
        "mean_ms": 1,
    }

    async def check():
        cleanup_entered, cleanup_release, process_entered = (
            asyncio.Event(),
            asyncio.Event(),
            asyncio.Event(),
        )

        async def wait():
            process_entered.set()
            if outcome == "stopped":
                await asyncio.Event().wait()
            return 0

        process = SimpleNamespace(returncode=0, wait=wait)

        async def launch(*args, **kwargs):
            if outcome == "completed":
                for stage in ("baseline", "during", "recovery"):
                    (kwargs["cwd"] / (stage + ".json")).write_text(json.dumps(metrics))
                (kwargs["cwd"] / "journal.toon").write_text(journal("completed"))
            return process

        engine = LabEngine(
            tmp_path, "http://127.0.0.1:1", "private-token", "/missing/tumult"
        )
        calls = 0

        async def reset():
            nonlocal calls
            calls += 1
            if calls == 2:
                cleanup_entered.set()
                await cleanup_release.wait()

        monkeypatch.setattr(engine, "_reset", reset)
        monkeypatch.setattr(engine, "_terminate", AsyncMock())
        monkeypatch.setattr(module.asyncio, "create_subprocess_exec", slo_aware(launch))
        monkeypatch.setattr(module, "sample", lambda *args: metrics)
        run = await engine.start("latency")
        await process_entered.wait()
        stopping = (
            asyncio.create_task(engine.stop(run["id"]))
            if outcome == "stopped"
            else None
        )
        await cleanup_entered.wait()
        repeated_stop = asyncio.create_task(engine.stop(run["id"]))
        await asyncio.sleep(0)
        try:
            assert not repeated_stop.done()
            assert engine._task.cancelling() == (1 if outcome == "stopped" else 0)
            pending = await engine.get(run["id"])
            assert pending["status"] in {"running", "stopping", "finalizing"}
            assert pending["finished_at"] is None
            assert engine.active_run_id == run["id"]
            saved = json.loads((tmp_path / run["id"] / "run.json").read_text())
            assert saved["status"] in {"running", "stopping", "finalizing"}
        finally:
            cleanup_release.set()
            await (stopping or engine._task)
            await repeated_stop
        finished = await engine.get(run["id"])
        assert finished["status"] == outcome
        assert finished["finished_at"] is not None
        assert finished["recovery"]["healthy"]
        assert engine.active_run_id is None

    asyncio.run(check())


def sample_line(expected: int, p95: float) -> str:
    """What tumult-http sample prints for 8 requests, as the journal quotes it."""
    printed = json.dumps(
        {
            "count": 8,
            "expected": expected,
            "host": "chaos-target",
            "last_status": 200 if expected else 503,
            "max_ms": p95,
            "min_ms": 0.5,
            "p50_ms": 1.0,
            "p95_ms": p95,
            "port": 5000,
        },
        separators=(",", ":"),
    )
    return json.dumps(printed)


def sampled_journal(**stages: tuple[int, float]) -> str:
    """The real journal of the lab, with the output of each measure step
    as tumult-http sample prints it: `stage=(expected, p95_ms)`."""
    import re

    steps = {"steady": "baseline", "during": "during", "recovery": "recovery"}

    def output(found: re.Match[str]) -> str:
        expected, p95 = stages[steps[found[2]]]
        return f'{found[1]}{sample_line(expected, p95)},"",""'

    return re.sub(
        r'^(\s*(steady|during|recovery),probe,succeeded,\d+,\d+,)".*","",""$',
        output,
        JOURNAL,
        flags=re.MULTILINE,
    )


@pytest.mark.parametrize(
    "stages,verdict",
    [
        (
            {"baseline": (8, 1.2), "during": (8, 402.5), "recovery": (8, 2.3)},
            "deviated",
        ),
        ({"baseline": (8, 1.2), "during": (2, 3.0), "recovery": (8, 2.3)}, "deviated"),
        ({"baseline": (8, 1.2), "during": (8, 200.0), "recovery": (8, 2.3)}, "held"),
        (
            {"baseline": (8, 1.2), "during": (8, 9.0), "recovery": (0, 2.3)},
            "inconclusive",
        ),
    ],
)
def test_the_measurements_are_the_sample_steps_of_the_journal(
    tmp_path, monkeypatch, stages, verdict
):
    """Tumult measures with tumult-http sample: no helper writes a file."""
    from types import SimpleNamespace
    from unittest.mock import AsyncMock

    from agent import engine as module

    async def launch(*args, **kwargs):
        (kwargs["cwd"] / "journal.toon").write_text(sampled_journal(**stages))
        return SimpleNamespace(returncode=0, wait=AsyncMock(return_value=0))

    monkeypatch.setattr(module.asyncio, "create_subprocess_exec", slo_aware(launch))
    monkeypatch.setattr(module, "request", lambda *args: (200, {}))
    engine = LabEngine(
        tmp_path, "http://127.0.0.1:1", "private-token", "/missing/tumult"
    )

    async def finished():
        run = await engine.start("latency")
        await engine._task
        return await engine.get(run["id"])

    result = asyncio.run(finished())
    assert result["status"] == "completed", result["explanation"]
    assert result["verdict"] == verdict
    for stage, (expected, p95) in stages.items():
        assert result[stage] == {
            "requests": 8,
            "errors": 8 - expected,
            "error_rate": (8 - expected) / 8,
            "p95_ms": p95,
            "healthy": expected == 8 and p95 <= 200,
        }
    assert not [
        path.name
        for path in (tmp_path / result["id"]).iterdir()
        if path.name in {"baseline.json", "during.json", "recovery.json", "phase.json"}
    ]


def test_a_measure_step_that_printed_no_sample_fails_closed(tmp_path, monkeypatch):
    from types import SimpleNamespace
    from unittest.mock import AsyncMock

    from agent import engine as module

    broken = sampled_journal(
        baseline=(8, 1.0), during=(8, 1.0), recovery=(8, 1.0)
    ).replace('\\"p95_ms\\":1.0', '\\"p95_ms\\":-1', 1)

    async def launch(*args, **kwargs):
        (kwargs["cwd"] / "journal.toon").write_text(broken)
        return SimpleNamespace(returncode=0, wait=AsyncMock(return_value=0))

    monkeypatch.setattr(module.asyncio, "create_subprocess_exec", slo_aware(launch))
    monkeypatch.setattr(module, "request", lambda *args: (200, {}))
    engine = LabEngine(
        tmp_path, "http://127.0.0.1:1", "private-token", "/missing/tumult"
    )

    async def finished():
        run = await engine.start("latency")
        await engine._task
        return await engine.get(run["id"])

    result = asyncio.run(finished())
    assert result["verdict"] == "inconclusive"
    assert result["status"] == "failed"

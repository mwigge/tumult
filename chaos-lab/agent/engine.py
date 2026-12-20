"""Bounded, evidence-driven Tumult experiments for a local teaching sandbox."""

import asyncio
import json
import logging
import math
import os
import re
from pathlib import Path
from typing import Any, Literal
from urllib.parse import urlsplit

from pydantic import field_validator

from agent.lab_activity import (
    FAULT_DURATION_S,
    THRESHOLD_MS,
    request,
    sample,
)
from labkit.estimate import Estimate, estimate_block
from labkit.hooks import Target
from labkit.journal import JournalError, check_results, journal_facts, read_journal
from labkit.kronika import Kronika, Sending
from labkit.manifest import Lesson, Manifest, Phase, load_manifest
from labkit.progress import LessonBook
from labkit.runs import RunLifecycle, RunSlot, atomic_json
from labkit.slo import check_facts

LOGGER = logging.getLogger(__name__)
LESSONS = Path(__file__).with_name("lessons.json")
# The one SLO file of the teaching API. Each run is checked against it with
# tumult slo check, in the demo stack and alone.
SLO_FILE = Path(__file__).with_name("slos") / "teaching-api.slo.yaml"
STAGES = ("baseline", "during", "recovery")
# Where the journal keeps the output of the step that measured each stage:
# the part of the journal, and the name of the step.
MEASURED_BY = {
    "baseline": ("steady_state_before", "steady"),
    "during": ("method_results", "during"),
    "recovery": ("rollback_results", "recovery"),
}
# The teaching API of the standalone lab (`target`), of the demo stack
# (`chaos-target`), and a loopback test server.
TARGET_HOSTS = frozenset(
    {"target", "chaos-target", "api", "localhost", "127.0.0.1", "::1"}
)
# A value the lab fills in: `${name}`. `${secrets.lab.control_token}` is
# Tumult's to fill.
VALUE = re.compile(r"\$\{(\w+)\}")
HYPOTHESIS = "All responses succeed and measured p95 stays at or below 200 ms."
TARGET = "Isolated teaching API; dependencies are simulated"


def _output_of(journal: dict[str, Any], part: str, name: str) -> str | None:
    """The output of the first step called `name` in `part` of the journal."""
    steps = journal.get(part)
    if isinstance(steps, dict):
        steps = steps.get("probe_results")
    for step in steps if isinstance(steps, list) else []:
        if isinstance(step, dict) and step.get("name") == name:
            output = step.get("output")
            return output if isinstance(output, str) else None
    return None


def _sampled(printed: str | None) -> dict:
    """The measurement of a stage from what `tumult-http` `sample` printed:
    the requests, the answers that were not expected, their share, the p95,
    and whether the objective held. A run of an older lab printed the
    measurement itself; it is read as it is."""
    found = json.loads(printed or "")
    if not isinstance(found, dict):
        raise ValueError("Invalid metrics evidence")
    if "count" not in found:
        return found
    count, expected, p95 = (
        found.get("count"),
        found.get("expected"),
        found.get("p95_ms"),
    )
    if (
        not isinstance(count, int)
        or not isinstance(expected, int)
        or isinstance(count, bool)
        or isinstance(expected, bool)
        or not 0 <= expected <= count
        or count < 1
    ):
        raise ValueError("Invalid metrics evidence")
    errors = count - expected
    return {
        "requests": count,
        "errors": errors,
        "error_rate": errors / count,
        "p95_ms": p95,
        "healthy": errors == 0
        and isinstance(p95, (int, float))
        and p95 <= THRESHOLD_MS,
    }


def _valid_metrics(metrics: object) -> bool:
    """Whether `metrics` is a measurement the page can show."""
    return (
        isinstance(metrics, dict)
        and isinstance(metrics.get("healthy"), bool)
        and all(
            isinstance(metrics.get(key), (int, float))
            and not isinstance(metrics.get(key), bool)
            and math.isfinite(metrics[key])
            and metrics[key] >= 0
            for key in ("requests", "errors", "error_rate", "p95_ms")
        )
    )


class ChaosLesson(Lesson):
    """A chaos lesson turns on one fault of the teaching API."""

    fault: Literal["latency", "http-errors", "cache-outage", "db-timeout"]

    @field_validator("phases")
    @classmethod
    def _measured_phases(cls, phases: list[Phase]) -> list[Phase]:
        if tuple(phase.id for phase in phases) != STAGES:
            raise ValueError(
                "the chaos lab measures baseline, during and recovery, in that order"
            )
        return phases


class LabEngine(RunLifecycle):
    """Execute a fixed catalogue with Tumult and retain measured, private evidence.

    In the demo stack `kronika` is set and each run goes to Krönika. The
    standalone lab has none, and its runs keep `--no-ingest`. `book` keeps
    the progress of each lesson, from the runs of the lab.
    """

    def __init__(
        self,
        data_dir: Path,
        target_url: str,
        control_token: str,
        tumult_bin: str,
        slot: RunSlot | None = None,
        kronika: Kronika | None = None,
    ) -> None:
        parsed = urlsplit(target_url)
        if (
            parsed.scheme != "http"
            or parsed.hostname not in TARGET_HOSTS
            or parsed.username
            or parsed.password
            or parsed.path not in {"", "/"}
            or parsed.query
            or parsed.fragment
        ):
            raise ValueError(
                "Target must be the isolated lab API or a loopback test server"
            )
        self.manifest = load_manifest(LESSONS, Manifest[ChaosLesson])
        super().__init__(
            data_dir,
            tumult_bin,
            slot=slot,
            name="chaos lab",
            kronika=kronika,
            # The run sends the control token to the teaching API alone.
            targets={"chaos-target": Target(target_url.rstrip("/"), control_token)},
            slo=SLO_FILE,
        )
        self.book = LessonBook(self.manifest, self.data_dir)
        self.target_url = target_url.rstrip("/")
        self.control_token = control_token

    def scenarios(self) -> list[dict]:
        """Return fixed educational choices without accepting provider commands."""
        return [
            {
                "id": lesson.id,
                "title": lesson.title,
                "description": lesson.description,
                "learning": lesson.teaches,
                "fault": lesson.fault,
                "hypothesis": HYPOTHESIS,
                "target": TARGET,
                "duration_s": FAULT_DURATION_S,
                "threshold_ms": THRESHOLD_MS,
            }
            for lesson in self.manifest.lessons
        ]

    async def _reset(self) -> None:
        status, _ = await asyncio.to_thread(
            request, self.target_url, "/reset", self.control_token, {}
        )
        if status != 200:
            raise RuntimeError("Target reset rejected with HTTP " + str(status))

    async def initialize(self) -> None:
        """Record interrupted work and reset a previous bounded fault lease."""
        self._interrupt_unfinished(
            "The lab restarted before this experiment finished. No recovery result is inferred.",
            "Previous process interrupted; the fault also has a target-enforced 15-second maximum lifetime.",
        )
        try:
            await self._reset()
        except (OSError, ValueError, RuntimeError) as exc:
            LOGGER.warning("Startup target reset unavailable: %s", type(exc).__name__)

    async def health(self) -> dict:
        """Report executable and target readiness using actual checks."""
        result = {
            "tumult": False,
            "target": False,
            "active_run_id": self.active_run_id,
            "version": None,
        }
        result["tumult"], result["version"] = await self._tumult_ready()
        try:
            status, _ = await asyncio.to_thread(request, self.target_url, "/health")
            result["target"] = status == 200
        except (OSError, ValueError):
            LOGGER.warning("Teaching target is not ready")
        return result

    async def start(self, scenario_id: str, estimate: Estimate | None = None) -> dict:
        """Start the run of a lesson, with the prediction of the learner if any.

        A lesson whose prerequisites are not done raises `LessonLocked`.
        """
        lesson = self.book.open_lesson(scenario_id, await self.list_runs())
        return await self._begin(
            lesson.id,
            lesson.title,
            {phase.id: None for phase in lesson.phases},
            "Starting a fixed Tumult experiment against the isolated teaching API.",
            lambda record: self._execute(record, lesson, estimate),
            estimate=estimate,
        )

    def _refresh(self, record: dict) -> None:
        """Read the measurement of each stage.

        Tumult measures each stage with a `tumult-http` `sample` step, and
        the journal keeps what it printed. A file `<stage>.json` comes
        first: the lab writes `recovery.json` when it sampled the recovery
        itself after the run, and runs of older versions of the lab keep
        all three. The journal exists only once Tumult ends, so a running
        run shows no measurement.
        """
        folder = self.data_dir / record["id"]
        printed = self._printed_samples(folder)
        for stage in STAGES:
            path = folder / (stage + ".json")
            if not path.exists() and printed.get(stage) is None:
                continue
            try:
                metrics = (
                    json.loads(path.read_text())
                    if path.exists()
                    else _sampled(printed[stage])
                )
                if not _valid_metrics(metrics):
                    raise ValueError("Invalid metrics evidence")
                record[stage] = metrics
            except (OSError, ValueError):
                record[stage] = None
                record.update(
                    status="failed",
                    phase="failed",
                    verdict="inconclusive",
                    explanation="Saved measurement evidence is unreadable or invalid; no result is inferred.",
                )
                LOGGER.warning("Invalid %s evidence for run %s", stage, record["id"])
        super()._refresh(record)

    @staticmethod
    def _printed_samples(folder: Path) -> dict[str, str | None]:
        """What the step that measured each stage printed, from the journal
        in `folder`; empty while there is no journal."""
        path = folder / "journal.toon"
        if not path.is_file():
            return {}
        try:
            journal = read_journal(path)
        except JournalError:
            LOGGER.warning("Unreadable journal in %s", folder.name)
            return {}
        return {
            stage: _output_of(journal, part, name)
            for stage, (part, name) in MEASURED_BY.items()
        }

    def _experiment(self, lesson: ChaosLesson, estimate: Estimate | None = None) -> str:
        """The lesson's experiment file, with the fault and the address of
        the teaching API.

        Its title names the fault, so each lesson has runs of its own name in
        Krönika. The control token stays `${secrets.lab.control_token}`:
        Tumult reads it from the environment of the run. The prediction of
        the learner is its `estimate` block.
        """
        values = {
            "fault": lesson.fault,
            "target": self.target_url,
        }

        def value(found: re.Match[str]) -> str:
            if found[1] not in values:
                raise ValueError(
                    f"The experiment names ${{{found[1]}}}, a value the chaos lab "
                    "does not fill in."
                )
            return values[found[1]]

        text = VALUE.sub(value, lesson.experiment_file.read_text())
        return text + estimate_block(estimate) if estimate else text

    async def _execute(
        self, record: dict, lesson: ChaosLesson, estimate: Estimate | None = None
    ) -> None:
        folder = self.data_dir / record["id"]
        outcome = "failed"
        # Set once Tumult starts: how the run reaches Krönika.
        sent: Sending | None = None
        try:
            await self._reset()
            experiment = folder / "experiment.toon"
            experiment.write_text(self._experiment(lesson, estimate))
            experiment.chmod(0o600)
            sent = self._sending()
            record["phase"] = "running"
            environment = {
                "PATH": os.defpath,
                "HOME": str(folder),
                "LAB_CONTROL_TOKEN": self.control_token,
                "NO_COLOR": "1",
                **sent.environment,
            }
            process = await self._run_tumult(
                [
                    "run",
                    str(experiment.resolve()),
                    "--journal-path",
                    str((folder / "journal.toon").resolve()),
                    "--rollback-strategy",
                    "always",
                    *sent.arguments,
                ],
                cwd=folder,
                env=environment,
                timeout_s=lesson.timeout_s,
            )
            self._refresh(record)
            if (
                not record["baseline"]
                or not record["during"]
                or not record["recovery"]
                or not record["journal_available"]
            ):
                raise RuntimeError(
                    "Tumult did not produce a complete experiment; inspect the saved journal when available"
                )
            await self._check_slo(record)
            facts = journal_facts(self.journal_path(record["id"])) | check_facts(
                record.get("slo_check")
            )
            record["native_status"] = facts["status"]
            record["checks"] = check_results(lesson, facts)
            passed = all(check["passed"] for check in record["checks"])
            if not passed or process.returncode not in {0, 1}:
                raise RuntimeError(
                    "Tumult reported an unsuccessful native experiment outcome"
                )
            outcome = "completed"
            record.update(status="finalizing", phase="cleanup")
            if not record["baseline"]["healthy"] or not record["recovery"]["healthy"]:
                record.update(
                    verdict="inconclusive",
                    explanation="The baseline or recovery failed the objective. Resolve that before interpreting the fault window.",
                )
            elif not record["during"]["healthy"]:
                record.update(
                    verdict="deviated",
                    explanation="The measured fault window broke the objective, and the final recovery probe passed.",
                )
            else:
                record.update(
                    verdict="held",
                    explanation="The objective held for these eight samples. This small teaching experiment does not establish production resilience.",
                )
            self._event(
                record,
                "Tumult finished its fault method and rollback; baseline, fault-window and recovery evidence are available.",
            )
        except asyncio.CancelledError:
            outcome = "stopped"
            record.update(
                status="stopping",
                phase="cleanup",
                verdict="inconclusive",
                explanation="Stopped by the learner. Partial measurements are preserved; recovery is checked after reset.",
            )
            await self._terminate()
            self._event(
                record, "Stop requested; the Tumult process group was terminated."
            )
        except (OSError, ValueError, RuntimeError, TimeoutError) as exc:
            await self._terminate()
            outcome = "failed"
            record.update(
                status="finalizing",
                phase="cleanup",
                verdict="inconclusive",
                explanation=str(exc)[:300],
            )
            self._event(record, "Experiment could not finish: " + type(exc).__name__)
        finally:
            try:
                await self._reset()
                if (
                    not (folder / "recovery.json").exists()
                    and self._printed_samples(folder).get("recovery") is None
                ):
                    recovery = await asyncio.to_thread(sample, self.target_url)
                    atomic_json(folder / "recovery.json", recovery)
                    self._event(
                        record,
                        "Recovery sampled by the lab safety cleanup after the Tumult process ended.",
                    )
                self._event(record, "Target reset acknowledged.")
            except (OSError, ValueError, RuntimeError) as exc:
                outcome = "failed"
                record.update(
                    verdict="inconclusive",
                    explanation="Cleanup could not contact the target. The target fault expires automatically within 15 seconds.",
                )
                self._event(record, "Reset failed: " + type(exc).__name__)
            if sent is not None:
                await self._record_arrival(record, sent)
            self._finish(record, outcome)

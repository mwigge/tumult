"""Run lifecycle: one run at a time, Tumult in its own process group, evidence on disk.

A lab subclasses `RunLifecycle` and keeps its own lessons, experiment and
verdict. The kit keeps the parts every lab needs the same way: the run
records, the history limit, a restart that marks unfinished runs, the time
cap, the stop signal to the whole process group, and the downloads.

A `RunSlot` holds the one run that may be active. A lab alone has a slot of
its own. The shell gives every lab it hosts the same slot, so a learner runs
one experiment at a time across all the labs.

A lab in the demo stack has a `Kronika` (labkit.kronika). A run then takes
the arguments and environment of `_sending()`, so `tumult run` sends its
journal to Krönika, and `_record_arrival` keeps on the run record whether
Krönika holds it. A lab alone runs with `--no-ingest` and records nothing.

A lab with targets to call (labkit.hooks) calls the `before` hooks of a
lesson with `_call_hooks` before it starts Tumult, and the `after` hooks
once Tumult ended, also after a failure, a stop or the time limit.

A lab with targets lets each `tumult run` and `tumult gameday run` send the
control token to them, and to no other host: a request of a `tumult-http`
step that carries a secret goes only to a host the tool policy lists. The
CLI reads the policy of the system, else `.tumult/tools.toon` in its HOME,
which a lab sets to the folder of the run. So, while the system has no
policy, `_run_tumult` writes that file of the run with
`tumult tools allow-host <host:port> --policy <file>` for each target,
before Tumult starts. The labs image has a system policy that lists the
targets of the stack, and the lab writes nothing there.

A lab with the SLO file of its target (`slo`) checks each run against it
with `_check_slo` once Tumult ended, before it judges the lesson: the run
record keeps the result of `tumult slo check` as `slo_check`
(labkit.slo).
"""

import asyncio
import copy
import json
import logging
import os
import re
import shutil
import signal
import tempfile
import uuid
from collections.abc import Callable, Coroutine, Mapping, Sequence
from datetime import UTC, datetime
from pathlib import Path
from typing import Any, Literal
from urllib.parse import urlsplit

from labkit.estimate import Estimate, journal_estimate, prediction
from labkit.hooks import HookError, Target, call_hook
from labkit.journal import JournalError
from labkit.kronika import Kronika, Sending, arrival, sending
from labkit.manifest import Hook
from labkit.slo import run_check

LOGGER = logging.getLogger(__name__)
MAX_RUNS = 200
RUN_ID = re.compile(r"^[a-f0-9]{32}$")
UNFINISHED = frozenset({"running", "queued", "stopping", "finalizing"})
STOP_GRACE_S = 3
VERSION_TIMEOUT_S = 5
LOG_NAME = "tumult.log"
JOURNAL_NAME = "journal.toon"
EXPERIMENT_NAME = "experiment.toon"
# The tool policy of the system. While it is there the CLI reads no other
# policy file, so it lists the targets of the lab itself.
SYSTEM_POLICY = Path("/etc/tumult/tools.toon")
# The commands whose steps may call the targets of the lab.
RUNS = frozenset({"run", "gameday"})
POLICY_TIMEOUT_S = 10
Execute = Callable[[dict], Coroutine[Any, Any, None]]


def now() -> str:
    return datetime.now(UTC).isoformat()


def atomic_json(path: Path, value: dict) -> None:
    """Publish private evidence atomically."""
    descriptor, name = tempfile.mkstemp(
        prefix=path.name + ".", suffix=".tmp", dir=path.parent
    )
    temporary = Path(name)
    try:
        with os.fdopen(descriptor, "w", encoding="utf-8") as handle:
            json.dump(value, handle, allow_nan=False)
            handle.flush()
            os.fsync(handle.fileno())
        temporary.replace(path)
    finally:
        temporary.unlink(missing_ok=True)


def control_token() -> str:
    """Load the lab control credential that the setup service wrote."""
    token_file = os.environ.get("LAB_CONTROL_TOKEN_FILE")
    token = (
        Path(token_file).read_text().strip()
        if token_file
        else os.environ.get("LAB_CONTROL_TOKEN", "")
    )
    if len(token) < 32:
        raise RuntimeError(
            "Lab control credential is missing. Start with Docker Compose."
        )
    return token


class RunRefused(RuntimeError):
    """A run the lab does not start. The message says why, in words a
    learner can act on."""


class LabBusy(RunRefused):
    """A lab that shares the run slot, this one too, is running an experiment."""


class PolicyNotWritten(OSError):
    """Tumult did not write the tool policy of a run. The message says why."""


def target_host(url: str) -> str:
    """The `host:port` of the target at `url`, with the port of its scheme
    when it names none."""
    parts = urlsplit(url)
    port = parts.port or (443 if parts.scheme == "https" else 80)
    return f"{parts.hostname}:{port}"


class RunSlot:
    """The one active run of every lab that shares this slot."""

    def __init__(self) -> None:
        self.holder: str | None = None
        self.lesson: str | None = None
        self.stoppable = True
        self.resetting = False

    def take(
        self, lab: str, lesson: str | None = None, *, stoppable: bool = True
    ) -> None:
        """Hold the slot for `lab`, or raise `LabBusy` naming the lab that has it.

        `lesson` is the title of the lesson that runs. `stoppable` says
        whether the page of the lab has a Stop for the run.
        """
        if self.holder is not None:
            raise LabBusy(self.busy())
        self.holder, self.lesson, self.stoppable = lab, lesson, stoppable

    def take_for_reset(self, lab: str) -> None:
        """Hold the slot while the Reset of `lab` runs, or raise `LabBusy`."""
        self.take(lab, stoppable=False)
        self.resetting = True

    def busy(self) -> str:
        """What a learner reads while the slot is held: the lab, its lesson
        and what to do."""
        if self.resetting:
            return f"The {self.holder} is being reset. Wait until the reset ends."
        running = f"the lesson {self.lesson}" if self.lesson else "an experiment"
        stop = ", or stop it there" if self.stoppable else ""
        return f"The {self.holder} is running {running}. Wait until it ends{stop}."

    def release(self) -> None:
        self.holder, self.lesson, self.stoppable = None, None, True
        self.resetting = False


class RunLifecycle:
    """Keep one active run at a time and every run record as private evidence.

    `name` names the lab in the answer another lab of the shell gives while
    this lab holds the shared `slot`. `kronika` is where the runs go in the
    demo stack; None for a lab alone. `targets` are the lab targets the
    hooks of a lesson may call, by the name the manifest gives them. `slo`
    is the SLO file of the lab target, which each run is checked against.
    """

    def __init__(
        self,
        data_dir: Path,
        tumult_bin: str,
        *,
        slot: RunSlot | None = None,
        name: str = "lab",
        kronika: Kronika | None = None,
        targets: Mapping[str, Target] | None = None,
        slo: Path | None = None,
    ) -> None:
        self.slot = slot or RunSlot()
        self.name = name
        self.kronika = kronika
        self.targets = dict(targets or {})
        self.slo = slo
        self.system_policy = SYSTEM_POLICY
        self.data_dir = Path(data_dir)
        self.data_dir.mkdir(parents=True, exist_ok=True, mode=0o700)
        resolved_binary = shutil.which(tumult_bin)
        self.tumult_bin = (
            str(Path(resolved_binary).resolve()) if resolved_binary else tumult_bin
        )
        self.active_run_id: str | None = None
        self._task: asyncio.Task | None = None
        self._process: asyncio.subprocess.Process | None = None
        self._records: dict[str, dict] = {}
        self._lock = asyncio.Lock()
        self._load()

    def _load(self) -> None:
        for path in self.data_dir.glob("*/run.json"):
            if not RUN_ID.fullmatch(path.parent.name):
                continue
            try:
                value = json.loads(path.read_text())
                if (
                    isinstance(value, dict)
                    and value.get("id") == path.parent.name
                    and isinstance(value.get("events"), list)
                    and isinstance(value.get("status"), str)
                ):
                    self._records[value["id"]] = value
            except (OSError, ValueError):
                LOGGER.warning("Unreadable run evidence: %s", path.parent.name)

    def _folder(self, run_id: str) -> Path | None:
        return self.data_dir / run_id if RUN_ID.fullmatch(run_id) else None

    def _evidence(self, run_id: str, name: str) -> Path | None:
        folder = self._folder(run_id)
        path = folder / name if folder else None
        return path if path and path.is_file() else None

    def journal_path(self, run_id: str) -> Path | None:
        return self._evidence(run_id, JOURNAL_NAME)

    def experiment_path(self, run_id: str) -> Path | None:
        return self._evidence(run_id, EXPERIMENT_NAME)

    def _save(self, record: dict) -> None:
        atomic_json(self.data_dir / record["id"] / "run.json", record)

    def _event(self, record: dict, message: str) -> None:
        record["events"].append({"at": now(), "message": message})
        self._save(record)

    def _interrupt_unfinished(self, explanation: str, message: str) -> None:
        """Mark runs that a restart cut short; infer no result for them."""
        for record in self._records.values():
            if record.get("status") in UNFINISHED:
                record.update(
                    status="interrupted",
                    phase="interrupted",
                    finished_at=now(),
                    verdict="inconclusive",
                    explanation=explanation,
                )
                self._event(record, message)

    async def _tumult_ready(self) -> tuple[bool, str | None]:
        """Run `tumult --version` with a time cap; report it, never raise."""
        try:
            process = await asyncio.create_subprocess_exec(
                self.tumult_bin,
                "--version",
                stdout=asyncio.subprocess.PIPE,
                stderr=asyncio.subprocess.DEVNULL,
            )
            try:
                stdout, _ = await asyncio.wait_for(
                    process.communicate(), VERSION_TIMEOUT_S
                )
            except TimeoutError:
                process.kill()
                await process.wait()
                raise
            return (
                process.returncode == 0,
                stdout.decode(errors="replace").strip()[:100],
            )
        except (OSError, TimeoutError):
            LOGGER.warning("Tumult executable is not ready")
            return False, None

    async def _begin(
        self,
        scenario_id: str,
        title: str,
        fields: dict[str, Any],
        message: str,
        execute: Execute,
        *,
        estimate: Estimate | None = None,
    ) -> dict:
        """Create a run record and start `execute` on it, one run at a time.

        `fields` holds the lab's own measurement fields, all empty at start.
        `estimate` is the prediction of the learner (labkit.estimate), which
        `execute` writes into the experiment; `_finish` keeps how the journal
        judged it.
        """
        async with self._lock:
            if self.active_run_id:
                # This lab holds the slot, so the slot names its lesson.
                raise LabBusy(self.slot.busy())
            if len(self._records) >= MAX_RUNS:
                raise RunRefused(
                    "History limit reached (200 runs). Export evidence before resetting lab storage."
                )
            self.slot.take(self.name, title)
            try:
                run_id = uuid.uuid4().hex
                (self.data_dir / run_id).mkdir(mode=0o700)
                record = {
                    "id": run_id,
                    "scenario_id": scenario_id,
                    "title": title,
                    "status": "running",
                    "phase": "preparing",
                    "started_at": now(),
                    "finished_at": None,
                    **fields,
                    "estimate": prediction(estimate),
                    "events": [],
                    "verdict": "pending",
                    "explanation": "Collecting real observations.",
                    "journal_available": False,
                    "native_status": None,
                }
                self._event(record, message)
            except OSError:
                # A run that cannot start on disk leaves the slot to the others.
                self.slot.release()
                raise
            self._records[run_id] = record
            self.active_run_id = run_id
            self._task = asyncio.create_task(execute(record))
            await asyncio.sleep(0)
            return copy.deepcopy(record)

    async def get(self, run_id: str) -> dict | None:
        record = self._records.get(run_id)
        if not record:
            return None
        self._refresh(record)
        return copy.deepcopy(record)

    async def list_runs(self) -> list[dict]:
        return [
            copy.deepcopy(self._records[run_id])
            for run_id in sorted(
                self._records,
                key=lambda key: self._records[key].get("started_at", ""),
                reverse=True,
            )
        ]

    def _refresh(self, record: dict) -> None:
        """Read the run's latest evidence into its record. Labs extend this."""
        record["journal_available"] = self.journal_path(record["id"]) is not None

    def _sending(self) -> Sending:
        """How the next run reaches Krönika: arguments and environment of `tumult run`."""
        return sending(self.kronika)

    async def _record_arrival(self, record: dict, sent: Sending) -> None:
        """Ask Krönika for the run once Tumult ended, and keep the answer.

        The record gets `kronika`: `saved` with the `url` of the run, or the
        `reason` it is not there. A lab alone records nothing.
        """
        if self.kronika is None:
            return
        result = await asyncio.to_thread(
            arrival,
            self.kronika,
            self.journal_path(record["id"]),
            self.data_dir / record["id"] / LOG_NAME,
            sent.refusal,
        )
        record["kronika"] = result
        message = (
            result["message"]
            if result["saved"]
            else "Not saved in Krönika: " + result["reason"]
        )
        self._event(record, message)

    async def _check_slo(self, record: dict) -> None:
        """Check the run against the SLO file of the lab target with
        `tumult slo check`, and keep the result on the record as `slo_check`.

        A lab with no SLO file, or a run that left no journal, checks
        nothing. A check that does not run says why on the record; it never
        stops the run.
        """
        journal = self.journal_path(record["id"])
        if self.slo is None or journal is None:
            return
        check = await run_check(
            self.tumult_bin, self.slo, journal, self.data_dir / record["id"]
        )
        record["slo_check"] = check
        self._event(record, "tumult slo check: " + check["words"])

    async def _call_hooks(
        self, record: dict, hooks: Sequence[Hook], when: Literal["before", "after"]
    ) -> None:
        """Call each hook in turn, and keep each answer as an event of the run.

        A `before` hook that fails raises HookError at once, so the hooks
        after it do not run. Each `after` hook puts back a part of the
        targets, so all of them run, and HookError then names each one that
        failed. A lab calls the `before` hooks before Tumult starts and the
        `after` hooks once Tumult ended, also after a failure, a stop or the
        time limit, so the targets end as the lesson left them.
        """
        moment = "Before" if when == "before" else "After"
        failed: list[HookError] = []
        for hook in hooks:
            target = self.targets[hook.target]
            try:
                status = await asyncio.to_thread(call_hook, target, hook)
            except HookError as error:
                self._event(record, f"{moment} the run: {error}.")
                if when == "before":
                    raise HookError(f"{moment} the run, {error}.") from error
                failed.append(error)
                continue
            self._event(
                record,
                f"{moment} the run: {hook.target} answered {hook.call} "
                f"with HTTP {status}.",
            )
        if failed:
            said = ", and ".join(str(error) for error in failed)
            raise HookError(f"{moment} the run, {said}.") from failed[0]

    async def _run_tumult(
        self,
        arguments: list[str],
        *,
        cwd: Path,
        env: dict[str, str],
        timeout_s: float,
    ) -> asyncio.subprocess.Process:
        """Run Tumult in its own process group, logged to a private file.

        Raises TimeoutError after `timeout_s`, the time limit of the lesson,
        with a message that names it; the caller then terminates Tumult.
        A stop that lands while the process starts still gets its handle, so
        the process group can be signalled. A run first gets the tool policy
        of its HOME (`_allow_the_targets`).
        """
        if arguments[:1] and arguments[0] in RUNS and "HOME" in env:
            await self._allow_the_targets(Path(env["HOME"]))
        with (cwd / LOG_NAME).open("wb") as log:
            os.chmod(cwd / LOG_NAME, 0o600)
            launch = asyncio.create_task(
                asyncio.create_subprocess_exec(
                    self.tumult_bin,
                    *arguments,
                    stdout=log,
                    stderr=log,
                    cwd=cwd,
                    env=env,
                    start_new_session=True,
                )
            )
            try:
                self._process = await asyncio.shield(launch)
            except asyncio.CancelledError:
                self._process = await launch
                raise
            try:
                await asyncio.wait_for(self._process.wait(), timeout_s)
            except TimeoutError as error:
                raise TimeoutError(
                    f"The run took longer than the {timeout_s:g} s its lesson "
                    "allows, so the lab stopped Tumult."
                ) from error
        return self._process

    async def _allow_the_targets(self, home: Path) -> None:
        """Write `.tumult/tools.toon` in `home` with each target of the lab,
        while the system has no tool policy. When it has one, the lab may
        not write it: Tumult says whether it lists each target. Raises
        PolicyNotWritten when a target is not allowed, so the run does not
        start."""
        hosts = sorted({target_host(target.url) for target in self.targets.values()})
        if not hosts:
            return
        if self.system_policy.exists():
            for host in hosts:
                code, why = await self._tumult_tools(home, "check-host", host)
                if code != 0:
                    raise PolicyNotWritten(
                        f"The system tool policy does not let the run call the "
                        f"target {host} ({why}). An admin adds it with: tumult "
                        f"tools allow-host {host} --policy {self.system_policy}"
                    )
            return
        policy = home / ".tumult" / "tools.toon"
        for host in hosts:
            code, why = await self._tumult_tools(
                home, "allow-host", host, "--policy", str(policy)
            )
            if code != 0:
                raise PolicyNotWritten(
                    f"Tumult did not let the run call the target {host}: {why}"
                )

    async def _tumult_tools(self, home: Path, *arguments: str) -> tuple[int, str]:
        """Run `tumult tools` with `arguments` for the run of `home`: its
        exit code, and the last line it said, or why there is none."""
        process = await asyncio.create_subprocess_exec(
            self.tumult_bin,
            "tools",
            *arguments,
            stdout=asyncio.subprocess.DEVNULL,
            stderr=asyncio.subprocess.PIPE,
            cwd=home,
            env={"PATH": os.defpath, "HOME": str(home), "NO_COLOR": "1"},
        )
        try:
            _, said = await asyncio.wait_for(process.communicate(), POLICY_TIMEOUT_S)
        except TimeoutError:
            process.kill()
            await process.wait()
            return 1, "it took too long"
        lines = said.decode(errors="replace").strip().splitlines()
        return process.returncode or 0, lines[-1] if lines else "no reason given"

    async def _terminate(self) -> None:
        """Send SIGINT to the process group, then SIGKILL after a grace period."""
        process = self._process
        if process is None or process.returncode is not None:
            return
        try:
            os.killpg(process.pid, signal.SIGINT)
        except ProcessLookupError:
            return
        try:
            await asyncio.wait_for(process.wait(), STOP_GRACE_S)
        except TimeoutError:
            try:
                os.killpg(process.pid, signal.SIGKILL)
            except ProcessLookupError:
                LOGGER.debug("Experiment exited before escalation")
            await process.wait()

    def _judge_estimate(self, record: dict) -> None:
        """Keep on the record how Tumult judged the prediction of the run.

        The journal holds the estimate of the run and its judgement. A run
        with no prediction, or that left no journal, keeps what it has.
        """
        path = self.journal_path(record["id"])
        if not record.get("estimate") or path is None:
            return
        try:
            judged = journal_estimate(path)
        except JournalError as error:
            LOGGER.warning(
                "The estimate of run %s is not judged: %s", record["id"], error
            )
            return
        if judged is not None:
            record["estimate"] = judged

    def _finish(self, record: dict, outcome: str) -> None:
        """Save the final status after cleanup and free the slot for a new run."""
        try:
            self._refresh(record)
            self._judge_estimate(record)
            if record["status"] == "failed":
                outcome = "failed"
            record.update(
                status=outcome,
                phase="complete" if outcome == "completed" else outcome,
            )
            record["finished_at"] = now()
            self._save(record)
        finally:
            self.active_run_id = None
            self._process = None
            self.slot.release()

    async def stop(self, run_id: str) -> dict | None:
        if run_id not in self._records:
            return None
        if run_id == self.active_run_id and self._task:
            if (
                self._records[run_id]["status"] == "running"
                and not self._task.cancelling()
            ):
                self._task.cancel()
            await asyncio.shield(self._task)
        return await self.get(run_id)

    async def close(self) -> None:
        if self.active_run_id:
            await self.stop(self.active_run_id)

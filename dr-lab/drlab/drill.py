"""Lesson 6 of the DR lab, a drill by hand.

Many DR tests in real firms are done by people: a person restores, a
person checks, and another person signs the record off. The lesson does
that with the backup the lessons before it made:

1. The learner restores the last backup into a check database, such as
   orders_check, with one button of the page. The lab runs that one step
   and nothing else (dr_activity.py restore-check): the restore of the
   Postgres plugin, then a count of the orders. The orders database stays
   as it is. The clock of the lab gives the times.
2. The learner records the drill in Krönika: a manual record of type
   restore, in the environment lab, with the planned and the actual RTO,
   the data checked, the steps with their times, the people and an action.
   The lab enters it and submits it with the token of the user learner,
   so the record names learner as the one who entered it.
3. The user reviewer, an approver of the environment lab, verifies the
   record in Krönika. The lab holds no credential of reviewer, and Krönika
   refuses a sign-off by the user who entered the record, so the sign-off
   stays with a second user. In the lab one person plays both, and the
   page says so.
4. The lab reads the record again: verified, its seal and audit trail
   checked, and listed on the DR page of the orders app. Then the
   questions of the lesson open.

A restore into a check database loses nothing, so the record holds no RPO.
The age of the newest order of the backup says what a real restore of it
would lose: the step that counts the orders says it.

The drill keeps its state in drill.json in the data folder of the lab: the
last restore, the record of that restore, and the records the reviewer
verified. A new restore starts a new drill.

The settings come from the environment, beside those of labkit.kronika:

    LAB_LEARNER_TOKEN_FILE  the file that holds the token of learner, which
                            the service lab-setup writes
"""

import asyncio
import json
import logging
import os
from collections.abc import Mapping, Sequence
from dataclasses import dataclass
from pathlib import Path
from typing import Annotated, Any, Protocol
from urllib.error import HTTPError, URLError
from urllib.parse import quote
from urllib.request import Request

from pydantic import (
    BaseModel,
    ConfigDict,
    Field,
    StrictBool,
    StrictInt,
    StringConstraints,
    field_validator,
)

from labkit.access import Payload
from labkit.kronika import OPENER, TOKEN_PREFIX, Kronika
from labkit.manifest import Lesson, Manifest
from labkit.progress import LessonBook, LessonLocked, Runs
from labkit.runs import atomic_json

LOGGER = logging.getLogger(__name__)
STATE_NAME = "drill.json"
TIMEOUT_S = 10
# The database the orders app writes to. A drill never restores into it.
LIVE_DATABASE = "orders"
TARGET_SYSTEM = "dr-orders"
ENVIRONMENT = "lab"
EXERCISE_TYPE = "restore"
LEARNER = "learner"
REVIEWER = "reviewer"
RECORDS = "/api/manual/experiments"
DR_TESTS = "/api/dr?target=dr-orders&environment=lab"
# The pages of Krönika for the learner and for the reviewer.
RECORD_PAGE = "/manual?tab=records&record="
REVIEW_PAGE = "/manual?tab=queue&record="
# The statuses a record keeps once Krönika decided, and the one the lab
# gives a record Krönika no longer has.
FINAL = ("verified", "rejected")
LOST = "lost"
ATTESTATION = (
    "I did this drill by hand in the DR lab. The times are the times of the "
    "lab clock."
)
WAITS = (
    "Your record of the drill is not verified yet. Ask the reviewer to verify "
    "it in Krönika, then answer."
)
NO_TOKEN = "Run make demo again: the service lab-setup writes the token of learner."

DatabaseName = Annotated[
    str, StringConstraints(strict=True, pattern=r"^[a-z_][a-z0-9_]{0,62}$")
]
RequirementId = Annotated[
    str,
    StringConstraints(strict=True, pattern=r"^[a-z0-9]+(?:\.[a-z0-9_]+){1,4}$"),
]
ScenarioId = Annotated[str, StringConstraints(strict=True, pattern=r"^[a-z_]{1,40}$")]


class Drill(BaseModel):
    """A drill by hand: the learner restores the last backup into a check
    database, records what they did, and another user verifies the record."""

    model_config = ConfigDict(extra="forbid", frozen=True)

    database: DatabaseName = Field(
        description="The check database the last backup is restored into. "
        "Never orders, the database of the orders app."
    )
    rto_target_s: StrictInt = Field(
        ge=1, le=3600, description="The planned RTO of the drill, in seconds."
    )
    cites: list[RequirementId] = Field(
        min_length=1,
        description="The DORA requirements the record of the drill cites, by "
        "their id in the registry, such as dora.art12.2.",
    )
    scenarios: list[ScenarioId] = Field(
        default_factory=list,
        description="The plan scenarios of RTS 2024/1774 the drill tests, such "
        "as backup_restore.",
    )

    @field_validator("database")
    @classmethod
    def _a_check_database(cls, database: str) -> str:
        if database == LIVE_DATABASE:
            raise ValueError(
                "the drill restores into a check database, never into orders"
            )
        return database


class RecordForm(Payload):
    """What the learner sets in the record of a drill. The times, the count
    and the people come from the lab."""

    rto_target_s: StrictInt = Field(ge=1, le=3600)
    data_verified: StrictBool
    findings: str = Field("", max_length=1000)
    action: str = Field("", max_length=200)


class DrillError(RuntimeError):
    """A step of the drill the learner cannot take now: the message says
    what to do."""


class KronikaError(DrillError):
    """Krönika did not take a call of the drill: the message says why."""


def refusal(step: str, status: int, answer: Mapping[str, Any]) -> str:
    reason = answer.get("error") or "no reason given"
    return f"Krönika refused to {step}: HTTP {status}: {reason}"


@dataclass(frozen=True)
class LearnerKronika:
    """Krönika as the user learner reaches it, with the token of learner."""

    url: str
    token_file: Path | None
    public_url: str

    @classmethod
    def from_env(
        cls, kronika: Kronika | None, environ: Mapping[str, str] | None = None
    ) -> "LearnerKronika | None":
        """The Krönika of the stack, or None for a lab alone."""
        if kronika is None:
            return None
        values = os.environ if environ is None else environ
        token_file = values.get("LAB_LEARNER_TOKEN_FILE", "").strip()
        return cls(
            kronika.url, Path(token_file) if token_file else None, kronika.public_url
        )

    def token(self) -> str:
        """The token of learner; a KronikaError that says how to get one."""
        if self.token_file is None:
            raise KronikaError(f"The lab has no token of learner. {NO_TOKEN}")
        try:
            token = self.token_file.read_text(encoding="utf-8").strip()
        except (OSError, UnicodeError):
            raise KronikaError(
                f"The lab cannot read the token of learner at {self.token_file}. "
                f"{NO_TOKEN}"
            ) from None
        if not token.startswith(TOKEN_PREFIX):
            raise KronikaError(
                f"The file {self.token_file} holds no token of learner. {NO_TOKEN}"
            )
        return token

    def call(
        self, method: str, path: str, body: Any = None
    ) -> tuple[int, dict[str, Any]]:
        """The status and the JSON object of a call as learner; a
        KronikaError when Krönika does not answer."""
        request = Request(
            self.url + path,
            data=None if body is None else json.dumps(body).encode(),
            headers={"Content-Type": "application/json"},
            method=method,
        )
        request.add_unredirected_header("Authorization", "Bearer " + self.token())
        try:
            # The address is the daemon of the stack, set by the compose file.
            with OPENER.open(request, timeout=TIMEOUT_S) as response:  # nosec B310
                status, data = int(response.status), response.read()
        except HTTPError as error:
            status, data = error.code, error.read()
        except (URLError, OSError) as error:
            reason = getattr(error, "reason", error)
            raise KronikaError(
                f"Krönika did not answer at {self.url} ({reason}). Start the "
                "demo stack with make demo."
            ) from None
        try:
            answer = json.loads(data or b"{}")
        except ValueError:
            answer = {}
        return status, answer if isinstance(answer, dict) else {}


def _seconds(start_ns: int, end_ns: int) -> float:
    return round((end_ns - start_ns) / 1e9, 3)


def restore_view(result: Mapping[str, Any], rto_target_s: int) -> dict[str, Any]:
    """A restore of `dr_activity.py restore-check` as the drill keeps it:
    the times of the lab clock, the count, and the RTO they make."""
    restore, check = result["restore"], result["check"]
    rto = _seconds(restore["started_at_ns"], check["ended_at_ns"])
    return {
        "backup": result["backup"],
        "database": result["database"],
        "orders": check["orders"],
        "newest_order_at": check["newest_order_at"],
        "restore_started_at_ns": restore["started_at_ns"],
        "restore_ended_at_ns": restore["ended_at_ns"],
        "check_started_at_ns": check["started_at_ns"],
        "check_ended_at_ns": check["ended_at_ns"],
        "restore_s": _seconds(restore["started_at_ns"], restore["ended_at_ns"]),
        "check_s": _seconds(check["started_at_ns"], check["ended_at_ns"]),
        "rto_s": rto,
        "met": rto <= rto_target_s,
    }


def _counted(restore: Mapping[str, Any]) -> str:
    newest = restore["newest_order_at"]
    if newest is None:
        return f"{restore['orders']} orders."
    return f"{restore['orders']} orders. The newest was written at {newest}."


def record_payload(
    drill: Drill, restore: Mapping[str, Any], form: RecordForm
) -> dict[str, Any]:
    """The manual record of a drill, as the API of Krönika takes it."""
    rto = restore["rto_s"]
    passed = form.data_verified and rto <= form.rto_target_s
    database = drill.database
    findings = form.findings.strip() or (
        f"The last backup restored into {database} in {rto:g} s, against a "
        f"planned RTO of {form.rto_target_s} s. {_counted(restore)} A real "
        "restore of this backup loses the orders written after it."
    )
    action = form.action.strip()
    return {
        "experiment_name": f"lab dr drill: restore the last backup into {database}",
        "exercise_type": EXERCISE_TYPE,
        "executed_at_ns": restore["restore_started_at_ns"],
        "hypothesis": (
            f"The last backup of the orders database restores into {database}, "
            f"and its orders can be read, within {form.rto_target_s} s."
        ),
        "method": (
            "By hand in the DR lab: restore the last backup into the check "
            f"database {database} on lab-pg-primary, then count the orders it "
            "holds. The orders database stays as it is."
        ),
        "outcome_status": "passed" if passed else "failed",
        "hypothesis_met": passed,
        "findings": findings,
        "target_system": TARGET_SYSTEM,
        "target_environment": ENVIRONMENT,
        "recovery_time_s": rto,
        "duration_s": rto,
        "attestation": ATTESTATION,
        "framework_refs": list(drill.cites),
        "rto_target_s": form.rto_target_s,
        "data_verified": form.data_verified,
        "participants": [
            {"name": LEARNER, "role": "Restored the backup and recorded the drill"},
            {"name": REVIEWER, "role": "Verifies the record"},
        ],
        "steps": [
            {
                "title": f"Restore the last backup into {database}",
                "actor": LEARNER,
                "started_at_ns": restore["restore_started_at_ns"],
                "ended_at_ns": restore["restore_ended_at_ns"],
                "result": "done",
                "note": f"From {Path(restore['backup']).name}.",
            },
            {
                "title": f"Count the orders of {database}",
                "actor": LEARNER,
                "started_at_ns": restore["check_started_at_ns"],
                "ended_at_ns": restore["check_ended_at_ns"],
                "result": "done",
                "note": _counted(restore),
            },
        ],
        "actions": [{"title": action, "owner": LEARNER}] if action else [],
        "scenarios": list(drill.scenarios),
    }


def _empty() -> dict[str, Any]:
    return {"restore": None, "record": None, "verified": []}


class ManualDrill:
    """The drill by hand of a lesson: its state on the data volume, its
    record in Krönika, and the next step of the learner."""

    # What the questions of the lesson say while the record waits.
    waits = WAITS

    def __init__(
        self,
        lesson: Lesson,
        drill: Drill,
        data_dir: Path,
        learner: LearnerKronika | None,
        auditor: str | None = None,
    ) -> None:
        self.lesson = lesson
        self.drill = drill
        self.learner = learner
        self.auditor = auditor
        self.path = Path(data_dir) / STATE_NAME
        self._state = self._load()

    def _load(self) -> dict[str, Any]:
        try:
            saved = json.loads(self.path.read_text(encoding="utf-8"))
        except FileNotFoundError:
            return _empty()
        except (OSError, ValueError) as error:
            LOGGER.warning("The state of the drill the lab cannot use: %s", error)
            return _empty()
        if not isinstance(saved, dict) or set(saved) != set(_empty()):
            LOGGER.warning(
                "The state of the drill the lab cannot use: %s holds no drill",
                self.path.name,
            )
            return _empty()
        return saved

    def _save(self) -> None:
        atomic_json(self.path, self._state)

    @property
    def tried(self) -> bool:
        """Whether the learner restored the backup in a drill."""
        return self._state["restore"] is not None

    @property
    def verified(self) -> bool:
        """Whether the reviewer verified a record of a drill of the learner."""
        return bool(self._state["verified"])

    @property
    def ready(self) -> bool:
        """Whether the questions open: once a record is verified."""
        return self.verified

    def restored(self, result: Mapping[str, Any]) -> None:
        """Keep a restore of the learner: a new drill, with no record yet."""
        self._state["restore"] = restore_view(result, self.drill.rto_target_s)
        self._state["record"] = None
        self._save()

    def _learner(self) -> LearnerKronika:
        if self.learner is None:
            raise DrillError(
                "The record of a drill goes to Krönika. Start the demo stack "
                "with make demo, then record the drill."
            )
        return self.learner

    async def record(self, form: RecordForm) -> None:
        """Enter the record of the last restore in Krönika as learner, and
        submit it for the reviewer."""
        restore = self._state["restore"]
        if restore is None:
            raise DrillError(
                "Restore the last backup first: the record holds the times of "
                "the restore."
            )
        record = self._state["record"]
        if record is not None and record["status"] != "draft":
            raise DrillError(
                "This restore has its record already. To record another drill, "
                "restore the backup again."
            )
        learner = self._learner()
        if record is None:
            payload = record_payload(self.drill, restore, form)
            status, answer = await asyncio.to_thread(
                learner.call, "POST", RECORDS, payload
            )
            if status != 201 or not isinstance(answer.get("id"), str):
                raise KronikaError(refusal("enter the record", status, answer))
            record = {"id": answer["id"], "status": "draft"}
            self._state["record"] = record
            self._save()
        path = f"{RECORDS}/{quote(record['id'], safe='')}/submit"
        status, answer = await asyncio.to_thread(learner.call, "POST", path, {})
        if status != 200:
            raise KronikaError(
                refusal("submit the record", status, answer)
                + ". Krönika keeps the draft: select Record and submit again."
            )
        record["status"] = "submitted"
        self._save()

    async def view(self) -> dict[str, Any]:
        """The drill as the page shows it. A record that waits for the
        reviewer is read again in Krönika first."""
        problem = None
        try:
            await self._refresh()
        except KronikaError as error:
            LOGGER.warning("The drill could not read its record: %s", error)
            problem = str(error)
        record = self._state["record"]
        public = self.learner.public_url if self.learner else None
        shown = None
        if record is not None:
            shown = dict(record)
            shown["url"] = (
                f"{public}{RECORD_PAGE}{quote(record['id'])}" if public else None
            )
            shown["review_url"] = (
                f"{public}{REVIEW_PAGE}{quote(record['id'])}" if public else None
            )
        verified = record is not None and record["status"] == "verified"
        return {
            "lesson": self.lesson.id,
            "database": self.drill.database,
            "rto_target_s": self.drill.rto_target_s,
            "kronika": self.learner is not None,
            "restore": self._state["restore"],
            "record": shown,
            "step": self._step(),
            "auditor": self.auditor if verified else None,
            "problem": problem,
        }

    def _step(self) -> str:
        """The one next step: restore, record, review, answer, or again."""
        record = self._state["record"]
        if self._state["restore"] is None:
            return "restore"
        if record is None or record["status"] == "draft":
            return "record"
        if record["status"] == "submitted":
            return "review"
        if record["status"] == "verified":
            return "answer"
        return "again"

    async def _refresh(self) -> None:
        """Read the record again while Krönika may still change it: until
        the reviewer decided, and a verified record until it is sealed and
        listed on the DR page."""
        record = self._state["record"]
        if record is None or self.learner is None or record["status"] == "draft":
            return
        if record["status"] == LOST or record.get("settled"):
            return
        learner = self.learner
        path = f"{RECORDS}/{quote(record['id'], safe='')}"
        status, detail = await asyncio.to_thread(learner.call, "GET", path)
        if status == 404:
            record["status"] = LOST
            self._save()
            return
        if status != 200:
            raise KronikaError(refusal("read the record", status, detail))
        experiment = detail.get("experiment") or {}
        record["status"] = experiment.get("status", record["status"])
        record["entered_by"] = experiment.get("entered_by")
        record["reviewed_by"] = experiment.get("reviewed_by")
        notes = [s.get("note") for s in detail.get("signoffs") or [] if s.get("note")]
        record["note"] = notes[-1] if notes else None
        if record["status"] == "verified":
            await self._settle(learner, record, path)
        else:
            record["settled"] = record["status"] in FINAL
        self._save()

    async def _settle(
        self, learner: LearnerKronika, record: dict[str, Any], path: str
    ) -> None:
        """For a verified record: whether its seal and audit trail check out,
        and whether the DR page of the orders app lists it."""
        if record["id"] not in self._state["verified"]:
            self._state["verified"].append(record["id"])
        status, audit = await asyncio.to_thread(
            learner.call, "GET", path + "/audit/verify"
        )
        record["sealed"] = status == 200 and audit.get("ok") is True
        status, view = await asyncio.to_thread(learner.call, "GET", DR_TESTS)
        tests = view.get("tests") if status == 200 else None
        record["listed"] = any(
            isinstance(test, dict) and test.get("evidence_id") == record["id"]
            for test in tests or []
        )
        record["settled"] = record["sealed"] and record["listed"]


class HandsOn(Protocol):
    """The work of a lesson with no run that its questions wait for, such
    as the drill by hand or the plan of a fix (drlab.plan)."""

    lesson: Lesson
    # What the questions say while they wait.
    waits: str

    @property
    def tried(self) -> bool: ...

    @property
    def ready(self) -> bool: ...


class DrillBook[L: Lesson](LessonBook[L]):
    """The lessons of the lab, where a lesson with no run is tried once the
    learner started its work, such as a restore of the drill, and its
    questions open once the work is ready, such as a verified record."""

    def __init__(
        self, manifest: Manifest[L], data_dir: Path, work: Sequence[HandsOn] = ()
    ) -> None:
        super().__init__(manifest, data_dir)
        self.work = {item.lesson.id: item for item in work}

    def progress(self, runs: Runs) -> dict[str, dict[str, Any]]:
        result = super().progress(runs)
        for lesson_id, item in self.work.items():
            state = result[lesson_id]
            if state["state"] == "new" and item.tried:
                state["state"] = "tried"
        return result

    def answer(
        self, lesson_id: str, chosen: Mapping[str, int], runs: Runs
    ) -> dict[str, Any]:
        item = self.work.get(lesson_id)
        if item is not None:
            self.open_lesson(lesson_id, runs)
            if not item.ready:
                raise LessonLocked(item.waits)
        return super().answer(lesson_id, chosen, runs)

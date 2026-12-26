"""The DR lab: each lesson breaks the orders database or a server of the lab
pair and recovers it, and Tumult measures the RTO and the RPO.

A lesson checks that the orders app takes orders (and calls its `before`
hooks on the pair), runs its experiment with `tumult run`, and is judged on
the journal of the run: the RTO and the RPO it measured, the state of each
objective, and the checks of the lesson (labkit.journal). The learner
predicts the result when the run starts; the run keeps the prediction, and
once the journal is read, the answer and why.

The experiments name the orders app, the control programs of the pair, the
ledger of the markers and the backup as `${orders}`, `${pg_primary}`,
`${pg_standby}`, `${ledger}` and `${backup}`; the lab fills them in for
each run. The
backup is one file the lessons share, so the lab keeps one at most. The
plugin and psql log in as the superuser postgres with the password of the
environment of the run, so the experiment and its journal never hold it.
The same goes for the control token of the pair: the steps that stop or
pause a server read it, and the address of each control program, from the
environment of the run.

A lesson may lose the database. A run that did not complete (a stop, a
failure, the time limit) therefore ends with a check: when the database
lost its table orders, the lab restores the last backup, so the next
lesson finds the orders app taking orders. A lesson that moves the primary
role to the standby has `before` and `after` hooks that reset the pair as
Reset does; when one of them fails, the lab checks nothing and says to
reset the lab. In the demo stack each run goes to Krönika
(labkit.kronika); alone, it keeps `--no-ingest`.
"""

import asyncio
import json
import logging
import os
import re
import sys
import time
from collections.abc import Callable, Collection, Mapping, Sequence
from pathlib import Path
from typing import Any, Self
from urllib.error import HTTPError, URLError
from urllib.parse import urlsplit
from urllib.request import Request

from pydantic import Field, model_validator

from drlab.drill import (
    Drill,
    DrillBook,
    DrillError,
    LearnerKronika,
    ManualDrill,
    RecordForm,
)
from drlab.plan import FixPlan, PlanForm, PlannedFix
from labkit import journal_reader
from labkit.hooks import HookError, Target
from labkit.journal import JournalError, check_results, journal_facts
from labkit.kronika import OPENER, Kronika, Sending
from labkit.manifest import (
    Hook,
    Lesson,
    Manifest,
    ManifestError,
    Problem,
    Question,
    Sentence,
    load_manifest,
)
from labkit.progress import LessonBook
from labkit.runs import EXPERIMENT_NAME, JOURNAL_NAME, RunLifecycle, RunSlot
from labkit.slo import check_facts

LOGGER = logging.getLogger(__name__)
LESSONS = Path(__file__).with_name("lessons.json")
HELPER = Path(__file__).with_name("dr_activity.py")
# The one SLO file of the orders app. Each run is checked against it with
# tumult slo check.
SLO_FILE = Path(__file__).with_name("slos") / "orders.slo.yaml"
NAME = "DR lab"
PRIMARY = "lab-pg-primary"
STANDBY = "lab-pg-standby"
ORDERS = "dr-orders"
# The systems a DR lesson may test, and the targets whose control program
# a hook may call.
DR_SYSTEMS = (ORDERS, PRIMARY, STANDBY)
PAIR = (PRIMARY, STANDBY)
# The values the lab fills in for each run.
PLACEHOLDERS = ("orders", "pg_primary", "pg_standby", "ledger", "backup")
LOOPBACK = frozenset({"localhost", "127.0.0.1", "::1"})
LEDGER_NAME = "orders.ledger"
BACKUP = Path("backups") / "orders.dump"
HEALTH_TIMEOUT_S = 3
# How long a run waits for the orders app to take orders before it starts.
ORDERS_WAIT_S = 30.0
ORDERS_POLL_S = 0.5
# The check after a run that did not complete: a restore may take a while.
REPAIR_TIMEOUT_S = 180
# The DR page of Krönika for the orders app of the lab.
DR_PAGE = "/dr?target=dr-orders&environment=lab"
STATUS_FIELDS = ("state", "takes_writes", "replication", "busy", "last_error")
RECOVERY_FIELDS = ("rto_target_s", "rto_measured_s", "rpo_target_s", "rpo_measured_s")
RESET_HINT = (
    "Press Reset the lab, or run make lab-reset LAB=dr, then run the lesson again."
)
# Why a run failed that was cancelled after Tumult ended.
CUT_SHORT = "The lab stopped before it put the pair back."
# A value of the lab in an experiment, and the quote that opens a string
# when the value starts one, such as "${orders}/health". Any other $, such
# as the end of a regex, is text.
VALUE = re.compile(r"(\"?)\$\{(\w+)\}")
# How long the restore of a drill by hand may take, with its count.
DRILL_TIMEOUT_S = 150
# The restore of a drill found no backup (dr_activity.py restore-check).
NO_BACKUP = 3
DRILL_HINT = "Press Reset the lab, or run make lab-reset LAB=dr, then restore again."


def fill_values(text: str, values: Mapping[str, str]) -> str:
    """The experiment with each `${name}` as the quoted TOON string of its
    value, and a `${name}` that opens a quoted string as its escaped text in
    that string; a ValueError names a value the lab does not fill in."""

    def value(found: re.Match[str]) -> str:
        quote, name = found[1], found[2]
        if name not in values:
            raise ValueError(
                f"The experiment names ${{{name}}}, a value the DR lab does "
                "not fill in."
            )
        quoted = json.dumps(values[name])
        return quoted[:-1] if quote else quoted

    return VALUE.sub(value, text)


def _dr_problem(experiment: dict[str, Any]) -> str | None:
    """Why the experiment is not one this lab runs; None when it is."""
    target = experiment.get("target") or {}
    rto = experiment.get("rto_target_s")
    if (
        experiment.get("kind") != "dr"
        or target.get("system") not in DR_SYSTEMS
        or isinstance(rto, bool)
        or not isinstance(rto, (int, float))
    ):
        return (
            "tests the DR pair: kind dr, a target.system of "
            f"{', '.join(DR_SYSTEMS[:-1])} or {DR_SYSTEMS[-1]}, and an rto_target_s"
        )
    return None


def _experiment(lesson: Lesson) -> dict[str, Any]:
    return journal_reader.read_toon(lesson.experiment_file.read_text())


class DrLesson(Lesson):
    """A lesson of the DR lab: a run with a prediction first, or a lesson
    with no run (`kind: read`): a drill by hand, or the plan of a fix."""

    predict: Question | None = Field(
        None,
        description="What the learner predicts before the run ends, with the "
        "right choice and why. Every run lesson has one.",
    )
    auditor: Sentence | None = Field(
        None,
        description="What an auditor reads from a run of the lesson, from "
        "the record of a drill, or from the evidence of the lessons. The "
        "learner sees it once the journal of the run is read, once the record "
        "is verified, or once the plan is made.",
    )
    drill: Drill | None = Field(
        None, description="The drill by hand of a lesson with no run."
    )
    plan: FixPlan | None = Field(
        None,
        description="The plan of a fix of a lesson with no run: a new test of "
        "the target an earlier lesson missed, by a due date.",
    )

    @model_validator(mode="after")
    def _a_lesson_of_the_lab(self) -> Self:
        if self.kind == "read":
            if self.drill is None and self.plan is None:
                raise Problem(
                    "drill",
                    "a lesson of this lab with no run is a drill by hand or the "
                    "plan of a fix: it needs a drill or a plan",
                )
            if self.drill is not None and self.plan is not None:
                raise Problem(
                    "plan",
                    "a lesson with no run has a drill by hand or the plan of a "
                    "fix, not both",
                )
            if self.predict is not None:
                raise Problem(
                    "predict",
                    "a lesson with no run asks no prediction: its questions come "
                    "after it",
                )
            return self
        if self.drill is not None:
            raise Problem("drill", "a run lesson runs Tumult: it has no drill by hand")
        if self.plan is not None:
            raise Problem("plan", "a run lesson runs Tumult: it has no plan of a fix")
        if self.predict is None:
            raise Problem(
                "predict", "a run lesson asks for a prediction before its run"
            )
        problem = _dr_problem(_experiment(self))
        if problem:
            raise Problem("experiment", f"a run lesson of this lab {problem}")
        return self

    @property
    def question(self) -> Question:
        """The prediction of a run lesson; a ValueError for a lesson with no run."""
        if self.predict is None:
            raise ValueError(
                f"{self.title} runs nothing, so there is nothing to predict"
            )
        return self.predict


def _fix_problem(
    lessons: Sequence[DrLesson], lesson: DrLesson, fixes: str
) -> str | None:
    """Why a plan of `lesson` cannot fix the run of the lesson `fixes`; None
    when it can: a run lesson before it."""
    fixed = next((item for item in lessons if item.id == fixes), None)
    if fixed is None:
        return f"there is no lesson {fixes}"
    if fixed.kind != "run":
        return (
            f"{fixes} runs no experiment: a plan fixes what the run of a lesson "
            "before it missed"
        )
    if fixed.order >= lesson.order:
        return f"{fixes} comes after this lesson: a plan fixes a lesson before it"
    return None


def load_lessons(
    path: Path = LESSONS, targets: Collection[str] = PAIR
) -> Manifest[DrLesson]:
    """The lessons of the lab; a ManifestError names each broken field. A
    plan of a fix must fix the run of a lesson before it."""
    manifest = load_manifest(path, Manifest[DrLesson], targets=targets)
    lessons = manifest.lessons
    # The manifest keeps the lessons in their order; a field names the
    # place of the lesson in the file.
    written = json.loads(path.read_text(encoding="utf-8"))["lessons"]
    place = {item["id"]: index for index, item in enumerate(written)}
    problems = [
        (f"lessons[{place[lesson.id]}].plan.fixes", problem)
        for lesson in lessons
        if lesson.plan is not None
        and (problem := _fix_problem(lessons, lesson, lesson.plan.fixes))
    ]
    if problems:
        raise ManifestError(path, problems)
    return manifest


def _manual_drill(
    manifest: Manifest[DrLesson], data_dir: Path, learner: LearnerKronika | None
) -> ManualDrill | None:
    """The drill by hand of the lessons, or None when they have none."""
    for lesson in manifest.lessons:
        if lesson.drill is not None:
            return ManualDrill(lesson, lesson.drill, data_dir, learner, lesson.auditor)
    return None


def _planned_fix(
    manifest: Manifest[DrLesson], data_dir: Path, learner: LearnerKronika | None
) -> PlannedFix | None:
    """The plan of a fix of the lessons, or None when they have none."""
    for lesson in manifest.lessons:
        if lesson.plan is not None:
            fixes = manifest.lesson(lesson.plan.fixes)
            return PlannedFix(
                lesson, lesson.plan, fixes, data_dir, learner, lesson.auditor
            )
    return None


def lesson_plan(lesson: DrLesson) -> dict[str, Any]:
    """What the run of a lesson tests: the system, the targets and the steps."""
    experiment = _experiment(lesson)
    return {
        "system": experiment["target"]["system"],
        "rto_target_s": experiment["rto_target_s"],
        "rpo_target_s": experiment.get("rpo_target_s"),
        "steps": [step["name"] for step in experiment.get("method") or []],
    }


def recovery_numbers(journal: dict[str, Any]) -> dict[str, Any] | None:
    """The RTO and the RPO of a journal: each target and what the run measured."""
    objectives = journal.get("objectives")
    if not isinstance(objectives, dict):
        return None
    return {name: objectives.get(name) for name in RECOVERY_FIELDS}


def objective_states(journal: dict[str, Any]) -> list[dict[str, Any]]:
    """Each objective the journal judged, with what the run measured."""
    verdicts = (journal.get("objectives") or {}).get("verdicts") or []
    return [
        {
            "id": row.get("nfr_id"),
            "metric": row.get("metric"),
            "operator": row.get("operator"),
            "threshold": row.get("threshold"),
            "observed": row.get("observed"),
            "state": row.get("state"),
            "recovered": row.get("recovered"),
        }
        for row in verdicts
    ]


def _seconds_from(start_ns: int, at_ns: int) -> float:
    return round((at_ns - start_ns) / 1e9, 1)


def timeline(journal: dict[str, Any]) -> list[dict[str, Any]]:
    """How the run measured its RTO, in seconds from its first step.

    Each step of the method has its `step` name and the seconds it `took`.
    The reads that start and stop the RTO clock have `read`: `down`, the
    first read of a probe that failed, and `up`, the first read that passed
    after it. A run that saw no outage, or did not recover, has only the
    reads it had. Empty when the journal ran no step.
    """
    steps = [
        step
        for step in journal.get("method_results") or []
        if isinstance(step, dict) and isinstance(step.get("started_at_ns"), int)
    ]
    if not steps:
        return []
    start = min(step["started_at_ns"] for step in steps)
    timed = [
        (
            step["started_at_ns"],
            {
                "at_s": _seconds_from(start, step["started_at_ns"]),
                "step": step.get("name"),
                "took_s": round((step.get("duration_ms") or 0) / 1000, 1),
            },
        )
        for step in steps
    ]
    post = journal.get("post_result") or {}
    for read, field in (("down", "outage_started_at_ns"), ("up", "recovered_at_ns")):
        at = post.get(field)
        if isinstance(at, int):
            timed.append((at, {"at_s": _seconds_from(start, at), "read": read}))
    return [row for _, row in sorted(timed, key=lambda item: item[0])]


def _is_number(value: object) -> bool:
    return isinstance(value, (int, float)) and not isinstance(value, bool)


def _missed(objective: dict[str, Any]) -> str:
    """One target the run missed, in plain words."""
    seen, target = objective.get("observed"), objective.get("threshold")
    if not (_is_number(seen) and _is_number(target)):
        name = {"rto": "RTO", "rpo": "RPO"}.get(str(objective.get("id")))
        return f"{name or objective.get('id')}: the target is breached."
    if objective.get("id") == "rpo":
        return (
            f"RPO: the run lost {seen:.1f} s of orders, and the target is {target:g} s."
        )
    if objective.get("id") != "rto":
        return f"{objective.get('id')}: Tumult measured {seen:g}, and the target is {target:g}."
    if objective.get("recovered") is False:
        return (
            "RTO: the orders app did not take orders again while Tumult watched. "
            f"It was down for at least {seen:.1f} s, and the target is {target:g} s."
        )
    return f"RTO: the orders app took no orders for {seen:.1f} s, and the target is {target:g} s."


def missed_targets(objectives: list[dict[str, Any]]) -> list[str]:
    """Each target the run missed, in plain words, from `objective_states`."""
    return [_missed(row) for row in objectives if row.get("state") == "breached"]


def pair_password(environ: Mapping[str, str]) -> str:
    """The password of the superuser of the pair, from the file of dr-setup.

    LAB_DR_PG_PASSWORD gives it directly, for a lab alone. A RuntimeError
    says how to get it.
    """
    given = environ.get("LAB_DR_PG_PASSWORD", "").strip()
    if given:
        return given
    path = Path(environ.get("LAB_DR_PG_PASSWORD_FILE", "/dr-secrets/postgres-password"))
    try:
        password = path.read_text(encoding="utf-8").strip()
    except OSError:
        password = ""
    if not password:
        raise RuntimeError(
            f"The DR lab has no password of the pair at {path}. "
            "Run make demo again: dr-setup writes it."
        )
    return password


def _target_url(url: str, hosts: Collection[str], setting: str, example: str) -> str:
    parts = urlsplit(url)
    if (
        parts.scheme != "http"
        or parts.hostname not in set(hosts) | LOOPBACK
        or parts.username
        or parts.path not in {"", "/"}
        or parts.query
        or parts.fragment
    ):
        raise ValueError(
            f"{setting} must be the address in the stack, such as {example}, "
            f"not {url!r}"
        )
    return url.rstrip("/")


def _answer(request: Request) -> tuple[int, dict[str, Any]]:
    """The HTTP status and the JSON object of an answer; a ValueError when
    the body is no JSON object."""
    try:
        # The address is a target of the lab, checked at start.
        with OPENER.open(request, timeout=HEALTH_TIMEOUT_S) as response:  # nosec B310
            status, body = int(response.status), response.read()
    except HTTPError as error:
        status, body = error.code, error.read()
    found = json.loads(body or b"{}")
    if not isinstance(found, dict):
        raise ValueError("the answer is not a JSON object")
    return status, found


def _no_answer(error: Exception) -> str:
    return f"no answer ({getattr(error, 'reason', error)})"


class DrLab(RunLifecycle):
    """Run the lessons of the DR lab against the pair, one at a time.

    `password` gives the password of the superuser of the pair when a run
    starts; it raises a RuntimeError that says what to do when there is none.
    `lessons` is the lesson manifest of the lab.
    """

    def __init__(
        self,
        data_dir: Path,
        orders_url: str,
        primary_url: str,
        standby_url: str,
        control_token: str,
        tumult_bin: str,
        *,
        password: Callable[[], str],
        slot: RunSlot | None = None,
        kronika: Kronika | None = None,
        orders_wait_s: float = ORDERS_WAIT_S,
        lessons: Path = LESSONS,
        learner: LearnerKronika | None = None,
    ) -> None:
        self.orders_url = _target_url(
            orders_url, {ORDERS}, "LAB_DR_ORDERS_URL", "http://dr-orders:8080"
        )
        pair = {
            PRIMARY: _target_url(
                primary_url,
                {PRIMARY},
                "LAB_PG_PRIMARY_URL",
                "http://lab-pg-primary:8008",
            ),
            STANDBY: _target_url(
                standby_url,
                {STANDBY},
                "LAB_PG_STANDBY_URL",
                "http://lab-pg-standby:8008",
            ),
        }
        self.control_token = control_token
        self.password = password
        self.orders_wait_s = orders_wait_s
        super().__init__(
            data_dir,
            tumult_bin,
            slot=slot,
            name=NAME,
            kronika=kronika,
            targets={name: Target(url, control_token) for name, url in pair.items()},
            slo=SLO_FILE,
        )
        self.backup_path = self.data_dir / BACKUP
        self.backup_path.parent.mkdir(mode=0o700, exist_ok=True)
        manifest = load_lessons(lessons)
        self.drill = _manual_drill(manifest, self.data_dir, learner)
        self.fix = _planned_fix(manifest, self.data_dir, learner)
        work = [item for item in (self.drill, self.fix) if item is not None]
        self.book: LessonBook[DrLesson] = DrillBook(manifest, self.data_dir, work)
        self.plans = {
            lesson.id: lesson_plan(lesson)
            for lesson in self.book.manifest.lessons
            if lesson.kind == "run"
        }

    def _lesson(self, lesson_id: str) -> DrLesson:
        lesson: DrLesson = self.book.manifest.lesson(lesson_id)
        return lesson

    def scenarios(self) -> list[dict[str, Any]]:
        """Each lesson with a run, its plan and its question, never its
        answer. The drill by hand has its own routes (drlab.drill)."""
        return [
            {
                "id": lesson.id,
                "title": lesson.title,
                "description": lesson.description,
                "teaches": lesson.teaches,
                **self.plans[lesson.id],
                "timeout_s": lesson.timeout_s,
                "predict": {
                    "prompt": lesson.question.prompt,
                    "choices": lesson.question.choices,
                },
                "dr_url": self.kronika.public_url + DR_PAGE if self.kronika else None,
            }
            for lesson in self.book.manifest.lessons
            if lesson.id in self.plans
        ]

    async def initialize(self) -> None:
        """Mark runs a restart cut short."""
        self._interrupt_unfinished(
            "The lab restarted before this run ended. No result is inferred.",
            "Interrupted by a restart of the lab. If the orders app takes no "
            "orders, press Reset the lab or run make lab-reset LAB=dr.",
        )

    def _server(self, name: str) -> dict[str, Any]:
        """What the control program of a server of the pair says of it."""
        request = Request(self.targets[name].url + "/status")
        request.add_unredirected_header("Authorization", "Bearer " + self.control_token)
        try:
            status, answer = _answer(request)
        except (URLError, OSError) as error:
            return {"state": "unknown", "error": _no_answer(error)}
        except ValueError as error:
            return {"state": "unknown", "error": str(error)}
        if status != 200:
            return {
                "state": "unknown",
                "error": f"the control program answered HTTP {status}",
            }
        return {name: answer.get(name) for name in STATUS_FIELDS}

    def _orders(self) -> dict[str, Any]:
        """Whether the orders app takes orders, and from which server."""
        try:
            status, answer = _answer(Request(self.orders_url + "/health"))
        except (URLError, OSError) as error:
            return {"takes_orders": False, "error": _no_answer(error)}
        except ValueError as error:
            return {"takes_orders": False, "error": str(error)}
        return {
            "takes_orders": status == 200,
            "server": answer.get("server"),
            "last_seq": answer.get("last_seq"),
            "error": answer.get("error") if status != 200 else None,
        }

    async def pair(self) -> dict[str, Any]:
        """The pair and the orders app now, and why a lesson cannot run, if so."""
        primary, standby, orders = await asyncio.gather(
            asyncio.to_thread(self._server, PRIMARY),
            asyncio.to_thread(self._server, STANDBY),
            asyncio.to_thread(self._orders),
        )
        reason = None
        if primary.get("takes_writes") is not True:
            why = primary.get("error") or f"it is {primary.get('state')}"
            reason = f"The primary takes no writes: {why}."
        elif not orders["takes_orders"]:
            reason = f"The orders app takes no orders: {orders['error']}."
        return {
            "healthy": reason is None,
            "reason": reason,
            "primary": primary,
            "standby": standby,
            "orders": orders,
        }

    async def health(self) -> dict[str, Any]:
        result: dict[str, Any] = {"active_run_id": self.active_run_id}
        result["tumult"], result["version"] = await self._tumult_ready()
        result["target"] = (await self.pair())["healthy"]
        return result

    async def start(self, scenario_id: str, choice: int | None = None) -> dict:
        """Start the run of a lesson, with the prediction of the learner.

        `choice` is the place of the predicted answer in the choices of the
        question, from 0. Raises ValueError for a choice the question does
        not have, LessonLocked for a lesson that waits on another, and
        RuntimeError when the lab has no password of the pair.
        """
        opened = self.book.open_lesson(scenario_id, await self.list_runs())
        lesson = self._lesson(opened.id)
        question = lesson.question
        prediction = None
        if choice is not None:
            if not 0 <= choice < len(question.choices):
                raise ValueError(f"The question has no choice {choice}.")
            prediction = {"choice": choice, "chosen": question.choices[choice]}
        password = self.password()
        plan = self.plans[lesson.id]
        message = (
            f"Starting the lesson {lesson.title}: an RTO target of "
            f"{plan['rto_target_s']:g} s and an RPO target of "
            f"{plan['rpo_target_s']:g} s."
        )
        if prediction:
            message += f" You predicted: {prediction['chosen']}."
        return await self._begin(
            lesson.id,
            lesson.title,
            {
                "system": plan["system"],
                "rto_target_s": plan["rto_target_s"],
                "rpo_target_s": plan["rpo_target_s"],
                "recovery": None,
                "objectives": None,
                "timeline": None,
                "misses": None,
                "auditor": None,
                "checks": None,
                "slo_check": None,
                "prediction": prediction,
            },
            message,
            lambda record: self._execute(record, lesson, password),
        )

    async def _wait_for_orders(self) -> str | None:
        """Wait until the orders app takes orders: None once it does, else why not."""
        deadline = time.monotonic() + self.orders_wait_s
        while True:
            orders = await asyncio.to_thread(self._orders)
            if orders["takes_orders"]:
                return None
            if time.monotonic() >= deadline:
                return str(orders["error"])
            await asyncio.sleep(ORDERS_POLL_S)

    async def _prepare(self, record: dict, hooks: Sequence[Hook]) -> None:
        """Call the `before` hooks, then wait for the orders app.

        Raises HookError when a hook fails or the app takes no orders.
        """
        await self._call_hooks(record, hooks, "before")
        reason = await self._wait_for_orders()
        if reason:
            raise HookError(
                f"Before the run, the orders app took no orders within "
                f"{self.orders_wait_s:g} s: {reason}. {RESET_HINT}"
            )
        self._event(record, "Before the run: the orders app takes orders.")

    def _environment(
        self, folder: Path, sent: Sending, password: str
    ) -> dict[str, str]:
        environment = {
            # The PATH of the image has the PostgreSQL 16 client first.
            "PATH": os.environ.get("PATH", os.defpath),
            "HOME": str(folder),
            # The ledger and the backup of a run are in here.
            "TUMULT_FILES_DIR": str(self.data_dir.resolve()),
            "NO_COLOR": "1",
            "TUMULT_PG_PASSWORD": password,
            "PGPASSWORD": password,
            # The steps that stop or pause a server of the pair send this
            # token to its control program, as ${secrets.lab.control_token}.
            "LAB_CONTROL_TOKEN": self.control_token,
            **sent.environment,
        }
        # The restore of the lab (dr_activity.py) reads the plugins folder
        # of the image, or the one a test names here. Tumult reads no
        # plugin folder, so the run gets no TUMULT_PLUGIN_PATH.
        plugins = os.environ.get("LAB_PLUGINS_DIR")
        if plugins:
            environment["LAB_PLUGINS_DIR"] = plugins
        return environment

    def _experiment_text(self, lesson: DrLesson, folder: Path) -> str:
        values = {
            "orders": self.orders_url,
            "pg_primary": self.targets[PRIMARY].url,
            "pg_standby": self.targets[STANDBY].url,
            "ledger": str((folder / LEDGER_NAME).resolve()),
            "backup": str(self.backup_path.resolve()),
        }
        return fill_values(lesson.experiment_file.read_text(), values)

    def _judge(self, record: dict, lesson: DrLesson) -> bool:
        """Read the journal and the SLO check into the record; True when
        every check passed."""
        path = self.journal_path(record["id"])
        facts = journal_facts(path) | check_facts(record.get("slo_check"))
        # journal_facts read it, so the journal is there and readable.
        journal = journal_reader.read_toon(path.read_text()) if path else {}
        record["native_status"] = facts["status"]
        record["recovery"] = recovery_numbers(journal)
        record["objectives"] = objective_states(journal)
        record["timeline"] = timeline(journal)
        record["misses"] = missed_targets(record["objectives"])
        record["auditor"] = lesson.auditor
        record["checks"] = check_results(lesson, facts)
        failed = [check for check in record["checks"] if not check["passed"]]
        if failed:
            record["explanation"] = (
                f"{len(failed)} of {len(record['checks'])} checks failed: "
                + ", ".join(check["fact"] for check in failed)
                + ". Read the RTO and the RPO, then run the lesson again."
            )
            return False
        if record["misses"]:
            record["explanation"] = (
                "Every check of the lesson passed. The run missed a target, as "
                f"this lesson expects, so Tumult marked it {facts['status']}. "
                "Read what it missed and what an auditor reads, then open the "
                "run in Krönika."
            )
            return True
        record["explanation"] = (
            "Every check of the lesson passed. Read the RTO and the RPO, then "
            "open the run in Krönika."
        )
        return True

    def _judge_prediction(self, record: dict, lesson: DrLesson) -> None:
        """Give the answer with the numbers: a run that read no journal keeps
        it back, so a failed run does not give it away."""
        prediction = record.get("prediction")
        if not prediction or record.get("checks") is None:
            return
        question = lesson.question
        prediction.update(
            answer=question.answer,
            right=prediction["chosen"] == question.answer,
            explain=question.explain,
        )

    async def _repair(
        self, record: dict, environment: dict[str, str], put_back: bool = True
    ) -> None:
        """After a run that did not complete: restore the orders database
        from the last backup when the run lost it.

        It runs when the after hooks could not put the pair back too
        (`put_back` False): a database the run lost is restored then as
        well. The primary may be down then, so a check that fails says
        only that the lab could not check, and the reason of the hooks
        stays the explanation of the run.
        """
        process = await asyncio.create_subprocess_exec(
            sys.executable,
            str(HELPER),
            "restore-if-lost",
            PRIMARY,
            "orders",
            str(self.backup_path),
            stdout=asyncio.subprocess.PIPE,
            stderr=asyncio.subprocess.PIPE,
            env=environment,
        )
        try:
            out, err = await asyncio.wait_for(process.communicate(), REPAIR_TIMEOUT_S)
        except TimeoutError:
            process.kill()
            await process.wait()
            out, err = b"", b"the restore took too long"
        except asyncio.CancelledError:
            # A check cut short does not run on after the run ended.
            process.kill()
            await process.wait()
            raise
        if process.returncode != 0:
            why = err.decode(errors="replace").strip() or "it failed"
            if not put_back:
                self._event(record, "After the run: " + why)
                return
            record["explanation"] = (
                f"The orders database is lost and the lab could not restore it: {why}"
            )
            self._event(record, "After the run: " + record["explanation"])
            return
        text = out.decode(errors="replace").strip()
        try:
            answer = json.loads(text)
        except ValueError:
            answer = None
        if not isinstance(answer, dict):
            LOGGER.warning("The check of the database said: %s", text)
            self._event(
                record,
                f"After the run: the lab could not read the check of the database: {text}",
            )
            return
        self._event(
            record,
            (
                "After the run: the orders database was lost, so the lab restored "
                "the last backup."
                if answer.get("restored") is True
                else "After the run: the orders database is there."
            ),
        )

    async def _execute(self, record: dict, lesson: DrLesson, password: str) -> None:
        folder = self.data_dir / record["id"]
        outcome = "failed"
        sent: Sending | None = None
        environment = self._environment(folder, Sending([], {}, None), password)
        try:
            record["phase"] = "prepare"
            await self._prepare(record, lesson.before)
            experiment = folder / EXPERIMENT_NAME
            experiment.write_text(self._experiment_text(lesson, folder))
            experiment.chmod(0o600)
            sent = self._sending()
            record["phase"] = "run"
            self._event(
                record,
                f"Tumult runs the {len(self.plans[lesson.id]['steps'])} steps of the lesson.",
            )
            await self._run_tumult(
                [
                    "run",
                    str(experiment.resolve()),
                    "--journal-path",
                    str((folder / JOURNAL_NAME).resolve()),
                    "--rollback-strategy",
                    "always",
                    *sent.arguments,
                ],
                cwd=folder,
                env=self._environment(folder, sent, password),
                timeout_s=lesson.timeout_s,
            )
            record["phase"] = "judge"
            await self._check_slo(record)
            if self._judge(record, lesson):
                outcome = "completed"
        except asyncio.CancelledError:
            outcome = "stopped"
            await self._terminate()
            record["explanation"] = (
                "Stopped by the learner. The lab checks the orders database, "
                "and restores the last backup if the run lost it."
            )
        except (HookError, TimeoutError, JournalError, OSError, ValueError) as error:
            await self._terminate()
            record["explanation"] = str(error)
        finally:
            await self._finish_run(record, lesson, outcome, sent, environment)

    async def _finish_run(
        self,
        record: dict,
        lesson: DrLesson,
        outcome: str,
        sent: Sending | None,
        environment: dict[str, str],
    ) -> None:
        """The after hooks, the check of the database, the answer, Krönika.

        The run ends whatever goes wrong here, so it lets go of the one run
        of the shell. Tumult has ended, so a Stop now waits for this part.
        A cancel that still lands here fails the run and says to reset.
        """
        record["status"] = "finalizing"
        try:
            put_back = await self._put_back(record, lesson)
            if not put_back:
                outcome = "failed"
            if outcome != "completed" and record.get("phase") != "prepare":
                await self._repair(record, environment, put_back)
            self._judge_prediction(record, lesson)
            if sent is not None:
                await self._record_arrival(record, sent)
        except asyncio.CancelledError:
            outcome = "failed"
            record["explanation"] = f"{CUT_SHORT} {RESET_HINT}"
            raise
        finally:
            self._finish(record, outcome)

    async def _open_drill(self) -> ManualDrill:
        """The drill, once the lessons before it are done; LessonLocked
        says what to finish first."""
        if self.drill is None:
            raise DrillError("This lab has no drill by hand.")
        self.book.open_lesson(self.drill.lesson.id, await self.list_runs())
        return self.drill

    async def drill_view(self) -> dict[str, Any]:
        """The drill by hand as the page shows it; a ValueError when the
        lab has none."""
        if self.drill is None:
            raise ValueError("This lab has no drill by hand.")
        return await self.drill.view()

    def read_lessons(self) -> dict[str, str]:
        """Each lesson with no run, by its id: `drill` for a drill by hand,
        `plan` for the plan of a fix. The page draws each one its way."""
        return {
            lesson.id: "drill" if lesson.drill is not None else "plan"
            for lesson in self.book.manifest.lessons
            if lesson.kind == "read"
        }

    async def plan_view(self) -> dict[str, Any]:
        """The lesson with the plan of a fix as the page shows it; a
        ValueError when the lab has none."""
        if self.fix is None:
            raise ValueError("This lab has no plan of a fix.")
        return await self.fix.view(await self.list_runs())

    async def plan_make(self, form: PlanForm) -> dict[str, Any]:
        """Enter the plan of the fix in Krönika as learner, due in the days
        the learner picked. Raises ValueError for days the lesson does not
        allow, LessonLocked for a lesson that waits on another, DrillError
        when the lab cannot plan now, and KronikaError when Krönika refuses.
        """
        if self.fix is None:
            raise DrillError("This lab has no plan of a fix.")
        runs = await self.list_runs()
        self.book.open_lesson(self.fix.lesson.id, runs)
        await self.fix.make(form.due_in_days, runs)
        return await self.fix.view(runs)

    async def drill_restore(self) -> dict[str, Any]:
        """The one step of the drill the lab runs for the learner: restore
        the last backup into the check database and count its orders.

        It holds the one run of the shell while it runs. Raises
        LessonLocked, LabBusy, DrillError, and a RuntimeError when the lab
        has no password of the pair.
        """
        drill = await self._open_drill()
        password = self.password()
        self.slot.take(NAME, drill.lesson.title, stoppable=False)
        try:
            result = await self._restore_check(drill.drill.database, password)
        finally:
            self.slot.release()
        drill.restored(result)
        return await drill.view()

    async def drill_record(self, form: RecordForm) -> dict[str, Any]:
        """Enter the record of the drill in Krönika as learner, and submit it."""
        drill = await self._open_drill()
        await drill.record(form)
        return await drill.view()

    async def _restore_check(self, database: str, password: str) -> dict[str, Any]:
        """Run `dr_activity.py restore-check` on the primary; its answer, or
        a DrillError that says why it did not work."""
        process = await asyncio.create_subprocess_exec(
            sys.executable,
            str(HELPER),
            "restore-check",
            PRIMARY,
            database,
            str(self.backup_path.resolve()),
            stdout=asyncio.subprocess.PIPE,
            stderr=asyncio.subprocess.PIPE,
            env=self._environment(self.data_dir, Sending([], {}, None), password),
        )
        try:
            out, err = await asyncio.wait_for(process.communicate(), DRILL_TIMEOUT_S)
        except TimeoutError:
            process.kill()
            await process.wait()
            raise DrillError(
                f"The restore took more than {DRILL_TIMEOUT_S} s. {DRILL_HINT}"
            ) from None
        said = err.decode(errors="replace").strip()
        if process.returncode == NO_BACKUP:
            raise DrillError(said)
        if process.returncode != 0:
            raise DrillError(f"{said or 'The restore did not work.'} {DRILL_HINT}")
        try:
            answer = json.loads(out)
        except ValueError:
            answer = None
        if not isinstance(answer, dict):
            raise DrillError(f"The lab cannot read what the restore said. {DRILL_HINT}")
        return answer

    async def _put_back(self, record: dict, lesson: DrLesson) -> bool:
        """Call the `after` hooks; False, with the explanation, when one fails.

        The pair may then be half way back, with the primary down: Reset
        puts the pair right. The lab still restores a database the run
        lost (`_repair`).
        """
        try:
            await self._call_hooks(record, lesson.after, "after")
        except HookError as error:
            record["explanation"] = f"{error} {RESET_HINT}"
            return False
        return True

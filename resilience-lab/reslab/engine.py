"""The resilience lab: lessons that combine the targets of the other labs.

The lab owns no target. Its lessons use the shop of the performance lab, the
orders app and the Postgres pair of the DR lab, and Krönika. The first
lesson, Payday failover, loads the checkout of the shop with oha while the
primary of the pair crashes and the standby is promoted. For each checkout
the shop calls the orders app (the downstream mode of the shop), so the
windows of the load show the outage the users saw.

A lesson resets the pair and turns the downstream mode of the shop on
(`before` hooks), runs its experiment with `tumult run --slo` and the SLO
file of the lesson, and is judged on the journal: the RTO and the RPO, the
windows of the load against the outage, what the outage cost the SLO, and
the checks of the lesson (labkit.journal). The `after` hooks turn the
downstream mode off and reset the pair, also after a failure or a stop, so
the performance lab finds the shop alone and the DR lab finds lab-pg-primary
as the primary. When an `after` hook fails, the lab says to reset the lab.

The experiments name Python, the step programs of this lab, of the DR lab
and of the performance lab, the checkout of the shop, the orders app and
the ledger of the markers as `${python}`, `${helper}`, `${dr_helper}`,
`${shop_helper}`, `${checkout}`, `${orders}` and `${ledger}`; the lab fills
them in for each run. The plugin and psql log in as the superuser of the
pair with the password of the environment of the run, and the steps that
stop a server read the control token from it, so the experiment and its
journal hold neither. In the demo stack each run goes to Krönika
(labkit.kronika); alone, it keeps `--no-ingest`.
"""

import asyncio
import json
import os
import re
import sys
import time
from collections.abc import Callable, Collection, Sequence
from pathlib import Path
from typing import Any, Self
from urllib.error import HTTPError, URLError
from urllib.parse import urlsplit
from urllib.request import Request

from pydantic import Field, ValidationInfo, field_validator, model_validator

from drlab.engine import HELPER as DR_HELPER
from drlab.engine import (
    ORDERS,
    PRIMARY,
    STANDBY,
    fill_values,
    missed_targets,
    objective_states,
    recovery_numbers,
    timeline,
)
from labkit import journal_reader
from labkit.hooks import HookError, Target
from labkit.journal import JournalError, check_results, journal_facts
from labkit.kronika import OPENER, Kronika, Sending
from labkit.manifest import (
    Hook,
    Lesson,
    Manifest,
    Problem,
    Question,
    Sentence,
    load_manifest,
)
from labkit.progress import LessonBook
from labkit.runs import EXPERIMENT_NAME, JOURNAL_NAME, RunLifecycle, RunSlot
from perflab.engine import HELPER as SHOP_HELPER
from perflab.engine import SHOP, load_numbers
from reslab.readout import outage_windows, slo_readout

LESSONS = Path(__file__).with_name("lessons.json")
HELPER = Path(__file__).with_name("resilience_activity.py")
NAME = "resilience lab"
# The targets whose control program a hook may call, and the system a
# lesson tests.
TARGETS = (SHOP, PRIMARY, STANDBY)
SYSTEMS = (SHOP,)
LOOPBACK = frozenset({"localhost", "127.0.0.1", "::1"})
LEDGER_NAME = "orders.ledger"
HEALTH_TIMEOUT_S = 3
# How long a run waits for the orders app and the shop before it starts,
# and for the shop to come back after it.
WAIT_S = 30.0
POLL_S = 0.5
# The DR page of Krönika for the shop of the lab.
DR_PAGE = "/dr?target=shop&environment=lab"
STATUS_FIELDS = ("state", "takes_writes", "replication", "busy", "last_error")
RESET_HINT = (
    "Press Reset the lab, or run make lab-reset LAB=resilience, then run the "
    "lesson again."
)
# The lines of an SLO file the lab reads: its id, and its target and window.
SLO_LINE = re.compile(r"^(id|  target|  window_days): *(\S+)", re.M)


def _experiment(lesson: Lesson) -> dict[str, Any]:
    return journal_reader.read_toon(lesson.experiment_file.read_text())


def _load_problem(experiment: dict[str, Any]) -> str | None:
    """Why the load of the experiment is not one this lab runs; None when it is."""
    load = experiment.get("load") or {}
    profile = load.get("profile") or {}
    if load.get("tool") != "oha" or load.get("script") != "${checkout}":
        return "loads the checkout of the shop with oha: load.script ${checkout}"
    if profile.get("type") != "soak" or not profile.get("sample_interval_s"):
        return "loads the shop in windows: a soak profile with sample_interval_s"
    return None


def _resilience_problem(experiment: dict[str, Any]) -> str | None:
    """Why the experiment is not one this lab runs; None when it is."""
    target = experiment.get("target") or {}
    rto = experiment.get("rto_target_s")
    if (
        experiment.get("kind") != "dr"
        or target.get("system") not in SYSTEMS
        or isinstance(rto, bool)
        or not isinstance(rto, (int, float))
    ):
        return (
            "tests the shop through a failover: kind dr, target.system "
            f"{SHOP} and an rto_target_s"
        )
    return _load_problem(experiment)


def slo_values(path: Path) -> dict[str, str]:
    """The id, the target and the window of the SLO file at `path`, as text."""
    return {key.strip(): value for key, value in SLO_LINE.findall(path.read_text())}


def _named_slos(experiment: dict[str, Any]) -> set[str]:
    return {
        str(item["slo"])
        for item in experiment.get("nfr") or []
        if isinstance(item, dict) and item.get("slo")
    }


class ResilienceLesson(Lesson):
    """A lesson of the resilience lab: it runs under load, with the SLO it
    reads the outage against, and asks for a prediction first."""

    predict: Question = Field(
        description="What the learner predicts before the run ends, with the "
        "right choice and why."
    )
    auditor: Sentence | None = Field(
        None,
        description="What an auditor reads from a run of the lesson. The "
        "learner sees it once the journal of the run is read.",
    )
    slo: Path = Field(
        description="The SLO file the run gets (tumult run --slo), relative to "
        "the manifest folder. An objective of the experiment names its id."
    )

    @field_validator("slo")
    @classmethod
    def _an_slo_file_of_the_lab(cls, slo: Path, info: ValidationInfo) -> Path:
        folder = (info.context or {}).get("folder")
        if folder is None:
            raise ValueError(
                "read lessons with load_manifest, which knows their folder"
            )
        if slo.is_absolute() or ".." in slo.parts:
            raise ValueError(
                "must be a path inside the lab folder, such as slos/name.slo.yaml"
            )
        path = (folder / slo).resolve()
        if not path.is_relative_to(folder.resolve()) or not path.is_file():
            raise ValueError(f"there is no file {slo} in the lab folder")
        return path

    @model_validator(mode="after")
    def _a_lesson_of_the_lab(self) -> Self:
        if self.kind == "read":
            raise Problem("kind", "the resilience lab has lessons that run only")
        experiment = _experiment(self)
        problem = _resilience_problem(experiment)
        if problem:
            raise Problem("experiment", f"a run lesson of this lab {problem}")
        named = _named_slos(experiment)
        given = slo_values(self.slo).get("id")
        if given not in named:
            raise Problem(
                "slo",
                f"the SLO file names the SLO {given}, and no objective of the "
                f"experiment names it ({', '.join(sorted(named)) or 'none'})",
            )
        return self


def load_lessons(
    path: Path = LESSONS, targets: Collection[str] = TARGETS
) -> Manifest[ResilienceLesson]:
    """The lessons of the lab; a ManifestError names each broken field."""
    return load_manifest(path, Manifest[ResilienceLesson], targets=targets)


def lesson_plan(lesson: ResilienceLesson) -> dict[str, Any]:
    """What the run of a lesson does: the load, the targets, the steps and
    the SLO it reads the outage against."""
    experiment = _experiment(lesson)
    load = experiment["load"]
    slo = slo_values(lesson.slo)
    return {
        "system": experiment["target"]["system"],
        "rto_target_s": experiment["rto_target_s"],
        "rpo_target_s": experiment.get("rpo_target_s"),
        "users": load["vus"],
        "seconds": load["duration_s"],
        "window_s": load["profile"]["sample_interval_s"],
        "steps": [step["name"] for step in experiment.get("method") or []],
        "slo": {
            "id": slo.get("id"),
            "target": float(slo.get("target", "nan")),
            "window_days": int(slo.get("window_days", "0")),
        },
    }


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


def _asked(request: Request) -> tuple[int, dict[str, Any]] | str:
    """The answer of a target, or why there is none."""
    try:
        return _answer(request)
    except (URLError, OSError) as error:
        return f"no answer ({getattr(error, 'reason', error)})"
    except ValueError as error:
        return str(error)


class ResilienceLab(RunLifecycle):
    """Run the lessons of the resilience lab against the shop and the pair,
    one at a time.

    `password` gives the password of the superuser of the pair when a run
    starts; it raises a RuntimeError that says what to do when there is none.
    """

    def __init__(
        self,
        data_dir: Path,
        shop_url: str,
        orders_url: str,
        primary_url: str,
        standby_url: str,
        control_token: str,
        tumult_bin: str,
        *,
        password: Callable[[], str],
        oha_bin: str = "oha",
        slot: RunSlot | None = None,
        kronika: Kronika | None = None,
        wait_s: float = WAIT_S,
        lessons: Path = LESSONS,
    ) -> None:
        self.shop_url = _target_url(
            shop_url, {SHOP}, "LAB_SHOP_URL", "http://shop:5000"
        )
        self.orders_url = _target_url(
            orders_url, {ORDERS}, "LAB_DR_ORDERS_URL", "http://dr-orders:8080"
        )
        urls = {
            SHOP: self.shop_url,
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
        self.oha_bin = oha_bin
        self.wait_s = wait_s
        super().__init__(
            data_dir,
            tumult_bin,
            slot=slot,
            name=NAME,
            kronika=kronika,
            targets={name: Target(url, control_token) for name, url in urls.items()},
        )
        self.book = LessonBook(load_lessons(lessons), self.data_dir)
        self.plans = {
            lesson.id: lesson_plan(lesson) for lesson in self.book.manifest.lessons
        }

    def _lesson(self, lesson_id: str) -> ResilienceLesson:
        lesson: ResilienceLesson = self.book.manifest.lesson(lesson_id)
        return lesson

    def scenarios(self) -> list[dict[str, Any]]:
        """Each lesson with its plan and its question, never its answer."""
        return [
            {
                "id": lesson.id,
                "title": lesson.title,
                "description": lesson.description,
                "teaches": lesson.teaches,
                **self.plans[lesson.id],
                "timeout_s": lesson.timeout_s,
                "predict": {
                    "prompt": lesson.predict.prompt,
                    "choices": lesson.predict.choices,
                },
                "dr_url": self.kronika.public_url + DR_PAGE if self.kronika else None,
            }
            for lesson in self.book.manifest.lessons
        ]

    async def initialize(self) -> None:
        """Mark runs a restart cut short."""
        self._interrupt_unfinished(
            "The lab restarted before this run ended. No result is inferred.",
            "Interrupted by a restart of the lab. The shop may still call the "
            "orders app, and the standby may be the primary: press Reset the "
            "lab or run make lab-reset LAB=resilience.",
        )

    def _authorized(self, url: str) -> Request:
        request = Request(url)
        request.add_unredirected_header("Authorization", "Bearer " + self.control_token)
        return request

    def _server(self, name: str) -> dict[str, Any]:
        """What the control program of a server of the pair says of it."""
        answer = _asked(self._authorized(self.targets[name].url + "/status"))
        if isinstance(answer, str):
            return {"state": "unknown", "error": answer}
        status, found = answer
        if status != 200:
            return {
                "state": "unknown",
                "error": f"the control program answered HTTP {status}",
            }
        return {field: found.get(field) for field in STATUS_FIELDS}

    def _orders(self) -> dict[str, Any]:
        """Whether the orders app takes orders, and from which server."""
        answer = _asked(Request(self.orders_url + "/health"))
        if isinstance(answer, str):
            return {"takes_orders": False, "error": answer}
        status, found = answer
        return {
            "takes_orders": status == 200,
            "server": found.get("server"),
            "error": found.get("error") if status != 200 else None,
        }

    def _shop(self) -> dict[str, Any]:
        """Whether the shop answers, its build, and whether it calls the
        orders app now."""
        answer = _asked(Request(self.shop_url + "/health"))
        if isinstance(answer, str):
            return {"answers": False, "error": answer}
        status, found = answer
        if status != 200:
            return {"answers": False, "error": f"it answered HTTP {status}"}
        downstream = found.get("downstream")
        return {
            "answers": True,
            "build": found.get("build"),
            "calls_orders": isinstance(downstream, dict),
            "downstream": (
                downstream.get("url") if isinstance(downstream, dict) else None
            ),
        }

    async def targets_now(self) -> dict[str, Any]:
        """The shop, the pair and the orders app now, and why a lesson
        cannot run, if so."""
        shop, primary, standby, orders = await asyncio.gather(
            asyncio.to_thread(self._shop),
            asyncio.to_thread(self._server, PRIMARY),
            asyncio.to_thread(self._server, STANDBY),
            asyncio.to_thread(self._orders),
        )
        reason = None
        if not shop["answers"]:
            reason = f"The shop does not answer: {shop['error']}."
        elif primary.get("takes_writes") is not True:
            why = primary.get("error") or f"it is {primary.get('state')}"
            reason = f"The primary takes no writes: {why}."
        elif not orders["takes_orders"]:
            reason = f"The orders app takes no orders: {orders['error']}."
        return {
            "healthy": reason is None,
            "reason": reason,
            "shop": shop,
            "primary": primary,
            "standby": standby,
            "orders": orders,
        }

    async def health(self) -> dict[str, Any]:
        result: dict[str, Any] = {"active_run_id": self.active_run_id}
        result["tumult"], result["version"] = await self._tumult_ready()
        result["target"] = (await self.targets_now())["healthy"]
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
        prediction = None
        if choice is not None:
            if not 0 <= choice < len(lesson.predict.choices):
                raise ValueError(f"The question has no choice {choice}.")
            prediction = {"choice": choice, "chosen": lesson.predict.choices[choice]}
        password = self.password()
        plan = self.plans[lesson.id]
        message = (
            f"Starting the lesson {lesson.title}: {plan['users']} users on the "
            f"checkout for {plan['seconds']:g} seconds, an RTO target of "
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
                "users": plan["users"],
                "seconds": plan["seconds"],
                "recovery": None,
                "objectives": None,
                "timeline": None,
                "misses": None,
                "load": None,
                "windows": None,
                "slo": None,
                "auditor": None,
                "checks": None,
                "prediction": prediction,
            },
            message,
            lambda record: self._execute(record, lesson, password),
        )

    async def _wait_until(
        self, ready: Callable[[], str | None], what: str, moment: str
    ) -> None:
        """Wait until `ready` gives None; HookError with its last reason when
        the wait is over."""
        deadline = time.monotonic() + self.wait_s
        while True:
            reason = await asyncio.to_thread(ready)
            if reason is None:
                return
            if time.monotonic() >= deadline:
                raise HookError(
                    f"{moment} the run, {what} within {self.wait_s:g} s: {reason}."
                )
            await asyncio.sleep(POLL_S)

    def _shop_calls_orders(self) -> str | None:
        shop = self._shop()
        if not shop["answers"]:
            return f"it does not answer ({shop['error']})"
        if not shop["calls_orders"]:
            return "it does not call the orders app yet"
        return None

    def _shop_alone(self) -> str | None:
        shop = self._shop()
        if not shop["answers"]:
            return f"it does not answer ({shop['error']})"
        if shop["calls_orders"]:
            return "it still calls the orders app"
        return None

    def _orders_take_orders(self) -> str | None:
        orders = self._orders()
        return None if orders["takes_orders"] else str(orders["error"])

    async def _prepare(self, record: dict, hooks: Sequence[Hook]) -> None:
        """Call the `before` hooks, then wait for the orders app and for the
        shop in downstream mode. Raises HookError when one is not ready."""
        await self._call_hooks(record, hooks, "before")
        await self._wait_until(
            self._orders_take_orders, "the orders app took no orders", "Before"
        )
        await self._wait_until(
            self._shop_calls_orders, "the shop did not call the orders app", "Before"
        )
        self._event(
            record,
            "Before the run: the orders app takes orders, and the shop calls it "
            "for each checkout.",
        )

    def _environment(
        self, folder: Path, sent: Sending, password: str
    ) -> dict[str, str]:
        environment = {
            # The PATH of the image has the PostgreSQL 16 client first.
            "PATH": os.environ.get("PATH", os.defpath),
            "HOME": str(folder),
            "NO_COLOR": "1",
            "TUMULT_PG_PASSWORD": password,
            "PGPASSWORD": password,
            "TUMULT_OHA_BINARY": self.oha_bin,
            # The step that crashes the primary calls its control program
            # (dr_activity.py stop).
            "LAB_CONTROL_TOKEN": self.control_token,
            "LAB_PG_PRIMARY_URL": self.targets[PRIMARY].url,
            "LAB_PG_STANDBY_URL": self.targets[STANDBY].url,
            **sent.environment,
        }
        plugins = os.environ.get("TUMULT_PLUGIN_PATH")
        if plugins:
            environment["TUMULT_PLUGIN_PATH"] = plugins
        return environment

    def _experiment_text(self, lesson: ResilienceLesson, folder: Path) -> str:
        values = {
            "python": sys.executable,
            "helper": str(HELPER.resolve()),
            "dr_helper": str(DR_HELPER.resolve()),
            "shop_helper": str(SHOP_HELPER.resolve()),
            "checkout": self.shop_url + "/checkout",
            "orders": self.orders_url,
            "ledger": str((folder / LEDGER_NAME).resolve()),
        }
        return fill_values(lesson.experiment_file.read_text(), values)

    def _judge(self, record: dict, lesson: ResilienceLesson) -> bool:
        """Read the journal into the record; True when every check passed."""
        path = self.journal_path(record["id"])
        facts = journal_facts(path)
        # journal_facts read it, so the journal is there and readable.
        journal = journal_reader.read_toon(path.read_text()) if path else {}
        record["native_status"] = facts["status"]
        record["recovery"] = recovery_numbers(journal)
        record["objectives"] = objective_states(journal)
        record["timeline"] = timeline(journal)
        record["misses"] = missed_targets(record["objectives"])
        record["load"] = load_numbers(journal)
        record["windows"] = outage_windows(journal)
        record["slo"] = slo_readout(journal)
        record["auditor"] = lesson.auditor
        record["checks"] = check_results(lesson, facts)
        failed = [check for check in record["checks"] if not check["passed"]]
        if failed:
            record["explanation"] = (
                f"{len(failed)} of {len(record['checks'])} checks failed: "
                + ", ".join(check["fact"] for check in failed)
                + ". Read the RTO, the windows and the SLO, then run the lesson "
                "again."
            )
            return False
        record["explanation"] = (
            "Every check of the lesson passed. Read the RTO and the RPO, the "
            "windows the outage hit and what it cost the SLO, then open the run "
            "in Krönika."
        )
        return True

    def _judge_prediction(self, record: dict, lesson: ResilienceLesson) -> None:
        """Give the answer with the numbers: a run that read no journal keeps
        it back, so a failed run does not give it away."""
        prediction = record.get("prediction")
        if not prediction or record.get("checks") is None:
            return
        prediction.update(
            answer=lesson.predict.answer,
            right=prediction["chosen"] == lesson.predict.answer,
            explain=lesson.predict.explain,
        )

    async def _execute(
        self, record: dict, lesson: ResilienceLesson, password: str
    ) -> None:
        folder = self.data_dir / record["id"]
        outcome = "failed"
        sent: Sending | None = None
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
                "oha puts the checkout under load, and Tumult runs the "
                f"{len(self.plans[lesson.id]['steps'])} steps of the lesson.",
            )
            await self._run_tumult(
                [
                    "run",
                    str(experiment.resolve()),
                    "--journal-path",
                    str((folder / JOURNAL_NAME).resolve()),
                    "--rollback-strategy",
                    "always",
                    "--slo",
                    str(lesson.slo),
                    *sent.arguments,
                ],
                cwd=folder,
                env=self._environment(folder, sent, password),
                timeout_s=lesson.timeout_s,
            )
            record["phase"] = "judge"
            if self._judge(record, lesson):
                outcome = "completed"
        except asyncio.CancelledError:
            outcome = "stopped"
            await self._terminate()
            record["explanation"] = (
                "Stopped by the learner. The lab turns the downstream mode of "
                "the shop off and resets the pair."
            )
        except (HookError, TimeoutError, JournalError, OSError, ValueError) as error:
            await self._terminate()
            record["explanation"] = str(error)
        finally:
            await self._finish_run(record, lesson, outcome, sent)

    async def _finish_run(
        self,
        record: dict,
        lesson: ResilienceLesson,
        outcome: str,
        sent: Sending | None,
    ) -> None:
        """The after hooks, the answer and Krönika. The run ends whatever
        goes wrong here, so it lets go of the one run of the shell."""
        try:
            if not await self._put_back(record, lesson):
                outcome = "failed"
            self._judge_prediction(record, lesson)
            if sent is not None:
                await self._record_arrival(record, sent)
        finally:
            self._finish(record, outcome)

    async def _put_back(self, record: dict, lesson: ResilienceLesson) -> bool:
        """Call the `after` hooks and wait for the shop alone; False, with the
        explanation, when that fails."""
        try:
            await self._call_hooks(record, lesson.after, "after")
            await self._wait_until(
                self._shop_alone, "the shop did not come back alone", "After"
            )
        except HookError as error:
            record["explanation"] = f"{error} {RESET_HINT}"
            return False
        self._event(
            record,
            "After the run: the shop works alone again, and the pair is a primary "
            "and a standby.",
        )
        return True

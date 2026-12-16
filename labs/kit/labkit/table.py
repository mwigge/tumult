"""The lab table: one row for each lab of the demo stack, in labs/labs.json.

Make, the labs shell and `make lab-check` read this one table:

- `make lab-reset LAB=<id>` removes the `services` and the `volumes` of one
  lab and starts the services again (scripts/lab-reset.py);
- the labs shell hosts each lab at its `path`, and the Reset button of a lab
  page makes its `reset` calls, each to a target of the lab (labkit.reset);
- `make lab-check` runs the `check` lessons of each lab and finds its runs
  in Krönika in the `environment` of the lab (scripts/lab-check.py).

`kind` says how a lab runs a lesson: `kit` for a lab on the run routes of
the kit, such as the chaos lab, `tour` for the Tour, whose lesson picks
an experiment, and `predict` for a lab whose lesson starts its run with a
prediction on its lesson route, such as the performance lab. A lesson of
a `predict` lab names its `choice`: the place of the answer, from 0.

A lab that combines the targets of other labs, such as the resilience lab,
may own no service: it names the labs whose targets it `uses`. Its reset
calls go to their services, and `make lab-reset` starts their services
again (`LabTable.reach`).

This module needs the Python standard library alone, so the scripts of the
host read the table without the packages of the labs image.
"""

from __future__ import annotations

import json
import re
from dataclasses import dataclass, field, replace
from pathlib import Path
from typing import Any

FORMAT = "tumult-lab-table/v1"
KINDS = ("kit", "tour", "predict")
AUTHS = ("control", "none")
METHODS = ("POST", "GET")
TAKEN_PATHS = frozenset({"api", "kit"})
ID = re.compile(r"[a-z][a-z0-9-]{0,30}")
NAME = re.compile(r"[a-z0-9][a-z0-9_.-]{0,62}")
BASE = re.compile(r"LAB_[A-Z0-9_]*URL")
LAB_FIELDS = frozenset(
    {
        "id",
        "path",
        "kind",
        "environment",
        "services",
        "uses",
        "volumes",
        "reset",
        "check",
    }
)
CALL_FIELDS = frozenset(
    {"service", "base", "path", "method", "auth", "body", "timeout_s"}
)
LESSON_FIELDS = frozenset({"lesson", "experiment", "choice"})
# How long a reset call may take by default, and at most: a standby of the
# DR pair stops, copies its primary and starts again before it answers,
# each in up to 120 s.
RESET_TIMEOUT_S = 5
MAX_RESET_TIMEOUT_S = 300


class TableError(ValueError):
    """The lab table cannot be read, or breaks a rule: the message says where."""


@dataclass(frozen=True)
class ResetCall:
    """One call of the soft reset of a lab: `method` to `path` under the
    address in the setting `base` of the labs shell, such as LAB_TARGET_URL.
    `auth` is `control` when the call carries the control token of the lab.
    The call sends `body` as JSON and waits `timeout_s` for the answer."""

    service: str
    base: str
    path: str
    method: str = "POST"
    auth: str = "none"
    body: dict[str, Any] = field(default_factory=dict, hash=False)
    timeout_s: int = RESET_TIMEOUT_S


@dataclass(frozen=True)
class Lesson:
    """A lesson `make lab-check` runs. A lesson of the tour also names the
    experiment it picks, and a lesson of a predict lab the `choice` it
    predicts."""

    lesson: str
    experiment: str | None = None
    choice: int | None = None


@dataclass(frozen=True)
class TableLab:
    """One row of the table: one lab of the demo stack. `uses` names the
    labs whose targets its lessons use, for a lab that combines them."""

    id: str
    path: str
    kind: str
    environment: str
    services: tuple[str, ...]
    volumes: tuple[str, ...]
    reset: tuple[ResetCall, ...]
    check: tuple[Lesson, ...]
    uses: tuple[str, ...] = ()


@dataclass(frozen=True)
class LabTable:
    """Every lab of the demo stack, in the order of the table."""

    labs: tuple[TableLab, ...]

    @property
    def ids(self) -> tuple[str, ...]:
        return tuple(lab.id for lab in self.labs)

    def lab(self, lab_id: str) -> TableLab:
        """The lab `lab_id`; LookupError names the labs of the table."""
        for lab in self.labs:
            if lab.id == lab_id:
                return lab
        raise LookupError(
            f"There is no lab {lab_id!r}. The labs: {', '.join(self.ids)}."
        )

    def reach(self, lab_id: str) -> TableLab:
        """The lab `lab_id` with the services and the volumes it owns, and
        those of each lab it uses: what `make lab-reset` starts again."""
        lab = self.lab(lab_id)
        used = [self.lab(name) for name in lab.uses]
        return replace(
            lab,
            services=lab.services + sum((item.services for item in used), ()),
            volumes=lab.volumes + sum((item.volumes for item in used), ()),
        )


def load_table(path: Path) -> LabTable:
    """Read and check the table at `path`; TableError names each problem."""
    try:
        text = Path(path).read_text(encoding="utf-8")
    except OSError as error:
        raise TableError(f"The lab table {path} cannot be read: {error}") from None
    try:
        value = json.loads(text)
    except ValueError as error:
        raise TableError(f"The lab table {path} is not JSON: {error}") from None
    reader = _Reader()
    labs = reader.table(value)
    if reader.problems:
        lines = "\n".join(f"- {problem}" for problem in reader.problems)
        raise TableError(f"The lab table {path} is broken:\n{lines}")
    return LabTable(labs)


class _Reader:
    """Read the rows of the table and collect each problem on the way."""

    def __init__(self) -> None:
        self.problems: list[str] = []
        self.taken: dict[str, set[str]] = {
            "id": set(),
            "path": set(),
            "service": set(),
            "volume": set(),
        }
        # Checked once every lab is read: each lab a row uses, and each
        # reset call that goes to a service of a lab it uses.
        self.used: list[tuple[str, str]] = []
        self.calls_to_used: list[tuple[str, str, tuple[str, ...]]] = []

    def problem(self, where: str, message: str) -> None:
        self.problems.append(f"{where}: {message}")

    def table(self, value: Any) -> tuple[TableLab, ...]:
        if not isinstance(value, dict):
            self.problem("table", "must be an object")
            return ()
        if value.get("format") != FORMAT:
            self.problem("format", f"must be {FORMAT}")
        labs = value.get("labs")
        if not isinstance(labs, list) or not labs:
            self.problem("labs", "must name one lab at least")
            return ()
        rows = (self.lab(f"labs[{index}]", row) for index, row in enumerate(labs))
        found = tuple(row for row in rows if row is not None)
        self.check_uses({row.id: row for row in found})
        return found

    def check_uses(self, labs: dict[str, TableLab]) -> None:
        """Each lab a row uses is a lab of the table, and each reset call to
        a lab it uses goes to a service of that lab."""
        for where, name in self.used:
            if name not in labs:
                self.problem(where, f"there is no lab {name} in the table")
        for where, service, uses in self.calls_to_used:
            reached = {
                owned for name in uses if name in labs for owned in labs[name].services
            }
            if service not in reached:
                self.problem(
                    where, f"{service} is not a service of this lab or of a lab it uses"
                )

    def uses(self, where: str, value: Any, lab_id: str) -> tuple[str, ...]:
        """The labs whose targets a lab uses, each once and none itself."""
        found: list[str] = []
        for index, item in enumerate(self.items(where, value)):
            place = f"{where}[{index}]"
            name = self.name(place, item, ID, "must be a lower case name, such as dr")
            if not name:
                continue
            if name in found:
                self.problem(place, f"{name} is already named above")
            elif name == lab_id:
                self.problem(place, "a lab cannot use itself")
            else:
                self.used.append((place, name))
                found.append(name)
        return tuple(found)

    def unknown(self, where: str, row: dict, known: frozenset[str]) -> None:
        for name in sorted(set(row) - known):
            self.problem(where, f"unknown field {name}")

    def items(self, where: str, value: Any) -> list[Any]:
        if isinstance(value, list):
            return value
        self.problem(where, "must be a list")
        return []

    def name(self, where: str, value: Any, pattern: re.Pattern[str], hint: str) -> str:
        if isinstance(value, str) and pattern.fullmatch(value):
            return value
        self.problem(where, hint)
        return ""

    def own(self, where: str, kind: str, value: str) -> None:
        """Note `value` as the `kind` of one lab; a second lab may not have it."""
        if not value:
            return
        if value in self.taken[kind]:
            article = "the" if kind in {"id", "path"} else "a"
            self.problem(where, f"{value} is {article} {kind} of another lab")
            return
        self.taken[kind].add(value)

    def lab(self, where: str, row: Any) -> TableLab | None:
        if not isinstance(row, dict):
            self.problem(where, "must be an object")
            return None
        self.unknown(where, row, LAB_FIELDS)
        lab_id = self.name(
            f"{where}.id", row.get("id"), ID, "must be a lower case name, such as chaos"
        )
        self.own(f"{where}.id", "id", lab_id)
        path = row.get("path")
        if not (isinstance(path, str) and ID.fullmatch(path)) or path in TAKEN_PATHS:
            self.problem(
                f"{where}.path", "must be a lower case name that is not api or kit"
            )
            path = ""
        self.own(f"{where}.path", "path", path)
        kind = row.get("kind")
        if kind not in KINDS:
            self.problem(f"{where}.kind", f"must be one of {', '.join(KINDS)}")
        environment = self.name(
            f"{where}.environment",
            row.get("environment"),
            ID,
            "must be a lower case name, such as lab",
        )
        uses = self.uses(f"{where}.uses", row.get("uses", []), lab_id)
        services = self.names(f"{where}.services", row.get("services"), "service")
        if isinstance(row.get("services"), list) and not row["services"] and not uses:
            self.problem(f"{where}.services", "must name one service at least")
        volumes = self.names(f"{where}.volumes", row.get("volumes"), "volume")
        reset = tuple(
            self.call(f"{where}.reset[{index}]", call, services, uses)
            for index, call in enumerate(self.items(f"{where}.reset", row.get("reset")))
        )
        check = tuple(
            self.lesson(f"{where}.check[{index}]", lesson, kind)
            for index, lesson in enumerate(
                self.items(f"{where}.check", row.get("check"))
            )
        )
        return TableLab(
            id=lab_id,
            path=path or "",
            kind=kind if kind in KINDS else "",
            environment=environment,
            services=services,
            volumes=volumes,
            reset=reset,
            check=check,
            uses=uses,
        )

    def names(self, where: str, value: Any, kind: str) -> tuple[str, ...]:
        """The compose names of a list; each belongs to this lab alone."""
        found = []
        for index, item in enumerate(self.items(where, value)):
            name = self.name(
                f"{where}[{index}]",
                item,
                NAME,
                "must be a compose name, such as lab-data",
            )
            self.own(where, kind, name)
            found.append(name)
        return tuple(found)

    def call(
        self,
        where: str,
        value: Any,
        services: tuple[str, ...],
        uses: tuple[str, ...] = (),
    ) -> ResetCall:
        row = value if isinstance(value, dict) else {}
        if not isinstance(value, dict):
            self.problem(where, "must be an object")
        self.unknown(where, row, CALL_FIELDS)
        service = row.get("service")
        if service not in services and uses:
            # A service of a lab it uses: known once every lab is read.
            self.calls_to_used.append((f"{where}.service", str(service), uses))
        elif service not in services:
            self.problem(f"{where}.service", f"{service} is not a service of this lab")
        base = self.name(
            f"{where}.base",
            row.get("base"),
            BASE,
            "must be a setting of the shell such as LAB_TARGET_URL",
        )
        path = row.get("path")
        if not isinstance(path, str) or not path.startswith("/"):
            self.problem(f"{where}.path", "must start with /")
        method = row.get("method", "POST")
        if method not in METHODS:
            self.problem(f"{where}.method", f"must be one of {', '.join(METHODS)}")
        auth = row.get("auth", "none")
        if auth not in AUTHS:
            self.problem(f"{where}.auth", f"must be one of {', '.join(AUTHS)}")
        return ResetCall(
            str(service),
            base,
            str(path),
            str(method),
            str(auth),
            self.body(f"{where}.body", row.get("body", {})),
            self.timeout(f"{where}.timeout_s", row.get("timeout_s", RESET_TIMEOUT_S)),
        )

    def body(self, where: str, value: Any) -> dict[str, Any]:
        """The JSON object a reset call sends."""
        if isinstance(value, dict):
            return value
        self.problem(where, "must be a JSON object, such as {}")
        return {}

    def timeout(self, where: str, value: Any) -> int:
        """The seconds a reset call waits for its answer."""
        if type(value) is int and 1 <= value <= MAX_RESET_TIMEOUT_S:
            return value
        self.problem(where, f"must be whole seconds from 1 to {MAX_RESET_TIMEOUT_S}")
        return RESET_TIMEOUT_S

    def lesson(self, where: str, value: Any, kind: Any) -> Lesson:
        row = value if isinstance(value, dict) else {}
        if not isinstance(value, dict):
            self.problem(where, "must be an object")
        self.unknown(where, row, LESSON_FIELDS)
        lesson = self.name(
            f"{where}.lesson",
            row.get("lesson"),
            ID,
            "must be a lower case name, such as latency",
        )
        experiment = row.get("experiment")
        if kind == "tour" and not (
            isinstance(experiment, str) and ID.fullmatch(experiment)
        ):
            self.problem(
                f"{where}.experiment", "a lesson of the tour picks an experiment"
            )
        if kind != "tour" and experiment is not None:
            self.problem(
                f"{where}.experiment", "only a lesson of the tour picks an experiment"
            )
        return Lesson(
            lesson,
            experiment if isinstance(experiment, str) else None,
            self.choice(f"{where}.choice", row.get("choice"), kind),
        )

    def choice(self, where: str, choice: Any, kind: Any) -> int | None:
        """The choice of a lesson of a predict lab; no other lesson has one."""
        if kind != "predict":
            if choice is not None:
                self.problem(where, "only a lesson of a predict lab names a choice")
            return None
        if type(choice) is int and choice >= 0:
            return choice
        self.problem(
            where,
            "a lesson of a predict lab names its choice: the place of the answer, from 0",
        )
        return None

"""The journal reader of scripts/check-proof-journals.py, shared with the labs.

`read_toon` reads a journal in the layout the Tumult CLI writes, not every
TOON document. `facts` gives what a check is compared with: the status, the
hypothesis before and after, the rollbacks, the load result and its
numbers (`load.throughput_rps`, `load.latency_p95_ms` and the others of
`LOAD_FACTS`, by the names of the load metrics of an objective), the RTO
and the RPO the run measured, and the state of each objective.

This module uses the standard library only, so the script loads it without
the packages of the lab kit.
"""

import json
import re
from typing import Any

INDENT = 2
KEY_LINE = re.compile(
    r"""(?:"((?:[^"\\]|\\.)*)"|([^\s:\[{"]+))(?:\[(\d+)(:?)\])?(?:\{(.*)\})?:(?: (.*))?"""
)
FIELD = re.compile(r"""("(?:[^"\\]|\\.)*"|[^,{}"]*)([,{}]|$)""")
ROW_KEY = re.compile(r"""(?:"((?:[^"\\]|\\.)*)"|([^:"]+)):(?: (.*))?""")
CELL = re.compile(r"""(?:"(?:[^"\\]|\\.)*"|[^,])+""")
NUMBER = re.compile(r"-?(?:0|[1-9]\d*)(\.\d+)?([eE][+-]?\d+)?")
WORDS = {"true": True, "false": False, "null": None}
# The numbers of the load result a check can read, each as the fact
# `load.<name>`. A journal with no load result gives None for each.
LOAD_FACTS = (
    "throughput_rps",
    "latency_p50_ms",
    "latency_p95_ms",
    "latency_p99_ms",
    "error_rate",
    "total_requests",
)


class Lines:
    """The lines of a document that are not blank, read one at a time."""

    def __init__(self, text: str) -> None:
        numbered = enumerate(text.splitlines(), start=1)
        self.rows = [
            (len(raw) - len(raw.lstrip(" ")), raw.strip(), number)
            for number, raw in numbered
            if raw.strip()
        ]
        self.at = 0

    def indent(self) -> int:
        """The indent of the next line, or -1 at the end."""
        return self.rows[self.at][0] if self.at < len(self.rows) else -1

    def content(self) -> str:
        return self.rows[self.at][1]

    def take(self) -> tuple[int, str, int]:
        row = self.rows[self.at]
        self.at += 1
        return row


def scalar(text: str) -> Any:
    """One value: a quoted string, a number, true, false, null or plain text."""
    text = text.strip()
    if text.startswith('"'):
        return json.loads(text)
    if text in WORDS:
        return WORDS[text]
    number = NUMBER.fullmatch(text)
    if not number:
        return text
    return float(text) if number[1] or number[2] else int(text)


def fields_of(text: str) -> list[tuple[str, ...]]:
    """The fields of a table, each as the keys that lead to its value: a field
    `at{from,to}` gives `("at", "from")` and `("at", "to")`."""
    paths: list[tuple[str, ...]] = []
    above: list[str] = []
    for name, mark in FIELD.findall(text):
        if name:
            path = (*above, str(scalar(name)))
        if mark == "{":
            above.append(path[-1])
            continue
        if name:
            paths.append(path)
        if mark == "}":
            above.pop()
    return paths


def row_of(fields: list[tuple[str, ...]], text: str) -> dict[str, Any]:
    """One row of a table as a dict."""
    row: dict[str, Any] = {}
    for path, value in zip(fields, cells(text), strict=False):
        into = row
        for key in path[:-1]:
            into = into.setdefault(key, {})
        into[path[-1]] = value
    return row


def cells(text: str) -> list[Any]:
    """The comma-separated values of a row. A comma inside quotes is text."""
    return [scalar(cell) for cell in CELL.findall(text)]


def read_toon(text: str) -> dict[str, Any]:
    """The document as dicts and lists. Raises ValueError with a line number."""
    lines = Lines(text)
    document = read_object(lines, 0, {})
    if lines.indent() != -1:
        raise ValueError(f"line {lines.take()[2]}: unexpected indent")
    return document


def read_object(lines: Lines, indent: int, into: dict[str, Any]) -> dict[str, Any]:
    """Read the `key:` lines at `indent` into `into`."""
    while lines.indent() == indent:
        _, content, number = lines.take()
        read_field(lines, indent, content, number, into)
    return into


def read_field(
    lines: Lines, indent: int, content: str, number: int, into: dict[str, Any]
) -> None:
    """Read one `key:` line, and the lines below that belong to it."""
    match = KEY_LINE.fullmatch(content)
    if not match:
        raise ValueError(f"line {number}: not a key line: {content}")
    quoted, plain, length, keyed, fields, rest = match.groups()
    key = plain if quoted is None else json.loads(f'"{quoted}"')
    if length is None:
        into[key] = read_plain(lines, indent, rest)
        return
    values: Any = (
        read_keyed(lines, indent + INDENT, fields or "")
        if keyed
        else read_list(lines, indent + INDENT, fields, rest)
    )
    if len(values) != int(length):
        raise ValueError(
            f"line {number}: {key} names {length} values and has {len(values)}"
        )
    into[key] = values


def read_plain(lines: Lines, indent: int, rest: str | None) -> Any:
    """The value of a key without a length: a scalar or an object below it."""
    if rest is not None:
        return [] if rest.strip() == "[]" else scalar(rest)
    if lines.indent() <= indent:
        return {}
    return read_object(lines, indent + INDENT, {})


def read_list(
    lines: Lines, indent: int, fields: str | None, rest: str | None
) -> list[Any]:
    """A list: inline values, the rows of a table, or `- ` items."""
    if rest is not None:
        return cells(rest)
    if fields is not None:
        names = fields_of(fields)
        return [row_of(names, row) for row in rows_at(lines, indent)]
    items = []
    while lines.indent() == indent and lines.content().startswith("-"):
        _, content, number = lines.take()
        items.append(read_item(lines, indent + INDENT, content[1:].strip(), number))
    return items


def read_keyed(lines: Lines, indent: int, fields: str) -> dict[str, Any]:
    """A table with a key for each row, `key[N:]{a,b}:`: an object of objects."""
    names = fields_of(fields)
    entries: dict[str, Any] = {}
    for row in rows_at(lines, indent):
        match = ROW_KEY.fullmatch(row)
        if not match:
            raise ValueError(f"not a row with a key: {row}")
        quoted, plain, values = match.groups()
        key = plain if quoted is None else json.loads(f'"{quoted}"')
        entries[key] = row_of(names, values or "")
    return entries


def rows_at(lines: Lines, indent: int) -> list[str]:
    rows = []
    while lines.indent() == indent:
        rows.append(lines.take()[1])
    return rows


def read_item(lines: Lines, indent: int, content: str, number: int) -> Any:
    """One list item: an object when its first line is a `key:` line."""
    if not KEY_LINE.fullmatch(content):
        return scalar(content)
    item: dict[str, Any] = {}
    read_field(lines, indent, content, number, item)
    return read_object(lines, indent, item)


def facts(journal: dict[str, Any]) -> dict[str, Any]:
    """What an expectation is compared with."""

    def met(block: object) -> Any:
        return block.get("met") if isinstance(block, dict) else None

    objectives = journal.get("objectives") or {}
    verdicts = objectives.get("verdicts") or []
    load = journal.get("load_result")
    measured = load if isinstance(load, dict) else {}
    return {
        "status": journal.get("status"),
        "hypothesis_before": met(journal.get("steady_state_before")),
        "hypothesis_after": met(journal.get("steady_state_after")),
        "rollbacks": len(journal.get("rollback_results") or []),
        "rollback_failures": journal.get("rollback_failures"),
        "load_result": load is not None,
        **{f"load.{name}": measured.get(name) for name in LOAD_FACTS},
        "objectives": {row["nfr_id"]: row["state"] for row in verdicts},
        "rto_measured_s": objectives.get("rto_measured_s"),
        "rpo_measured_s": objectives.get("rpo_measured_s"),
    }

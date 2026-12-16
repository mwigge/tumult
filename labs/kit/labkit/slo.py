"""The SLO of a lab target, checked on each run with `tumult slo check`.

A lab with a target keeps one SLO file for it, next to its lessons. Once a
run ended, the lab runs

    tumult slo check <SLO file> --journal <journal of the run>

which needs no daemon and opens no lake, so it works in the demo stack and
in a lab alone. Each probe sample of the run is one event of the SLO, and
the probe stands for the operation the SLO names. `read_check` reads what
the command printed and its exit code into the `slo_check` of the run
record:

    {
        "slo": "lab-checkout-availability",
        "result": "missed",            # met, missed or nothing_to_judge
        "good": 52, "valid": 62, "attainment": 0.839,
        "target": 0.995, "window_days": 30, "probes": ["checkout"],
        "exit_code": 1,
        "command": "tumult slo check checkout.slo.yaml --journal tumult-<run id>.toon",
        "output": [...],               # the lines the command printed
        "words": "Missed by this run: ...",
        "band": "freeze",              # the test advice of the events
        "reason": "The error budget is spent: ...",
    }

`command` names the journal as the learner saves it with Tumult journal,
`tumult-<run id>.toon`, so they can run the same check on it. `result` is
None when the command did not run or printed no result; then `words` says
why. A run lasts minutes and an SLO weeks, so the check says
what this run did to the SLO, not whether the SLO is met over its window.
The same goes for the test advice: `band` (room, care, protect or freeze)
and `reason` come from the line `Test advice:` of the command, the band
and the reason that `--json` gives as `test_advice`, and say what the
events of this run alone leave of the error budget. A check with no event
has no advice: both are None.

`check_facts` gives the facts a lesson check may read: `slo_check.result`,
`slo_check.attainment`, `slo_check.good_events`,
`slo_check.valid_events`, `slo_check.band` and `slo_check.reason`, all
None when the run has no check.
"""

import asyncio
import json
import logging
import os
import re
from collections.abc import Mapping
from pathlib import Path
from typing import Any

LOGGER = logging.getLogger(__name__)
# What `tumult slo check` found, by its exit code.
RESULTS = ("met", "missed", "nothing_to_judge")
EXIT_CODES = {0: "met", 1: "missed", 4: "nothing_to_judge"}
# The bands of the test advice of an SLO, from the most room to none.
BANDS = ("room", "care", "protect", "freeze")
CHECK_TIMEOUT_S = 30.0
# The run id in the command of a check that knows no run.
ANY_RUN = "<run id>"
ID_LINE = re.compile(r"^id: *([a-z0-9-]+) *$", re.M)
SLO_LINE = re.compile(
    r"^SLO (?P<id>\S+): (?:availability|latency), target (?P<target>[0-9.]+) % "
    r"over (?P<days>[0-9]+) days$"
)
READ_LINE = re.compile(r"^Read (?P<valid>[0-9]+) samples of the probes (?P<probes>.+)$")
ATTAINMENT_LINE = re.compile(
    r"^Attainment: [0-9.]+ % \((?P<good>[0-9]+) good of (?P<valid>[0-9]+)\)$"
)
ADVICE_LINE = re.compile(
    r"^Test advice: (?P<band>" + "|".join(BANDS) + r")\. (?P<reason>.+)$"
)
NO_SAMPLE_LINE = re.compile(
    r"^No sample of the probes (?P<asked>.+) in the run\. Its probes: (?P<seen>.+?)\."
)
MET_LINE = "Target met by this run: "
MISSED_LINE = "Target missed by this run: "
NO_PROBE_SAMPLE = "The run has no probe sample."
ON_PURPOSE = (
    "A lesson that breaks a promise on purpose misses the SLO too: the checks "
    "of the lesson decide whether it is done."
)
FACTS = (
    "slo_check.result",
    "slo_check.attainment",
    "slo_check.good_events",
    "slo_check.valid_events",
    "slo_check.band",
    "slo_check.reason",
)


def slo_id(path: Path) -> str | None:
    """The id the SLO file at `path` names on its `id:` line, if any."""
    found = ID_LINE.search(path.read_text(encoding="utf-8"))
    return found[1] if found else None


def check_arguments(slo: Path, journal: Path) -> list[str]:
    """The arguments of `tumult slo check` for the SLO file and the journal."""
    return ["slo", "check", str(slo), "--journal", str(journal)]


def check_command(slo: Path, run_id: str) -> str:
    """The check as the learner runs it on the journal they saved: Tumult
    journal on the page of a run saves it as `tumult-<run id>.toon`
    (labkit.run_api)."""
    return f"tumult slo check {slo.name} --journal tumult-{run_id}.toon"


def percent(share: float) -> str:
    """A share from 0 to 1 as `tumult slo check` prints it, such as 99.5 %."""
    text = f"{share * 100:.2f}".rstrip("0").rstrip(".")
    return f"{text} %"


def _empty(slo: Path, code: int | None, lines: list[str]) -> dict[str, Any]:
    return {
        "slo": slo_id(slo),
        "result": None,
        "good": None,
        "valid": None,
        "attainment": None,
        "target": None,
        "window_days": None,
        "probes": [],
        "exit_code": code,
        "command": check_command(slo, ANY_RUN),
        "output": lines,
        "words": "",
        "band": None,
        "reason": None,
    }


def did_not_run(slo: Path, reason: str, code: int | None = None) -> dict[str, Any]:
    """The check of a run whose command did not run or gave no result."""
    check = _empty(slo, code, [])
    check["words"] = f"The check did not run: {reason}"
    return check


def _read_lines(check: dict[str, Any], lines: list[str]) -> None:
    """Fill `check` with the numbers the lines of the command give."""
    for line in lines:
        if found := SLO_LINE.match(line):
            check["slo"] = found["id"]
            check["target"] = float(found["target"]) / 100
            check["window_days"] = int(found["days"])
        elif found := READ_LINE.match(line):
            check["probes"] = found["probes"].split(", ")
        elif found := ATTAINMENT_LINE.match(line):
            check["good"], check["valid"] = int(found["good"]), int(found["valid"])
        elif found := ADVICE_LINE.match(line):
            check["band"], check["reason"] = found["band"], found["reason"]


def _shown(result: str | None, lines: list[str]) -> bool:
    """Whether the lines say the result the exit code gives."""
    if result == "met":
        return any(line.startswith(MET_LINE) for line in lines)
    if result == "missed":
        return any(line.startswith(MISSED_LINE) for line in lines)
    return result == "nothing_to_judge"


def _nothing_words(lines: list[str]) -> str:
    for line in lines:
        if found := NO_SAMPLE_LINE.match(line):
            return (
                f"Nothing to judge: the run has no sample of {found['asked']}, "
                f"the probe the SLO reads. Its probes: {found['seen']}."
            )
    return "Nothing to judge: the run has no probe sample."


def _error_of(line: str) -> str:
    """The error a line of the errors of Tumult says: the `error.message` of
    a JSON log line, else the line as it is."""
    try:
        logged = json.loads(line)
    except ValueError:
        return line
    message = logged.get("error.message") if isinstance(logged, dict) else None
    return message if isinstance(message, str) else line


def _words(check: dict[str, Any], lines: list[str]) -> str:
    result = check["result"]
    if result == "nothing_to_judge":
        return _nothing_words(lines)
    counted = (
        f"{check['good']} of {check['valid']} samples of "
        f"{', '.join(check['probes'])} were good ({percent(check['attainment'])})"
    )
    target = percent(check["target"])
    if result == "met":
        return f"Met by this run: {counted}, at or above the target of {target}."
    return f"Missed by this run: {counted}, below the target of {target}. {ON_PURPOSE}"


def read_check(slo: Path, code: int, out: str, err: str) -> dict[str, Any]:
    """The check of a run from what `tumult slo check` printed on `out` and
    `err`, and its exit `code`."""
    lines = out.splitlines()
    result = EXIT_CODES.get(code)
    check = _empty(slo, code, lines)
    _read_lines(check, lines)
    complete = check["target"] is not None and (
        result == "nothing_to_judge" or check["valid"]
    )
    if not _shown(result, lines) or not complete:
        said = _error_of(
            (err.strip().splitlines() or lines or ["it printed nothing"])[-1]
        )
        LOGGER.warning("tumult slo check gave no result (exit %s): %s", code, said)
        check["words"] = f"The check did not run: {said}"
        return check
    check["result"] = result
    if result == "nothing_to_judge":
        check["good"], check["valid"] = 0, 0
    else:
        check["attainment"] = check["good"] / check["valid"]
    check["words"] = _words(check, lines)
    return check


def check_facts(check: Mapping[str, Any] | None) -> dict[str, object]:
    """The facts a lesson check may read of the SLO check of a run."""
    if not check:
        return dict.fromkeys(FACTS)
    return {
        "slo_check.result": check.get("result"),
        "slo_check.attainment": check.get("attainment"),
        "slo_check.good_events": check.get("good"),
        "slo_check.valid_events": check.get("valid"),
        "slo_check.band": check.get("band"),
        "slo_check.reason": check.get("reason"),
    }


async def run_check(
    tumult_bin: str,
    slo: Path,
    journal: Path,
    folder: Path,
    *,
    timeout_s: float = CHECK_TIMEOUT_S,
) -> dict[str, Any]:
    """Run `tumult slo check` on the journal in `folder`, the folder of the
    run, and read its result. The command of the check names the journal
    the learner saves of that run.

    A command that does not start, or does not answer within `timeout_s`, is
    a check that did not run, with the reason. A stop of the run ends the
    command too.
    """
    check = await _checked(tumult_bin, slo, journal, folder, timeout_s)
    check["command"] = check_command(slo, folder.name)
    return check


async def _checked(
    tumult_bin: str, slo: Path, journal: Path, folder: Path, timeout_s: float
) -> dict[str, Any]:
    try:
        process = await asyncio.create_subprocess_exec(
            tumult_bin,
            *check_arguments(slo, journal),
            stdout=asyncio.subprocess.PIPE,
            stderr=asyncio.subprocess.PIPE,
            cwd=folder,
            env={"PATH": os.defpath, "HOME": str(folder), "NO_COLOR": "1"},
            start_new_session=True,
        )
    except OSError as error:
        LOGGER.warning("tumult slo check did not start: %s", error)
        return did_not_run(slo, f"tumult did not start ({error}).")
    try:
        out, err = await asyncio.wait_for(process.communicate(), timeout_s)
    except (TimeoutError, asyncio.CancelledError) as error:
        process.kill()
        await process.wait()
        if isinstance(error, asyncio.CancelledError):
            raise
        LOGGER.warning("tumult slo check did not answer within %g s", timeout_s)
        return did_not_run(
            slo,
            f"tumult slo check did not answer within {timeout_s:g} s, so the "
            "lab stopped it.",
        )
    return read_check(
        slo,
        -1 if process.returncode is None else process.returncode,
        out.decode(errors="replace"),
        err.decode(errors="replace"),
    )

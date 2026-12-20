"""Lesson checks judged on the run's own Tumult journal.

A lab runs `tumult run ... --journal-path <run folder>/journal.toon`, so the
journal of a run is `RunLifecycle.journal_path(run_id)`. Tumult writes every
journal as TOON. `journal_facts` reads it with the reader that
scripts/check-proof-journals.py uses (`labkit.journal_reader`), so every lab
judges the same facts as the proof checks of the repository:

    {
        "status": "completed",
        "hypothesis_before": True,
        "hypothesis_after": True,
        "rollbacks": 2,
        "rollback_failures": 0,
        "load_result": True,
        "load.throughput_rps": 191.2,
        "load.latency_p50_ms": 20.6,
        "load.latency_p95_ms": 21.9,
        "load.latency_p99_ms": 23.1,
        "load.error_rate": 0,
        "load.total_requests": 5739,
        "rto_measured_s": 4.1,
        "rpo_measured_s": None,
        "objectives.rto": "met",
        "step.orders-app-writes-to-the-standby": "lab-pg-standby:5432",
    }

There is one `objectives.<id>` key for each objective the journal judged,
and one `step.<name>` key for each step of the method that printed
something: the text it printed, such as the server an app writes to. A
`tumult-http` step prints one line of JSON with the body it got; when that
body is a JSON object, each value in it is a fact too, such as
`step.orders-app-writes-to-the-standby.body.server`.
The `load.` facts are None when the run had no load. `rto_measured_s` is
None when the run saw no outage, or did not recover.

A run under load that saw an outage and recovered also has the `windows.`
facts: how many windows of the load overlap the outage
(`windows.during_outage`), how many of those had errors
(`windows.with_errors_during_outage`), and whether the windows span the
whole outage (`windows.cover_outage`). Each SLO an objective names
(`slo_impacts`) gives `slo.<SLO id>.budget_burned`, `.downtime_seen_s`,
`.bad_events`, `.valid_events` and `.rts_met`: whether the outage, handled
as fast as in the run, meets the criterion of RTS 2024/1772 Art. 9(3),
None when the run cannot tell. `.band_at_start` is the band of the test
advice the SLO had when the run started (`advice_at_start`), None when the
run could not read the budget of the SLO.

A lab that runs `tumult gameday run` judges the journal of the GameDay. It
gives the score of the day and its parts (`gameday.score`,
`gameday.pass_rate`, `gameday.recovery`, `gameday.load_impact`,
`gameday.compliance`; None for a part that was not measured), the number
of runs (`gameday.runs`), whether the day stopped before its last
experiment (`gameday.stopped`), and whether it passed: it ran every
experiment and its score is 0.90 or more (`gameday.passed`), the rule of
the exit code of `tumult gameday run`. The `load.` facts are those of the
shared load. Each run of the day gives the facts of one run above as
`run.<n>.<fact>`, from 1, such as `run.2.objectives.rto`.
A fact the journal does not hold is None. `check_results` gives each check
of a lesson with the value the journal holds and whether it passed, as the
learner sees it. A run without a journal, or with one that cannot be read,
raises `JournalError`: its checks never pass.
"""

import json
from collections.abc import Mapping
from pathlib import Path
from typing import Any

from labkit import journal_reader
from labkit.manifest import Lesson

# The overall score a GameDay needs for `tumult gameday run` to exit 0, as
# ResilienceScore::SCORE_BAR of tumult-core has it.
SCORE_BAR = 0.90
# The parts of the score of a GameDay journal, as `gameday.<name>` facts,
# by their fields in `resilience_score`.
SCORE_PARTS = {
    "score": "overall",
    "pass_rate": "pass_rate",
    "recovery": "recovery_compliance",
    "load_impact": "load_impact_tolerance",
    "compliance": "compliance_coverage",
}
# The facts of the shared load of a GameDay: the load facts of one run.
LOAD_NAMES = frozenset(
    {"load_result", *(f"load.{name}" for name in journal_reader.LOAD_FACTS)}
)


class JournalError(ValueError):
    """The run has no journal a lesson can be judged on."""


def read_journal(path: Path | None) -> dict[str, Any]:
    """The journal at `path` as dicts and lists; a JournalError when there is none."""
    if path is None or not path.is_file():
        raise JournalError(
            "The run left no Tumult journal, so no check of the lesson can pass."
        )
    try:
        return journal_reader.read_toon(path.read_text(encoding="utf-8"))
    except (OSError, UnicodeError, ValueError) as error:
        raise JournalError(
            f"The Tumult journal of the run cannot be read: {error}"
        ) from error


def journal_facts(path: Path | None) -> dict[str, object]:
    """The facts of the journal at `path`; a JournalError when there is none.
    The journal of a GameDay gives the facts of the day and of each run."""
    journal = read_journal(path)
    if "gameday_id" in journal:
        return _day_facts(journal)
    return _run_facts(journal, "it has no status")


def _wrong_shape(error: Exception) -> JournalError:
    return JournalError(
        "The Tumult journal of the run cannot be read: "
        f"a part has the wrong shape ({type(error).__name__}: {error})"
    )


def _reader_facts(journal: dict[str, Any]) -> dict[str, Any]:
    try:
        return journal_reader.facts(journal)
    except (AttributeError, KeyError, TypeError) as error:
        raise _wrong_shape(error) from error


def _day_facts(journal: dict[str, Any]) -> dict[str, object]:
    """The facts of a GameDay journal: its score and the parts of it, its
    runs, whether it stopped and whether it passed, the numbers of its shared
    load, and the facts of each run as `run.<n>.<fact>`."""
    runs = journal.get("experiment_journals")
    score = journal.get("resilience_score") or {}
    if not isinstance(runs, list) or not isinstance(score, dict):
        raise _wrong_shape(TypeError("experiment_journals or resilience_score"))
    overall = score.get("overall")
    stopped = journal.get("stopped") is not None
    reached = (
        isinstance(overall, (int, float))
        and not isinstance(overall, bool)
        and overall >= SCORE_BAR
    )
    found: dict[str, object] = {
        f"gameday.{name}": score.get(field) for name, field in SCORE_PARTS.items()
    } | {
        "gameday.runs": len(runs),
        "gameday.stopped": stopped,
        "gameday.passed": not stopped and reached,
    }
    load = _reader_facts(journal)
    found |= {name: value for name, value in load.items() if name in LOAD_NAMES}
    for number, run in enumerate(runs, start=1):
        if not isinstance(run, dict):
            raise _wrong_shape(TypeError(f"run {number} of the GameDay"))
        facts = _run_facts(run, f"run {number} of the GameDay has no status")
        found |= {f"run.{number}.{name}": value for name, value in facts.items()}
    return found


def _run_facts(journal: dict[str, Any], no_status: str) -> dict[str, object]:
    """The facts of the journal of one run; `no_status` says what lacks a
    status when it has none."""
    found = _reader_facts(journal)
    if not isinstance(found["status"], str):
        raise JournalError(
            f"The Tumult journal of the run is not a journal: {no_status}."
        )
    objectives = found.pop("objectives")
    return (
        found
        | {f"objectives.{name}": state for name, state in objectives.items()}
        | _printed(journal)
        | _windows(journal)
        | _slo_costs(journal)
    )


def _whole(value: object) -> bool:
    return isinstance(value, int) and not isinstance(value, bool)


def _seconds(value: object) -> bool:
    return isinstance(value, (int, float)) and not isinstance(value, bool)


def _windows(journal: dict[str, Any]) -> dict[str, object]:
    """What the windows of the load saw of the outage, as `windows.<fact>`.

    A window spans `duration_s` from `ts_ns`. It saw the outage when the two
    overlap. A run with no window, no outage or no recovery has no window
    facts, so a check of them fails.
    """
    load = journal.get("load_result")
    post = journal.get("post_result")
    if not isinstance(load, dict) or not isinstance(post, dict):
        return {}
    start, end = post.get("outage_started_at_ns"), post.get("recovered_at_ns")
    spans = [
        (window["ts_ns"], window["ts_ns"] + round(window["duration_s"] * 1e9), window)
        for window in load.get("samples") or []
        if isinstance(window, dict)
        and _whole(window.get("ts_ns"))
        and _seconds(window.get("duration_s"))
    ]
    if not spans or not _whole(start) or not _whole(end):
        return {}
    seen = [window for begin, stop, window in spans if begin < end and stop > start]
    errors = [window for window in seen if (window.get("error_rate") or 0) > 0]
    return {
        "windows.during_outage": len(seen),
        "windows.with_errors_during_outage": len(errors),
        "windows.cover_outage": min(item[0] for item in spans) <= start
        and max(item[1] for item in spans) >= end,
    }


def _slo_costs(journal: dict[str, Any]) -> dict[str, object]:
    """What the run cost each SLO it names, as `slo.<SLO id>.<fact>`."""
    found: dict[str, object] = {}
    for impact in journal.get("slo_impacts") or []:
        if not isinstance(impact, dict) or not isinstance(impact.get("slo_id"), str):
            continue
        name = f"slo.{impact['slo_id']}"
        for fact in ("budget_burned", "downtime_seen_s", "bad_events", "valid_events"):
            found[f"{name}.{fact}"] = impact.get(fact)
        rts = impact.get("rts")
        found[f"{name}.rts_met"] = (
            rts.get("criterion_met") if isinstance(rts, dict) else None
        )
        advice = impact.get("advice_at_start")
        found[f"{name}.band_at_start"] = (
            advice.get("band") if isinstance(advice, dict) else None
        )
    return found


def _printed(journal: dict[str, Any]) -> dict[str, object]:
    """What each step of the method printed, as `step.<name>`, and each value
    of the JSON body a tumult-http step got, as `step.<name>.body.<key>`. A
    step that printed nothing has no fact, so a check of it fails."""
    steps = journal.get("method_results") or []
    found: dict[str, object] = {}
    for step in steps:
        if not (
            isinstance(step, dict)
            and isinstance(step.get("name"), str)
            and isinstance(step.get("output"), str)
        ):
            continue
        name = f"step.{step['name']}"
        found[name] = step["output"]
        found |= _body_values(name + ".body", _http_body(step["output"]))
    return found


def _json_object(text: object) -> dict[str, Any] | None:
    """`text` read as a JSON object; None when it is no JSON object."""
    if not isinstance(text, str):
        return None
    try:
        value = json.loads(text)
    except ValueError:
        return None
    return value if isinstance(value, dict) else None


def _http_body(printed: str) -> dict[str, Any] | None:
    """The JSON object a tumult-http step got as its body, from the line the
    step printed; None for any other line."""
    line = _json_object(printed)
    return _json_object(line.get("body")) if line else None


def _body_values(prefix: str, body: dict[str, Any] | None) -> dict[str, object]:
    """Each text, number, true, false or null of `body`, named `<prefix>.<key>`
    with a `.<key>` for each object it is in. A list gives nothing."""
    found: dict[str, object] = {}
    for key, value in (body or {}).items():
        if isinstance(value, dict):
            found |= _body_values(f"{prefix}.{key}", value)
        elif not isinstance(value, list):
            found[f"{prefix}.{key}"] = value
    return found


def check_results(lesson: Lesson, facts: Mapping[str, object]) -> list[dict]:
    """Each check of the lesson, the value the journal holds and whether it passed.

    The checks keep their manifest order. `Lesson.failed_checks` judges them.
    """
    failed = lesson.failed_checks(facts)
    return [
        {
            "fact": check.fact,
            "op": check.op,
            "value": check.value,
            "seen": facts.get(check.fact),
            "passed": check not in failed,
        }
        for check in lesson.checks
    ]

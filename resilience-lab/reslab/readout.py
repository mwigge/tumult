"""What the page of the resilience lab reads from the journal of a run.

`outage_windows` gives each window of the load with whether it saw the
outage. `slo_readout` gives what the outage cost the SLO the run names, from
the block `slo_impacts` that `tumult run --slo` writes: the share of the
error budget, and the outage read against the RTS 2024/1772 preset, as
numbers and in plain words.

The preset reads one criterion of a major incident, the duration and
service downtime of Art. 9(3). The words say whether the outage, handled as
fast as in the run, crosses the duration threshold. They never call it a
major incident: that needs a second criterion, which a run does not
measure.

`missed_promises` says each objective the run breached in plain words: the
p95 and the failed checkouts of the load as this lab says them, the RTO and
the RPO as the DR lab says them.

The journal of a GameDay reads in three parts. `day_readout` gives the score
of the day and its parts against the bar of 0.90, and says in words why
`tumult gameday run` exited as it did. `day_runs` gives each run with its
verdicts, its time in the day and the forecast it was judged on.
`day_windows` gives the windows of the shared load, each with the run it
saw: the windows belong to the day, and no run has windows of its own.
"""

import json
from typing import Any, TypeGuard

from drlab.engine import missed_targets, objective_states, recovery_numbers
from labkit.journal import SCORE_BAR
from reslab.words import duration_words

# The limb of Art. 9(3) for a service that supports critical or important
# functions: service downtime over 2 hours.
DOWNTIME_LIMB = "rts1772.art9.3.b"
DOWNTIME_LIMIT_S = 7200
NO_OUTAGE = "The SLO saw no outage, so there is nothing to read against RTS 2024/1772."
NO_ALERT = (
    "No alert of the SLO fires at the error share of this outage, so nothing "
    "would detect it, and the run cannot tell how long it would last."
)


def _number(value: object) -> TypeGuard[int | float]:
    return isinstance(value, (int, float)) and not isinstance(value, bool)


def _outage(journal: dict[str, Any]) -> tuple[int, int] | None:
    """When the outage the probes saw began and ended; the end of the run
    when it did not recover. None when the run saw no outage."""
    post = journal.get("post_result") or {}
    start = post.get("outage_started_at_ns") if isinstance(post, dict) else None
    if not _number(start):
        return None
    end = post.get("recovered_at_ns")
    if not _number(end):
        end = journal.get("ended_at_ns")
    return int(start), int(end) if _number(end) else 0


def outage_windows(journal: dict[str, Any]) -> list[dict[str, Any]]:
    """Each window of the load: when it began in seconds from the first, how
    long it ran, its error rate, its p95 and its requests, and whether it
    overlaps the outage the probes saw."""
    load = journal.get("load_result")
    samples = load.get("samples") or [] if isinstance(load, dict) else []
    windows = [
        window
        for window in samples
        if isinstance(window, dict)
        and _number(window.get("ts_ns"))
        and _number(window.get("duration_s"))
    ]
    if not windows:
        return []
    first = windows[0]["ts_ns"]
    outage = _outage(journal)
    rows = []
    for window in windows:
        begin = window["ts_ns"]
        end = begin + round(window["duration_s"] * 1e9)
        rows.append(
            {
                "at_s": round((begin - first) / 1e9, 1),
                "seconds": window["duration_s"],
                "error_rate": window.get("error_rate"),
                "p95_ms": window.get("latency_p95_ms"),
                "requests": window.get("requests"),
                "in_outage": outage is not None
                and begin < outage[1]
                and end > outage[0],
            }
        )
    return rows


def _percent(share: float) -> str:
    value = share * 100
    return f"{value:.2f} %" if value < 1 else f"{value:.1f} %"


def _budget_words(slo: dict[str, Any]) -> str:
    if slo["budget_burned_pct"] is None:
        return "The run gave the SLO no events, so it cannot say what the outage cost."
    cost = _percent(slo["budget_burned_pct"] / 100)
    if not slo["downtime_seen_s"]:
        return (
            f"The SLO saw no outage: the run cost {cost} of its error budget of "
            f"{slo['window_days']} days."
        )
    return (
        f"The outage cost {cost} of the error budget of {slo['window_days']} "
        f"days: {duration_words(slo['downtime_seen_s'])} of the "
        f"{slo['budget_minutes']:g} minutes of full outage that a target of "
        f"{slo['target'] * 100:g} % allows."
    )


def _rts(rts: object) -> dict[str, Any] | None:
    """The numbers of the RTS reading the page shows, for the downtime limb."""
    if not isinstance(rts, dict):
        return None
    limbs = rts.get("limbs") or []
    limb = next(
        (
            item
            for item in limbs
            if isinstance(item, dict) and item.get("limb") == DOWNTIME_LIMB
        ),
        {},
    )
    return {
        "time_to_detect_s": rts.get("time_to_detect_s"),
        "detected_by": rts.get("detected_by"),
        "time_to_act_s": rts.get("time_to_act_s"),
        "time_to_recover_s": rts.get("time_to_recover_s"),
        "projected_downtime_s": rts.get("projected_downtime_s"),
        "limit_s": limb.get("over_s", DOWNTIME_LIMIT_S),
        "time_left_to_act_s": limb.get("time_left_to_act_s"),
        "met": rts.get("criterion_met"),
    }


def _rts_words(slo: dict[str, Any]) -> str:
    rts = slo["rts"]
    if rts is None:
        return NO_OUTAGE
    if slo["recovered"] is False:
        return (
            "The checkout did not work again while Tumult watched, so "
            f"{duration_words(slo['downtime_seen_s'] or 0)} is a lower bound, and "
            "the run cannot tell how the outage reads against RTS 2024/1772."
        )
    if not _number(rts["time_to_detect_s"]) or not _number(rts["projected_downtime_s"]):
        return NO_ALERT
    limit = duration_words(rts["limit_s"])
    said = (
        "Handled as fast as in this run, the outage would last "
        f"{duration_words(rts['projected_downtime_s'])}: the {rts['detected_by']} "
        f"alert fires after {duration_words(rts['time_to_detect_s'])}, the team "
        f"takes {duration_words(rts['time_to_act_s'])} to act, and the checkout "
        f"works again after {duration_words(rts['time_to_recover_s'])}."
    )
    limb = f"the {limit} of service downtime of RTS 2024/1772 Art. 9(3)(b)"
    if rts["met"] is True:
        return (
            f"{said} That is longer than {limb}: it crosses the duration "
            "threshold, which is 1 of the 2 criteria Art. 8(1)(b) needs for a "
            "major incident."
        )
    if rts["met"] is None:
        # Over the limit, for a service whose criticality the run does not name.
        return (
            f"{said} That is longer than {limb}, but the target of the run names "
            "no criticality, so the run cannot tell whether that limb holds for "
            "the service."
        )
    left = rts["time_left_to_act_s"]
    rest = (
        f": the team would have {duration_words(left)} left to act"
        if _number(left) and left > 0
        else ""
    )
    return (
        f"{said} That is below {limb}, so it does not cross the duration "
        f"threshold{rest}."
    )


def slo_readout(journal: dict[str, Any]) -> dict[str, Any] | None:
    """What the run cost the first SLO it names, with the RTS reading of its
    outage; None when the run names no SLO."""
    impacts = journal.get("slo_impacts") or []
    impact = impacts[0] if impacts and isinstance(impacts[0], dict) else None
    if impact is None:
        return None
    target = impact.get("target")
    window_days = impact.get("window_days")
    burned = impact.get("budget_burned")
    slo: dict[str, Any] = {
        "id": impact.get("slo_id"),
        "target": target,
        "window_days": window_days,
        "budget_minutes": (
            round((1 - target) * window_days * 1440, 1)
            if _number(target) and _number(window_days)
            else None
        ),
        "budget_burned_pct": burned * 100 if _number(burned) else None,
        "downtime_seen_s": impact.get("downtime_seen_s"),
        "bad_events": impact.get("bad_events"),
        "valid_events": impact.get("valid_events"),
        "recovered": impact.get("recovered"),
        "rts": _rts(impact.get("rts")),
    }
    slo["budget_words"] = _budget_words(slo)
    slo["rts_words"] = _rts_words(slo)
    return slo


def _load_words(metric: object, seen: float, target: float) -> str | None:
    """A missed promise of the load in plain words; None for another metric."""
    if metric == "load.latency_p95_ms":
        return (
            f"p95 of the checkout: {seen:.0f} ms, and the promise is at most "
            f"{target:g} ms."
        )
    if metric == "load.error_rate":
        return (
            f"Failed checkouts: {seen * 100:.1f} %, and the promise is at most "
            f"{target * 100:g} %."
        )
    return None


def missed_promises(objectives: list[dict[str, Any]]) -> list[str]:
    """Each objective the run breached, in plain words, from the objective
    states of the journal (drlab.engine.objective_states)."""
    words = []
    for row in objectives:
        if row.get("state") != "breached":
            continue
        seen, target = row.get("observed"), row.get("threshold")
        said = (
            _load_words(row.get("metric"), seen, target)
            if _number(seen) and _number(target)
            else None
        )
        words.extend([said] if said else missed_targets([row]))
    return words


def _score_words(score: object, stopped: object, exit_code: object) -> str:
    """Why `tumult gameday run` exited as it did, in plain words: it exits 0
    when the day ran every run and its score is at or above the bar."""
    if isinstance(stopped, dict):
        return (
            f"The day stopped at run {stopped.get('position')} "
            f"({stopped.get('experiment')}): {stopped.get('reason')}. A GameDay "
            f"that stops fails whatever its score, so tumult gameday run exited "
            f"{exit_code}."
        )
    value = score if _number(score) else 0
    side = "at or above" if value >= SCORE_BAR else "below"
    said = f"The score of the day is {value:.2f}, {side} the bar of {SCORE_BAR:.2f}"
    if (value >= SCORE_BAR) == (exit_code == 0):
        return f"{said}, so tumult gameday run exited {exit_code}."
    return (
        f"{said}, and yet tumult gameday run exited {exit_code}: a run or the "
        "GameDay was not stored. Its log (tumult.log) says why."
    )


def day_readout(
    journal: dict[str, Any], facts: dict[str, Any], exit_code: int | None
) -> dict[str, Any]:
    """The score of a GameDay and its parts against the bar, whether it
    passed or stopped, the exit code of `tumult gameday run`, whether the
    exit code follows the score, and why it exited, in words. `facts` are
    the facts of the journal (labkit.journal)."""
    stopped = journal.get("stopped")
    passed = facts.get("gameday.passed") is True
    return {
        "score": facts.get("gameday.score"),
        "pass_rate": facts.get("gameday.pass_rate"),
        "recovery": facts.get("gameday.recovery"),
        "load_impact": facts.get("gameday.load_impact"),
        "compliance": facts.get("gameday.compliance"),
        "bar": SCORE_BAR,
        "passed": passed,
        "stopped": stopped if isinstance(stopped, dict) else None,
        "exit_code": exit_code,
        "exit_follows_score": (exit_code == 0) == passed,
        "words": _score_words(facts.get("gameday.score"), stopped, exit_code),
    }


def _forecast(run: dict[str, Any]) -> dict[str, Any] | None:
    """The forecast a run was judged on: its estimate block, and how Tumult
    judged it (the analysis of the journal). None for a run with none."""
    estimate = run.get("estimate")
    if not isinstance(estimate, dict):
        return None
    found = run.get("analysis")
    analysis: dict[str, Any] = found if isinstance(found, dict) else {}
    return {
        "expected_outcome": estimate.get("expected_outcome"),
        "expected_recovery_s": estimate.get("expected_recovery_s"),
        "expected_data_loss": estimate.get("expected_data_loss"),
        "rationale": estimate.get("rationale"),
        "accuracy": analysis.get("estimate_accuracy"),
        "recovery_delta_s": analysis.get("estimate_recovery_delta_s"),
        "data_loss_correct": analysis.get("estimate_data_loss_correct"),
    }


def _origin_ns(journal: dict[str, Any]) -> int | None:
    """The time the day counts its seconds from: the first window of the
    shared load, or the start of the GameDay."""
    load = journal.get("load_result")
    samples = load.get("samples") or [] if isinstance(load, dict) else []
    starts = [item["ts_ns"] for item in samples if _number(item.get("ts_ns"))]
    if starts:
        return int(min(starts))
    start = journal.get("started_at_ns")
    return int(start) if _number(start) else None


def _recovery(run: dict[str, Any]) -> dict[str, Any] | None:
    """The RTO and the RPO of a run; None for a run that has neither."""
    numbers = recovery_numbers(run)
    if not numbers or all(value is None for value in numbers.values()):
        return None
    return numbers


def _seconds_in(origin: int | None, at: object) -> float | None:
    """Seconds from `origin` to `at`, both in nanoseconds; 0.0, not -0.0,
    for a time a hair before the origin."""
    if origin is None or not _number(at):
        return None
    return round((at - origin) / 1e9, 1) + 0.0


def _json_object(text: Any) -> dict[str, Any] | None:
    """`text` read as a JSON object; None when it is no JSON object."""
    if not isinstance(text, str):
        return None
    try:
        value = json.loads(text)
    except ValueError:
        return None
    return value if isinstance(value, dict) else None


def _printed(output: str) -> dict[str, Any] | str:
    """What a step printed: the JSON body a tumult-http step got, when the
    step printed the line of tumult-http and the body is a JSON object, else
    the text."""
    line = _json_object(output)
    body = _json_object(line.get("body")) if line else None
    return output if body is None else body


def day_runs(journal: dict[str, Any]) -> list[dict[str, Any]]:
    """Each run of a GameDay: its title, its kind and its status, its time
    in the day in seconds (`from_s`, `to_s`), whether it had a load of its
    own, its objectives, its RTO and RPO, what its steps printed (the JSON
    body a tumult-http step got), and the
    forecast it was judged on."""
    origin = _origin_ns(journal)
    runs = journal.get("experiment_journals") or []
    return [
        {
            "number": number,
            "title": run.get("experiment_title"),
            "kind": run.get("kind"),
            "status": run.get("status"),
            "from_s": _seconds_in(origin, run.get("started_at_ns")),
            "to_s": _seconds_in(origin, run.get("ended_at_ns")),
            "own_load": run.get("load_result") is not None,
            "objectives": objective_states(run),
            "recovery": _recovery(run),
            "printed": {
                step["name"]: _printed(step["output"])
                for step in run.get("method_results") or []
                if isinstance(step, dict) and isinstance(step.get("output"), str)
            },
            "forecast": _forecast(run),
        }
        for number, run in enumerate(runs, start=1)
        if isinstance(run, dict)
    ]


def day_windows(journal: dict[str, Any]) -> list[dict[str, Any]]:
    """Each window of the shared load of a GameDay: when it began in seconds
    from the first, how long it ran, its error rate, its p95 and its
    requests, and the run whose time its middle falls in (None between and
    after the runs)."""
    load = journal.get("load_result")
    samples = load.get("samples") or [] if isinstance(load, dict) else []
    windows = [
        item
        for item in samples
        if isinstance(item, dict)
        and _number(item.get("ts_ns"))
        and _number(item.get("duration_s"))
    ]
    origin = _origin_ns(journal)
    spans = [
        (run["number"], run["from_s"], run["to_s"])
        for run in day_runs(journal)
        if run["from_s"] is not None and run["to_s"] is not None
    ]
    rows = []
    for item in windows:
        at_s = _seconds_in(origin, item["ts_ns"]) or 0.0
        middle = at_s + item["duration_s"] / 2
        rows.append(
            {
                "at_s": at_s,
                "seconds": item["duration_s"],
                "error_rate": item.get("error_rate"),
                "p95_ms": item.get("latency_p95_ms"),
                "requests": item.get("requests"),
                "run": next(
                    (number for number, begin, end in spans if begin <= middle < end),
                    None,
                ),
            }
        )
    return rows

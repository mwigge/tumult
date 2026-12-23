"""A run that the Tour asked for, from the request to its evidence.

The daemon of Krönika holds the run. `follow` asks tumult-mcp where it
stands and says it in words a learner can act on, for each way a run goes:
it waits for a person, it runs, it ended, a person refused it, or its
request ran out. Nothing here approves or stops a run.
"""

import asyncio
import re
from typing import Any

from labkit.kronika import Kronika, look_up
from tour.lessons import Experiment
from tour.mcp import McpError, TumultMcp, facts

STATUS = "tumult_run_status"
FINDINGS = "tumult_run_findings"
# The user of the token for MCP of the labs (lab_setup.py): the one who asks.
USER = "demo-tour"
RUN_ID = re.compile(r"[A-Za-z0-9-]{1,100}")
NOT_OURS = "The Tour asked for no such run."
AGAIN = "Run the lesson again to ask again."
NOT_STORED = (
    "Krönika has the request and no evidence of its run. Open the page of the run."
)
# The states of a run that no step follows.
STARTS = frozenset({"queued", "validating"})
# The trail of a run whose approval no longer holds.
CHANGED = frozenset({"approval_voided", "request_changed"})


class NotOurs(LookupError):
    """The run is not one that the Tour asked for."""


def _event(told: dict, name: str) -> dict:
    """The last event `name` of the trail of a run, or an empty one."""
    trail = [event for event in told.get("trail") or [] if isinstance(event, dict)]
    return next((event for event in reversed(trail) if event.get("event") == name), {})


def _waiting(told: dict) -> str:
    """What a run that waits for a person says."""
    approval = told.get("approval") or {}
    blocked = approval.get("cannot_approve")
    if isinstance(blocked, dict):
        return f"No one can approve this run now. {blocked.get('hint')}"
    if any(_event(told, name) for name in CHANGED):
        return "The plan or a tool changed, so the run waits for a new approval."
    return "The run waits for a person. No step ran yet."


def _never_ran(told: dict) -> str:
    """Why a run that ended ran no step."""
    state = told.get("state")
    if state == "rejected":
        event = _event(told, "rejected")
        note = f": {event['detail']}" if event.get("detail") else ""
        return f"{event.get('actor') or 'A person'} said no{note}. No step ran. {AGAIN}"
    if state == "expired":
        return f"No one approved the run in time. No step ran. {AGAIN}"
    if state == "aborted":
        return f"A person stopped the run before it started. No step ran. {AGAIN}"
    return f"The run did not start: {told.get('error') or 'the daemon gave no reason'}"


def _on_its_way(told: dict) -> str | None:
    """What a run that has not ended says, or None for one that ended."""
    state = told.get("state")
    by = f"{told['approved_by']} approved it. " if told.get("approved_by") else ""
    if state == "pending_approval":
        return _waiting(told)
    if state in STARTS:
        return f"{by}The run is about to start."
    if state == "running":
        return f"{by}The run goes on now."
    if state == "stopping":
        return "A person stopped the run. Its rollbacks go on now."
    if state == "orphaned":
        return "The daemon restarted during the run. Its rollback comes first."
    return None


def _slos(told: dict) -> list[dict]:
    """What the run did to each SLO it named: the band of the SLO at its
    start (None when the run could not read it) and the budget it burned."""
    return [
        {
            "id": cost.get("slo_id"),
            "band_at_start": cost.get("band_at_start"),
            "budget_burned": cost.get("budget_burned"),
            "bad_events": cost.get("bad_events"),
        }
        for cost in told.get("slo_costs") or []
        if isinstance(cost, dict)
    ]


def _run(told: dict, evidence_id: str, experiment: Experiment) -> dict:
    """The run as its evidence in Krönika says it went."""
    run = told.get("run") or {}
    status = run.get("status")
    if not isinstance(status, str):
        raise McpError(f"{FINDINGS} gave no status of the run.")
    duration = run.get("duration_ns")
    return {
        "id": evidence_id,
        "title": run.get("name") or experiment.title,
        "status": status,
        "seconds": round(duration / 1e9, 1) if isinstance(duration, int) else None,
        "expected": experiment.expect,
        "as_planned": status == experiment.expect,
        "slos": _slos(told),
    }


def _answer(told: dict, *, done: bool, said: str, **more: Any) -> dict:
    return {
        "run_id": told.get("run_id"),
        "state": told.get("state"),
        "waits": told.get("state") == "pending_approval",
        "done": done,
        "said": said,
        "asked_by": told.get("requested_by"),
        "approved_by": told.get("approved_by"),
        "run": None,
        "kronika": None,
        **more,
    }


async def follow(
    mcp: TumultMcp, kronika: Kronika | None, experiment: Experiment, run_id: str
) -> dict:
    """Where the run `run_id` stands, and its evidence once it ended.

    Raises NotOurs for a run the Tour did not ask for, and McpError when
    tumult-mcp gives no answer.
    """
    if not RUN_ID.fullmatch(run_id):
        raise NotOurs(NOT_OURS)
    told = facts(STATUS, await mcp.call(STATUS, {"run_id": run_id}))
    if told.get("requested_by") != USER:
        raise NotOurs(NOT_OURS)
    on_its_way = _on_its_way(told)
    if on_its_way:
        return _answer(told, done=False, said=on_its_way)
    evidence_id = told.get("experiment_id")
    if not isinstance(evidence_id, str):
        return _answer(told, done=True, said=_never_ran(told))
    found = facts(FINDINGS, await mcp.call(FINDINGS, {"run_id": evidence_id}))
    run = _run(found, evidence_id, experiment)
    saved = None
    if kronika is not None:
        saved = await asyncio.to_thread(look_up, kronika, evidence_id, NOT_STORED)
    said = f"{run['status']} in {run['seconds']} seconds"
    if told.get("state") == "rollback_pending":
        said = (
            "The run ended and its rollback did not. An admin retries it on its page."
        )
    return _answer(told, done=True, said=said, run=run, kronika=saved)

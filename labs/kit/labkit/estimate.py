"""The prediction of a learner, saved as the estimate block of the run.

Before a run the learner says what will happen. The lab writes the
prediction into the experiment of the run as its `estimate` block, so the
Tumult journal keeps it. Tumult judges it against what the run measured:
`analysis.estimate_accuracy` is 1 when the run measured the expected outcome
and 0 when it measured another. The run record keeps the prediction in
`estimate`, and once the run ended, how Tumult judged it:

    {"expected_outcome": "deviated", "accuracy": 1.0}

`accuracy` is None while the run goes on, and when Tumult could not judge
the prediction, such as for a run that was stopped.
"""

from pathlib import Path
from typing import Any, Literal, get_args

from labkit.access import Payload
from labkit.journal import read_journal

Outcome = Literal["deviated", "recovered", "unaffected"]
OUTCOMES = frozenset(get_args(Outcome))


class Estimate(Payload):
    """What the learner expects the run to measure, in the words of Tumult."""

    expected_outcome: Outcome


def estimate_block(estimate: Estimate) -> str:
    """The `estimate` block of an experiment file, in TOON."""
    return f"estimate:\n  expected_outcome: {estimate.expected_outcome}\n"


def prediction(estimate: Estimate | None) -> dict[str, Any] | None:
    """The estimate of a run record when the run starts: not judged yet."""
    if estimate is None:
        return None
    return {"expected_outcome": estimate.expected_outcome, "accuracy": None}


def journal_estimate(path: Path) -> dict[str, Any] | None:
    """The estimate in the journal at `path`, with how Tumult judged it.

    None when the journal holds no estimate. A JournalError when the journal
    cannot be read.
    """
    journal = read_journal(path)
    estimate = journal.get("estimate")
    if not isinstance(estimate, dict):
        return None
    outcome = estimate.get("expected_outcome")
    if outcome not in OUTCOMES:
        return None
    analysis = journal.get("analysis")
    accuracy = analysis.get("estimate_accuracy") if isinstance(analysis, dict) else None
    if isinstance(accuracy, bool) or not isinstance(accuracy, (int, float)):
        return {"expected_outcome": outcome, "accuracy": None}
    return {"expected_outcome": outcome, "accuracy": float(accuracy)}

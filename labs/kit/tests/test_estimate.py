"""The prediction of a learner, kept as the estimate block of Tumult."""

from pathlib import Path

import pytest
from pydantic import ValidationError

from labkit import journal_reader
from labkit.estimate import Estimate, estimate_block, journal_estimate, prediction
from labkit.journal import JournalError

JOURNALS = Path(__file__).with_name("journals")
# A real journal of a run with no estimate: `estimate: null`, `analysis: null`.
PLAIN = JOURNALS / "api-malformed-input.journal.toon"


def judged(tmp_path: Path, outcome: str, accuracy: str | None) -> Path:
    """The real journal as Tumult writes it for a run with an estimate.

    `accuracy` is the `analysis.estimate_accuracy` it holds; None leaves
    `analysis: null`, as Tumult writes it for a run it did not analyse.
    """
    text = PLAIN.read_text().replace(
        "\nestimate: null\n",
        f"\nestimate:\n  expected_outcome: {outcome}\n  confidence: null\n",
        1,
    )
    if accuracy is not None:
        text = text.replace(
            "\nanalysis: null\n",
            f"\nanalysis:\n  estimate_accuracy: {accuracy}\n  resilience_score: 1\n",
            1,
        )
    path = tmp_path / "journal.toon"
    path.write_text(text)
    return path


def test_a_prediction_becomes_the_estimate_block_tumult_reads():
    experiment = "title: lab demo\ntarget:\n  system: demo\n  environment: lab\n"
    block = estimate_block(Estimate(expected_outcome="deviated"))
    document = journal_reader.read_toon(experiment + block)
    assert document["estimate"] == {"expected_outcome": "deviated"}
    assert document["target"] == {"system": "demo", "environment": "lab"}


@pytest.mark.parametrize(
    "accuracy,seen",
    [("1", 1.0), ("0", 0.0), ("null", None), (None, None)],
    ids=["right", "wrong", "not-judged", "no-analysis"],
)
def test_the_journal_says_how_tumult_judged_the_prediction(tmp_path, accuracy, seen):
    path = judged(tmp_path, "deviated", accuracy)
    assert journal_estimate(path) == {"expected_outcome": "deviated", "accuracy": seen}


def test_a_journal_with_no_estimate_has_no_judgement():
    assert journal_estimate(PLAIN) is None


def test_an_estimate_with_an_outcome_tumult_does_not_name_is_no_judgement(tmp_path):
    assert journal_estimate(judged(tmp_path, "broken", "1")) is None


def test_a_journal_the_lab_cannot_read_raises_a_journal_error(tmp_path):
    path = tmp_path / "journal.toon"
    path.write_text("status: completed\n    estimate: wrong\n")
    with pytest.raises(JournalError, match="cannot be read: line 2"):
        journal_estimate(path)


@pytest.mark.parametrize("outcome", ["deviated", "recovered", "unaffected"])
def test_a_prediction_names_an_outcome_tumult_judges(outcome):
    assert prediction(Estimate(expected_outcome=outcome)) == {
        "expected_outcome": outcome,
        "accuracy": None,
    }


@pytest.mark.parametrize(
    "fields",
    [
        {"expected_outcome": "broken"},
        {"expected_outcome": "deviated", "rationale": "a guess"},
        {},
    ],
    ids=["unknown-outcome", "other-field", "no-outcome"],
)
def test_a_prediction_tumult_does_not_take_is_refused(fields):
    with pytest.raises(ValidationError):
        Estimate(**fields)


def test_a_run_with_no_prediction_has_no_estimate():
    assert prediction(None) is None

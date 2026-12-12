"""A change to the kit runs the checks of every lab that uses it."""

from pathlib import Path

import pytest
import yaml

REPO = Path(__file__).resolve().parents[3]


def workflow_paths(name: str, event: str) -> list[str]:
    workflow = yaml.safe_load((REPO / ".github/workflows" / name).read_text())
    # YAML 1.1 reads the bare key `on` as true.
    triggers = workflow.get("on", workflow.get(True))
    return triggers[event]["paths"]


@pytest.mark.parametrize("event", ["push", "pull_request"])
def test_the_chaos_lab_workflow_runs_when_the_kit_changes(event):
    assert "labs/kit/**" in workflow_paths("chaos-lab.yml", event)
    assert "chaos-lab/**" in workflow_paths("chaos-lab.yml", event)


def test_the_chaos_lab_check_also_checks_the_kit():
    check = (REPO / "chaos-lab/scripts/check.sh").read_text()
    assert "pytest ../labs/kit/tests" in check
    assert "--cov=labkit" in check


def test_the_examples_proof_runs_when_the_journal_reader_changes():
    """scripts/check-proof-journals.py reads every proof journal with it."""
    paths = workflow_paths("examples-proof.yml", "pull_request")
    assert "scripts/check-proof-journals.py" in paths
    assert "labs/kit/labkit/journal_reader.py" in paths

"""A change to the labs image or its compose file runs the lab checks."""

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
def test_the_lab_workflow_runs_when_the_labs_image_changes(event):
    paths = workflow_paths("chaos-lab.yml", event)
    assert "labs/engine/**" in paths
    assert "docker/docker-compose.labs.yml" in paths


def test_the_lab_check_also_checks_the_labs_image():
    check = (REPO / "chaos-lab/scripts/check.sh").read_text()
    for line in (
        ".venv/bin/ruff check ../labs/engine",
        ".venv/bin/black --check --workers 1 ../labs/engine",
        ".venv/bin/mypy --config-file ../labs/engine/pyproject.toml ../labs/engine/install_tools.py ../labs/engine/labs_app.py ../labs/engine/lab_setup.py",
        ".venv/bin/bandit -r ../labs/engine -x ../labs/engine/tests -ll",
        ".venv/bin/python -m pytest ../labs/engine/tests --cov=install_tools --cov=labs_app --cov=lab_setup --cov-report=term-missing --cov-fail-under=95",
    ):
        assert line + "\n" in check, line

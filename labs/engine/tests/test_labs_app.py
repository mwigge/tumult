"""The labs shell of the demo stack: its home page, and the chaos lab at /chaos/."""

import json
import sys
from pathlib import Path

import pytest
from fastapi.testclient import TestClient

from labkit.shell import WEB_DIR

CHAOS = Path(__file__).resolve().parents[3] / "chaos-lab"
FAKE_TUMULT = '#!{python}\nimport sys\nprint("tumult 3.1.1")\n'


@pytest.fixture
def shell(tmp_path, monkeypatch):
    """The app the labs image serves, with the settings the compose file gives
    it. Nothing listens on the target port, so the target reads unhealthy."""
    binary = tmp_path / "tumult"
    binary.write_text(FAKE_TUMULT.format(python=sys.executable))
    binary.chmod(0o700)
    monkeypatch.setenv("LAB_CONTROL_TOKEN", "private" * 8)
    monkeypatch.delenv("LAB_CONTROL_TOKEN_FILE", raising=False)
    monkeypatch.setenv("LAB_TARGET_URL", "http://127.0.0.1:1")
    monkeypatch.setenv("LAB_DATA_DIR", str(tmp_path / "data" / "chaos"))
    monkeypatch.setenv("TUMULT_BIN", str(binary))
    from labs_app import app

    with TestClient(app, base_url="http://localhost:8088") as client:
        yield client


def test_the_home_page_lists_the_chaos_lab(shell):
    assert shell.get("/").text == (WEB_DIR / "home.html").read_text()
    labs = shell.get("/api/labs").json()
    assert labs["running"] is None
    assert [(lab["path"], lab["title"]) for lab in labs["labs"]] == [
        ("chaos/", "Chaos lab")
    ]


def test_the_chaos_lab_answers_at_chaos_with_its_own_page_and_lessons(shell):
    assert shell.get("/chaos/").text == (CHAOS / "web" / "index.html").read_text()
    assert shell.get("/chaos/guide.html").status_code == 200
    assert shell.get("/chaos/app.js").status_code == 200
    assert shell.get("/chaos/kit/shell.js").text == (WEB_DIR / "shell.js").read_text()
    lessons = json.loads((CHAOS / "agent" / "lessons.json").read_text())["lessons"]
    scenarios = shell.get("/chaos/api/scenarios").json()
    assert sorted(item["id"] for item in scenarios) == sorted(
        lesson["id"] for lesson in lessons
    )


def test_the_chaos_lab_runs_tumult_of_the_image_and_keeps_its_runs_apart(
    shell, tmp_path
):
    status = shell.get("/chaos/api/status").json()
    assert status["engine"] == {"available": True, "version": "tumult 3.1.1"}
    assert status["target"] == {"healthy": False}
    assert (tmp_path / "data" / "chaos").is_dir()


def test_the_image_answers_its_health_check(shell):
    assert shell.get("/api/health").json() == {"status": "ok"}

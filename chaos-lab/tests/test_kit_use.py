"""The chaos lab is built on the shared lab kit, not on a copy of it."""

import re
from pathlib import Path
from unittest.mock import AsyncMock

import pytest
from fastapi.testclient import TestClient

from agent.app import COOKIE, create_app
from agent.engine import LabEngine
from agent.tutor import TUTOR_PROMPT
from labkit.runs import RunLifecycle
from labkit.sessions import SessionStore
from labkit.shell import WEB_DIR

ROOT = Path(__file__).parents[1]


@pytest.fixture
def client():
    engine = AsyncMock()
    engine.scenarios = lambda: []
    engine.health.return_value = {"tumult": True, "target": True, "version": "2.22.0"}
    app = create_app(engine=engine, web_dir=ROOT / "web")
    with TestClient(app, base_url="http://localhost:8089") as client:
        yield client


def test_sessions_live_in_the_kit_store_under_the_chaos_cookie(client):
    store = client.app.state.sessions
    assert isinstance(store, SessionStore)
    assert store.cookie == COOKIE == "chaos_lab_session"
    client.get("/api/status")
    assert len(store) == 1


def test_the_engine_runs_on_the_kit_run_lifecycle():
    assert issubclass(LabEngine, RunLifecycle)
    for name in ("get", "list_runs", "stop", "close", "journal_path"):
        assert name not in vars(LabEngine)


@pytest.mark.parametrize("name", ["shell.js", "shell.css"])
def test_the_lab_serves_the_shared_shell(client, name):
    response = client.get(f"/kit/{name}")
    assert response.status_code == 200
    assert response.text == (WEB_DIR / name).read_text()


@pytest.mark.parametrize("page", ["index.html", "guide.html"])
def test_both_pages_use_the_shared_stylesheet(client, page):
    html = client.get(f"/{page}").text
    assert '<link rel="stylesheet" href="kit/shell.css" />' in html
    assert not (ROOT / "web" / "styles.css").exists()


@pytest.mark.parametrize("page", ["index.html", "guide.html", "app.js"])
def test_the_lab_names_no_absolute_address_so_it_works_under_a_path(page):
    """The labs shell serves this lab at /chaos/, and the standalone lab at /."""
    absolute = re.compile(
        r"""["'`]/(?:api|kit)\b|(?:href|src)=["']/(?!/)|from\s+["']/"""
    )
    for number, line in enumerate((ROOT / "web" / page).read_text().splitlines(), 1):
        assert not absolute.search(line), f"{page}:{number}: {line}"


def test_the_page_script_imports_the_shell_instead_of_a_copy():
    script = (ROOT / "web" / "app.js").read_text()
    assert 'from "./kit/shell.js";' in script
    for copied in ("async function api(", "function openSettings(", "fetch("):
        assert copied not in script


def test_the_tutor_gets_the_chaos_prompt(client, monkeypatch):
    tutor = AsyncMock(return_value="Measure the baseline.")
    monkeypatch.setattr("labkit.tutor.ask_provider", tutor)
    client.get("/api/status")
    client.post("/api/settings", json={"provider": "ollama", "model": "llama3.2:3b"})
    assert client.post("/api/ask", json={"q": "explain"}).status_code == 200
    assert tutor.call_args.args[3] == TUTOR_PROMPT
    assert "Chaos Lab tutor" in TUTOR_PROMPT

"""The web shell: shared page assets at /kit, the lab page at /."""

import re

import pytest
from conftest import DemoLab, make_app
from fastapi.testclient import TestClient

from labkit.shell import WEB_DIR


@pytest.fixture
def client(tmp_path, fake_tumult):
    web = tmp_path / "web"
    (web / "kit").mkdir(parents=True)
    (web / "index.html").write_text("<h1>Demo lab</h1>")
    (web / "kit" / "shell.js").write_text("lab copy must not win")
    engine = DemoLab(tmp_path / "data", fake_tumult)
    with TestClient(make_app(engine, web), base_url="http://localhost:8089") as client:
        yield client


@pytest.mark.parametrize(
    "name,kind", [("shell.js", "text/javascript"), ("shell.css", "text/css")]
)
def test_the_shared_shell_assets_are_served_from_the_kit(client, name, kind):
    response = client.get(f"/kit/{name}")
    assert response.status_code == 200
    assert response.headers["content-type"].startswith(kind)
    assert response.text == (WEB_DIR / name).read_text()
    assert response.headers["x-content-type-options"] == "nosniff"


def test_the_lab_page_is_served_at_the_root(client):
    assert client.get("/").text == "<h1>Demo lab</h1>"
    assert client.get("/kit/missing.js").status_code == 404


def test_a_lab_without_a_web_folder_still_serves_the_shell(tmp_path, fake_tumult):
    engine = DemoLab(tmp_path / "data", fake_tumult)
    app = make_app(engine, tmp_path / "no-web")
    with TestClient(app, base_url="http://localhost:8089") as client:
        assert client.get("/kit/shell.css").status_code == 200
        assert client.get("/").status_code == 404


def test_the_shell_module_exports_what_a_lab_page_imports():
    source = (WEB_DIR / "shell.js").read_text()
    exported = set(
        re.findall(r"^export (?:async )?(?:function|const) ([\w$]+)", source, re.M)
    )
    assert exported == {
        "$",
        "api",
        "node",
        "notice",
        "formatTime",
        "readable",
        "isActive",
        "createTutor",
    }
    assert "innerHTML" not in source
    assert "localStorage" not in source
